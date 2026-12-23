//! Un ítem de T3 → los mensajes de OpenCode que lo dibujan.
//!
//! Regla: primero la pieza nativa que ya sabe dibujar session-view (texto, razonamiento,
//! herramienta conocida, aviso, compactación); si no hay, una tarjeta propia ([`Tarjeta`]); la
//! tarjeta genérica queda para los tipos que esta versión no conoce.
//!
//! Qué ítems se esconden sale de `packages/client-runtime/src/state/turnItemPresentation.ts` de
//! T3 Code.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use opencode_kit::model::{
    Assistant, Attachment, Compaction, CompactionStatus, Finished, Message, ModelRef, Notice,
    NoticeKind, OptTimestamp, Outcome as Fin, Part, ProseText, ReasoningText, Retry, StepError,
    TextPhase, intern_model, parse_message, set_user_created, set_user_files,
};
use serde_json::{Map, Value, json};
use t3_wire::model::{self as t3, Kind, Status, TurnItem};

use crate::tarjeta::{Marca, Tarjeta};
use crate::tiempo::ms;

/// Una imagen puesta en el texto se ve como en el compositor: su nombre, que la abre.
fn fotos_como_enlaces(texto: &str) -> Cow<'_, str> {
    const FOTO: &str = "](t3-context://v1/image/";
    if !texto.contains(FOTO) {
        return texto.into();
    }
    let (mut sale, mut resto) = (String::with_capacity(texto.len()), texto);
    while let Some((antes, sigue)) = resto.split_once(FOTO) {
        match antes.rsplit_once("![") {
            Some((texto, nombre)) if !nombre.contains('\n') => {
                sale.extend([texto, "[", nombre]);
            }
            _ => sale.push_str(antes),
        }
        sale.push_str(FOTO);
        resto = sigue;
    }
    (sale + resto).into()
}

/// Un pedido que contesta una respuesta empieza nombrándola: el nombre, y lo que dice sin eso.
pub fn sin_cita(texto: &str) -> (Option<&str>, &str) {
    let partes = texto.strip_prefix('[').and_then(|r| {
        let (nombre, resto) = r.split_once("](t3-context://v1/response/")?;
        let (id, resto) = resto.split_once(')')?;
        let entero = !nombre.contains('\n') && !id.contains(char::is_whitespace);
        entero.then(|| (nombre, resto.strip_prefix(' ').unwrap_or(resto)))
    });
    partes.map_or((None, texto), |(nombre, resto)| (Some(nombre), resto))
}

/// Lo que un ítem necesita saber del resto del hilo.
#[derive(Default)]
pub struct Contexto {
    /// El modelo de cada turno, para el pie de la respuesta.
    pub modelos: HashMap<String, Arc<ModelRef>>,
    /// El hilo de cada subagente que corre en otra computadora: el aviso de que terminó solo dice
    /// su tarea.
    pub remotos: HashMap<String, String>,
}

/// Los archivos que cambió un turno.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Archivo {
    pub ruta: String,
    /// `added`, `deleted` o `modified`, como los nombra OpenCode.
    pub estado: &'static str,
    pub sumadas: u64,
    pub quitadas: u64,
}

#[derive(Default)]
pub struct Mapeado {
    pub mensajes: Vec<Message>,
    /// El texto todavía está llegando: el mensaje va vacío y el texto se agrega aparte.
    pub en_vivo: Option<EnVivo>,
    pub archivos: Vec<Archivo>,
    /// El checkpoint del que salen `archivos`.
    pub checkpoint: Option<String>,
    pub adjuntos: Vec<Adjunto>,
}

/// Un archivo adjunto a un pedido, para bajar su contenido.
#[derive(Clone, Debug, PartialEq)]
pub struct Adjunto {
    /// El mensaje que lo lleva y su lugar en él.
    pub mensaje: String,
    pub lugar: usize,
    pub id: String,
    pub nombre: String,
    pub mime: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EnVivo {
    Texto(Option<TextPhase>),
    Razonamiento,
}

pub fn modelo(instancia: &str, id: &str) -> Arc<ModelRef> {
    intern_model(ModelRef {
        id: id.into(),
        provider: instancia.into(),
        variant: String::new(),
    })
}

/// El texto que crece de un ítem que se escribe en vivo.
pub fn texto_vivo<'a>(item: &TurnItem<'a>) -> Option<&'a str> {
    match &item.kind {
        Kind::AssistantMessage(m) if m.streaming => Some(m.text),
        Kind::Reasoning(r) if r.streaming => Some(r.text),
        _ => None,
    }
}

