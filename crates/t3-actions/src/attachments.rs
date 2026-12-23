//! Adjuntos: comprobar, subir con progreso, borrar lo que no se mandó y mostrar los recibidos.
//!
//! Primero se sube y queda guardado aparte en el servidor; el mensaje lleva solo su identidad. Lo que
//! se sube y no se manda hay que borrarlo con [`Server::discard_upload`].
//!
//! Límites de T3 Code (MIT): `packages/contracts/src/{chatAttachment,assets}.ts` y
//! `packages/client-runtime/src/state/attachments.ts`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use t3_state::record::{str_of, text};

use crate::config::Config;
use crate::failure::Failure;
use crate::server::Server;

const MIB: u64 = 1024 * 1024;
/// Por mensaje o por respuesta.
pub const MAX_ATTACHMENTS: usize = 100;
pub const MAX_IMAGE_BYTES: u64 = 10 * MIB;
/// Entre todas las imágenes de un mensaje.
pub const MAX_ALL_IMAGES_BYTES: u64 = 80 * MIB;
pub const MAX_FILE_BYTES: u64 = 50 * MIB;
/// Tope para una conexión directa (esta PC, red local o Tailscale), si el servidor lo ofrece.
pub const MAX_DIRECT_FILE_BYTES: u64 = 2048 * MIB;

#[derive(Debug, Clone, PartialEq)]
pub enum AttachmentKind {
    Image,
    File,
    /// De una versión más nueva.
    Other(String),
}

/// Un archivo que ya está en el servidor.
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub kind: AttachmentKind,
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Con qué nombre está puesta en el texto ([`Named::Image`](crate::mentions::Named::Image)).
    pub placed: Option<String>,
    /// El original, para no perder campos que no conocemos.
    record: Value,
}

impl Attachment {
    pub fn read(value: &Value) -> Option<Attachment> {
        Some(Attachment {
            kind: match text(value, "type")? {
                "image" => AttachmentKind::Image,
                "file" => AttachmentKind::File,
                other => AttachmentKind::Other(other.into()),
            },
            id: text(value, "id")?.into(),
            name: str_of(value, "name").into(),
            mime: str_of(value, "mimeType").into(),
            size: value["fullSizeBytes"]
                .as_u64()
                .or(value["sizeBytes"].as_u64())
                .unwrap_or(0),
            placed: None,
            record: value.clone(),
        })
    }

    /// Los de un mensaje, con el lugar que tiene cada uno en el texto.
    pub fn of(message: &Value) -> Vec<Attachment> {
        let mut all = Self::all(&message["attachments"]);
        let records = message["context"]["records"].as_array();
        for one in &mut all {
            let mut records = records.into_iter().flatten();
            let own = records.find(|r| r["kind"] == "image" && r["attachmentId"] == *one.id);
            one.placed = own.and_then(|r| Some(text(r, "contextId")?.to_owned()));
        }
        all
    }

    /// Lo que le dice al agente qué imagen es la que se puso en el texto.
    pub(crate) fn context(&self) -> Option<Value> {
        let to = self.placed.as_ref()?;
        Some(json!({
            "version": 1, "kind": "image", "contextId": to,
            "label": crate::mentions::label(&self.name, "image"),
            "attachmentId": self.id, "name": self.name, "mimeType": self.mime,
            "sizeBytes": self.record["sizeBytes"],
        }))
    }

    pub fn all(list: &Value) -> Vec<Attachment> {
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(Attachment::read)
            .collect()
    }

    pub fn json(&self) -> Value {
        self.record.clone()
    }

    fn uploaded(id: &str, upload: &Upload) -> Attachment {
        let mut record = json!({
            "type": if upload.image { "image" } else { "file" },
            "id": id, "name": upload.name, "mimeType": upload.mime,
            // Un cliente viejo rechaza el hilo entero si ve un tamaño mayor.
            "sizeBytes": upload.size.min(MAX_FILE_BYTES),
        });
        if upload.size > MAX_FILE_BYTES {
            record["fullSizeBytes"] = upload.size.into();
        }
        Attachment::read(&record).expect("tiene tipo e id")
    }

    fn is_image(&self) -> bool {
        self.kind == AttachmentKind::Image || is_supported_image(&self.mime)
    }
}

