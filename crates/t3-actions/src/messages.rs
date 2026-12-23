//! Mandar mensajes y manejar la cola y el turno. Las reglas de cuándo se puede están en [`crate::turn`].
//!
//! Comandos de T3 Code (MIT): `packages/client-runtime/src/operations/commands.ts` y
//! `apps/web/src/components/chat/useComposerResume.ts`.

use serde_json::{Value, json};
use t3_state::Effect;
use t3_state::record::{flag, id, is_nil, str_of, text};

use crate::attachments::{Attachment, limit_error};
use crate::config::{InteractionMode, RuntimeMode};
use crate::failure::Failure;
use crate::mentions::context;
use crate::reply::Reply;
use crate::selection::Selection;
use crate::server::{DISPATCH, LAUNCH, Pending, Receipt, Server, typed};
use crate::turn::Delivery;

/// Unidades UTF-16, como las cuenta el servidor.
pub const MAX_TEXT: usize = 120_000;

/// Un mensaje por mandar.
#[derive(Debug, Clone)]
pub struct Message {
    /// Su identidad, ya puesta: sirve para dibujarlo antes de que el servidor lo confirme.
    pub id: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// `None`: el modelo que ya tiene el hilo.
    pub selection: Option<Selection>,
    /// Sale de [`Turn::delivery`](crate::turn::Turn::delivery).
    pub delivery: Delivery,
    /// El servidor al que va. Hace falta si el texto nombra otros hilos; vacío, van como texto.
    pub environment: String,
    /// La respuesta que contesta. Va nombrada al principio del texto: ver [`Message::replying`].
    pub reply: Option<Reply>,
    /// Empieza de cero: el agente no lee lo anterior del hilo. Necesita `freshContext` en
    /// [`Config::has`](crate::Config::has).
    pub fresh: bool,
}

impl Message {
    pub fn new(text: impl Into<String>) -> Message {
        Message {
            id: t3_wire::new_id(),
            text: text.into(),
            attachments: Vec::new(),
            selection: None,
            delivery: Delivery::Auto,
            environment: String::new(),
            reply: None,
            fresh: false,
        }
    }

    /// Contesta a `reply`.
    pub fn replying(mut self, reply: Option<Reply>) -> Message {
        if let Some(reply) = &reply {
            self.text = reply.before(&self.text);
        }
        self.reply = reply;
        self
    }

    /// Por qué no se puede mandar. `None`: se puede.
    pub fn problem(&self) -> Option<String> {
        problem(&self.text, &self.attachments)
    }

    /// Los campos que comparten un hilo nuevo y uno existente.
    pub(crate) fn body(&self) -> Value {
        let mut out = json!({
            "messageId": self.id, "text": self.text,
            "attachments": self.attachments.iter().map(Attachment::json).collect::<Vec<_>>(),
        });
        let reply = self.reply.iter().map(|r| r.json().clone());
        let images = self.attachments.iter().filter_map(Attachment::context);
        let known: Vec<Value> = reply.chain(images).collect();
        if let Some(context) = context(&self.text, &self.environment, &known) {
            out["context"] = context;
        }
        out
    }

    fn payload(&self, thread: &str) -> Value {
        let mut out = self.body();
        for (key, value) in [
            ("type", "message.dispatch"),
            ("threadId", thread),
            ("createdBy", "user"),
            ("creationSource", "web"),
        ] {
            out[key] = value.into();
        }
        if self.fresh {
            out["freshContext"] = true.into();
        }
        let (mode, intent) = match self.delivery {
            // Empezar de cero no se puede en el medio de un turno.
            Delivery::Steer | Delivery::Restart if self.fresh => ("queue_after_active", None),
            Delivery::Auto => ("start_immediately", Some("auto")),
            Delivery::Steer => ("start_immediately", Some("steer")),
            Delivery::Restart => ("start_immediately", Some("restart")),
            Delivery::Queue => ("queue_after_active", None),
        };
        out["dispatchMode"] = typed(mode);
        if let Some(intent) = intent {
            out["deliveryIntent"] = intent.into();
        }
        if let Some(selection) = &self.selection {
            out["modelSelection"] = selection.json();
        }
        out
    }
}