pub fn mapear(item: &TurnItem, cx: &Contexto) -> Mapeado {
    let m = Mapeo {
        item,
        cx,
        id: item.base.id,
    };
    let mut out = Mapeado::default();
    let b = &item.base;
    match &item.kind {
        Kind::UserMessage(u) => {
            out.mensajes = m.usuario(u);
            out.adjuntos = u
                .attachments
                .iter()
                .enumerate()
                .map(|(lugar, a)| Adjunto {
                    mensaje: m.id.into(),
                    lugar,
                    id: a.id.into(),
                    nombre: a.name.into(),
                    mime: a.mime_type.into(),
                })
                .collect();
        }

        Kind::AssistantMessage(a) => {
            let retirado = b.status == Status::Cancelled && a.text.trim().is_empty();
            if retirado && a.attachments.is_empty() {
                return out;
            }
            let fase = a.phase.and_then(|f| match f {
                t3::Phase::Commentary => Some(TextPhase::Commentary),
                t3::Phase::FinalAnswer => Some(TextPhase::FinalAnswer),
                _ => None,
            });
            let mut paso = m.paso(Vec::new());
            if a.streaming {
                paso.completed = OptTimestamp::NONE;
                out.en_vivo = Some(EnVivo::Texto(fase));
            } else {
                let texto = con_adjuntos_de_respuesta(b.thread_id, a.text, &a.attachments);
                paso.parts = vec![Part::Text {
                    text: ProseText::settled(&texto),
                }]
                .into();
                if let Some(fase) = fase {
                    paso.set_text_phase(0, fase);
                }
            }
            out.mensajes.push(Message::Assistant(paso));
        }

        Kind::Reasoning(r) => {
            let mut paso = m.paso(Vec::new());
            if r.streaming {
                paso.completed = OptTimestamp::NONE;
                out.en_vivo = Some(EnVivo::Razonamiento);
            } else {
                paso.parts = vec![Part::Reasoning {
                    text: ReasoningText::settled(r.text),
                    started: m.inicio(),
                    completed: OptTimestamp::some(m.fin()),
                }]
                .into();
            }
            out.mensajes.push(Message::Assistant(paso));
        }

        Kind::ProposedPlan(p) => {
            let estado = if p.streaming {
                "Writing plan…"
            } else {
                "Proposed plan"
            };
            out.mensajes
                .push(m.texto(format!("**{estado}**\n\n{}", p.markdown)));
        }

        Kind::TodoList(t) => {
            let hechos = t
                .steps
                .iter()
                .filter(|s| s.status == t3::StepStatus::Completed)
                .count();
            let mut tarjeta = Tarjeta::nueva(&format!("Tasks {hechos}/{}", t.steps.len()))
                .texto(t.explanation.unwrap_or_default());
            for s in t.steps.iter() {
                let marca = match s.status {
                    t3::StepStatus::Completed => Marca::Hecho,
                    t3::StepStatus::Running => Marca::EnCurso,
                    _ => Marca::Pendiente,
                };
                let tardo = s.duration_ms.map(duracion);
                tarjeta = tarjeta.item(marca, s.text, tardo.as_deref());
            }
            out.mensajes.push(m.texto(tarjeta.fin()));
        }

        // Lo que espera respuesta se contesta al pie del hilo: acá aparece cuando se resuelve.
        Kind::UserInputRequest(_) if !b.status.settled() && item.answers().is_none() => {}
        Kind::ApprovalRequest(_) if !b.status.settled() => {}
        Kind::SecretRequest(s) if s.secret_status == t3::SecretStatus::Pending => {}

        Kind::UserInputRequest(q) => out.mensajes.push(m.pregunta(q)),
        Kind::FileChange(f) => out.mensajes.push(m.archivo(f)),

        Kind::CommandExecution(c) => {
            // T3 anuncia así que preparó la carpeta del hilo; su cliente tampoco lo muestra.
            if c.input == "Preparing workspace" && b.status == Status::Completed {
                return out;
            }
            let mut meta = Map::new();
            if let Some(exit) = c.exit_code {
                meta.insert("exit".into(), exit.into());
                meta.insert("status".into(), "exited".into());
            }
            // Una salida distinta de cero es un comando que terminó, no uno que no pudo correr.
            let fallo = b.status == Status::Failed && c.exit_code.is_none();
            out.mensajes.push(m.herramienta(
                "shell",
                json!({"command": c.input, "description": c.description.or(b.title)}),
                Value::Object(meta),
                c.output.map(Into::into),
                fallo.then_some("The command failed"),
            ));
        }

        Kind::FileSearch(f) => {
            let n = f.results.len();
            let salida = f.results.iter().fold(String::new(), |mut s, r| {
                s.push_str(r.file_name);
                if let Some(l) = r.line {
                    s.push_str(&format!(":{l}"));
                }
                if let Some(p) = r.preview {
                    s.push_str(": ");
                    s.push_str(p.trim());
                }
                s.push('\n');
                s
            });
            let por_texto = f.results.iter().any(|r| r.line.is_some());
            let (nombre, cuenta) = if por_texto {
                ("grep", "matches")
            } else {
                ("glob", "count")
            };
            let meta = if n > 0 { json!({cuenta: n}) } else { json!({}) };
            let patron = f.pattern.or(b.title).unwrap_or("files");
            let entrada = json!({"pattern": patron});
            out.mensajes
                .push(m.herramienta(nombre, entrada, meta, Some(salida), None));
        }

        Kind::WebSearch(w) => {
            let salida = w.results.iter().fold(String::new(), |mut s, r| {
                for (rotulo, v) in [("Title", r.title), ("URL", r.url), ("Text", r.snippet)] {
                    if let Some(v) = v {
                        s.push_str(&format!("{rotulo}: {v}\n"));
                    }
                }
                s.push('\n');
                s
            });
            let consulta = w.patterns.join(" · ");
            let consulta = if consulta.is_empty() {
                b.title.unwrap_or_default().into()
            } else {
                consulta
            };
            let entrada = json!({"query": consulta});
            out.mensajes
                .push(m.herramienta("websearch", entrada, json!({}), Some(salida), None));
        }

        Kind::ApprovalRequest(a) => out.mensajes.push(m.permiso(a)),

        Kind::Checkpoint(c) => {
            if c.files.is_empty() {
                return out;
            }
            out.checkpoint = Some(c.checkpoint_id.into());
            out.archivos = c
                .files
                .iter()
                .map(|f| Archivo {
                    ruta: f.path.into(),
                    estado: estado_de(f.kind),
                    sumadas: f.additions,
                    quitadas: f.deletions,
                })
                .collect();
            let mut paso = m.paso(Vec::new());
            paso.set_changed(out.archivos.iter().map(|a| a.ruta.clone()).collect());
            out.mensajes.push(Message::Assistant(paso));
            // El fin del turno: ahí cuelga OpenCode la fila «archivos cambiados».
            out.mensajes.push(m.aviso("#fin", NoticeKind::Idle));
        }

        Kind::RunInterruptRequest(r) => {
            // Una vez detenido, lo cuenta el resultado.
            if b.status.settled() {
                return out;
            }
            let texto = match r.unresponsive_at {
                Some(_) => "The agent is not responding to the stop request",
                None => "Stopping the response…",
            };
            out.mensajes
                .push(m.aviso("", NoticeKind::Text(texto.into())));
        }

        Kind::RunInterruptResult(r) => {
            let mut paso = m.paso(Vec::new());
            paso.set_error(Some(r.message.into()));
            // Un tipo con «interrupt» es lo que session-view dibuja como «Interrumpido».
            paso.set_failure(Some(StepError {
                kind: "t3.interrupted".into(),
                message: r.message.into(),
                ..StepError::default()
            }));
            out.mensajes.push(Message::Assistant(paso));
        }

        Kind::SystemNotice(n) => match n.level {
            Some(t3::NoticeLevel::Error) => {
                out.mensajes.push(m.error("t3.notice", n.message, None))
            }
            _ => out
                .mensajes
                .push(m.aviso("", NoticeKind::Text(n.message.into()))),
        },

        Kind::Error(e) => {
            let mut texto = e.failure.message.to_owned();
            if let Some(url) = e.failure.verification_url {
                texto.push_str(&format!("\n\n{url}"));
            }
            let clase = format!("t3.{}", e.failure.class.as_str());
            let mut paso = m.paso(Vec::new());
            match (&e.retry, b.status.settled()) {
                (Some(r), false) => {
                    paso.completed = OptTimestamp::NONE;
                    paso.set_retry(Some(Retry {
                        attempt: r.attempt as u32,
                        at: m.cambio() + r.retry_delay_ms.unwrap_or(0) as i64,
                        message: texto,
                    }));
                    out.mensajes.push(Message::Assistant(paso));
                }
                (Some(r), true) if b.status == t3::Status::Completed => {
                    let veces = if r.attempt == 1 { "retry" } else { "retries" };
                    let dice = format!("Provider recovered ({} {veces})", intentos(r));
                    out.mensajes.push(m.aviso("", NoticeKind::Text(dice)));
                }
                _ => {
                    let titulo = titulo_del_error(e, b.title, b.status);
                    out.mensajes.push(m.error(&clase, &texto, Some(titulo)));
                }
            }
        }

        Kind::Compaction(c) => out.mensajes.push(Message::Compaction(Compaction {
            id: m.id.into(),
            status: match b.status {
                Status::Failed | Status::Cancelled | Status::Interrupted => {
                    CompactionStatus::Failed
                }
                Status::Completed => CompactionStatus::Completed,
                _ => CompactionStatus::Running,
            },
            summary: c.summary.unwrap_or_default().into(),
            created: m.inicio(),
            ..Compaction::default()
        })),

        Kind::Handoff(h) => {
            let destino = h.to_model.unwrap_or(h.to_provider_instance_id);
            let antes = h.from_model_selections.last();
            let instancia = h
                .from_provider_instance_ids
                .last()
                .copied()
                .unwrap_or_default();
            let kind = NoticeKind::Model {
                model: modelo(h.to_provider_instance_id, destino),
                previous: antes
                    .map(|s| modelo(s.instance_id.unwrap_or(instancia), s.model))
                    .or_else(|| (!instancia.is_empty()).then(|| modelo(instancia, instancia))),
            };
            out.mensajes.push(m.aviso("", kind));
        }

        Kind::Fork(f) => {
            // Con `run`, este hilo salió de otro; si no, otro salió de este.
            let texto = if f.source.r#type == "run" {
                "Forked from another thread"
            } else {
                "This thread was forked"
            };
            out.mensajes
                .push(m.aviso("", NoticeKind::Text(texto.into())));
        }

        Kind::ThreadCreated(t) => {
            let titulo = b.title.unwrap_or(t.target_model);
            let texto = format!("Thread created · {titulo}");
            out.mensajes.push(m.aviso("", NoticeKind::Text(texto)));
        }

        // OpenCode tiene una tarjeta de secretos, pero es para variables de entorno: dice «solo
        // escritura», corta el motivo y marca como hecho lo que espera.
        Kind::SecretRequest(s) => {
            let (marca, estado) = match s.secret_status {
                t3::SecretStatus::Saved => (Marca::Hecho, "Saved"),
                t3::SecretStatus::Declined => (Marca::Riesgo, "Declined"),
                t3::SecretStatus::Cancelled => (Marca::Riesgo, "Cancelled"),
                _ => (Marca::EnCurso, "Waiting for you to enter it"),
            };
            let campos: Vec<_> = s.fields.iter().map(|c| c.label).collect();
            let t = Tarjeta::nueva("Secret")
                .texto(s.label)
                .item(marca, estado, None)
                .dato("Reason", Some(s.reason))
                .dato("Fields", Some(&campos.join(", ")))
                .dato("Where to get it", s.url);
            out.mensajes.push(m.texto(t.fin()));
        }

        Kind::LinkRequest(l) => {
            let (marca, estado) = match l.link_status {
                t3::LinkStatus::Linked => (Marca::Hecho, "Linked"),
                t3::LinkStatus::Declined => (Marca::Riesgo, "Declined"),
                t3::LinkStatus::Cancelled => (Marca::Riesgo, "Cancelled"),
                t3::LinkStatus::Failed => (Marca::Riesgo, "Could not link"),
                _ => (Marca::EnCurso, "Waiting for your response"),
            };
            let equipo = l.linked_label.or(l.label).or(l.hint);
            let t = Tarjeta::nueva("Link another environment")
                .texto(l.reason)
                .item(marca, estado, l.failure)
                .dato("Environment", equipo)
                .dato("Access", l.linked_access.or(l.requested_access).map(acceso));
            out.mensajes.push(m.texto(t.fin()));
        }

        Kind::FeedbackRequest(f) => {
            let (marca, estado) = match f.feedback_status {
                t3::FeedbackStatus::Sent => (Marca::Hecho, "Sent"),
                t3::FeedbackStatus::Declined => (Marca::Riesgo, "Not sent"),
                t3::FeedbackStatus::Cancelled => (Marca::Riesgo, "Cancelled"),
                _ => (Marca::EnCurso, "Waiting for your permission to send it"),
            };
            let p = &f.preview;
            let t = Tarjeta::nueva("Feedback for T3 Code")
                .texto(p.subject)
                .item(marca, estado, None)
                .dato("Expected", Some(p.expected))
                .dato("Actual", Some(p.actual))
                .dato("Workaround", Some(p.workaround));
            out.mensajes.push(m.texto(t.fin()));
        }

        Kind::HandoffRequest(h) => {
            let (marca, estado) = match h.handoff_status {
                t3::HandoffStatus::Accepted => (Marca::Hecho, "Accepted"),
                t3::HandoffStatus::Declined => (Marca::Riesgo, "Declined"),
                t3::HandoffStatus::Cancelled => (Marca::Riesgo, "Cancelled"),
                _ => (Marca::EnCurso, "Waiting for your response"),
            };
            let t = Tarjeta::nueva("Continue on another environment")
                .item(marca, estado, h.failure)
                .dato("Environment", h.accepted_label.or(h.label))
                .dato("To continue", h.continuation_prompt);
            out.mensajes.push(m.texto(t.fin()));
        }

        Kind::Subagent(s) => {
            let titulo = b.title.unwrap_or_else(|| primera_linea(s.prompt));
            // De uno en otra computadora, `driver` solo dice eso.
            let quien = match s.driver {
                "remote" => s.provider_instance_id,
                driver => driver,
            };
            let hijo = s
                .child_thread_id
                .or(s.remote_child.as_ref().map(|r| r.thread_id));
            let error = match b.status {
                Status::Failed => Some(s.result.unwrap_or("The agent failed")),
                Status::Cancelled | Status::Interrupted => Some("Stopped"),
                _ => None,
            };
            out.mensajes.push(m.herramienta(
                "subagent",
                json!({"description": titulo, "agent": agente(quien), "prompt": s.prompt}),
                json!({"sessionID": hijo, "status": b.status.as_str()}),
                s.result.or(s.progress).map(Into::into),
                error,
            ));
        }

        // El subagente que lanzó ya tiene su fila.
        Kind::DynamicTool(d) if b.status == Status::Completed && lanza_agente(d) => {}
        Kind::DynamicTool(d) => {
            if let Some(msg) = m.html_render(d) {
                out.mensajes.push(msg);
            } else {
                out.mensajes.push(m.dinamica(d));
            }
        }

        Kind::Notification(n) => {
            let fin = match n.outcome {
                t3::Outcome::Failed => Some(Fin::Error),
                t3::Outcome::Cancelled => Some(Fin::Cancelled),
                t3::Outcome::Completed => Some(Fin::Completed),
                _ => None,
            };
            let s = &n.source;
            let es_agente =
                matches!(s.kind, Some("delegated_task" | "subagent")) || s.work == Some("subagent");
            let es_comando = matches!(s.kind, Some("background_command" | "command"));
            let kind = match fin {
                Some(outcome) if es_agente || es_comando => NoticeKind::Finished(Finished {
                    agent: None,
                    subagent: es_agente,
                    outcome,
                    data: Some(n.summary.into()),
                    required: outcome == Fin::Error,
                    shell: None,
                    child: s.child_thread_id.map(Into::into).or_else(|| {
                        let tarea = s.task_ids.first()?;
                        cx.remotos.get(*tarea).cloned()
                    }),
                }),
                _ => NoticeKind::Text(n.summary.into()),
            };
            // El turno que despierta cuenta su tiempo desde acá.
            set_user_created(m.id, m.inicio());
            out.mensajes.push(m.aviso("", kind));
        }

        Kind::Desconocido { tipo } => {
            let nombre = tipo.replace('_', " ");
            let titulo = b.title.unwrap_or(if nombre.is_empty() {
                "Untyped item"
            } else {
                &nombre
            });
            let (marca, estado) = estado(b.status);
            let mut t = Tarjeta::nueva(titulo).item(marca, estado, None);
            // Los textos cortos que traiga, para que se entienda algo sin conocer el tipo.
            for (k, v) in item
                .raw
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(k, _)| propio(k))
                .take(6)
            {
                match v {
                    Value::String(s) if !s.is_empty() => t = t.dato(k, Some(&recorte(s, 160))),
                    Value::Number(n) => t = t.dato(k, Some(&n.to_string())),
                    _ => {}
                }
            }
            out.mensajes.push(m.texto(t.fin()));
        }
    }
    out
}

