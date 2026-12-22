//! Qué se puede hacer ahora con el turno y con la cola de un hilo.
//!
//! Portado de T3 Code (MIT): `packages/client-runtime/src/state/{threadWorkflows,composerDispatch,
//! threadExecution}.ts` y `packages/shared/src/orchestrationV2ThreadError.ts`.
//!
//! Son funciones puras. Recorren el hilo: conviene llamarlas al llegar una foto nueva, no por cuadro.

use serde_json::Value;
use t3_state::Projection;
use t3_state::projection::Record;
use t3_state::record::{flag, id, is_nil, millis, ordinal, str_of, text};

use crate::attachments::Attachment;

/// Qué hacer con un mensaje si el agente está trabajando.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Delivery {
    /// Nadie está trabajando: empieza un turno.
    #[default]
    Auto,
    /// Espera a que termine.
    Queue,
    /// Lo lee ahora, sin cortar el turno.
    Steer,
    /// Corta el turno y sigue con esto.
    Restart,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Turn {
    /// El turno que ocupa al agente.
    pub active: Option<String>,
    /// `preparing`, `starting`, `running` o `waiting`; vacío si no hay turno.
    pub status: String,
    /// Ya se pidió interrumpirlo.
    pub stopping: bool,
    /// Tiene sentido mostrar el botón de interrumpir.
    pub can_interrupt: bool,
    /// Se puede redirigir. Si no, un mensaje nuevo va a la cola.
    pub can_steer: bool,
    /// Está resumiendo su contexto.
    pub compacting: bool,
    /// Mensajes en espera, en el orden en que van a salir.
    pub queue: Vec<Queued>,
    /// La cola está detenida (después de interrumpir) hasta [`Server::resume_queue`](crate::Server).
    pub held: bool,
    /// El último turno quedó cortado y se puede seguir desde ahí.
    pub resumable: Option<String>,
    /// "Seguir" está disponible: continúa el turno cortado o suelta la cola.
    pub can_resume: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Queued {
    /// Para las acciones sobre la cola.
    pub run: String,
    pub message: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// Lo que nombra el texto, para no perderlo al cambiarlo.
    pub records: Vec<Value>,
    /// Lo mandó un invitado: no se edita.
    pub from_guest: bool,
    /// Qué pasa si se elige "enviar ya". `None`: ahora no se puede.
    pub send_now: Option<SendNow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendNow {
    /// Nadie trabaja: empieza su turno.
    Start,
    /// Entra en el turno actual.
    Steer,
    /// Corta el resumen de contexto y sigue con esto.
    SkipCompaction,
}

fn is_active(run: &Value) -> bool {
    matches!(
        str_of(run, "status"),
        "preparing" | "starting" | "running" | "waiting"
    )
}

fn by_id<'a>(all: &'a [Record], wanted: &str) -> Option<&'a Record> {
    all.iter().find(|one| id(one) == wanted)
}

fn has_attachments(message: &Value) -> bool {
    message["attachments"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
}

/// `isCompactionCommandMessage`.
fn asks_compaction(message: &Value) -> bool {
    str_of(message, "text")
        .trim()
        .eq_ignore_ascii_case("/compact")
        && !has_attachments(message)
}

/// `isSlashCommand`: `/nombre`, solo o seguido de un espacio.
fn is_command(message: &Value) -> bool {
    let body = str_of(message, "text").trim();
    let word = body.split_whitespace().next().unwrap_or("");
    !has_attachments(message)
        && word.strip_prefix('/').is_some_and(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-'))
        })
}

/// `resolveThreadProviderSession`.
fn session<'a>(p: &'a Projection, active: Option<&Record>) -> Option<&'a Record> {
    let wanted = active
        .and_then(|run| text(run, "providerThreadId"))
        .or_else(|| text(&p.thread, "activeProviderThreadId"));
    let thread = wanted
        .and_then(|wanted| by_id(&p.provider_threads, wanted))
        .or_else(|| {
            p.provider_threads.iter().find(|one| {
                str_of(one, "appThreadId") == id(&p.thread) && !is_nil(one, "providerSessionId")
            })
        });
    match thread.and_then(|one| text(one, "providerSessionId")) {
        Some(session) => by_id(&p.provider_sessions, session),
        None => p
            .provider_sessions
            .iter()
            .rfind(|one| !matches!(str_of(one, "status"), "stopped" | "error")),
    }
}