/// `getProviderAttachmentLimitError`: límites del conjunto. `None`: se puede mandar.
pub fn limit_error(all: &[Attachment]) -> Option<String> {
    if all.len() > MAX_ATTACHMENTS {
        return Some(format!(
            "You can attach up to {MAX_ATTACHMENTS} files per message."
        ));
    }
    let images: u64 = all.iter().filter(|a| a.is_image()).map(|a| a.size).sum();
    (images > MAX_ALL_IMAGES_BYTES).then(|| "Images can total up to 80 MB per message.".into())
}

/// El tope de un archivo en esta conexión. Lo anuncia el servidor según por dónde se llega.
pub fn max_file_bytes(config: &Config) -> u64 {
    config
        .capabilities
        .get("fileAttachments")
        .and_then(|offer| offer["maxUploadBytes"].as_u64())
        .unwrap_or(0)
        .min(MAX_DIRECT_FILE_BYTES)
}

fn is_supported_image(mime: &str) -> bool {
    ["image/gif", "image/jpeg", "image/png", "image/webp"]
        .iter()
        .any(|one| one.eq_ignore_ascii_case(mime))
}

/// Algo por subir, ya descrito y comprobado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Viaja como imagen, y el modelo la ve. Las que no entran en los límites van como archivo.
    pub image: bool,
    path: Option<PathBuf>,
}

/// El tipo por los primeros bytes: un `.jpg` que en verdad es PNG lo rechaza el modelo.
fn sniff(head: &[u8]) -> Option<&'static str> {
    match head {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        [b'%', b'P', b'D', b'F', ..] => Some("application/pdf"),
        _ => None,
    }
}

fn by_extension(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    match extension.to_ascii_lowercase().as_str() {
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "zip" => "application/zip",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

impl Upload {
    /// Un archivo del disco.
    pub fn file(path: &Path) -> std::io::Result<Upload> {
        let mut file = std::fs::File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(std::io::Error::other("no es un archivo"));
        }
        let mut head = Vec::new();
        Read::by_ref(&mut file).take(16).read_to_end(&mut head)?;
        let name = path
            .file_name()
            .map_or("file".into(), |name| name.to_string_lossy().into_owned());
        let mut upload = Upload::describe(&name, None, &head, meta.len());
        upload.path = Some(path.into());
        Ok(upload)
    }

    /// Algo en memoria: una imagen pegada, por ejemplo. `mime` si se sabe.
    pub fn bytes(name: &str, mime: Option<&str>, content: &[u8]) -> Upload {
        let head = &content[..content.len().min(16)];
        Upload::describe(name, mime, head, content.len() as u64)
    }

    fn describe(name: &str, mime: Option<&str>, head: &[u8], size: u64) -> Upload {
        let mime = sniff(head)
            .or(mime.filter(|mime| !mime.trim().is_empty() && mime.len() <= 100))
            .unwrap_or_else(|| by_extension(name))
            .to_ascii_lowercase();
        Upload {
            name: short_name(name),
            image: is_supported_image(&mime) && size <= MAX_IMAGE_BYTES,
            mime,
            size,
            path: None,
        }
    }

    /// Por qué no se puede subir. `max` es [`max_file_bytes`].
    pub fn problem(&self, max: u64) -> Option<String> {
        if self.size == 0 {
            return Some(format!("{} is empty.", self.name));
        }
        (!self.image && self.size > max)
            .then(|| format!("{} is over the {} MB limit.", self.name, max / MIB))
    }
}

/// Hasta 255 unidades UTF-16, como las cuenta el servidor, sin perder la extensión.
fn short_name(name: &str) -> String {
    const MAX: usize = 255;
    let name = name.trim();
    let long = |text: &str| text.encode_utf16().count();
    if name.is_empty() {
        return "file".into();
    }
    if long(name) <= MAX {
        return name.into();
    }
    let (stem, extension) = name
        .rfind('.')
        .filter(|&dot| long(&name[dot..]) <= 16)
        .map_or((name, ""), |dot| name.split_at(dot));
    let mut room = MAX - long(extension);
    let kept: String = stem
        .chars()
        .take_while(|c| {
            let fits = c.len_utf16() <= room;
            room = room.saturating_sub(c.len_utf16());
            fits
        })
        .collect();
    format!("{kept}{extension}")
}

/// Avisa lo leído y corta la subida si `tell` devuelve `false`.
struct Watched<'a> {
    inner: &'a mut dyn Read,
    sent: u64,
    total: u64,
    tell: &'a mut dyn FnMut(u64, u64) -> bool,
}

