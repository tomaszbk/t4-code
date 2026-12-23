//! La voz del servidor: qué modelo tiene, bajar otro y pasar audio a texto.
//!
//! `packages/contracts/src/speech.ts` y `packages/shared/src/speech.ts` de T3 Code (MIT).

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Error, Result, Session};

/// Lo que espera el servidor: un solo canal.
pub const SAMPLE_RATE: u32 = 16_000;

/// Bajar un modelo o transcribir varios minutos en una máquina lenta.
const LONG: Duration = Duration::from_secs(30 * 60);
/// Con esto prendido en el largo de las opciones, el audio son enteros de 16 bits.
const PCM16: u32 = 0x8000_0000;

/// El modelo elegido en el servidor. Sin `supported`, `reason` dice por qué.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub supported: bool,
    pub reason: String,
    /// `missing-model`, `ready` o `transcribing`.
    pub state: String,
    pub model_id: String,
    pub model: String,
    pub size: u64,
    pub languages: Vec<String>,
    supports_stream_pcm16: bool,
}

impl Status {
    pub fn missing_model(&self) -> bool {
        self.state == "missing-model"
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub languages: Vec<String>,
    /// `downloadable`, `downloading`, `verifying` o `installed`.
    pub state: String,
    pub active: bool,
    pub downloaded: Option<u64>,
}

impl Model {
    pub fn installed(&self) -> bool {
        self.state == "installed"
    }

    pub fn busy(&self) -> bool {
        matches!(&*self.state, "downloading" | "verifying")
    }
}

#[derive(Deserialize)]
struct Models {
    models: Vec<Model>,
}

pub fn status(session: &Session) -> Result<Status> {
    crate::json::parse(session.get("/api/voice/status")?.get())
}

pub fn models(session: &Session) -> Result<Vec<Model>> {
    let found: Models = crate::json::parse(session.get("/api/voice/models")?.get())?;
    Ok(found.models)
}

fn about(session: &Session, action: &str, id: &str) -> Result<()> {
    let body = json!({ "modelId": id }).to_string();
    let path = format!("/api/voice/models/{action}");
    session.send(&path, "application/json", body.as_bytes(), LONG)?;
    Ok(())
}

/// Vuelve cuando terminó, o cuando otro la canceló.
pub fn download(session: &Session, id: &str) -> Result<()> {
    about(session, "download", id)
}

pub fn cancel_download(session: &Session, id: &str) -> Result<()> {
    about(session, "cancel", id)
}

pub fn select(session: &Session, id: &str) -> Result<()> {
    about(session, "select", id)
}

/// Deja el modelo cargado, para que lo primero que se diga no lo espere.
pub fn prepare(session: &Session) -> Result<()> {
    match session.send("/api/voice/models/prepare", "application/json", b"", LONG) {
        // Contesta sin cuerpo.
        Ok(_) | Err(Error::Decode(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

fn framed(pcm: &[i16], pcm16: bool) -> Vec<u8> {
    let options = json!({
        "speechLanguage": "auto",
        "speechTranslateToEnglish": false,
        "speechCustomWords": [],
        "speechRemoveFillerWords": true,
        "speechSilenceFiltering": true,
    })
    .to_string();
    let mut body = Vec::with_capacity(4 + options.len() + pcm.len() * 4);
    let mark = if pcm16 { PCM16 } else { 0 };
    body.extend_from_slice(&(options.len() as u32 | mark).to_le_bytes());
    body.extend_from_slice(options.as_bytes());
    for s in pcm {
        match pcm16 {
            true => body.extend_from_slice(&s.to_le_bytes()),
            false => body.extend_from_slice(&(f32::from(*s) / 32768.0).to_le_bytes()),
        }
    }
    body
}

/// El texto de lo que se dijo, vacío si no se dijo nada. `pcm` va a [`SAMPLE_RATE`].
pub fn transcribe(session: &Session, status: &Status, pcm: &[i16]) -> Result<String> {
    let body = framed(pcm, status.supports_stream_pcm16);
    let kind = "application/octet-stream";
    let said: Value = session.send("/api/voice/transcribe", kind, &body, LONG)?;
    Ok(said["text"].as_str().unwrap_or_default().trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_goes_after_its_options() {
        for (pcm16, bytes) in [(true, 2), (false, 4)] {
            let body = framed(&[0, -32768], pcm16);
            let head = u32::from_le_bytes(body[..4].try_into().unwrap());
            assert_eq!(head & PCM16 != 0, pcm16);
            let end = 4 + (head & !PCM16) as usize;
            let options: Value = serde_json::from_slice(&body[4..end]).unwrap();
            assert_eq!(options["speechLanguage"], "auto");
            assert_eq!(body[end..].len(), 2 * bytes);
        }
        let float = framed(&[-32768], false);
        assert!(float.ends_with(&(-1.0f32).to_le_bytes()));
    }

    #[test]
    fn a_server_without_voice_says_why() {
        let s: Status = serde_json::from_str(r#"{"supported":false,"reason":"no"}"#).unwrap();
        assert!(!s.supported && !s.missing_model());
        assert_eq!(s.reason, "no");
    }
}