fn problem(text: &str, attachments: &[Attachment]) -> Option<String> {
    if text.trim().is_empty() && attachments.is_empty() {
        return Some("There is nothing to send.".into());
    }
    if text.encode_utf16().count() > MAX_TEXT {
        return Some(format!("The message is over {MAX_TEXT} characters."));
    }
    limit_error(attachments)
}

fn find<'a>(projection: &'a Value, list: &str, wanted: &str) -> Option<&'a Value> {
    projection[list]
        .as_array()?
        .iter()
        .find(|one| id(one) == wanted)
}

fn run_status<'a>(projection: &'a Value, run: &str) -> Option<&'a str> {
    find(projection, "runs", run).map(|run| str_of(run, "status"))
}

/// El mensaje ya no espera: salió, se redirigió o se canceló.
fn left_queue(run: &str) -> impl Fn(&Value) -> bool + Send + Sync + use<> {
    let run = run.to_string();
    move |p| run_status(p, &run).is_none_or(|status| status != "queued")
}

/// Un cambio sobre un mensaje en espera. Lo que va en `None` queda como estaba.
#[derive(Debug, Clone, Default)]
pub struct Edit {
    pub text: String,
    /// `Some` reemplaza a todos.
    pub attachments: Option<Vec<Attachment>>,
    pub selection: Option<Selection>,
    /// Como en [`Message::environment`].
    pub environment: String,
    /// Lo que nombraba ([`Queued::records`](crate::turn::Queued)): se conserva lo que siga en el texto.
    pub records: Vec<Value>,
}

impl Edit {
    /// Si el servidor ya tiene el mensaje así.
    fn is_in(&self, projection: &Value, run: &str) -> bool {
        let Some(run) = find(projection, "runs", run) else {
            return false;
        };
        let Some(message) = find(projection, "messages", str_of(run, "userMessageId")) else {
            return false;
        };
        let ids = |all: &[Attachment]| all.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        str_of(message, "text") == self.text
            && self
                .attachments
                .as_ref()
                .is_none_or(|new| ids(new) == ids(&Attachment::all(&message["attachments"])))
            && self.selection.as_ref().is_none_or(|new| {
                Selection::read(&run["modelSelection"]).is_some_and(|now| now.same(new))
            })
    }
}

/// Un envío que se puede guardar en disco: si la app se cierra en el medio, al volver se termina con
/// [`Server::finish`] sin mandarlo dos veces.
impl Pending {
    /// Lo deja listo, sin mandar nada. Se manda con [`Server::deliver`].
    pub fn message(thread: &str, message: &Message) -> Result<Pending, Failure> {
        match message.problem() {
            Some(why) => Err(Failure::NotAllowed(why)),
            None => Ok(message_command(
                thread,
                &message.id,
                message.payload(thread),
            )),
        }
    }

    /// Para guardar. Es el mensaje entero: tratarlo como privado. `None` si no es un mensaje.
    pub fn saved(&self) -> Option<&Value> {
        self.outgoing().map(|_| self.payload())
    }

    /// Lo contrario de [`Pending::saved`]. `None` si está incompleto.
    pub fn restore(saved: Value) -> Option<Pending> {
        text(&saved, "commandId")?;
        let out = Outgoing::read(&saved)?;
        let effect = Effect::Message {
            thread: out.thread.into(),
            message: out.message.into(),
        };
        let method = if out.starts { LAUNCH } else { DISPATCH };
        Some(Pending::new(method, saved, effect))
    }

    /// Lo que lleva, si es un mensaje.
    pub fn outgoing(&self) -> Option<Outgoing<'_>> {
        Outgoing::read(self.payload())
    }
}

/// Un mensaje que está saliendo, visto desde afuera.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing<'a> {
    pub thread: &'a str,
    pub message: &'a str,
    /// Sin la referencia a la respuesta que contesta.
    pub text: &'a str,
    pub reply: Option<Reply>,
    pub attachments: Vec<Attachment>,
    /// Crea el hilo.
    pub starts: bool,
}