impl Read for Watched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        if count == 0 && self.sent < self.total && !buffer.is_empty() {
            // Mandar de menos dejaría al servidor esperando el resto.
            return Err(std::io::Error::other("el archivo se achicó"));
        }
        self.sent += count as u64;
        if !(self.tell)(self.sent, self.total) {
            return Err(std::io::Error::other("cancelado"));
        }
        Ok(count)
    }
}

/// Dónde bajar algo del servidor. Es una dirección firmada: abre sin token y vence.
#[derive(Clone, PartialEq, Eq)]
pub struct AssetUrl {
    pub url: String,
    /// Milisegundos desde 1970. Pasada esa hora hay que pedir otra.
    pub expires_at: i64,
    /// Ancho y alto, si es una imagen y el servidor los sabe.
    pub size: Option<(u32, u32)>,
}

impl std::fmt::Debug for AssetUrl {
    /// Sin la dirección: quien la tenga puede bajar el archivo.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AssetUrl(vence {}, {:?})", self.expires_at, self.size)
    }
}

impl Server {
    /// Sube un archivo del disco. `tell(subido, total)` se llama seguido; con `false` se cancela.
    pub fn upload_file(
        &self,
        upload: &Upload,
        max: u64,
        tell: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<Attachment, Failure> {
        let path = upload.path.as_ref().expect("viene de Upload::file");
        let mut file = std::fs::File::open(path)
            .map_err(|error| Failure::not_allowed(format!("The file cannot be read: {error}")))?;
        self.upload(upload, &mut file, max, tell)
    }

    /// Sube el contenido de `body`, que tiene que medir lo que dice `upload`. Si falla o se cancela, no
    /// queda nada a medias: repetir es empezar de nuevo.
    pub fn upload(
        &self,
        upload: &Upload,
        body: &mut dyn Read,
        max: u64,
        tell: &mut dyn FnMut(u64, u64) -> bool,
    ) -> Result<Attachment, Failure> {
        if let Some(why) = upload.problem(max) {
            return Err(Failure::NotAllowed(why));
        }
        let ticket = self.read(
            "attachments.createUploadUrl",
            &json!({
                "type": if upload.image { "image" } else { "file" },
                "name": upload.name, "mimeType": upload.mime, "sizeBytes": upload.size,
            }),
        )?;
        let id = str_of(&ticket, "attachmentId");
        let url = format!(
            "{}{}",
            self.link().session().base(),
            str_of(&ticket, "relativeUrl")
        );
        let mut cancelled = false;
        let mut watch = |sent, total| {
            cancelled = !tell(sent, total);
            !cancelled
        };
        let sent = send_body(&url, upload, body, &mut watch);
        if cancelled || sent.is_err() {
            // Mejor esfuerzo, sin esperar la red: si no hay, el servidor lo borra solo al vencer.
            let now = self.clone().with_patience(Duration::ZERO);
            let _ = now.discard_upload(id);
        }
        if cancelled {
            return Err(Failure::not_allowed("Cancelled."));
        }
        sent.map(|()| Attachment::uploaded(id, upload))
    }

    /// Borra algo subido que no se mandó. Lo que ya va en un mensaje no se borra.
    pub fn discard_upload(&self, attachment: &str) -> Result<(), Failure> {
        self.read("attachments.delete", &json!({ "attachmentId": attachment }))
            .map(|_| ())
    }

    /// Una dirección para mostrar o guardar un adjunto.
    pub fn attachment_url(&self, attachment: &str) -> Result<AssetUrl, Failure> {
        self.asset_url(json!({ "_tag": "attachment", "attachmentId": attachment }))
    }

    /// Lo mismo para cualquier `AssetResource` de T3: archivo del proyecto, imagen de una herramienta…
    pub fn asset_url(&self, resource: Value) -> Result<AssetUrl, Failure> {
        let found = self.read("assets.createUrl", &json!({ "resource": resource }))?;
        let side = |name: &str| found["imageDimensions"][name].as_u64().map(|n| n as u32);
        Ok(AssetUrl {
            url: format!(
                "{}{}",
                self.link().session().base(),
                str_of(&found, "relativeUrl")
            ),
            expires_at: found["expiresAt"].as_f64().unwrap_or(0.0) as i64,
            size: side("width").zip(side("height")),
        })
    }
}

fn send_body(
    url: &str,
    upload: &Upload,
    body: &mut dyn Read,
    tell: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), Failure> {
    // Sin límite total: 2 GB tardan lo que tarden. Sí para conectar y para esperar la respuesta.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .into();
    // Exactamente lo anunciado: si el archivo creció mientras tanto, sobra.
    let mut limited = body.take(upload.size);
    let mut watched = Watched {
        inner: &mut limited,
        sent: 0,
        total: upload.size,
        tell,
    };
    let mut response = agent
        .post(url)
        .header("content-type", &upload.mime)
        .header("content-length", upload.size.to_string())
        .send(ureq::SendBody::from_reader(&mut watched))
        // El error de red puede traer la dirección, que está firmada.
        .map_err(|_| Failure::Wire(t3_wire::Error::Transport("se cortó la subida".into())))?;
    match response.status().as_u16() {
        200..=299 => Ok(()),
        status => {
            let body = response.body_mut().read_to_string().unwrap_or_default();
            Err(Failure::from_error(t3_wire::Error::Http { status, body }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";

    #[test]
    fn el_tipo_sale_del_contenido() {
        let png = Upload::bytes("foto.jpg", Some("image/jpeg"), PNG);
        assert_eq!((png.mime.as_str(), png.image), ("image/png", true));
        let text = Upload::bytes("notas.MD", None, b"# hola");
        assert_eq!((text.mime.as_str(), text.image), ("text/markdown", false));
        // El modelo no las acepta como imagen.
        let svg = Upload::bytes("dibujo.svg", None, b"<svg/>");
        assert_eq!((svg.mime.as_str(), svg.image), ("image/svg+xml", false));
        assert_eq!(
            Upload::bytes("x", None, b"?").mime,
            "application/octet-stream"
        );
    }

    #[test]
    fn limites() {
        assert!(
            Upload::bytes("a", None, b"")
                .problem(MAX_FILE_BYTES)
                .is_some()
        );
        let big = Upload::describe("a.zip", None, b"", MAX_FILE_BYTES + 1);
        assert!(big.problem(MAX_FILE_BYTES).is_some());
        assert_eq!(big.problem(MAX_DIRECT_FILE_BYTES), None);
        // Una imagen grande viaja como archivo.
        assert!(Upload::describe("a.png", None, PNG, MAX_IMAGE_BYTES).image);
        assert!(!Upload::describe("a.png", None, PNG, MAX_IMAGE_BYTES + 1).image);

        let image = Attachment::uploaded("x", &Upload::describe("a", None, PNG, 9 * MIB));
        assert_eq!(limit_error(&vec![image.clone(); 8]), None);
        assert!(
            limit_error(&vec![image.clone(); 9])
                .unwrap()
                .contains("80 MB")
        );
        let small = Attachment::uploaded("x", &Upload::bytes("a", None, b"1"));
        assert_eq!(limit_error(&vec![small.clone(); 100]), None);
        assert!(limit_error(&vec![small; 101]).is_some());
    }

    #[test]
    fn el_tamano_grande_va_aparte() {
        let big = Attachment::uploaded("x", &Upload::describe("a.zip", None, b"", 60 * MIB));
        assert_eq!(big.json()["sizeBytes"], MAX_FILE_BYTES);
        assert_eq!(
            (big.json()["fullSizeBytes"].as_u64(), big.size),
            (Some(60 * MIB), 60 * MIB)
        );
        assert_eq!(Attachment::read(&big.json()), Some(big));
        // Uno desconocido se conserva entero.
        let odd = json!({ "type": "holograma", "id": "z", "raro": 1 });
        assert_eq!(Attachment::read(&odd).unwrap().json(), odd);
    }

    #[test]
    fn nombres_largos() {
        let name = short_name(&format!("{}.pdf", "ñ".repeat(400)));
        assert_eq!(name.chars().count(), 255);
        assert!(name.ends_with(".pdf"));
        assert_eq!(short_name("  "), "file");
        assert_eq!(short_name(&"😀".repeat(200)).encode_utf16().count(), 254);
    }
}