struct Mapeo<'a> {
    item: &'a TurnItem<'a>,
    cx: &'a Contexto,
    id: &'a str,
}

impl Mapeo<'_> {
    fn cambio(&self) -> i64 {
        ms(self.item.base.updated_at).unwrap_or(0)
    }

    fn inicio(&self) -> i64 {
        self.item
            .base
            .started_at
            .and_then(ms)
            .unwrap_or_else(|| self.cambio())
    }

    fn fin(&self) -> i64 {
        self.item
            .base
            .completed_at
            .and_then(ms)
            .unwrap_or_else(|| self.cambio())
    }

    /// Un paso del asistente con `parts`; terminado si el ítem lo está.
    fn paso(&self, parts: Vec<Part>) -> Assistant {
        let b = &self.item.base;
        Assistant {
            id: self.id.into(),
            created: self.inicio(),
            completed: if b.status.settled() || b.status == Status::Idle {
                OptTimestamp::some(self.fin())
            } else {
                OptTimestamp::NONE
            },
            parts: parts.into(),
            model: b.run_id.and_then(|r| self.cx.modelos.get(r)).cloned(),
            ..Assistant::default()
        }
    }

    fn texto(&self, texto: String) -> Message {
        // Terminado aunque el ítem siga abierto: una tarjeta no se escribe de a poco.
        let mut paso = self.paso(vec![Part::Text {
            text: ProseText::settled(&texto),
        }]);
        paso.completed = OptTimestamp::some(self.fin());
        Message::Assistant(paso)
    }

    fn aviso(&self, sufijo: &str, kind: NoticeKind) -> Message {
        Message::Notice(Notice {
            id: format!("{}{sufijo}", self.id),
            kind,
        })
    }

    /// `titulo`: va en `body`, que es donde OpenCode guarda lo que contestó el proveedor.
    fn error(&self, clase: &str, texto: &str, titulo: Option<String>) -> Message {
        let mut paso = self.paso(Vec::new());
        paso.completed = OptTimestamp::some(self.fin());
        paso.set_error(Some(texto.into()));
        paso.set_failure(Some(StepError {
            kind: clase.into(),
            message: texto.into(),
            body: titulo,
            ..StepError::default()
        }));
        Message::Assistant(paso)
    }

    fn herramienta(
        &self,
        nombre: &str,
        entrada: Value,
        metadata: Value,
        salida: Option<String>,
        error: Option<&str>,
    ) -> Message {
        self.herramienta_en(
            self.item.base.status,
            nombre,
            entrada,
            metadata,
            salida,
            error,
        )
    }

    fn herramienta_en(
        &self,
        estado: Status,
        nombre: &str,
        entrada: Value,
        metadata: Value,
        salida: Option<String>,
        error: Option<&str>,
    ) -> Message {
        let error = error.or(match estado {
            Status::Cancelled => Some("Cancelled"),
            Status::Interrupted => Some("Interrupted"),
            _ => None,
        });
        let estado = match estado {
            // Para OpenCode "pending" es que todavía no se sabe qué va a correr. En T3 ya se sabe.
            Status::Pending | Status::Running | Status::Waiting => "running",
            _ if error.is_some() => "error",
            _ => "completed",
        };
        let inicio = self.inicio();
        let mut state = json!({"status": estado, "input": entrada, "metadata": metadata});
        if let Some(salida) = salida {
            state["content"] = json!([{"type": "text", "text": salida}]);
        }
        if let Some(error) = error {
            state["error"] = json!({"message": error});
        }
        // Se arma con el lector de OpenCode: es el camino que cubre cada nombre de herramienta.
        let parte = json!({
            "type": "tool", "id": self.id, "name": nombre, "time": {"ran": inicio}, "state": state,
        });
        let leido = parse_message(&json!({"id": self.id, "type": "assistant", "content": [parte]}));
        let mut paso = self.paso(Vec::new());
        if let Some(Message::Assistant(a)) = leido {
            paso.parts = a.parts;
        }
        if matches!(estado, "completed" | "error") {
            paso.completed = OptTimestamp::some(self.fin());
        }
        Message::Assistant(paso)
    }

    fn usuario(&self, u: &t3::UserMessage) -> Vec<Message> {
        let mut out = Vec::new();
        if let Some(cambio) = &u.model_switch {
            out.push(self.aviso(
                "#modelo",
                NoticeKind::Model {
                    model: modelo(cambio.to.instance_id.unwrap_or_default(), cambio.to.model),
                    previous: Some(modelo(
                        cambio.from.instance_id.unwrap_or_default(),
                        cambio.from.model,
                    )),
                },
            ));
        }
        let origen = match (&u.linked_sender, u.sender_thread_id, u.scheduled_task_id) {
            (Some(l), ..) => Some(format!("Sent from another environment · {}", l.title)),
            (_, Some(_), _) => Some("Sent by another thread".into()),
            (_, _, Some(_)) => Some("Sent by a scheduled task".into()),
            _ if u.created_by == t3::CreatedBy::Agent => Some("Sent by an agent".into()),
            _ => None,
        };
        if let Some(origen) = origen {
            out.push(self.aviso("#origen", NoticeKind::Text(origen)));
        }
        set_user_created(self.id, self.cambio());
        if !u.attachments.is_empty() {
            let archivos = u.attachments.iter().map(|a| {
                let es_imagen = es_adjunto_imagen(a);
                let mime = mime_de_adjunto(a, es_imagen);
                let media = (es_imagen && !a.id.trim().is_empty())
                    .then(|| ref_adjunto(self.item.base.thread_id, a.id.trim(), &mime, a.name));
                Attachment {
                    mime,
                    name: a.name.into(),
                    media,
                    ..Attachment::default()
                }
            });
            set_user_files(self.id, archivos.collect());
        } else if !opencode_kit::model::user_files(self.id).is_empty() {
            set_user_files(self.id, Vec::new());
        }
        let texto = if u.text.is_empty() && u.text_omitted {
            "…"
        } else {
            sin_cita(u.text).1
        };
        let texto = &*fotos_como_enlaces(texto);
        let con_citas = t3_state::cite::readable(texto);
        out.push(Message::User {
            id: self.id.into(),
            text: ProseText::settled(con_citas.as_deref().unwrap_or(texto)),
        });
        out
    }

    fn pregunta(&self, q: &t3::UserInputRequest) -> Message {
        let Some(respuestas) = self.item.answers().filter(|r| !r.is_empty()) else {
            let entrada = json!({"questions": q.questions.iter()
                .map(|q| json!({"question": q.question})).collect::<Vec<_>>()});
            // El texto que session-view reconoce como «preguntas descartadas».
            let descartada = Some("The user dismissed this question");
            return self.herramienta("question", entrada, json!({}), None, descartada);
        };
        let preguntas: Vec<_> = q
            .questions
            .iter()
            .map(|q| json!({"question": q.question}))
            .collect();
        let textos = |v: &Value| match v {
            Value::String(s) => vec![s.clone()],
            Value::Array(l) => l
                .iter()
                .filter_map(|v| v.as_str().map(Into::into))
                .collect(),
            Value::Null => Vec::new(),
            otro => vec![otro.to_string()],
        };
        let en_orden: Vec<Vec<String>> = q
            .questions
            .iter()
            .map(|q| respuestas.get(q.id).map(textos).unwrap_or_default())
            .collect();
        self.herramienta_en(
            Status::Completed,
            "question",
            json!({"questions": preguntas}),
            json!({"answers": en_orden}),
            None,
            None,
        )
    }

    fn archivo(&self, f: &t3::FileChange) -> Message {
        let (nombre, estado) = match f.operation {
            Some(t3::FileOperation::Create) => ("write", "added"),
            Some(t3::FileOperation::Delete) => ("patch", "deleted"),
            _ => ("edit", "modified"),
        };
        let error =
            (self.item.base.status == Status::Failed).then_some("Could not change the file");
        let mut entrada = json!({"path": f.file_name});
        let mut archivos = Vec::new();
        if let Some(diff) = f.diff_str.filter(|d| es_diff(d)) {
            let (sumadas, quitadas) = contar(diff);
            archivos.push(json!({
                "file": f.file_name, "status": estado, "patch": diff,
                "additions": f.additions.unwrap_or(sumadas),
                "deletions": f.deletions.unwrap_or(quitadas),
            }));
        } else if let Some(nuevo) = f.new_str {
            match f.old_str.filter(|v| !v.is_empty()) {
                None if nombre == "write" => entrada["content"] = nuevo.into(),
                viejo => {
                    entrada["oldString"] = viejo.unwrap_or_default().into();
                    entrada["newString"] = nuevo.into();
                }
            }
        } else if error.is_none() {
            // Lo normal: el servidor saca el diff y manda solo la ruta. Las herramientas de
            // edición de OpenCode no nombran un archivo sin diff; sus scripts sí, y piden el
            // contenido al host recién al abrir la fila (`TimelineHost::script_file_fallback`).
            // El host tiene que contestar `full_codemode` y `flatten_code_mode` con `true`.
            let cambios: Vec<_> = match f.changes.is_empty() {
                true => vec![(f.file_name, estado)],
                false => f
                    .changes
                    .iter()
                    .map(|c| (c.path, estado_de(c.operation)))
                    .collect(),
            };
            let archivos: Vec<_> = cambios
                .iter()
                .map(|(ruta, estado)| {
                    json!({
                        "file": ruta, "status": estado,
                        "additions": f.additions.unwrap_or(0),
                        "deletions": f.deletions.unwrap_or(0),
                    })
                })
                .collect();
            // La llamada interna `edit` hace que el script no dibuje su propio título: quedan solo
            // las filas de archivos.
            let llamadas =
                json!([{"tool": "edit", "status": "completed", "input": {"path": f.file_name}}]);
            let meta = json!({"files": archivos, "toolCalls": llamadas});
            return self.herramienta("execute", json!({}), meta, None, None);
        }
        let meta = if archivos.is_empty() {
            json!({})
        } else {
            json!({"files": archivos})
        };
        self.herramienta(nombre, entrada, meta, None, error)
    }

    fn permiso(&self, a: &t3::ApprovalRequest) -> Message {
        let titulo = match a.request_kind {
            t3::RequestKind::Command => "Permission to run a command",
            t3::RequestKind::FileRead => "Permission to read files",
            t3::RequestKind::FileChange => "Permission to change files",
            t3::RequestKind::McpElicitation => "A tool needs input",
            _ => "Permission",
        };
        let (marca, estado) = match self.item.base.status {
            Status::Completed => (Marca::Hecho, "Answered"),
            Status::Failed => (Marca::Riesgo, "Failed"),
            _ => (Marca::Riesgo, "No response"),
        };
        let mut t = Tarjeta::nueva(titulo)
            .texto(a.prompt.or(self.item.base.title).unwrap_or_default())
            .item(marca, estado, None)
            .dato("App", a.app_name)
            .dato("Reason", a.reason);
        if let Some(push) = &a.push_hooks {
            t = t.dato("Rama", Some(push.branch));
            for c in push.commands.iter() {
                t = t.dato(c.name, Some(c.command));
            }
        }
        for aviso in a.options.iter().filter_map(|o| o.warning) {
            t = t.item(Marca::Riesgo, aviso, None);
        }
        self.texto(t.fin())
    }

    /// Si una herramienta `html_render` devolvió un adjunto HTML, muestra una tarjeta propia fuera
    /// de "Worked for" (como `htmlRenderFromToolItem` en T3 Code).
    fn html_render(&self, d: &t3::DynamicTool) -> Option<Message> {
        if self.item.base.status != Status::Completed {
            return None;
        }
        if !es_html_render(d.tool_name?) {
            return None;
        }
        let salida = self.item.output()?;
        let render = extraer_html_render(salida)?;
        let id = render.get("attachmentId")?.as_str()?.trim();
        if id.is_empty() || id.len() > 256 {
            return None;
        }
        let titulo = render
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("HTML preview");
        let titulo: String = titulo.chars().take(200).collect();
        let alto = render.get("height").and_then(Value::as_f64);
        let payload = json!({
            "id": id,
            "title": titulo,
            "height": alto,
        });
        let texto = format!("~~~~~~~~t4-host\nhtml:{payload}\n~~~~~~~~\n");
        let paso = self.paso(vec![Part::Text {
            text: ProseText::settled(&texto),
        }]);
        Some(Message::Assistant(paso))
    }

    fn dinamica(&self, d: &t3::DynamicTool) -> Message {
        let cruda = self.item.input().cloned().unwrap_or(Value::Null);
        let nombre = d.tool_name.unwrap_or("tool");
        let campo = |claves: &[&str]| claves.iter().find_map(|k| cruda.get(k)?.as_str());
        let titulo = self.item.base.title;
        let (nombre, entrada) = match nombre {
            "Read" | "View" | "read_file" | "read" => {
                let ruta = campo(&["file_path", "filePath", "path"]).or(d.viewed_image_path);
                let (desde, cuantas) = (cruda.get("offset"), cruda.get("limit"));
                (
                    "read".into(),
                    json!({"path": ruta, "offset": desde, "limit": cuantas}),
                )
            }
            "Skill" | "skill" => (
                "skill".into(),
                json!({"name": campo(&["skill", "name", "id"]).or(titulo)}),
            ),
            "WebFetch" | "web_fetch" | "webfetch" => {
                ("webfetch".into(), json!({"url": campo(&["url"])}))
            }
            "LS" | "list" => ("list".into(), json!({"path": campo(&["path"])})),
            "Glob" => ("glob".into(), cruda.clone()),
            "Grep" => ("grep".into(), cruda.clone()),
            otro => {
                // `mcp__servidor__método` → `servidor.método`, como los nombra OpenCode.
                let nombre = match otro.strip_prefix("mcp__").and_then(|r| r.split_once("__")) {
                    Some((servidor, metodo)) => format!("{servidor}.{metodo}"),
                    None => otro.to_owned(),
                };
                let mut entrada = match &cruda {
                    Value::Object(m) => m.clone(),
                    Value::Null => Map::new(),
                    v => Map::from_iter([("input".to_owned(), v.clone())]),
                };
                let rotulos = ["description", "query", "url", "path", "pattern", "name"];
                if let Some(titulo) = titulo.filter(|t| *t != otro)
                    && !rotulos.iter().any(|r| entrada.contains_key(*r))
                {
                    entrada.insert("description".into(), titulo.into());
                }
                (nombre, Value::Object(entrada))
            }
        };
        let salida = self.item.output().map(texto_de);
        let fallo = self.item.base.status == Status::Failed;
        let error = fallo.then(|| {
            salida
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or("Failed".into())
        });
        let mut msg = self.herramienta(&nombre, entrada, json!({}), salida, error.as_deref());
        let fotos = self
            .item
            .output()
            .map(|o| imagenes_de_herramienta(self.item.base.thread_id, self.id, o))
            .unwrap_or_default();
        if !fotos.is_empty()
            && let Message::Assistant(paso) = &mut msg
        {
            let mut partes = paso.parts.to_vec();
            if let Some(Part::Tool(t)) = partes.first_mut() {
                t.files = Some(fotos.into_boxed_slice());
            }
            paso.parts = partes.into();
        }
        msg
    }
}