impl Outgoing<'_> {
    fn read(payload: &Value) -> Option<Outgoing<'_>> {
        let first = &payload["initialMessage"];
        let starts = first.is_object();
        if !starts && str_of(payload, "type") != "message.dispatch" {
            return None;
        }
        let body = if starts { first } else { payload };
        let (reply, said) = Reply::split(str_of(body, "text"), &body["context"]);
        Some(Outgoing {
            thread: text(payload, "threadId")?,
            message: text(body, "messageId")?,
            text: said,
            reply,
            attachments: Attachment::of(body),
            starts,
        })
    }
}

fn message_command(thread: &str, message: &str, payload: Value) -> Pending {
    let effect = Effect::Message {
        thread: thread.into(),
        message: message.into(),
    };
    Pending::new(DISPATCH, payload, effect)
}

impl Server {
    /// Manda un mensaje a un hilo. Vuelve cuando el servidor lo aceptó, no cuando el agente contesta.
    pub fn send(&self, thread: &str, message: &Message) -> Result<Receipt, Failure> {
        self.deliver(Pending::message(thread, message)?)
    }

    /// Manda por primera vez algo preparado con [`Pending::message`]. Si pudo haber salido antes, va
    /// [`Server::finish`].
    pub fn deliver(&self, pending: Pending) -> Result<Receipt, Failure> {
        self.run(pending)
    }

    /// Sigue un turno que quedó cortado (`Turn::resumable`).
    pub fn continue_run(&self, thread: &str, run: &str) -> Result<Receipt, Failure> {
        // El texto lo reconoce el servidor: no traducir.
        let message = Message::new("Continue where you left off.");
        let mut payload = message.payload(thread);
        payload["manualContinuationOfRunId"] = run.into();
        if let Some(fields) = payload.as_object_mut() {
            fields.remove("deliveryIntent");
        }
        self.run(message_command(thread, &message.id, payload))
    }

    /// Interrumpe el turno. La cola queda detenida hasta [`Server::resume_queue`].
    pub fn interrupt(&self, thread: &str, run: &str) -> Result<Receipt, Failure> {
        let mut payload = typed("run.interrupt");
        payload["runId"] = run.into();
        payload["holdQueue"] = true.into();
        let run = run.to_string();
        self.on_thread(thread, payload, move |p| {
            let asked = p["turnItems"].as_array().is_some_and(|items| {
                items.iter().any(|item| {
                    str_of(item, "type") == "run_interrupt_request"
                        && str_of(item, "runId") == run
                        && str_of(item, "status") != "cancelled"
                })
            });
            asked
                || !matches!(
                    run_status(p, &run),
                    Some("preparing" | "starting" | "running" | "waiting")
                )
        })
    }

    /// Para lo que haya quedado corriendo sin turno: comandos y subagentes de fondo.
    pub fn stop_background(&self, thread: &str) -> Result<Receipt, Failure> {
        let mut payload = typed("thread.stop");
        payload["threadId"] = thread.into();
        self.run(Pending::new(DISPATCH, payload, Effect::Unknown))
    }

    /// Para un subagente. `thread` es el hilo que lo lanzó.
    pub fn stop_subagent(&self, thread: &str, subagent: &str) -> Result<Receipt, Failure> {
        let parent = self.thread(thread)?;
        let found = parent
            .subagents
            .iter()
            .find(|one| id(one) == subagent)
            .ok_or_else(|| Failure::not_allowed("That subagent is not in this thread."))?;
        let child = str_of(found, "childThreadId");
        let own_thread = str_of(found, "origin") == "app_owned" && !child.is_empty();
        if is_nil(found, "runId") {
            return match own_thread {
                true => self.stop_background(child),
                false => Err(Failure::not_allowed("That subagent cannot be stopped.")),
            };
        }
        let mut payload = typed("subagent.stop");
        payload["runId"] = found["runId"].clone();
        payload["subagentId"] = subagent.into();
        let wanted = subagent.to_string();
        let stopped = self.on_thread(thread, payload, move |p| {
            find(p, "subagents", &wanted).is_some_and(|one| {
                !matches!(
                    str_of(one, "status"),
                    "pending" | "running" | "waiting" | "idle"
                )
            })
        });
        // Con hilo propio, además se para el hilo: es lo que hace T3, y su resultado es el que cuenta.
        if own_thread {
            return self.stop_background(child);
        }
        stopped
    }

