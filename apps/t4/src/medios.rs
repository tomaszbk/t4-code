//! Descarga de fotos del chat (adjuntos de mensajes, imágenes en markdown, salidas de
//! herramientas) a través de `assets.createUrl` del servidor T3 y la web.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use session_view::images::MediaStore;
use t3_state::Link;
use t3_state::sidebar::ThreadKey;

use crate::hilo::Abierto;

/// Estado compartido con los hilos que descargan imágenes.
#[derive(Default)]
pub struct Medios {
    enlaces: HashMap<Arc<str>, Link>,
    /// Hilo abierto ahora: `(entorno, hilo, carpeta)`.
    activo: Option<(Arc<str>, Arc<str>, String)>,
    /// Hilos abiertos en memoria: `(entorno, hilo, carpeta)`.
    hilos: Vec<(Arc<str>, Arc<str>, String)>,
}

impl Medios {
    pub fn refrescar(
        &mut self,
        enlaces: &HashMap<Arc<str>, Link>,
        activo: Option<&ThreadKey>,
        hilos: &[Abierto],
    ) {
        self.enlaces = enlaces.clone();
        self.hilos = hilos
            .iter()
            .map(|a| {
                (
                    a.key.environment.clone(),
                    a.key.thread.clone(),
                    a.carpeta.clone(),
                )
            })
            .collect();
        self.activo = activo.map(|k| {
            let carpeta = hilos
                .iter()
                .find(|a| a.key == *k)
                .map(|a| a.carpeta.clone())
                .unwrap_or_default();
            (k.environment.clone(), k.thread.clone(), carpeta)
        });
    }

    fn enlace_para_hilo(&self, hilo: &str) -> Option<(Link, String)> {
        if let Some((env, t, _)) = &self.activo
            && (&**t == hilo || hilo.is_empty())
            && let Some(link) = self.enlaces.get(env)
        {
            return Some((link.clone(), t.to_string()));
        }
        if let Some((env, t, _)) = self.hilos.iter().find(|(_, t, _)| &**t == hilo)
            && let Some(link) = self.enlaces.get(env)
        {
            return Some((link.clone(), t.to_string()));
        }
        if let Some((env, t, _)) = &self.activo
            && let Some(link) = self.enlaces.get(env)
        {
            return Some((link.clone(), t.to_string()));
        }
        None
    }

    fn enlace_para_carpeta(&self, carpeta: &str) -> Option<(Link, String)> {
        if !carpeta.is_empty() {
            if let Some((env, t, c)) = &self.activo
                && c == carpeta
                && let Some(link) = self.enlaces.get(env)
            {
                return Some((link.clone(), t.to_string()));
            }
            if let Some((env, t, _)) = self.hilos.iter().find(|(_, _, c)| c == carpeta)
                && let Some(link) = self.enlaces.get(env)
            {
                return Some((link.clone(), t.to_string()));
            }
        }
        self.enlace_para_hilo("")
    }
}

/// Conecta los dos descargadores de `MediaStore`: adjuntos (`media:` refs) e imágenes en Markdown.
pub fn conectar(medios: Arc<Mutex<Medios>>, store: &mut MediaStore) {
    let para_refs = medios.clone();
    store.set_fetch(Arc::new(move |clave| bajar_ref(&para_refs, clave)));

    let para_archivos = medios;
    let archivos = Arc::new(move |carpeta: &str, ruta: &str| {
        bajar_archivo_markdown(&para_archivos, carpeta, ruta)
    });
    let web = Arc::new(bajar_web);
    store.markdown.set_fetch(archivos, web);
}

/// Pide al servidor activo la dirección firmada de un adjunto HTML (`html_render`).
pub fn url_html_firmada(
    medios: &Arc<Mutex<Medios>>,
    attachment_id: &str,
    nombre_archivo: &str,
) -> Option<String> {
    let (link, _) = medios
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .enlace_para_hilo("")?;
    let base = link.session().base().to_owned();
    let recurso = json!({
        "resource": {
            "_tag": "attachment",
            "attachmentId": attachment_id,
            "fileName": nombre_archivo,
            "mimeType": "text/html",
            "disposition": "inline",
        }
    });
    let raw = link
        .client_within(Duration::from_secs(5))?
        .call("assets.createUrl", &recurso)
        .ok()?;
    let resp: Value = serde_json::from_str(raw.get()).ok()?;
    let rel = resp["relativeUrl"]
        .as_str()
        .and_then(|s| s.strip_prefix('/'))
        .filter(|s| !s.starts_with('/'))?;
    Some(format!("{base}/{rel}"))
}