fn es_adjunto_imagen(a: &t3::Attachment) -> bool {
    a.r#type.eq_ignore_ascii_case("image")
        || a.mime_type
            .trim()
            .to_ascii_lowercase()
            .starts_with("image/")
}

fn extension_de_mime(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/bmp" => "bmp",
        _ => "png",
    }
}

fn mime_de_adjunto(a: &t3::Attachment, es_imagen: bool) -> String {
    let m = a.mime_type.trim();
    if !m.is_empty() {
        return m.to_ascii_lowercase();
    }
    if !es_imagen {
        return String::new();
    }
    match a
        .name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg".into(),
        Some("gif") => "image/gif".into(),
        Some("webp") => "image/webp".into(),
        Some("svg") => "image/svg+xml".into(),
        Some("bmp") => "image/bmp".into(),
        _ => "image/png".into(),
    }
}

fn ref_adjunto(hilo: &str, id: &str, mime: &str, nombre: &str) -> String {
    format!("t3-att|{hilo}|{id}|{mime}|{nombre}")
}

fn nombre_imagen_seguro(nombre: &str, mime: &str) -> String {
    let base: String = nombre
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\n' | '\r' | '\t' | '?' | '#' | '[' | ']' | '(' | ')' => '_',
            c if c.is_whitespace() => '_',
            c => c,
        })
        .collect();
    let base = if base.is_empty() {
        "image".to_owned()
    } else {
        base
    };
    let ext = base.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if matches!(
        ext.as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "apng")
    ) {
        base
    } else {
        format!("{base}.{}", extension_de_mime(mime))
    }
}