    /// Suelta la cola detenida.
    pub fn resume_queue(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_thread(thread, typed("queue.resume"), |p| {
            p["runs"].as_array().is_some_and(|runs| {
                !runs
                    .iter()
                    .any(|run| str_of(run, "status") == "queued" && flag(run, "queueHeld"))
            })
        })
    }

    /// "Enviar ya" sin nadie trabajando ([`SendNow::Start`](crate::turn::SendNow)).
    pub fn start_queued(&self, thread: &str, run: &str) -> Result<Receipt, Failure> {
        let mut payload = typed("queued-run.start");
        payload["runId"] = run.into();
        self.on_thread(thread, payload, left_queue(run))
    }

    /// "Enviar ya" con el agente trabajando: entra en el turno `active`.
    pub fn promote_queued(
        &self,
        thread: &str,
        run: &str,
        active: &str,
    ) -> Result<Receipt, Failure> {
        let mut payload = typed("queued-message.promote-to-steer");
        payload["queuedRunId"] = run.into();
        payload["targetRunId"] = active.into();
        self.on_thread(thread, payload, left_queue(run))
    }

    /// Lo saca de la cola.
    pub fn cancel_queued(&self, thread: &str, run: &str) -> Result<Receipt, Failure> {
        let mut payload = typed("queued-run.cancel");
        payload["runId"] = run.into();
        self.on_thread(thread, payload, left_queue(run))
    }