/// `latestExecutedRun`: el que terminó último, contando como último al que no terminó.
fn latest_executed(p: &Projection) -> Option<&Record> {
    let end = |run: &Value| match is_nil(run, "completedAt") {
        true => i64::MAX,
        false => millis(run, "completedAt"),
    };
    p.runs
        .iter()
        .filter(|run| match str_of(run, "status") {
            "queued" => false,
            "cancelled" => !is_nil(run, "startedAt"),
            _ => true,
        })
        .max_by_key(|run| (end(run), ordinal(run)))
}

/// `deriveResumableRunId`. Diferencia con T3: si el proveedor no sabe retomar, no se ofrece nunca (T3
/// lo ofrece cuando el mensaje no llegó a salir).
fn resumable(p: &Projection) -> Option<String> {
    let run = latest_executed(p)?;
    let failure = |class: &str, code: &str| {
        p.turn_items
            .iter()
            .rfind(|item| {
                str_of(item, "type") == "error"
                    && str_of(item, "status") == "failed"
                    && str_of(item, "runId") == id(run)
                    && item["nodeId"] == run["rootNodeId"]
            })
            .is_some_and(|item| {
                str_of(&item["failure"], "class") == class
                    || str_of(&item["failure"], "code") == code
            })
    };
    let cut = match str_of(run, "status") {
        "interrupted" => true,
        "failed" => failure("usage_limit", "t3_workspace_missing"),
        _ => false,
    };
    let provider = by_id(&p.provider_threads, str_of(run, "providerThreadId"))
        .and_then(|thread| by_id(&p.provider_sessions, str_of(thread, "providerSessionId")))
        .or_else(|| {
            p.provider_sessions
                .iter()
                .rfind(|one| one["providerInstanceId"] == run["providerInstanceId"])
        });
    let knows_how = provider.is_none_or(|one| {
        one["capabilities"]["turns"]["supportsNativeResume"] != Value::Bool(false)
    });
    (cut && knows_how).then(|| id(run).to_string())
}

/// `getUserQueuedThreadRuns`, en el orden de salida.
fn queued(p: &Projection) -> Vec<(&Record, Option<&Record>)> {
    let mut all: Vec<_> = p
        .runs
        .iter()
        .filter(|run| str_of(run, "status") == "queued")
        .map(|run| (run, by_id(&p.messages, str_of(run, "userMessageId"))))
        // Los avisos automáticos (un subagente que terminó) también esperan, pero no son del usuario.
        .filter(|(_, message)| {
            message.is_none_or(|m| is_nil(m, "delegatedCompletion") && is_nil(m, "notification"))
        })
        .collect();
    all.sort_by_key(|(run, _)| {
        let place = run["queuePosition"].as_i64().unwrap_or(ordinal(run));
        (place, ordinal(run))
    });
    all
}

impl Turn {
    pub fn read(p: &Projection) -> Turn {
        let active = p.runs.iter().rfind(|run| is_active(run));
        let status = active.map_or("", |run| str_of(run, "status"));
        let turns = session(p, active).map(|one| &one["capabilities"]["turns"]);
        let steers = turns.map(|turns| {
            flag(turns, "supportsActiveSteering")
                || (flag(turns, "supportsInterrupt")
                    && flag(turns, "supportsSteeringByInterruptRestart"))
        });
        let of_run = |kind: &'static str| {
            p.turn_items.iter().filter(move |item| {
                active.is_some_and(|run| {
                    str_of(item, "type") == kind && str_of(item, "runId") == id(run)
                })
            })
        };
        let stopping =
            of_run("run_interrupt_request").any(|item| str_of(item, "status") != "cancelled");

