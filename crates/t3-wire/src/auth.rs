//! Descubrimiento, canje del código de emparejamiento y tickets. HTTP bloqueante.

use std::fmt;
use std::io::Write;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use crate::{Error, PROTOCOL_VERSION, Result};

const TIMEOUT: Duration = Duration::from_secs(10);
/// Un pedido que salió por una red que ya no está no tiene que frenar al siguiente intento.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const FILE_TIMEOUT: Duration = Duration::from_secs(600);

/// `GET /.well-known/t3/environment`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub environment_id: String,
    pub label: String,
    pub server_version: String,
    #[serde(default)]
    pub orchestration_protocol_version: Option<u32>,
    /// Si cambia, el servidor pudo reescribir sus datos sin mandar eventos.
    #[serde(default)]
    pub database_migration: Option<u64>,
    #[serde(default)]
    pub platform: Platform,
    #[serde(default)]
    pub capabilities: serde_json::Map<String, Value>,
}

/// `os` es `darwin`, `linux` o `windows`; `arch`, `arm64` o `x64`. Vacíos si no se conocen.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Platform {
    pub os: String,
    pub arch: String,
}

impl Environment {
    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.get(capability) == Some(&Value::Bool(true))
    }
}

/// Un servidor y el token para hablarle. El token no aparece en `Debug`.
#[derive(Clone)]
pub struct Session {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

const APARATO: (&str, &str) = if cfg!(target_os = "android") {
    ("mobile", "Android")
} else if cfg!(target_os = "macos") {
    ("desktop", "macOS")
} else {
    ("desktop", "Linux")
};

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into()
}

fn read<T: serde::de::DeserializeOwned>(
    response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T> {
    let mut response = response.map_err(|e| Error::Transport(e.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(512 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| Error::Transport(e.to_string()))?;
    match status {
        200..=299 => crate::json::parse(&body),
        426 => Err(Error::ProtocolMismatch),
        _ => Err(Error::Http { status, body }),
    }
}

/// Lee la identidad y las capacidades de un servidor, sin autenticarse.
pub fn discover(base: &str) -> Result<Environment> {
    read(
        agent()
            .get(format!(
                "{}/.well-known/t3/environment",
                base.trim_end_matches('/')
            ))
            .call(),
    )
}

impl Session {
    /// Usa un token ya guardado.
    pub fn new(base: &str, token: String) -> Self {
        Session {
            base: base.trim_end_matches('/').to_string(),
            token,
            agent: agent(),
        }
    }

    /// Canjea un código de `t3 pair` (sirve una sola vez) por un token de sesión.
    pub fn pair(base: &str, code: &str, label: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Token {
            access_token: String,
        }
        let base = base.trim_end_matches('/');
        let token: Token = read(agent().post(format!("{base}/oauth/token")).send_form([
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange",
            ),
            ("subject_token", code),
            (
                "subject_token_type",
                "urn:t3:params:oauth:token-type:environment-bootstrap",
            ),
            (
                "requested_token_type",
                "urn:ietf:params:oauth:token-type:access_token",
            ),
            ("client_label", label),
            // Con qué aparato se entra: así los demás saben que es el teléfono.
            ("client_device_type", APARATO.0),
            ("client_os", APARATO.1),
        ]))?;
        Ok(Self::new(base, token.access_token))
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// Para guardarlo en el llavero. No registrarlo ni mostrarlo.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// GET autenticado a la API HTTP, sin interpretar el cuerpo.
    pub fn get(&self, path: &str) -> Result<Box<RawValue>> {
        read(
            self.agent
                .get(format!("{}{path}", self.base))
                .header("authorization", format!("Bearer {}", self.token))
                .header("x-t3-orchestration-protocol", PROTOCOL_VERSION.to_string())
                .call(),
        )
    }

    /// POST autenticado con cuerpo JSON.
    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        read(
            self.agent
                .post(format!("{}{path}", self.base))
                .header("authorization", format!("Bearer {}", self.token))
                .header("x-t3-orchestration-protocol", PROTOCOL_VERSION.to_string())
                .send_json(body),
        )
    }

    /// GET que escribe el cuerpo en `to` a medida que llega.
    pub(crate) fn download(&self, path: &str, to: &mut impl Write) -> Result<u64> {
        let response = self
            .agent
            .get(format!("{}{path}", self.base))
            .config()
            .timeout_global(Some(FILE_TIMEOUT))
            .build()
            .header("authorization", format!("Bearer {}", self.token))
            .call()
            .map_err(|e| Error::Transport(e.to_string()))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(Error::Http {
                status,
                body: String::new(),
            });
        }
        let mut body = response.into_body();
        std::io::copy(&mut body.as_reader(), to).map_err(|e| Error::Transport(e.to_string()))
    }

    /// POST con un cuerpo de bytes. La respuesta no trae nada.
    pub(crate) fn upload(&self, path: &str, kind: &str, body: &[u8]) -> Result<()> {
        let response = self
            .agent
            .post(format!("{}{path}", self.base))
            .config()
            .timeout_global(Some(FILE_TIMEOUT))
            .build()
            .header("authorization", format!("Bearer {}", self.token))
            .header("content-type", kind)
            .send(body)
            .map_err(|e| Error::Transport(e.to_string()))?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            status => Err(Error::Http {
                status,
                body: String::new(),
            }),
        }
    }

    /// POST de bytes que contesta con JSON y puede tardar.
    pub(crate) fn send(
        &self,
        path: &str,
        kind: &str,
        body: &[u8],
        timeout: Duration,
    ) -> Result<Value> {
        read(
            self.agent
                .post(format!("{}{path}", self.base))
                .config()
                .timeout_global(Some(timeout))
                .build()
                .header("authorization", format!("Bearer {}", self.token))
                .header("content-type", kind)
                .send(body),
        )
    }

    /// Pide un ticket de corta vida y arma la URL del WebSocket. La URL contiene el ticket: no registrarla.
    pub fn socket_url(&self) -> Result<String> {
        // Sin reusar conexiones: si la red se congeló, las guardadas murieron junto con el socket y
        // esperarlas cuesta el tiempo límite entero.
        let fresh = Session::new(&self.base, self.token.clone());
        let ticket = fresh.post(
            "/api/auth/websocket-ticket",
            &Value::Object(Default::default()),
        )?;
        let ticket = ticket["ticket"]
            .as_str()
            .ok_or_else(|| Error::Decode("falta el ticket".into()))?;
        let ws = if let Some(rest) = self.base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = self.base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            return Err(Error::Transport("la dirección no es http ni https".into()));
        };
        Ok(format!(
            "{ws}/ws?orchestrationProtocol={PROTOCOL_VERSION}&wsTicket={}",
            percent_encode(ticket)
        ))
    }
}

/// La ruta HTTP de un hilo. El id se codifica: los que crean los agentes llevan `:` y `%`, y sin
/// codificar el servidor contesta 404, igual que si no existieran.
pub fn thread_path(id: &str) -> String {
    format!("/api/orchestration/threads/{}", percent_encode(id))
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
