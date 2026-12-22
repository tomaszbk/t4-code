//! Lo que un agente le pide al usuario: aprobaciones, preguntas, secretos y vincular otra PC.
//!
//! [`Requests::read`] los saca del hilo. Los de un subagente viven en **su** hilo y se contestan ahí:
//! [`Server::child_requests`] los busca.
//!
//! De un secreto no queda nada: viaja una sola vez, no se guarda, y los errores salen sin el texto del
//! servidor, que podría repetirlo.
//!
//! Portado de T3 Code (MIT): `packages/client-runtime/src/state/{threadRequests,pendingUserInput}.ts` y
//! `packages/contracts/src/{secretRequest,peerLink}.ts`.

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use t3_state::projection::{Projection, Record};
use t3_state::record::{flag, id, str_of, text};
use t3_state::{Effect, record};

use crate::attachments::{Attachment, limit_error};
use crate::devices::Access;
use crate::failure::Failure;
use crate::selection::Selection;
use crate::server::{DISPATCH, Pending, Receipt, Server, typed};

/// Todo lo que un hilo está esperando del usuario.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Requests {
    pub approvals: Vec<Approval>,
    pub questions: Vec<Questions>,
    pub secrets: Vec<SecretRequest>,
    pub links: Vec<LinkRequest>,
    /// Pedidos que T4 todavía no sabe contestar (`handoff_request`, `feedback_request`…): hay que
    /// avisar y mandar al usuario a T3.
    pub others: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Accept,
    AcceptForSession,
    AcceptAlways,
    Decline,
    /// Rechaza y además corta el turno.
    Cancel,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Accept => "accept",
            Decision::AcceptForSession => "acceptForSession",
            Decision::AcceptAlways => "acceptAlways",
            Decision::Decline => "decline",
            Decision::Cancel => "cancel",
        }
    }

    pub fn parse(text: &str) -> Option<Decision> {
        use Decision::{Accept, AcceptAlways, AcceptForSession, Cancel, Decline};
        [Accept, AcceptForSession, AcceptAlways, Decline, Cancel]
            .into_iter()
            .find(|one| one.as_str() == text)
    }
}

/// Un botón.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalOption {
    pub decision: Decision,
    pub label: String,
    pub warning: Option<String>,
    /// Vale para todo el proyecto.
    pub for_project: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Approval {
    pub id: String,
    /// `command`, `file-read`, `file-change`, `mcp-elicitation`, `permission` u otro.
    pub kind: String,
    /// Lo que se aprueba. Mostrarlo pasado por [`crate::reveal::reveal`].
    pub detail: String,
    pub reason: String,
    /// Por qué pregunta aunque el hilo tenga acceso total: `ask_rule` u otro.
    pub despite_full_access: Option<String>,
    pub app: Option<String>,
    pub options: Vec<ApprovalOption>,
    /// `false`: el agente ya no espera; no se puede contestar.
    pub answerable: bool,
    /// Se puede rechazar explicando por qué.
    pub takes_feedback: bool,
}

