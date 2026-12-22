//! Por qué no se pudo, separando lo que importa: si se ejecutó o no.

use std::fmt;

use serde_json::Value;
use t3_wire::Error;

use crate::server::Pending;

#[derive(Debug, Clone)]
pub enum Failure {
    /// Sin conexión. No se mandó nada.
    Offline,
    /// El servidor contestó que no. No se ejecutó.
    Refused(Refusal),
    /// Se cortó en el camino y no se pudo averiguar si quedó hecho. Guardarlo y pasarlo a
    /// [`Server::finish`](crate::Server::finish) cuando vuelva la red: lo termina sin hacerlo dos veces.
    Uncertain(Pending),
    /// Se cortó en el camino algo que el servidor no permite repetir sin riesgo (vincular, por
    /// ejemplo). Hay que volver a leer el estado y que el usuario decida.
    Cut,
    /// Una regla local no lo permite. No se mandó nada.
    NotAllowed(String),
    /// La red o el servidor fallaron al leer.
    Wire(Error),
}

/// Lo que contestó el servidor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refusal {
    /// `_tag` del error, o vacío.
    pub tag: String,
    /// Motivo corto para decidir (`not_found`, `pairing_rejected`…), o vacío.
    pub reason: String,
    /// Texto en inglés, tal como lo escribe el servidor.
    pub message: String,
    /// Código HTTP, si fue por HTTP.
    pub status: Option<u16>,
}

impl Failure {
    pub(crate) fn not_allowed(why: impl Into<String>) -> Failure {
        Failure::NotAllowed(why.into())
    }

    /// Un error que no deja dudas: o no se mandó, o el servidor dijo que no.
    pub(crate) fn from_error(error: Error) -> Failure {
        match &error {
            Error::Remote(value) => Failure::Refused(Refusal::read(value, None)),
            Error::Http { status, body } => {
                let value = t3_wire::json::parse(body).unwrap_or(Value::Null);
                Failure::Refused(Refusal::read(&value, Some(*status)))
            }
            _ => Failure::Wire(error),
        }
    }

    /// Para llamadas que llevaban un secreto o un código: el error del servidor puede repetir lo
    /// recibido, así que solo queda la etiqueta y el motivo.
    pub(crate) fn sealed(self) -> Failure {
        // Estos los escribe el servidor y no repiten la entrada; los de un pedido mal formado, sí.
        const SAFE: [&str; 2] = ["PeerLinkError", "SecretRequestError"];
        match self {
            Failure::Refused(refusal) if SAFE.contains(&refusal.tag.as_str()) => {
                Failure::Refused(refusal)
            }
            Failure::Refused(refusal) => Failure::Refused(Refusal {
                message: String::new(),
                ..refusal
            }),
            Failure::Wire(_) => Failure::Wire(Error::Decode("respuesta inesperada".into())),
            other => other,
        }
    }

    pub fn refusal(&self) -> Option<&Refusal> {
        match self {
            Failure::Refused(refusal) => Some(refusal),
            _ => None,
        }
    }
}

impl Refusal {
    fn read(value: &Value, status: Option<u16>) -> Refusal {
        let text = |field: &str| value[field].as_str().unwrap_or("").to_string();
        // Una entrada mal formada llega como defecto: `[{ "_tag": "Die", "defect": "…" }]`.
        let defect = value[0]["defect"].as_str();
        Refusal {
            tag: match text("_tag") {
                tag if tag.is_empty() && defect.is_some() => "Die".into(),
                tag => tag,
            },
            reason: ["reason", "code", "failure", "error"]
                .iter()
                .map(|field| text(field))
                .find(|found| !found.is_empty())
                .unwrap_or_default(),
            message: match text("message") {
                message if message.is_empty() => defect.unwrap_or("").to_string(),
                message => message,
            },
            status,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let said = [&self.message, &self.reason, &self.tag];
        match (said.iter().find(|text| !text.is_empty()), self.status) {
            (Some(text), _) => f.write_str(text),
            (None, Some(status)) => write!(f, "HTTP {status}"),
            (None, None) => f.write_str("The server refused without a reason."),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Offline => write!(f, "Offline. Nothing was sent."),
            Failure::Refused(refusal) => write!(f, "{refusal}"),
            Failure::Uncertain(_) => {
                write!(
                    f,
                    "The connection dropped and it is unknown whether this went through."
                )
            }
            Failure::Cut => write!(f, "The connection dropped. Check before trying again."),
            Failure::NotAllowed(why) => f.write_str(why),
            Failure::Wire(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Failure {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lee_lo_que_contesta_el_servidor() {
        let refused = |error| Failure::from_error(error).refusal().cloned().unwrap();
        let remote = refused(Error::Remote(
            json!({ "_tag": "SecretRequestError", "reason": "already_answered" }),
        ));
        assert_eq!(
            (remote.tag.as_str(), remote.reason.as_str()),
            ("SecretRequestError", "already_answered")
        );
        assert_eq!(remote.to_string(), "already_answered");
        let http = refused(Error::Http {
            status: 403,
            body: r#"{"_tag":"X","code":"scope_required","message":"no"}"#.into(),
        });
        assert_eq!(
            (http.status, http.reason.as_str()),
            (Some(403), "scope_required")
        );
        let die = refused(Error::Remote(
            json!([{ "_tag": "Die", "defect": "Expected string" }]),
        ));
        assert_eq!(
            (die.tag.as_str(), die.message.as_str()),
            ("Die", "Expected string")
        );
        let html = refused(Error::Http {
            status: 502,
            body: "<html>".into(),
        });
        assert_eq!(html.to_string(), "HTTP 502");
    }

    #[test]
    fn sellado_no_repite_lo_que_mandamos() {
        let failure = Failure::from_error(Error::Remote(
            json!([{ "_tag": "Die", "defect": "Expected string, got hunter2" }]),
        ));
        assert!(format!("{failure:?}").contains("hunter2"));
        assert!(!format!("{:?}", failure.sealed()).contains("hunter2"));
    }
}