fn con_adjuntos_de_respuesta<'a>(
    hilo: &str,
    texto: &'a str,
    adjuntos: &[t3::Attachment],
) -> Cow<'a, str> {
    let mut extras = Vec::new();
    for a in adjuntos {
        if !es_adjunto_imagen(a) || a.id.trim().is_empty() {
            continue;
        }
        let mime = mime_de_adjunto(a, true);
        let nombre = nombre_imagen_seguro(a.name, &mime);
        let alt = a.name.trim().replace(['[', ']', '\n', '\r'], " ");
        let alt = if alt.is_empty() { "image" } else { &alt };
        extras.push(format!(
            "![{alt}](/__t3_att__/{hilo}/{}/{nombre})",
            a.id.trim()
        ));
    }
    if extras.is_empty() {
        return Cow::Borrowed(texto);
    }
    let mut out = String::from(texto);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str("\n\n");
    } else if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&extras.join("\n\n"));
    Cow::Owned(out)
}

fn imagenes_de_herramienta(hilo: &str, item_id: &str, salida: &Value) -> Vec<Attachment> {
    let bloques: &[Value] = match salida {
        Value::Array(l) => l.as_slice(),
        Value::Object(o) => match o.get("content").and_then(Value::as_array) {
            Some(l) => l.as_slice(),
            None => std::slice::from_ref(salida),
        },
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut idx = 0usize;
    for b in bloques {
        let Some(o) = b.as_object() else { continue };
        let tipo = o.get("type").and_then(Value::as_str).unwrap_or_default();
        if !tipo.eq_ignore_ascii_case("image") {
            continue;
        }
        let mime = o
            .get("mimeType")
            .or_else(|| o.get("mime_type"))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| s.starts_with("image/"))
            .unwrap_or_else(|| "image/png".into());
        let ext = extension_de_mime(&mime);
        out.push(Attachment {
            mime,
            name: format!("image-{idx}.{ext}"),
            media: Some(format!("t3-tool-img|{hilo}|{item_id}|{idx}")),
            ..Attachment::default()
        });
        idx += 1;
    }
    out
}