/// Una tanda de preguntas. Se contestan todas juntas.
#[derive(Debug, Clone, PartialEq)]
pub struct Questions {
    pub id: String,
    pub questions: Vec<Question>,
    /// Se puede cerrar sin contestar.
    pub dismissible: bool,
    /// La respuesta viaja como un mensaje, y puede empezar un turno nuevo.
    pub answered_by_message: bool,
    pub answerable: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Question {
    pub id: String,
    pub header: String,
    pub text: String,
    pub choices: Vec<QuestionChoice>,
    pub multiple: bool,
    pub at_least: Option<usize>,
    /// Admite texto propio.
    pub free_text: bool,
    /// El texto con el que empieza el campo libre.
    pub initial: Option<String>,
    /// `None`: el agente no lo aclaró. No es lo mismo que `Some(false)`.
    pub required: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuestionChoice {
    pub label: String,
    pub description: String,
    pub preview: Option<String>,
    value: Option<String>,
}

/// Lo que el usuario va contestando a una pregunta.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    /// Posiciones en [`Question::choices`], en el orden en que se marcaron.
    pub chosen: Vec<usize>,
    pub text: Option<String>,
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretField {
    /// Vacío si es el único valor.
    pub name: String,
    pub label: String,
    pub placeholder: String,
    /// `false`: se puede mostrar mientras se escribe (un correo, por ejemplo).
    pub hidden: bool,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretRequest {
    /// El ítem del hilo, para contestar.
    pub item: String,
    pub label: String,
    pub reason: String,
    /// La página donde se consigue. Solo `http` o `https`.
    pub url: Option<String>,
    pub fields: Vec<SecretField>,
    /// Los comandos del agente van a poder leerlo por un día. Hay que decirlo: si es `false`, el
    /// agente nunca lo ve.
    pub readable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRequest {
    pub item: String,
    pub reason: String,
    /// La dirección que dio el agente.
    pub url: Option<String>,
    /// La PC que dio el agente.
    pub environment: Option<String>,
    /// Con qué palabras la nombró el usuario.
    pub hint: Option<String>,
    /// Solo una sugerencia: decide el usuario.
    pub access: Option<Access>,
}

/// Cómo se contesta a un [`LinkRequest`].
#[derive(Clone)]
pub enum LinkAnswer {
    /// Una PC que ya está vinculada.
    Existing {
        environment: String,
    },
    New {
        /// La que mejor anda, primero.
        urls: Vec<String>,
        /// De una sola vez. No se registra.
        code: String,
        access: Access,
    },
    Decline,
}

/// Lo que espera un subagente.
#[derive(Debug, Clone, PartialEq)]
pub struct ChildRequests {
    /// El hilo del subagente: es a quien se le contesta.
    pub thread: String,
    pub title: String,
    pub requests: Requests,
}

fn owned(value: &Value, field: &str) -> String {
    str_of(value, field).into()
}

fn some(value: &Value, field: &str) -> Option<String> {
    text(value, field)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_string)
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

impl Requests {
    pub fn is_empty(&self) -> bool {
        *self == Requests::default()
    }

    /// `derivePendingThreadRequests`, más las tarjetas de secretos y de enlaces.
    pub fn read(p: &Projection) -> Requests {
        let mut out = Requests::default();
        let item = |kind: &str, request: &Record| {
            p.turn_items.iter().rfind(|item| {
                str_of(item, "type") == kind && str_of(item, "requestId") == id(request)
            })
        };
        let pending = p
            .runtime_requests
            .iter()
            .filter(|one| str_of(one, "status") == "pending");
        for request in pending {
            let able = &request["responseCapability"];
            match str_of(request, "kind") {
                "user_input" => {
                    // Las tarjetas de secretos y enlaces también abren un pedido: van más abajo.
                    if let Some(item) = item("user_input_request", request) {
                        out.questions.push(Questions::read(request, item));
                    }
                }
                "auth_refresh" | "dynamic_tool_call" => {}
                kind => {
                    let empty = Value::Null;
                    let item = item("approval_request", request).map_or(&empty, |item| item);
                    out.approvals.push(Approval {
                        id: id(request).into(),
                        kind: kind.into(),
                        detail: owned(item, "prompt"),
                        reason: owned(item, "reason"),
                        despite_full_access: some(item, "fullAccessOverride"),
                        app: some(item, "appName"),
                        options: options(&item["options"]),
                        answerable: str_of(able, "type") == "live",
                        takes_feedback: str_of(able, "type") == "live"
                            && flag(able, "supportsFeedback"),
                    });
                }
            }
        }
        for item in &p.turn_items {
            match str_of(item, "type") {
                "secret_request" if str_of(item, "secretStatus") == "pending" => {
                    out.secrets.push(SecretRequest::read(item));
                }
                "link_request" if str_of(item, "linkStatus") == "pending" => {
                    out.links.push(LinkRequest {
                        item: id(item).into(),
                        reason: owned(item, "reason"),
                        url: some(item, "url"),
                        // Al lado de una dirección es lo que contestó ahí alguien sin identificarse.
                        environment: some(item, "environmentId").filter(|_| item["url"].is_null()),
                        hint: some(item, "hint"),
                        access: text(item, "requestedAccess").and_then(Access::parse),
                    });
                }
                kind @ ("handoff_request" | "feedback_request")
                    if ["handoffStatus", "feedbackStatus"]
                        .iter()
                        .any(|field| str_of(item, field) == "pending") =>
                {
                    out.others.push(kind.into());
                }
                _ => {}
            }
        }
        out
    }
}

fn options(offered: &Value) -> Vec<ApprovalOption> {
    let read: Vec<_> = list(offered)
        .filter_map(|one| {
            Some(ApprovalOption {
                decision: Decision::parse(text(one, "decision")?)?,
                label: text(one, "label")?.into(),
                warning: some(one, "warning"),
                for_project: str_of(one, "scope") == "project",
            })
        })
        .collect();
    if !read.is_empty() {
        return read;
    }
    [
        (Decision::Cancel, "Cancel"),
        (Decision::Decline, "Decline"),
        (Decision::AcceptForSession, "Always allow this session"),
        (Decision::Accept, "Approve"),
    ]
    .map(|(decision, label)| ApprovalOption {
        decision,
        label: label.into(),
        warning: None,
        for_project: false,
    })
    .into()
}

impl Questions {
    fn read(request: &Value, item: &Value) -> Questions {
        let able = str_of(&request["responseCapability"], "type");
        let by_message = str_of(item, "responseMode") == "message" || able == "message";
        Questions {
            id: id(request).into(),
            questions: list(&item["questions"])
                .map(|one| Question {
                    id: id(one).into(),
                    header: owned(one, "header"),
                    text: owned(one, "question"),
                    choices: list(&one["options"])
                        .map(|choice| QuestionChoice {
                            label: owned(choice, "label"),
                            description: owned(choice, "description"),
                            preview: some(choice, "preview"),
                            value: text(choice, "value").map(str::to_string),
                        })
                        .collect(),
                    multiple: flag(one, "multiSelect"),
                    at_least: one["minSelections"].as_u64().map(|n| n as usize),
                    free_text: one["allowCustomAnswer"] != Value::Bool(false),
                    initial: text(one, "initialAnswer").map(str::to_string),
                    required: one["required"].as_bool(),
                })
                .collect(),
            dismissible: by_message,
            answered_by_message: by_message,
            answerable: able != "not_resumable",
        }
    }

    /// Lo que se manda, por pregunta. `None`: falta contestar algo.
    /// `buildPendingUserInputAnswers`.
    pub fn answers(&self, given: &HashMap<String, Answer>) -> Option<Map<String, Value>> {
        let empty = Answer::default();
        let mut out = Map::new();
        for question in &self.questions {
            match question.resolve(given.get(&question.id).unwrap_or(&empty)) {
                Some(answer) => {
                    out.insert(question.id.clone(), answer);
                }
                // Opcional y sin elegir: se saltea.
                None if question.required == Some(false) => {}
                None => return None,
            }
        }
        Some(out)
    }
}

impl Question {
    /// Con qué se empieza a contestar.
    pub fn start(&self) -> Answer {
        Answer {
            text: self.initial.clone().filter(|_| self.free_text),
            ..Answer::default()
        }
    }

    /// `resolvePendingUserInputAnswer`. `None`: falta contestar.
    pub fn resolve(&self, answer: &Answer) -> Option<Value> {
        // Un mínimo obligatorio de opciones no se cumple escribiendo.
        let must_choose = self.multiple && self.required == Some(true) && self.at_least.is_some();
        let typed = answer
            .text
            .as_deref()
            .filter(|_| self.free_text)
            // Un campo que ya venía escrito vale tal cual, aunque se lo vacíe.
            .map(|text| {
                if self.initial.is_some() {
                    text
                } else {
                    text.trim()
                }
            })
            .filter(|text| self.initial.is_some() || !text.is_empty());
        if let Some(typed) = typed.filter(|text| !text.is_empty())
            && !must_choose
        {
            return Some(typed.into());
        }
        if self.required == Some(false) && self.choices.is_empty() {
            return Some("".into());
        }
        let mut chosen: Vec<&str> = Vec::new();
        for choice in answer.chosen.iter().filter_map(|&at| self.choices.get(at)) {
            let value = choice.value.as_deref().unwrap_or(choice.label.trim());
            if !chosen.contains(&value) {
                chosen.push(value);
            }
        }
        let fallback = typed.or((self.free_text && !answer.attachments.is_empty()).then_some(""));
        if !self.multiple {
            return chosen.first().copied().or(fallback).map(Value::from);
        }
        if chosen.is_empty() {
            return match fallback {
                _ if must_choose => None,
                Some(text) => Some(text.into()),
                None if self.required == Some(true) => None,
                // No marcar nada quiere decir "ninguna".
                None => Some(json!([])),
            };
        }
        (chosen.len() >= self.at_least.unwrap_or(1)).then(|| json!(chosen))
    }
}

impl Answer {
    /// Marca o desmarca una opción. Borra el texto propio, que no puede convivir.
    pub fn toggle(&mut self, question: &Question, choice: usize) {
        self.text = None;
        if !question.multiple {
            self.chosen = vec![choice];
        } else if let Some(at) = self.chosen.iter().position(|&one| one == choice) {
            self.chosen.remove(at);
        } else {
            self.chosen.push(choice);
        }
    }

    /// Escribe texto propio. Si dice algo, desmarca las opciones.
    pub fn write(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !text.trim().is_empty() {
            self.chosen.clear();
        }
        self.text = Some(text);
    }
}

impl SecretRequest {
    fn read(item: &Value) -> SecretRequest {
        let mut fields: Vec<_> = list(&item["fields"])
            .map(|one| SecretField {
                name: owned(one, "name"),
                label: owned(one, "label"),
                placeholder: owned(one, "placeholder"),
                hidden: one["secret"] != Value::Bool(false),
                optional: flag(one, "optional"),
            })
            .collect();
        if fields.is_empty() {
            fields.push(SecretField {
                name: String::new(),
                label: owned(item, "label"),
                placeholder: owned(item, "placeholder"),
                hidden: true,
                optional: false,
            });
        }
        SecretRequest {
            item: id(item).into(),
            label: owned(item, "label"),
            reason: owned(item, "reason"),
            url: some(item, "url")
                .filter(|url| url.starts_with("https://") || url.starts_with("http://")),
            fields,
            readable: str_of(item, "delivery") == "file",
        }
    }

    /// Si alcanza para mandar, según qué campos tienen algo escrito.
    pub fn is_complete(&self, filled: &[bool]) -> bool {
        let filled = |at: usize| filled.get(at).copied().unwrap_or(false);
        let mut fields = self.fields.iter().enumerate();
        fields.all(|(at, field)| filled(at) || field.optional) && (0..self.fields.len()).any(filled)
    }

    /// `values` en el orden de [`SecretRequest::fields`]. `None`: falta alguno.
    fn answer(&self, values: &[&str]) -> Option<Value> {
        let filled = |at: usize| values.get(at).map(|v| v.trim()).filter(|v| !v.is_empty());
        if self.fields.len() == 1 && self.fields[0].name.is_empty() {
            return Some(json!({ "type": "save", "secret": filled(0)? }));
        }
        let mut out = Map::new();
        for (at, field) in self.fields.iter().enumerate() {
            match filled(at) {
                Some(value) => {
                    out.insert(field.name.clone(), value.into());
                }
                None if field.optional => {}
                None => return None,
            }
        }
        (!out.is_empty()).then(|| json!({ "type": "save", "values": out }))
    }
}

/// Los subagentes de `thread`, directos o no, que esperan algo. `threads` son las filas que manda el
/// servidor.
pub fn asking_children<'a>(threads: &'a [Value], thread: &str) -> Vec<&'a Value> {
    let parent = |row: &'a Value| {
        let lineage = &row["lineage"];
        (str_of(lineage, "relationshipToParent") == "subagent")
            .then(|| text(lineage, "parentThreadId"))
            .flatten()
    };
    let find = |wanted: &str| threads.iter().find(|row| id(row) == wanted);
    threads
        .iter()
        .filter(|row| !record::is_nil(row, "pendingRuntimeRequest"))
        .filter(|row| {
            let mut above = parent(row);
            // El tope corta un ciclo, que no debería existir.
            for _ in 0..32 {
                match above {
                    Some(found) if found == thread => return true,
                    Some(found) => above = find(found).and_then(parent),
                    None => return false,
                }
            }
            false
        })
        .collect()
}

impl Server {
    /// Lo que esperan los subagentes de un hilo. Lee la lista y cada hilo que pide algo.
    pub fn child_requests(&self, thread: &str) -> Result<Vec<ChildRequests>, Failure> {
        let shell = self.shell()?;
        let threads = shell["threads"].as_array().map_or(&[][..], Vec::as_slice);
        asking_children(threads, thread)
            .into_iter()
            .map(|row| {
                Ok(ChildRequests {
                    thread: id(row).into(),
                    title: owned(row, "title"),
                    requests: Requests::read(&self.thread(id(row))?),
                })
            })
            .collect()
    }