        let asked = active.and_then(|run| by_id(&p.messages, str_of(run, "userMessageId")));
        let is_compact = asked.is_some_and(|message| asks_compaction(message));
        let running = of_run("compaction").any(|item| str_of(item, "status") == "running");
        let settled = of_run("compaction").any(|item| {
            matches!(
                str_of(item, "status"),
                "completed" | "failed" | "interrupted" | "cancelled"
            )
        });
        // `compactionBlocksSteering`.
        let takes_steers = turns.is_some_and(|t| flag(t, "activeSteeringDuringCompaction"));
        let compact_active = is_compact && !settled;
        let blocked = compact_active
            || (running
                && (!takes_steers
                    || asked.is_some_and(|m| {
                        !has_attachments(m)
                            && str_of(m, "text")
                                .split_whitespace()
                                .next()
                                .is_some_and(|word| word.eq_ignore_ascii_case("/compact"))
                    })));

        let alive = is_nil(&p.thread, "archivedAt") && is_nil(&p.thread, "deletedAt");
        let in_provider = status == "running"
            && active.is_some_and(|run| {
                text(run, "activeAttemptId").is_some_and(|attempt| {
                    p.provider_turns.iter().any(|turn| {
                        str_of(turn, "runAttemptId") == attempt
                            && str_of(turn, "status") == "running"
                    })
                })
            });
        let can_promote = is_compact
            || (matches!(status, "preparing" | "starting") && steers != Some(false))
            || (in_provider && steers == Some(true));

        let queue = queued(p)
            .into_iter()
            .map(|(run, message)| {
                let body: &Value = message.map_or(&Value::Null, |m| m);
                let guest = &body["context"]["guest"];
                let own_turn = flag(run, "freshContext") || run.get("outputSchema").is_some();
                let send_now = if active.is_none() {
                    alive.then_some(SendNow::Start)
                } else if is_compact {
                    Some(SendNow::SkipCompaction)
                } else if can_promote && !own_turn && (!stopping || is_command(body)) {
                    Some(SendNow::Steer)
                } else {
                    None
                };
                Queued {
                    run: id(run).into(),
                    message: str_of(run, "userMessageId").into(),
                    text: text(guest, "text").unwrap_or(str_of(body, "text")).into(),
                    attachments: Attachment::all(&body["attachments"]),
                    records: body["context"]["records"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                    from_guest: !guest.is_null(),
                    send_now,
                }
            })
            .collect();

        let held = p
            .runs
            .iter()
            .any(|run| str_of(run, "status") == "queued" && flag(run, "queueHeld"));
        let resumable = active.is_none().then(|| resumable(p)).flatten();
        let asking = p
            .runtime_requests
            .iter()
            .any(|one| str_of(one, "status") == "pending");
        Turn {
            active: active.map(|run| id(run).to_string()),
            status: status.into(),
            stopping,
            can_interrupt: matches!(status, "preparing" | "starting" | "running") && !stopping,
            can_steer: active.is_some() && steers != Some(false) && !stopping && !blocked,
            compacting: running || compact_active,
            queue,
            held,
            can_resume: match resumable {
                Some(_) => !asking,
                None => held && active.is_none(),
            },
            resumable,
        }
    }

    /// `threadRuntimeCanArchive`: con el agente trabajando, T3 no deja archivar. El servidor sí, y el
    /// turno seguiría sin que se vea.
    pub fn can_archive(&self) -> bool {
        self.active.is_none()
            || !matches!(self.status.as_str(), "preparing" | "starting" | "running")
    }

    /// `resolveComposerDispatchMode`: qué hace la tecla de enviar. `usual` es la costumbre del usuario
    /// mientras el agente trabaja ([`Delivery::Steer`] o [`Delivery::Queue`]) y `other` que apretó la
    /// combinación para lo contrario.
    pub fn delivery(&self, usual: Delivery, other: bool) -> Delivery {
        if self.active.is_none() {
            return Delivery::Auto;
        }
        match (self.can_steer, usual, other) {
            (false, ..) => Delivery::Queue,
            (_, Delivery::Queue, true) => Delivery::Steer,
            (_, _, true) => Delivery::Queue,
            (_, Delivery::Auto, false) => Delivery::Steer,
            (_, usual, false) => usual,
        }
    }