fn es_html_render(nombre: &str) -> bool {
    let n = nombre.trim().to_ascii_lowercase();
    if n == "execute" {
        return true;
    }
    let limpio = n
        .trim_end_matches(" completed")
        .trim_end_matches(" complete")
        .trim_end_matches(" running")
        .trim_end_matches(" failed")
        .trim();
    limpio == "html_render"
        || limpio.ends_with("__html_render")
        || limpio.ends_with(".html_render")
        || limpio.ends_with("::html_render")
        || limpio.ends_with("/html_render")
        || limpio.ends_with("_html_render")
}

/// Desenvuelve la salida de una herramienta (incluidos sobres MCP, cadenas JSON y salida de
/// terminal), exactamente como `readResult` en `packages/shared/src/toolOutput.ts`.
fn extraer_html_render(v: &Value) -> Option<Value> {
    let (data, failed) = leer_sobre(v, 0);
    if failed {
        return None;
    }
    data?.get("htmlRender").cloned()
}

fn leer_sobre(v: &Value, depth: u8) -> (Option<Value>, bool) {
    if depth > 4 {
        return (None, false);
    }
    match v {
        Value::String(s) => {
            let t = s.trim_start();
            if !t.starts_with(['{', '[', '"']) {
                return (None, false);
            }
            match serde_json::from_str::<Value>(t) {
                Ok(parsed) => leer_sobre(&parsed, depth + 1),
                Err(_) => (None, false),
            }
        }
        Value::Array(arr) => {
            let mut data = None;
            let mut failed = false;
            for block in arr.iter().take(32) {
                let text = block.get("text").map(|t| t.get("text").unwrap_or(t));
                if let Some(t) = text {
                    let (d, f) = leer_sobre(t, depth + 1);
                    if data.is_none() {
                        data = d;
                    }
                    failed |= f;
                }
            }
            (data, failed)
        }
        Value::Object(o) => {
            let failed = o.get("isError").and_then(Value::as_bool) == Some(true)
                || o.get("is_error").and_then(Value::as_bool) == Some(true)
                || o.get("_tag").and_then(Value::as_str) == Some("OrchestratorMcpFailure")
                || o.get("error").is_some_and(|e| !e.is_null());
            if let Some(sc) = o.get("structuredContent") {
                let (d, f) = leer_sobre(sc, depth + 1);
                return (d, failed || f);
            }
            if let Some(c) = o.get("content") {
                let (d, f) = leer_sobre(c, depth + 1);
                return (d, failed || f);
            }
            if let Some(out) = o.get("output").and_then(Value::as_str)
                && let Some((_, tail)) = out.split_once("\nCommand output:\n")
            {
                let (d, f) = leer_sobre(&Value::String(tail.to_owned()), depth + 1);
                return (d, failed || f);
            }
            (Some(v.clone()), failed)
        }
        _ => (None, false),
    }
}