    fn respond(&self, thread: &str, request: &str, mut payload: Value) -> Result<Receipt, Failure> {
        payload["threadId"] = thread.into();
        payload["requestId"] = request.into();
        let effect = Effect::Answered {
            thread: thread.into(),
            request: request.into(),
        };
        self.run(Pending::new(DISPATCH, payload, effect))
    }

    /// Contesta una aprobación. `why` solo al rechazar, y si [`Approval::takes_feedback`].
    pub fn decide(
        &self,
        thread: &str,
        approval: &Approval,
        decision: Decision,
        why: Option<&str>,
    ) -> Result<Receipt, Failure> {
        if !approval.answerable {
            return Err(Failure::not_allowed(
                "The agent is no longer waiting for this approval.",
            ));
        }
        let mut payload = typed("runtime-request.respond");
        payload["decision"] = decision.as_str().into();
        if let Some(why) = why.map(str::trim).filter(|why| !why.is_empty()) {
            if decision != Decision::Decline || !approval.takes_feedback {
                return Err(Failure::not_allowed(
                    "This request does not take a comment.",
                ));
            }
            payload["feedback"] = why.into();
        }
        self.respond(thread, &approval.id, payload)
    }

    /// Contesta una tanda de preguntas. `selection`: con qué modelo sigue, si la respuesta empieza un
    /// turno ([`Questions::answered_by_message`]).
    pub fn answer(
        &self,
        thread: &str,
        asked: &Questions,
        given: &HashMap<String, Answer>,
        selection: Option<&Selection>,
    ) -> Result<Receipt, Failure> {
        let answers = asked
            .answers(given)
            .ok_or_else(|| Failure::not_allowed("Some questions still need an answer."))?;
        let mut files = Map::new();
        for question in &asked.questions {
            if let Some(answer) = given.get(&question.id)
                && !answer.attachments.is_empty()
            {
                if let Some(why) = limit_error(&answer.attachments) {
                    return Err(Failure::NotAllowed(why));
                }
                files.insert(
                    question.id.clone(),
                    answer.attachments.iter().map(Attachment::json).collect(),
                );
            }
        }
        let mut payload = typed("runtime-request.respond");
        payload["answers"] = answers.into();
        if !files.is_empty() {
            payload["attachmentsByQuestionId"] = files.into();
        }
        if let Some(selection) = selection.filter(|_| asked.answered_by_message) {
            payload["modelSelection"] = selection.json();
        }
        self.respond(thread, &asked.id, payload)
    }