    /// Dónde poner un mensaje de la cola para subirlo un lugar. El valor va a
    /// [`Server::move_queued`](crate::Server::move_queued). `None`: ya es el primero.
    pub fn move_up(&self, index: usize) -> Option<Option<&str>> {
        self.queue.get(index)?;
        Some(Some(&self.queue[index.checked_sub(1)?].run))
    }

    /// Lo mismo para bajarlo. `None`: ya es el último.
    pub fn move_down(&self, index: usize) -> Option<Option<&str>> {
        self.queue.get(index + 1)?;
        Some(self.queue.get(index + 2).map(|one| one.run.as_str()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// Una proyección con lo que se pase y el resto vacío.
    pub(crate) fn projection(parts: Value) -> Projection {
        let mut all = json!({ "thread": { "id": "t" }, "updatedAt": "" });
        for list in [
            "runs",
            "attempts",
            "nodes",
            "subagents",
            "providerSessions",
            "providerThreads",
            "providerTurns",
            "runtimeRequests",
            "messages",
            "plans",
            "turnItems",
            "checkpointScopes",
            "checkpoints",
            "contextHandoffs",
            "contextTransfers",
            "visibleTurnItems",
        ] {
            all[list] = json!([]);
        }
        for (key, value) in parts.as_object().unwrap() {
            all[key] = value.clone();
        }
        serde_json::from_value(all).unwrap()
    }

    fn working(turns: Value, text: &str, more: Value) -> Projection {
        let mut parts = json!({
            "runs": [
                { "id": "r1", "ordinal": 1, "status": "running", "userMessageId": "m1", "activeAttemptId": "a1" },
                { "id": "r2", "ordinal": 2, "status": "queued", "userMessageId": "m2", "queuePosition": 2 },
                { "id": "r3", "ordinal": 3, "status": "queued", "userMessageId": "m3", "queuePosition": 1 },
                { "id": "r4", "ordinal": 4, "status": "queued", "userMessageId": "m4" },
            ],
            "messages": [
                { "id": "m1", "text": text },
                { "id": "m2", "text": "dos" },
                { "id": "m3", "text": "/algo", "context": { "guest": { "text": "invitado" } } },
                { "id": "m4", "text": "aviso", "notification": {} },
            ],
            "providerSessions": [{ "id": "s", "status": "running", "capabilities": { "turns": turns } }],
            "providerTurns": [{ "runAttemptId": "a1", "status": "running" }],
        });
        for (key, value) in more.as_object().unwrap() {
            parts[key] = value.clone();
        }
        projection(parts)
    }

    #[test]
    fn la_cola_va_en_orden_y_sin_avisos_automaticos() {
        let turn = Turn::read(&working(
            json!({ "supportsActiveSteering": true }),
            "hola",
            json!({}),
        ));
        let runs: Vec<_> = turn.queue.iter().map(|q| q.run.as_str()).collect();
        assert_eq!(runs, ["r3", "r2"]);
        assert_eq!(turn.queue[0].text, "invitado");
        assert!(turn.queue[0].from_guest);
        assert_eq!(turn.queue[1].send_now, Some(SendNow::Steer));
        assert_eq!((turn.move_up(0), turn.move_up(1)), (None, Some(Some("r3"))));
        assert_eq!((turn.move_down(0), turn.move_down(1)), (Some(None), None));
        assert_eq!(turn.move_up(7), None);
        assert!(turn.can_steer && turn.can_interrupt && !turn.can_resume && !turn.can_archive());
    }

    #[test]
    fn redirigir_depende_del_proveedor_y_de_que_no_se_haya_pedido_parar() {
        let restart =
            json!({ "supportsInterrupt": true, "supportsSteeringByInterruptRestart": true });
        assert!(Turn::read(&working(restart, "hola", json!({}))).can_steer);

        let never = Turn::read(&working(
            json!({ "supportsInterrupt": true }),
            "hola",
            json!({}),
        ));
        assert!(!never.can_steer);
        assert_eq!(never.queue[1].send_now, None);
        assert_eq!(never.delivery(Delivery::Steer, false), Delivery::Queue);

        let stop = json!({ "turnItems": [{ "type": "run_interrupt_request", "runId": "r1", "status": "running" }] });
        let stopping = Turn::read(&working(
            json!({ "supportsActiveSteering": true }),
            "hola",
            stop,
        ));
        assert!(stopping.stopping && !stopping.can_steer && !stopping.can_interrupt);
        // Un comando pasa primero igual; un mensaje común, no.
        assert_eq!(stopping.queue[0].send_now, Some(SendNow::Steer));
        assert_eq!(stopping.queue[1].send_now, None);
    }

    #[test]
    fn resumir_contexto_no_acepta_redirecciones() {
        let turns = json!({ "supportsActiveSteering": true });
        let asked = Turn::read(&working(turns.clone(), " /COMPACT ", json!({})));
        assert!(asked.compacting && !asked.can_steer);
        assert_eq!(asked.queue[1].send_now, Some(SendNow::SkipCompaction));

        let item = |status: &str| json!({ "turnItems": [{ "type": "compaction", "runId": "r1", "status": status }] });
        assert!(!Turn::read(&working(turns.clone(), "hola", item("running"))).can_steer);
        assert!(Turn::read(&working(turns, "hola", item("completed"))).can_steer);
        let tolerant =
            json!({ "supportsActiveSteering": true, "activeSteeringDuringCompaction": true });
        assert!(Turn::read(&working(tolerant, "hola", item("running"))).can_steer);
    }

    #[test]
    fn que_hace_la_tecla_de_enviar() {
        let turn = Turn::read(&working(
            json!({ "supportsActiveSteering": true }),
            "hola",
            json!({}),
        ));
        assert_eq!(turn.delivery(Delivery::Auto, false), Delivery::Steer);
        assert_eq!(turn.delivery(Delivery::Steer, true), Delivery::Queue);
        assert_eq!(turn.delivery(Delivery::Queue, false), Delivery::Queue);
        assert_eq!(turn.delivery(Delivery::Queue, true), Delivery::Steer);
        assert_eq!(turn.delivery(Delivery::Restart, false), Delivery::Restart);
        assert_eq!(
            Turn::default().delivery(Delivery::Queue, true),
            Delivery::Auto
        );
    }

    #[test]
    fn seguir_despues_de_un_corte() {
        let cut = |more: Value| {
            let mut parts = json!({
                "runs": [
                    { "id": "r1", "ordinal": 1, "status": "interrupted", "startedAt": "x",
                      "completedAt": "2026-01-01T00:00:00Z", "providerInstanceId": "p" },
                    { "id": "r2", "ordinal": 2, "status": "cancelled", "startedAt": null,
                      "completedAt": "2026-01-02T00:00:00Z" },
                    { "id": "r3", "ordinal": 3, "status": "queued", "queueHeld": true },
                ],
            });
            for (key, value) in more.as_object().unwrap() {
                parts[key] = value.clone();
            }
            Turn::read(&projection(parts))
        };
        let turn = cut(json!({}));
        assert_eq!(turn.resumable.as_deref(), Some("r1"));
        assert!(turn.can_resume && turn.held && turn.active.is_none() && turn.can_archive());
        assert_eq!(turn.queue[0].send_now, Some(SendNow::Start));
        assert!(!cut(json!({ "runtimeRequests": [{ "status": "pending" }] })).can_resume);
        let forgets = json!([{ "id": "s", "providerInstanceId": "p",
            "capabilities": { "turns": { "supportsNativeResume": false } } }]);
        let turn = cut(json!({ "providerSessions": forgets }));
        // No puede seguir el turno, pero sí soltar la cola.
        assert_eq!((turn.resumable, turn.can_resume), (None, true));
        let archived =
            cut(json!({ "thread": { "id": "t", "archivedAt": "2026-01-01T00:00:00Z" } }));
        assert_eq!(archived.queue[0].send_now, None);
    }
}
