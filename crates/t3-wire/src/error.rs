use std::fmt;

use serde_json::Value;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub enum Error {
    /// La red falló o el servidor no contestó. Se puede reconectar.
    Transport(String),
    /// La conexión se cerró con la llamada pendiente: no se sabe si el servidor la ejecutó.
    Disconnected,
    /// Respuesta HTTP con error.
    Http { status: u16, body: String },
    /// El servidor habla otra versión del protocolo (HTTP 426).
    ProtocolMismatch,
    /// El servidor ejecutó la llamada y devolvió un error propio del método.
    Remote(Value),
    /// Algo no tuvo la forma esperada.
    Decode(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Transport(m) => write!(f, "red: {m}"),
            Error::Disconnected => write!(f, "conexión cortada con la llamada pendiente"),
            Error::Http { status, body } => write!(f, "HTTP {status}: {body}"),
            Error::ProtocolMismatch => write!(f, "el servidor usa otra versión del protocolo"),
            Error::Remote(v) => write!(f, "error del servidor: {v}"),
            Error::Decode(m) => write!(f, "respuesta inesperada: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Decode(e.to_string())
    }
}