    /// Cierra las preguntas sin contestar.
    pub fn dismiss(&self, thread: &str, asked: &Questions) -> Result<Receipt, Failure> {
        if !asked.dismissible {
            return Err(Failure::not_allowed("These questions need an answer."));
        }
        self.respond(thread, &asked.id, typed("thread.user-input.dismiss"))
    }

    /// Entrega un secreto, con los valores en el orden de [`SecretRequest::fields`]. El hilo solo se
    /// entera de que se guardó.
    pub fn give_secret(
        &self,
        thread: &str,
        request: &SecretRequest,
        values: &[&str],
    ) -> Result<(), Failure> {
        let answer = request
            .answer(values)
            .ok_or_else(|| Failure::not_allowed("Fill in every required field."))?;
        self.answer_card("secrets.answerRequest", thread, &request.item, answer)
    }

    pub fn decline_secret(&self, thread: &str, request: &SecretRequest) -> Result<(), Failure> {
        let answer = typed("decline");
        self.answer_card("secrets.answerRequest", thread, &request.item, answer)
    }

    /// Contesta un pedido de vincular otra PC. Si la otra PC no acepta, no da error: el motivo queda en
    /// la tarjeta del hilo.
    pub fn answer_link(
        &self,
        thread: &str,
        request: &LinkRequest,
        answer: &LinkAnswer,
    ) -> Result<(), Failure> {
        let answer = match answer {
            LinkAnswer::Decline => typed("decline"),
            LinkAnswer::Existing { environment } => {
                json!({ "type": "use-existing", "environmentId": environment })
            }
            LinkAnswer::New { urls, code, access } => json!({
                "type": "link", "urls": urls, "access": access.as_str(), "pairingCode": code.trim(),
            }),
        };
        self.answer_card("peerLinks.answerRequest", thread, &request.item, answer)
    }