    /// Lo pone antes de `before`, o al final con `None`. Ver
    /// [`Turn::move_up`](crate::turn::Turn::move_up).
    pub fn move_queued(
        &self,
        thread: &str,
        run: &str,
        before: Option<&str>,
    ) -> Result<Receipt, Failure> {
        let mut payload = typed("queued-run.reorder");
        payload["runId"] = run.into();
        payload["beforeRunId"] = before.into();
        let (run, before) = (run.to_string(), before.map(str::to_string));
        self.on_thread(thread, payload, move |p| {
            let mut queue: Vec<_> = p["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|one| str_of(one, "status") == "queued")
                .collect();
            queue.sort_by_key(|one| one["queuePosition"].as_i64().or(one["ordinal"].as_i64()));
            let next = queue
                .iter()
                .position(|one| id(one) == run)
                .map(|at| queue.get(at + 1).map(|one| id(one)));
            next == Some(before.as_deref())
        })
    }

    pub fn edit_queued(&self, thread: &str, run: &str, edit: &Edit) -> Result<Receipt, Failure> {
        if let Some(why) = match &edit.attachments {
            Some(attachments) => problem(&edit.text, attachments),
            // Quedan los que tenía: un texto vacío lo juzga el servidor.
            None => (edit.text.encode_utf16().count() > MAX_TEXT)
                .then(|| format!("The message is over {MAX_TEXT} characters.")),
        } {
            return Err(Failure::NotAllowed(why));
        }
        let mut payload = typed("queued-run.edit");
        payload["runId"] = run.into();
        payload["text"] = edit.text.as_str().into();
        if let Some(attachments) = &edit.attachments {
            payload["attachments"] = attachments.iter().map(Attachment::json).collect();
        }
        if let Some(selection) = &edit.selection {
            payload["modelSelection"] = selection.json();
        }
        if let Some(context) = context(&edit.text, &edit.environment, &edit.records) {
            payload["context"] = context;
        }
        let (edit, run) = (edit.clone(), run.to_string());
        self.on_thread(thread, payload, move |p| edit.is_in(p, &run))
    }

    /// Qué puede hacer el agente sin preguntar. Vale desde el próximo turno.
    pub fn set_runtime_mode(&self, thread: &str, mode: RuntimeMode) -> Result<Receipt, Failure> {
        self.set_field(
            thread,
            "thread.runtime-mode.set",
            "runtimeMode",
            mode.as_str(),
        )
    }

    /// Planificar o hacer.
    pub fn set_interaction_mode(
        &self,
        thread: &str,
        mode: InteractionMode,
    ) -> Result<Receipt, Failure> {
        self.set_field(
            thread,
            "thread.interaction-mode.set",
            "interactionMode",
            mode.as_str(),
        )
    }

    fn set_field(
        &self,
        thread: &str,
        kind: &str,
        field: &'static str,
        value: &'static str,
    ) -> Result<Receipt, Failure> {
        let mut payload = typed(kind);
        payload[field] = value.into();
        self.on_thread(thread, payload, move |p| {
            str_of(&p["thread"], field) == value
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_forma_de_mandar() {
        let sent = |delivery| {
            let payload = Message {
                delivery,
                ..Message::new("hola")
            }
            .payload("t");
            (
                payload["dispatchMode"]["type"]
                    .as_str()
                    .unwrap()
                    .to_string(),
                payload["deliveryIntent"].as_str().map(str::to_string),
            )
        };
        let now = |intent: &str| ("start_immediately".to_string(), Some(intent.to_string()));
        assert_eq!(sent(Delivery::Auto), now("auto"));
        assert_eq!(sent(Delivery::Steer), now("steer"));
        assert_eq!(sent(Delivery::Restart), now("restart"));
        assert_eq!(sent(Delivery::Queue), ("queue_after_active".into(), None));
    }

    #[test]
    fn un_envio_guardado_vuelve_igual() {
        let message = Message::new("hola");
        let pending = Pending::message("t", &message).unwrap();
        let saved = pending.saved().unwrap().clone();
        let back = Pending::restore(saved.clone()).unwrap();
        assert_eq!((back.id(), back.saved()), (pending.id(), Some(&saved)));
        assert_eq!(saved["messageId"], message.id.as_str());
        let mut other = saved.clone();
        other["type"] = "thread.archive".into();
        assert!(Pending::restore(other).is_none());
        let mut broken = saved;
        broken["commandId"] = Value::Null;
        assert!(Pending::restore(broken).is_none());
    }

    /// El formato de `composerContextReferences.ts`.
    #[test]
    fn una_imagen_en_el_texto_va_con_su_registro() {
        let one = |id: &str, placed: Option<&str>| {
            let mut one = Attachment::read(&json!({ "type": "image", "id": id,
                "name": "a [1].png", "mimeType": "image/png", "sizeBytes": 9 }))
            .unwrap();
            one.placed = placed.map(str::to_owned);
            one
        };
        let message = Message {
            attachments: vec![one("u", Some("image_x")), one("v", Some("image_y"))],
            ..Message::new("hola ![a 1 .png](t3-context://v1/image/image_x)")
        };
        let pending = Pending::message("t", &message).unwrap();
        let saved = pending.saved().unwrap();
        let records = json!([{ "version": 1, "kind": "image", "contextId": "image_x",
            "label": "a 1 .png", "attachmentId": "u", "name": "a [1].png",
            "mimeType": "image/png", "sizeBytes": 9 }]);
        assert_eq!(saved["context"]["records"], records);
        let back = pending.outgoing().unwrap().attachments;
        assert_eq!(back, [one("u", Some("image_x")), one("v", None)]);
    }

    #[test]
    fn que_no_se_manda() {
        assert!(Message::new(" \n").problem().is_some());
        assert_eq!(Message::new("😀".repeat(MAX_TEXT / 2)).problem(), None);
        assert!(
            Message::new("😀".repeat(MAX_TEXT / 2 + 1))
                .problem()
                .is_some()
        );
    }

    #[test]
    fn reconoce_una_edicion_ya_hecha() {
        let projection = json!({
            "runs": [{ "id": "r", "userMessageId": "m", "modelSelection": { "instanceId": "p", "model": "x" } }],
            "messages": [{ "id": "m", "text": "nuevo", "attachments": [{ "type": "file", "id": "a" }] }],
        });
        let edit = |text: &str, attachments, model: Option<&str>| Edit {
            text: text.into(),
            attachments,
            selection: model.map(|model| Selection::new("p", model)),
            ..Edit::default()
        };
        assert!(edit("nuevo", None, None).is_in(&projection, "r"));
        assert!(!edit("viejo", None, None).is_in(&projection, "r"));
        // El texto coincide pero falta quitar el adjunto.
        assert!(!edit("nuevo", Some(vec![]), None).is_in(&projection, "r"));
        assert!(edit("nuevo", None, Some("x")).is_in(&projection, "r"));
        assert!(!edit("nuevo", None, Some("y")).is_in(&projection, "r"));
    }
}