fn pedir_asset(link: &Link, recurso: &Value) -> Result<Vec<u8>, String> {
    let client = link
        .client_within(Duration::from_secs(5))
        .ok_or_else(|| "Not connected".to_owned())?;
    let raw = client
        .call("assets.createUrl", &json!({ "resource": recurso }))
        .map_err(|e| e.to_string())?;
    let resp: Value = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
    let rel = resp["relativeUrl"]
        .as_str()
        .ok_or_else(|| "Missing asset URL".to_owned())?;
    let bytes = crate::hilo::bajar(&link.session(), rel)
        .ok_or_else(|| "Could not download image".to_owned())?;
    Ok(bytes.to_vec())
}

fn recurso_adjunto(id: &str, mime: &str, nombre: &str) -> Value {
    let mut recurso = json!({
        "_tag": "attachment",
        "attachmentId": id,
        "disposition": "inline",
    });
    let nombre = nombre.trim();
    if !nombre.is_empty() {
        let corto: String = nombre.chars().take(255).collect();
        recurso["fileName"] = corto.into();
    }
    let mime = mime.trim();
    if !mime.is_empty() {
        let corto: String = mime.chars().take(100).collect();
        recurso["mimeType"] = corto.into();
    }
    recurso
}

fn bajar_ref(medios: &Arc<Mutex<Medios>>, clave: &str) -> Result<Vec<u8>, String> {
    if let Some(resto) = clave.strip_prefix("t3-att|") {
        let mut partes = resto.splitn(4, '|');
        let hilo = partes.next().unwrap_or_default();
        let id = partes.next().unwrap_or_default();
        let mime = partes.next().unwrap_or_default();
        let nombre = partes.next().unwrap_or_default();
        if id.is_empty() {
            return Err("Missing attachment id".into());
        }
        let (link, _) = medios
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .enlace_para_hilo(hilo)
            .ok_or_else(|| "No active server".to_owned())?;
        return pedir_asset(&link, &recurso_adjunto(id, mime, nombre));
    }
    if let Some(resto) = clave.strip_prefix("t3-tool-img|") {
        let mut partes = resto.splitn(3, '|');
        let hilo = partes.next().unwrap_or_default();
        let item = partes.next().unwrap_or_default();
        let indice: u64 = partes
            .next()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| "Bad image index".to_owned())?;
        let (link, thread_id) = medios
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .enlace_para_hilo(hilo)
            .ok_or_else(|| "No active server".to_owned())?;
        let recurso = json!({
            "_tag": "tool-output-image",
            "threadId": thread_id,
            "itemId": item,
            "index": indice,
        });
        return pedir_asset(&link, &recurso);
    }
    Err("Unknown media ref".into())
}

fn bajar_archivo_markdown(
    medios: &Arc<Mutex<Medios>>,
    carpeta: &str,
    ruta: &str,
) -> Result<Vec<u8>, String> {
    // Adjunto de una respuesta del asistente: `/__t3_att__/{hilo}/{attachmentId}/{nombre}`.
    if let Some(resto) = carpeta.strip_prefix("/__t3_att__/") {
        let (hilo, id) = resto
            .split_once('/')
            .ok_or_else(|| "Bad attachment path".to_owned())?;
        let (link, _) = medios
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .enlace_para_hilo(hilo)
            .ok_or_else(|| "No active server".to_owned())?;
        return pedir_asset(&link, &recurso_adjunto(id, "", ruta));
    }

    let completa = if carpeta.is_empty() {
        ruta.to_owned()
    } else if carpeta.ends_with('/') {
        format!("{carpeta}{ruta}")
    } else {
        format!("{carpeta}/{ruta}")
    };
    let (link, thread_id) = medios
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .enlace_para_carpeta(carpeta)
        .ok_or_else(|| "No active server".to_owned())?;
    let media_file = json!({
        "_tag": "media-file",
        "threadId": thread_id,
        "path": completa,
    });
    if let Ok(bytes) = pedir_asset(&link, &media_file) {
        return Ok(bytes);
    }
    let workspace_file = json!({
        "_tag": "workspace-file",
        "threadId": thread_id,
        "path": completa,
    });
    pedir_asset(&link, &workspace_file)
}

fn bajar_web(url: &str) -> Result<Vec<u8>, String> {
    const TOPE: u64 = 16 * 1024 * 1024;
    let agente: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let r = agente.get(url).call().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    r.into_body()
        .into_reader()
        .take(TOPE)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}