fn lanza_agente(d: &t3::DynamicTool) -> bool {
    let nombre = d.tool_name.unwrap_or_default();
    nombre.contains("t3-code") && nombre.ends_with("delegate_task")
}

/// La salida libre de una herramienta como texto: tal cual, los bloques de texto, o el JSON.
fn texto_de(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(l) if l.iter().any(|b| b["text"].is_string()) => l
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(o)
            if o.get("content")
                .is_some_and(|c| c.is_array() || c.is_string()) =>
        {
            texto_de(&o["content"])
        }
        otro => serde_json::to_string_pretty(otro).unwrap_or_default(),
    }
}

/// Una operación sobre un archivo, como la nombra OpenCode.
fn estado_de(operacion: &str) -> &'static str {
    match operacion {
        "added" | "create" | "created" | "add" => "added",
        "deleted" | "delete" | "removed" => "deleted",
        _ => "modified",
    }
}

/// El nombre del agente para mostrar: `claudeAgent` → `Claude`.
fn agente(driver: &str) -> &str {
    match driver {
        "claudeAgent" => "Claude",
        "acpRegistry" => "Agent",
        otro => otro,
    }
}

/// Claude manda en `diffStr` el texto que devolvió su herramienta, que no siempre es un diff.
fn es_diff(s: &str) -> bool {
    s.lines().any(|l| l.starts_with("@@ "))
}

