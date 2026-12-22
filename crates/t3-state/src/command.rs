//! Enviar un comando una sola vez, aunque la conexión se corte en el medio.
//!
//! Si el socket cae con el comando pendiente no se sabe si el servidor lo ejecutó. Acá nunca se reenvía
//! solo: [`Command::send`] dice [`Sent::Uncertain`], después de reconectar se consulta con
//! [`Command::check`], y si no quedó hecho quien llama decide volver a mandar **el mismo** `commandId`.
//! El servidor guarda un recibo por `commandId`, así que repetirlo devuelve el resultado anterior.

use serde_json::Value;
use t3_wire::{Client, Error, Session};

use crate::record::str_of;

/// Qué se ve en el servidor si el comando se ejecutó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Existe el hilo.
    Thread { thread: String },
    /// El hilo tiene el mensaje.
    Message { thread: String, message: String },
    /// La aprobación o la pregunta ya no está pendiente.
    Answered { thread: String, request: String },
    /// No hay forma de saberlo mirando el hilo.
    Unknown,
}

#[derive(Debug, Clone)]
pub enum Sent {
    Accepted(Value),
    /// El servidor contestó que no. No se ejecutó.
    Rejected(Error),
    /// Se cortó antes de la respuesta.
    Uncertain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Done,
    /// No quedó hecho: se puede volver a mandar igual.
    Missing,
    Unknown,
}

/// Un comando con su `commandId` ya puesto, para poder repetirlo idéntico.
#[derive(Debug, Clone)]
pub struct Command {
    method: String,
    payload: Value,
    effect: Effect,
}

impl Command {
    /// Le pone un `commandId` si no lo tiene.
    pub fn new(method: impl Into<String>, mut payload: Value, effect: Effect) -> Self {
        if payload["commandId"].is_null() {
            payload["commandId"] = t3_wire::new_id().into();
        }
        Command {
            method: method.into(),
            payload,
            effect,
        }
    }

    pub fn id(&self) -> &str {
        str_of(&self.payload, "commandId")
    }

    /// Lo que se manda, con su `commandId`: guardarlo alcanza para repetirlo idéntico otro día.
    pub fn payload(&self) -> &Value {
        &self.payload
    }

    /// Bloquea hasta la respuesta o el corte.
    pub fn send(&self, client: &Client) -> Sent {
        match client.call(&self.method, &self.payload) {
            Ok(body) => match t3_wire::json::parse(body.get()) {
                Ok(value) => Sent::Accepted(value),
                Err(_) => Sent::Accepted(Value::Null),
            },
            Err(Error::Disconnected | Error::Transport(_)) => Sent::Uncertain,
            Err(error) => Sent::Rejected(error),
        }
    }

    /// Pregunta al servidor si el comando quedó hecho.
    pub fn check(&self, session: &Session) -> Result<Check, Error> {
        let thread = match &self.effect {
            Effect::Thread { thread }
            | Effect::Message { thread, .. }
            | Effect::Answered { thread, .. } => thread,
            Effect::Unknown => return Ok(Check::Unknown),
        };
        // El hilo entero, no la ventana: un mensaje puede haber quedado atrás.
        let path = t3_wire::auth::thread_path(thread);
        let body = match session.get(&path) {
            Ok(body) => body,
            Err(Error::Http { status: 404, .. }) => return Ok(Check::Missing),
            Err(error) => return Err(error),
        };
        let snapshot: Value = t3_wire::json::parse(body.get())?;
        Ok(self.effect.seen_in(&snapshot["projection"]))
    }
}

impl Effect {
    fn seen_in(&self, projection: &Value) -> Check {
        let find = |list: &str, id: &str| {
            projection[list]
                .as_array()
                .and_then(|all| all.iter().find(|one| str_of(one, "id") == id))
        };
        let done = match self {
            Effect::Thread { .. } => true,
            Effect::Message { message, .. } => find("messages", message).is_some(),
            Effect::Answered { request, .. } => match find("runtimeRequests", request) {
                Some(request) => str_of(request, "status") != "pending",
                None => return Check::Unknown,
            },
            Effect::Unknown => return Check::Unknown,
        };
        if done { Check::Done } else { Check::Missing }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn el_mismo_id_siempre() {
        let command = Command::new("x", json!({ "a": 1 }), Effect::Unknown);
        assert_eq!(command.id().len(), 36);
        assert_eq!(command.clone().id(), command.id());
        let given = Command::new("x", json!({ "commandId": "c1" }), Effect::Unknown);
        assert_eq!(given.id(), "c1");
    }

    #[test]
    fn efecto_visible() {
        let thread = || "t".to_string();
        let projection = json!({
            "messages": [{ "id": "m1" }],
            "runtimeRequests": [{ "id": "r1", "status": "pending" }, { "id": "r2", "status": "resolved" }],
        });
        let message = |id: &str| Effect::Message {
            thread: thread(),
            message: id.into(),
        };
        let answered = |id: &str| Effect::Answered {
            thread: thread(),
            request: id.into(),
        };
        assert_eq!(message("m1").seen_in(&projection), Check::Done);
        assert_eq!(message("m2").seen_in(&projection), Check::Missing);
        assert_eq!(answered("r1").seen_in(&projection), Check::Missing);
        assert_eq!(answered("r2").seen_in(&projection), Check::Done);
        assert_eq!(answered("r3").seen_in(&projection), Check::Unknown);
    }
}