    /// Las tarjetas no llevan `commandId`: se manda una vez y, tras un corte, se mira cómo quedó.
    fn answer_card(
        &self,
        method: &str,
        thread: &str,
        item: &str,
        answer: Value,
    ) -> Result<(), Failure> {
        let payload = json!({ "threadId": thread, "turnItemId": item, "answer": answer });
        match self.once(method, &payload).map_err(Failure::sealed) {
            Err(Failure::Cut) => {}
            other => return other.map(|_| ()),
        }
        self.wait_online()?;
        let after = self.thread(thread).map_err(|_| Failure::Cut)?;
        let card = after.turn_items.iter().find(|one| id(one) == item);
        let status = card.map_or("", |card| {
            text(card, "secretStatus").unwrap_or(str_of(card, "linkStatus"))
        });
        match status {
            // No llegó, o todavía está en eso: que decida el usuario.
            "pending" | "" => Err(Failure::Cut),
            _ => Ok(()),
        }
    }

    /// Guarda en el servidor una clave pegada en el mensaje y devuelve el archivo donde quedó, para
    /// nombrarlo en lugar de la clave.
    pub fn store_pasted_secret(&self, thread: &str, value: &str) -> Result<String, Failure> {
        let value = value.trim();
        if value.is_empty() || value.encode_utf16().count() > 4096 {
            return Err(Failure::not_allowed("That value cannot be stored."));
        }
        self.once(
            "secrets.storePasted",
            &json!({ "threadId": thread, "value": value }),
        )
        .map(|stored| owned(&stored, "file"))
        .map_err(Failure::sealed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turn::tests::projection;

    fn question(more: Value) -> Question {
        let mut one = json!({ "id": "q", "header": "h", "question": "¿?", "options": [
            { "label": " Uno ", "description": "" }, { "label": "Dos", "description": "", "value": " 2" },
        ]});
        for (key, value) in more.as_object().unwrap() {
            one[key] = value.clone();
        }
        Questions::read(&json!({}), &json!({ "questions": [one] }))
            .questions
            .remove(0)
    }

    fn chosen(at: &[usize]) -> Answer {
        Answer {
            chosen: at.to_vec(),
            ..Answer::default()
        }
    }

    fn typed_in(text: &str) -> Answer {
        Answer {
            text: Some(text.into()),
            ..Answer::default()
        }
    }

    #[test]
    fn una_opcion_o_texto() {
        let q = question(json!({}));
        assert_eq!(q.resolve(&Answer::default()), None);
        assert_eq!(q.resolve(&chosen(&[0])), Some("Uno".into()));
        // El valor va exacto, con sus espacios.
        assert_eq!(q.resolve(&chosen(&[1])), Some(" 2".into()));
        assert_eq!(q.resolve(&typed_in("  otra ")), Some("otra".into()));
        assert_eq!(q.resolve(&typed_in("  ")), None);
        assert_eq!(q.resolve(&chosen(&[9])), None);
        let closed = question(json!({ "allowCustomAnswer": false }));
        assert_eq!(closed.resolve(&typed_in("otra")), None);
    }

    #[test]
    fn varias_opciones() {
        let q = question(json!({ "multiSelect": true }));
        assert_eq!(q.resolve(&Answer::default()), Some(json!([])));
        assert_eq!(q.resolve(&chosen(&[1, 0, 1])), Some(json!([" 2", "Uno"])));
        let must = question(json!({ "multiSelect": true, "required": true }));
        assert_eq!(must.resolve(&Answer::default()), None);
        assert_eq!(must.resolve(&typed_in("x")), Some("x".into()));
        let two = question(json!({ "multiSelect": true, "required": true, "minSelections": 2 }));
        assert_eq!(two.resolve(&typed_in("x")), None);
        assert_eq!(two.resolve(&chosen(&[0])), None);
        assert!(two.resolve(&chosen(&[0, 1])).is_some());
    }

    #[test]
    fn texto_inicial_y_opcionales() {
        let q = question(json!({ "options": [], "initialAnswer": " base " }));
        assert_eq!(q.resolve(&q.start()), Some(" base ".into()));
        assert_eq!(q.resolve(&typed_in("")), Some("".into()));
        let optional = question(json!({ "options": [], "required": false }));
        assert_eq!(optional.resolve(&Answer::default()), Some("".into()));
        let batch = Questions {
            id: "r".into(),
            questions: vec![
                question(json!({ "id": "a", "required": false })),
                question(json!({ "id": "b" })),
            ],
            dismissible: false,
            answered_by_message: false,
            answerable: true,
        };
        assert_eq!(batch.answers(&HashMap::new()), None);
        let given = HashMap::from([("b".to_string(), chosen(&[0]))]);
        assert_eq!(
            Value::from(batch.answers(&given).unwrap()),
            json!({ "b": "Uno" })
        );
    }

    #[test]
    fn marcar_y_escribir_no_conviven() {
        let q = question(json!({ "multiSelect": true }));
        let mut answer = typed_in("x");
        answer.toggle(&q, 1);
        answer.toggle(&q, 0);
        assert_eq!(
            (answer.text.clone(), answer.chosen.clone()),
            (None, vec![1, 0])
        );
        answer.toggle(&q, 1);
        assert_eq!(answer.chosen, [0]);
        answer.write(" ");
        assert_eq!(answer.chosen, [0]);
        answer.write("y");
        assert_eq!(answer, typed_in("y"));
    }

    #[test]
    fn saca_los_pedidos_del_hilo() {
        let live = json!({ "type": "live", "supportsFeedback": true });
        let p = projection(json!({
            "runtimeRequests": [
                { "id": "a", "kind": "command", "status": "pending", "responseCapability": live },
                { "id": "b", "kind": "user_input", "status": "pending", "responseCapability": { "type": "message" } },
                { "id": "c", "kind": "file-read", "status": "resolved", "responseCapability": live },
                { "id": "d", "kind": "novedad", "status": "pending", "responseCapability": { "type": "not_resumable" } },
                { "id": "e", "kind": "user_input", "status": "pending", "responseCapability": live },
            ],
            "turnItems": [
                { "id": "i1", "type": "approval_request", "requestId": "a", "prompt": "rm x",
                  "options": [{ "decision": "accept", "label": "Yes" }, { "decision": "raro", "label": "?" }] },
                { "id": "i2", "type": "user_input_request", "requestId": "b", "questions": [] },
                { "id": "i3", "type": "secret_request", "label": "Clave", "secretStatus": "pending",
                  "url": "javascript:alert(1)" },
                { "id": "i4", "type": "secret_request", "label": "Vieja", "secretStatus": "saved" },
                { "id": "i5", "type": "link_request", "linkStatus": "pending", "reason": "r",
                  "url": "http://x", "environmentId": "falso", "requestedAccess": "auto" },
                { "id": "i6", "type": "handoff_request", "handoffStatus": "pending" },
            ],
        }));
        let found = Requests::read(&p);
        let ids: Vec<_> = found
            .approvals
            .iter()
            .map(|a| (a.id.as_str(), a.answerable))
            .collect();
        assert_eq!(ids, [("a", true), ("d", false)]);
        assert_eq!(found.approvals[0].options.len(), 1);
        assert_eq!(found.approvals[1].options.len(), 4);
        assert!(found.approvals[0].takes_feedback && found.questions[0].dismissible);
        assert_eq!(found.questions.len(), 1);
        assert_eq!(
            (found.secrets.len(), found.secrets[0].url.as_deref()),
            (1, None)
        );
        assert_eq!(found.links[0].access, Some(Access::Auto));
        assert_eq!(found.links[0].environment, None);
        assert_eq!(found.others, ["handoff_request"]);
    }

    #[test]
    fn campos_de_un_secreto() {
        let one = SecretRequest::read(&json!({ "id": "i", "label": "Clave" }));
        assert_eq!(
            one.answer(&[" abc "]),
            Some(json!({ "type": "save", "secret": "abc" }))
        );
        assert_eq!(one.answer(&[" "]), None);
        let many = SecretRequest::read(&json!({ "id": "i", "label": "Cuenta", "fields": [
            { "name": "mail", "label": "Mail", "secret": false },
            { "name": "clave", "label": "Clave" },
            { "name": "extra", "label": "Extra", "optional": true },
        ]}));
        assert!(!many.fields[0].hidden && many.fields[1].hidden);
        assert_eq!(many.answer(&["a", ""]), None);
        assert_eq!(
            many.answer(&["a", "b", ""]),
            Some(json!({ "type": "save", "values": { "mail": "a", "clave": "b" } }))
        );
    }

    #[test]
    fn subagentes_que_esperan() {
        let row = |id: &str, parent: Option<&str>, asks: bool| {
            json!({ "id": id, "pendingRuntimeRequest": asks.then_some(json!({ "kind": "command" })),
                "lineage": { "parentThreadId": parent,
                    "relationshipToParent": parent.map(|_| "subagent") } })
        };
        let threads = [
            row("padre", None, true),
            row("hijo", Some("padre"), true),
            row("nieto", Some("hijo"), true),
            row("callado", Some("padre"), false),
            row("ajeno", Some("otro"), true),
            row("ciclo", Some("ciclo"), true),
        ];
        let found: Vec<_> = asking_children(&threads, "padre")
            .into_iter()
            .map(id)
            .collect();
        assert_eq!(found, ["hijo", "nieto"]);
    }
}