fn contar(diff: &str) -> (u64, u64) {
    diff.lines()
        .fold((0, 0), |(s, q), l| match l.as_bytes().first() {
            Some(b'+') if !l.starts_with("+++") => (s + 1, q),
            Some(b'-') if !l.starts_with("---") => (s, q + 1),
            _ => (s, q),
        })
}

fn duracion(ms: u64) -> String {
    match ms / 1000 {
        0 => "less than 1s".into(),
        s @ 1..60 => format!("{s} s"),
        s => format!("{}m {}s", s / 60, s % 60),
    }
}

fn acceso(a: t3::Access) -> &'static str {
    match a {
        t3::Access::ReadOnly => "Read only",
        t3::Access::ApprovalRequired => "Asks before everything",
        t3::Access::AutoAcceptEdits => "Accepts edits",
        t3::Access::Auto => "Auto",
        t3::Access::FullAccess => "Full access",
        t3::Access::Otro => "",
    }
}

fn estado(s: Status) -> (Marca, &'static str) {
    match s {
        Status::Completed => (Marca::Hecho, "Completed"),
        Status::Failed => (Marca::Riesgo, "Failed"),
        Status::Cancelled | Status::Interrupted => (Marca::Riesgo, "Stopped"),
        Status::Running | Status::Waiting => (Marca::EnCurso, "Running"),
        _ => (Marca::Pendiente, "Pending"),
    }
}

/// Si un campo es del tipo y no de los que tienen todos los ítems.
fn propio(campo: &str) -> bool {
    !matches!(
        campo,
        "id" | "type"
            | "status"
            | "ordinal"
            | "title"
            | "threadId"
            | "runId"
            | "nodeId"
            | "providerThreadId"
            | "providerTurnId"
            | "parentItemId"
            | "startedAt"
            | "completedAt"
            | "updatedAt"
    )
}

fn primera_linea(s: &str) -> &str {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Subagent")
}

fn recorte(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.into(),
    }
}

/// Cuántas veces se reintentó, y de cuántas: `2/5`.
fn intentos(r: &t3::Retry) -> String {
    match r.max_attempts {
        Some(todas) => format!("{}/{todas}", r.attempt),
        None => r.attempt.to_string(),
    }
}

/// `providerErrorPresentation` de `packages/client-runtime/src/work-log/presentation.ts` (T3 Code, MIT).
fn titulo_del_error(e: &t3::RunError, titulo: Option<&str>, estado: t3::Status) -> String {
    let limite = e.failure.class == t3::FailureClass::UsageLimit;
    let base = if limite {
        "Usage limit reached"
    } else {
        "Provider error"
    };
    match &e.retry {
        Some(r) if estado == t3::Status::Failed => {
            let veces = if r.attempt == 1 { "retry" } else { "retries" };
            format!("{base} after {} {veces}", intentos(r))
        }
        Some(r) => format!("Provider retry stopped ({})", intentos(r)),
        None if limite => base.into(),
        None => titulo
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(base)
            .into(),
    }
}
