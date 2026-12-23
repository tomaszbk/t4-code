//! Los archivos de un mensaje: elegirlos, subirlos y mandarlos.
//!
//! Cada uno se sube apenas se agrega. Si se manda antes de que terminen, el mensaje sale del compositor y
//! espera sus subidas; si una falla, vuelve entero. Comportamiento y textos de T3 Code (MIT):
//! `apps/web/src/components/chat/{useComposerAttachmentIntake,composerAttachmentFiles}.ts` y
//! `apps/web/src/lib/{attachmentUploadQueue,imageCompression}.ts`. Se dibuja en `adjuntos_ver.rs`.
//!
//! ```text
//!  agregar ─► Espera ─► Subiendo ─► Listo ─► va en el mensaje
//!               ▲           │
//!               └─ probar ──┴─► Fallo
//! ```
//!
//! Lo que no es un archivo del usuario (una imagen pegada, una convertida) se guarda en `attachments/`,
//! adentro de la carpeta de datos, hasta que se manda o se saca.

use std::collections::HashSet;
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rune::{ClipboardContent, FileDialogOptions, FileHandle, Image, Tx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_actions::attachments::{
    self, Attachment, AttachmentKind, MAX_ATTACHMENTS, MAX_IMAGE_BYTES, Upload,
};
use t3_actions::mentions::{Named, named};
use t3_actions::{Failure, Message, Pending, Server};
use t3_state::sidebar::ThreadKey;

use crate::almacen::Almacen;
use crate::app::App;
use crate::compositor::{Compositor, ESCRIBIR, Envio, Estado, Paso, Traba, juntar};
use crate::fichas;
use crate::obrero::{Lanzar, Tarea, Vuelta};

/// Cuántos se suben a la vez a cada servidor.
const A_LA_VEZ: usize = 3;
/// La imagen más pesada que se intenta achicar: `MAX_COMPRESSIBLE_SOURCE_BYTES`.
const MAX_ACHICABLE: u64 = 50 * 1024 * 1024;
/// El lado de la miniatura.
pub const LADO: f32 = 64.0;

#[derive(Clone, Debug)]
pub enum Subida {
    Espera,
    /// Cuánto va, de 0 a 1, y cómo cortarla.
    Subiendo(f32, Arc<AtomicBool>),
    Listo(Attachment),
    Fallo(String),
}

#[derive(Clone, Debug)]
pub struct Adjunto {
    pub id: String,
    pub nombre: String,
    pub tam: u64,
    /// Se muestra con miniatura.
    pub imagen: bool,
    pub paso: Subida,
    pub mini: Option<Image>,
    /// `None`: solo se sabe lo que quedó en el servidor.
    ruta: Option<PathBuf>,
    /// La copia es nuestra: se borra cuando deja de hacer falta.
    propia: bool,
    /// Ya se había subido, pero puede haber vencido: se comprueba antes de usarlo.
    antes: Option<Attachment>,
    /// Con qué nombre se la pone en el texto. No cambia aunque el borrador pase a otra PC.
    ficha: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AdjuntoGuardado {
    pub id: String,
    pub nombre: String,
    pub tam: u64,
    pub imagen: bool,
    pub ruta: Option<PathBuf>,
    pub propia: bool,
    pub subido: Option<Value>,
    pub ficha: Option<String>,
}

/// Lo que sale en cuanto estén sus archivos.
#[derive(Debug)]
pub enum Salida {
    Mensaje(Box<Message>),
    Hilo(Box<Lanzar>),
}

/// Para el hilo de trabajo.
pub struct Subir {
    pub id: String,
    nombre: String,
    ruta: Option<PathBuf>,
    antes: Option<Attachment>,
    max: u64,
    /// Dónde dejar una imagen convertida.
    carpeta: Option<PathBuf>,
    cortar: Arc<AtomicBool>,
}

fn ficha_nueva() -> String {
    format!("image_{}", t3_wire::new_id())
}

fn termina_en(nombre: &str, cuales: &[&str]) -> bool {
    let ext = nombre.rsplit_once('.').map_or("", |(_, e)| e);
    cuales.iter().any(|c| c.eq_ignore_ascii_case(ext))
}

/// Las que el modelo no acepta como están y se pueden convertir.
fn es_heic(nombre: &str) -> bool {
    termina_en(nombre, &["heic", "heif"])
}

/// Las que T3 no acepta.
fn imagen_rara(nombre: &str) -> bool {
    termina_en(nombre, &["bmp", "tif", "tiff", "avif", "ico", "jxl"])
}

/// `formatAttachmentSize`.
pub fn tamano(bytes: u64) -> String {
    let k = bytes.div_ceil(1024);
    match (bytes, k) {
        (0, _) => "0 bytes".into(),
        (_, ..1024) => format!("{k} KB"),
        _ => format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)),
    }
}

/// Qué trae el portapapeles además de una imagen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Junto {
    /// Nada, o su dirección: es lo que deja «Copiar imagen» en un navegador.
    Nada,
    /// Lo que se copió tenía texto y fotos: van los dos.
    Texto,
    /// Un texto que también se copia dibujado: vale el texto.
    Planilla,
}

/// `clipboardHtmlImageContent`.
fn al_lado_de_la_imagen(que: &ClipboardContent) -> Junto {
    if que.text().trim().is_empty() {
        return Junto::Nada;
    }
    let html = que.html().unwrap_or_default();
    let (mut foto, mut texto) = (false, false);
    for parte in html.split('<').skip(usize::from(html.starts_with('<'))) {
        let (marca, sigue) = parte.split_once('>').unwrap_or(("", parte));
        foto |= marca
            .get(..3)
            .is_some_and(|m| m.eq_ignore_ascii_case("img"));
        texto |= !sigue.trim().is_empty();
    }
    match (foto, texto) {
        (false, _) => Junto::Planilla,
        (true, false) => Junto::Nada,
        (true, true) => Junto::Texto,
    }
}

/// Las compara por lo que hay en el disco: soltar dos veces el mismo no lo agrega dos veces.
fn el_mismo(a: &Adjunto, b: &Adjunto) -> bool {
    a.ruta == b.ruta && a.tam == b.tam
}

impl Adjunto {
    /// Un archivo del disco. El error dice por qué no se puede.
    fn de_ruta(ruta: &Path, max: Option<u64>) -> Result<Adjunto, String> {
        let nombre = ruta
            .file_name()
            .map_or("file".into(), |n| n.to_string_lossy().into_owned());
        Self::llamado(nombre, ruta, max)
    }

    fn llamado(nombre: String, ruta: &Path, max: Option<u64>) -> Result<Adjunto, String> {
        if ruta.is_dir() {
            return Err(format!(
                "'{nombre}' is a folder. Attach the files inside it."
            ));
        }
        let u =
            Upload::file(ruta).map_err(|_| format!("'{nombre}' is empty or could not be read."))?;
        if u.size == 0 {
            return Err(format!("'{nombre}' is empty or could not be read."));
        }
        if imagen_rara(&nombre) {
            return Err(format!(
                "'{nombre}' is not a supported image type. Attach GIF, HEIC, HEIF, JPEG, PNG, or WebP images."
            ));
        }
        let imagen = u.image || es_heic(&nombre) || achicable(&u);
        if imagen && u.size > MAX_ACHICABLE {
            return Err(format!(
                "'{nombre}' is too large to attach, even after compression."
            ));
        }
        match max {
            Some(0) if !imagen => {
                return Err("This server does not support file attachments.".into());
            }
            Some(max) if !imagen && u.size > max => {
                return Err(format!(
                    "'{nombre}' is too large to attach. The limit is {}.",
                    tamano(max)
                ));
            }
            _ => {}
        }
        Ok(Adjunto {
            id: t3_wire::new_id(),
            nombre,
            tam: u.size,
            imagen,
            paso: Subida::Espera,
            mini: None,
            ruta: Some(ruta.to_owned()),
            propia: false,
            antes: None,
            ficha: ficha_nueva(),
        })
    }

    /// Uno de un mensaje que quedó a medio mandar.
    pub fn del_servidor(a: Attachment) -> Adjunto {
        Adjunto {
            id: t3_wire::new_id(),
            nombre: a.name.clone(),
            tam: a.size,
            imagen: a.kind == AttachmentKind::Image,
            paso: Subida::Espera,
            mini: None,
            ruta: None,
            propia: false,
            ficha: a.placed.clone().unwrap_or_else(ficha_nueva),
            antes: Some(a),
        }
    }

    pub fn leer(g: AdjuntoGuardado) -> Adjunto {
        Adjunto {
            id: g.id,
            nombre: g.nombre,
            tam: g.tam,
            imagen: g.imagen,
            paso: Subida::Espera,
            mini: None,
            ruta: g.ruta,
            propia: g.propia,
            antes: g.subido.as_ref().and_then(Attachment::read),
            ficha: g.ficha.unwrap_or_else(ficha_nueva),
        }
    }

    pub fn guardado(&self) -> AdjuntoGuardado {
        AdjuntoGuardado {
            id: self.id.clone(),
            nombre: self.nombre.clone(),
            tam: self.tam,
            imagen: self.imagen,
            ruta: self.ruta.clone(),
            propia: self.propia,
            subido: self.en_el_servidor().map(Attachment::json),
            ficha: self.imagen.then(|| self.ficha.clone()),
        }
    }

    pub fn ruta(&self) -> Option<&Path> {
        self.ruta.as_deref()
    }

    pub fn ficha(&self) -> &str {
        &self.ficha
    }

    /// La imagen, puesta en el texto.
    pub fn nombrada(&self) -> Named {
        Named::Image {
            context: self.ficha.clone(),
            label: self.nombre.clone(),
        }
    }

    fn en_el_servidor(&self) -> Option<&Attachment> {
        match &self.paso {
            Subida::Listo(a) => Some(a),
            _ => self.antes.as_ref(),
        }
    }

    /// Volvió al compositor: lo subido pudo haberse usado o vencido.
    fn por_comprobar(&mut self) {
        if let Subida::Listo(a) = std::mem::replace(&mut self.paso, Subida::Espera) {
            self.antes = Some(a);
        }
    }

    /// Se lo había sacado, y vuelve: lo que conteste una subida cortada ya no es de este.
    pub fn de_vuelta(&mut self) {
        self.cortar();
        if !matches!(self.paso, Subida::Listo(_)) {
            (self.id, self.paso) = (t3_wire::new_id(), Subida::Espera);
        }
        self.por_comprobar();
    }

    fn cortar(&self) {
        if let Subida::Subiendo(_, c) = &self.paso {
            c.store(true, Ordering::Relaxed);
        }
    }

    pub fn borrar_copia(&self) {
        if let Some(r) = self.ruta.as_ref().filter(|_| self.propia) {
            let _ = std::fs::remove_file(r);
        }
    }
}

/// Una foto que pesa más de lo que entra. Un GIF perdería la animación: va como archivo.
fn achicable(u: &Upload) -> bool {
    u.size > MAX_IMAGE_BYTES && ["image/png", "image/jpeg", "image/webp"].contains(&&*u.mime)
}

// ---- en el hilo de trabajo ----

/// Una copia JPEG que entra en el límite, hecha con la herramienta del sistema.
fn convertir(ruta: &Path, carpeta: &Path) -> Option<PathBuf> {
    crear_carpeta(carpeta).ok()?;
    let salida = carpeta.join(format!("{}.jpg", t3_wire::new_id()));
    for lado in [None, Some("2000")] {
        let mut c = std::process::Command::new("/usr/bin/sips");
        c.args(["-s", "format", "jpeg", "-s", "formatOptions", "85"]);
        c.args(lado.iter().flat_map(|l| ["-Z", l]));
        c.arg(ruta).arg("--out").arg(&salida);
        c.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let bien = c.status().is_ok_and(|s| s.success());
        let tam = std::fs::metadata(&salida).map_or(0, |m| m.len());
        if bien && tam > 0 && tam <= MAX_IMAGE_BYTES {
            return Some(salida);
        }
    }
    let _ = std::fs::remove_file(&salida);
    None
}

/// Copias propias de lo que llevaba un pedido, para volver a mandarlo.
pub fn recuperar(
    s: &Server,
    todos: &[Attachment],
    carpeta: &Path,
) -> Result<Vec<Adjunto>, Failure> {
    let mut copias: Vec<Adjunto> = Vec::new();
    for a in todos {
        let uno = s.attachment_url(&a.id).and_then(|u| {
            bajar(&u.url, a, carpeta).ok_or_else(|| {
                Failure::NotAllowed(format!("'{}' could not be downloaded.", a.name))
            })
        });
        match uno {
            Ok(uno) => copias.push(uno),
            Err(e) => {
                copias.iter().for_each(Adjunto::borrar_copia);
                return Err(e);
            }
        }
    }
    Ok(copias)
}

/// Dónde dejar una copia propia de un archivo con ese nombre.
fn ruta_propia(nombre: &str, carpeta: &Path) -> PathBuf {
    let ext = nombre.rsplit_once('.').map_or("", |(_, e)| e);
    let sirve = ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric());
    let ext = if sirve { ext } else { "" };
    carpeta.join(format!("{}.{ext}", t3_wire::new_id()))
}

fn escribir_propia(ruta: &Path, de: &mut dyn Read) -> std::io::Result<u64> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(ruta)?;
    std::io::copy(de, &mut f)
}

/// Lo elegido en un celular no tiene ruta: se copia para poder subirlo cuando haya red.
pub fn copiar(f: &FileHandle, max: Option<u64>, carpeta: &Path) -> Result<Adjunto, String> {
    let nombre = f.name().to_owned();
    let ruta = ruta_propia(&nombre, carpeta);
    // Uno más de lo que entra alcanza para saber que no entra.
    // Sin saber cuánto acepta el servidor va entero: el servidor dirá.
    let tope = max.map_or(u64::MAX, |max| max.max(MAX_ACHICABLE) + 1);
    let hecha = crear_carpeta(carpeta)
        .and_then(|()| f.reader())
        .and_then(|r| escribir_propia(&ruta, &mut r.take(tope)));
    let a = match hecha {
        Ok(_) => Adjunto::llamado(nombre, &ruta, max),
        Err(_) => Err(format!("'{nombre}' could not be read.")),
    };
    if a.is_err() {
        let _ = std::fs::remove_file(&ruta);
    }
    a.map(|a| Adjunto { propia: true, ..a })
}

fn bajar(url: &str, a: &Attachment, carpeta: &Path) -> Option<Adjunto> {
    crear_carpeta(carpeta).ok()?;
    let ruta = ruta_propia(&a.name, carpeta);
    let traer = || {
        let agente: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .into();
        let mut r = agente.get(url).call().ok()?;
        let n = escribir_propia(&ruta, &mut r.body_mut().as_reader()).ok()?;
        // Una copia a medias no sirve.
        (n == a.size).then_some(())
    };
    if traer().is_none() {
        let _ = std::fs::remove_file(&ruta);
        return None;
    }
    Some(Adjunto {
        ruta: Some(ruta),
        propia: true,
        antes: None,
        ..Adjunto::del_servidor(a.clone())
    })
}

impl Subir {
    /// Sube uno. `avisar` recibe lo que cambia en el camino.
    pub fn hacer(self, s: &Server, avisar: &dyn Fn(Vuelta)) -> Vuelta {
        let como = self.subir(s, avisar);
        Vuelta::Subido { id: self.id, como }
    }

    fn subir(&self, s: &Server, avisar: &dyn Fn(Vuelta)) -> Result<Attachment, Failure> {
        let no = |por: String| Err(Failure::NotAllowed(por));
        if let Some(a) = &self.antes {
            match s.attachment_url(&a.id) {
                Ok(_) => return Ok(a.clone()),
                Err(Failure::Wire(e)) if self.ruta.is_none() => return Err(Failure::Wire(e)),
                Err(_) => {}
            }
        }
        let Some(ruta) = &self.ruta else {
            return no("Uploaded file expired. Remove it and attach it again.".into());
        };
        let leer = |ruta: &Path| {
            Upload::file(ruta)
                .map_err(|_| Failure::NotAllowed("Original file is no longer available".to_owned()))
        };
        let mut u = leer(ruta)?;
        if es_heic(&self.nombre) || achicable(&u) {
            let hecha = self.carpeta.as_ref().and_then(|c| convertir(ruta, c));
            let Some(hecha) = hecha else {
                return no(match es_heic(&self.nombre) {
                    true => format!("'{}' could not be read as an image.", self.nombre),
                    false => format!(
                        "'{}' is too large to attach, even after compression.",
                        self.nombre
                    ),
                });
            };
            u = leer(&hecha)?;
            let tronco = self.nombre.rsplit_once('.').map_or(&*self.nombre, |x| x.0);
            u.name = format!("{tronco}.jpg");
            avisar(Vuelta::Convertido {
                id: self.id.clone(),
                ruta: hecha,
                nombre: u.name.clone(),
                tam: u.size,
            });
        } else {
            u.name = self.nombre.clone();
        }
        let mut paso = 0;
        let mut cuenta = |va: u64, total: u64| {
            let ahora = va * 20 / total.max(1);
            if ahora != paso {
                paso = ahora;
                let va = va as f32 / total.max(1) as f32;
                avisar(Vuelta::Avance(self.id.clone(), va));
            }
            !self.cortar.load(Ordering::Relaxed)
        };
        let hecho = s.upload_file(&u, self.max, &mut cuenta)?;
        if self.cortar.load(Ordering::Relaxed) {
            // Se lo sacó justo al terminar.
            let _ = s.discard_upload(&hecho.id);
        }
        Ok(hecho)
    }
}

// ---- en el compositor ----

fn crear_carpeta(c: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(c)
}

/// La carpeta de las copias propias.
pub fn carpeta(a: &Almacen) -> PathBuf {
    a.raiz().join("attachments")
}

/// Borra las copias que ningún borrador usa.
pub fn limpiar<'a>(carpeta: &Path, usados: impl Iterator<Item = &'a Adjunto>) {
    let usados: HashSet<&Path> = usados.filter_map(|a| a.ruta.as_deref()).collect();
    for f in std::fs::read_dir(carpeta).into_iter().flatten().flatten() {
        if !usados.contains(&*f.path()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

impl Estado {
    fn todos_los_adjuntos(&mut self) -> impl Iterator<Item = &mut Adjunto> {
        let saliendo = self.envios.iter_mut().flat_map(|e| &mut e.adjuntos);
        self.adjuntos.iter_mut().chain(saliendo)
    }

    /// Un mensaje que no salió vuelve a lo escrito, con sus archivos.
    pub fn devolver_envio(&mut self, mut envio: Envio) {
        for a in &mut envio.adjuntos {
            a.por_comprobar();
        }
        self.adjuntos.splice(0..0, envio.adjuntos);
        self.devolver(&envio.texto);
        self.responde = self.responde.take().or(envio.responde);
        self.de_cero |= envio.de_cero;
    }
}

impl Compositor {
    /// Empieza lo que espera, sin pasar de unos pocos por servidor.
    pub fn subir_pendientes(&mut self) {
        for (entorno, eq) in &self.equipos {
            if !eq.en_linea() {
                continue;
            }
            let Some(config) = eq.config() else { continue };
            let max = attachments::max_file_bytes(&config);
            let suyos = self
                .hilos
                .iter_mut()
                .filter(|(k, _)| k.environment == *entorno);
            let mut todos: Vec<_> = suyos.flat_map(|(_, e)| e.todos_los_adjuntos()).collect();
            let van = todos
                .iter()
                .filter(|a| matches!(a.paso, Subida::Subiendo(..)));
            let libres = A_LA_VEZ.saturating_sub(van.count());
            let esperan = todos
                .iter_mut()
                .filter(|a| matches!(a.paso, Subida::Espera));
            for a in esperan.take(libres) {
                let cortar = Arc::new(AtomicBool::new(false));
                a.paso = Subida::Subiendo(0.0, cortar.clone());
                eq.obrero.ya(Tarea::Subir(Subir {
                    id: a.id.clone(),
                    nombre: a.nombre.clone(),
                    ruta: a.ruta.clone(),
                    antes: a.antes.take(),
                    max,
                    carpeta: self.carpeta.clone(),
                    cortar,
                }));
            }
        }
    }

    fn adjunto(&mut self, id: &str) -> Option<&mut Adjunto> {
        let todos = self.hilos.values_mut();
        todos
            .flat_map(Estado::todos_los_adjuntos)
            .find(|a| a.id == id)
    }

    /// Una miniatura si hay de dónde sacarla. Se decodifica aparte y se dibuja al estar.
    fn miniatura(imagenes: Option<&rune::ImageCache>, a: &mut Adjunto) {
        if a.imagen
            && a.mini.is_none()
            && let (Some(c), Some(r)) = (imagenes, &a.ruta)
        {
            a.mini = Some(c.file_scaled(r, LADO, 2.0));
        }
    }

    /// Los suma a lo que se está escribiendo en ese hilo. Los que no se pueden dicen por qué.
    /// Como en T3, una imagen queda además en el lugar del texto donde estaba el cursor; sin nada
    /// escrito, solo arriba.
    pub fn sumar(&mut self, key: &ThreadKey, nuevos: Vec<Result<Adjunto, String>>) {
        let e = self.hilos.entry(key.clone()).or_default();
        let antes = e.adjuntos.len();
        self.sumar_arriba(key, nuevos);
        let Some(e) = self.hilos.get_mut(key) else {
            return;
        };
        let nuevas = e.adjuntos[antes..].iter().filter(|a| a.imagen);
        let nuevas: Vec<String> = nuevas.map(|a| a.nombrada().text()).collect();
        if !nuevas.is_empty() && e.edicion.is_none() && !e.texto.text.trim().is_empty() {
            fichas::pegar_suelto(&mut e.texto, &(nuevas.join(" ") + " "));
            self.guardar();
        }
    }

    /// Sin nombrarlos en el texto.
    fn sumar_arriba(&mut self, key: &ThreadKey, nuevos: Vec<Result<Adjunto, String>>) {
        let e = self.hilos.entry(key.clone()).or_default();
        e.error = None;
        for nuevo in nuevos {
            match nuevo {
                Ok(a) if e.adjuntos.iter().any(|x| el_mismo(x, &a)) => {}
                Ok(a) if e.adjuntos.len() >= MAX_ATTACHMENTS => {
                    a.borrar_copia();
                    e.error = Some(format!(
                        "You can attach up to {MAX_ATTACHMENTS} files per message."
                    ));
                }
                Ok(a) => e.adjuntos.push(a),
                Err(por) => e.error = Some(por),
            }
        }
        self.miniaturas();
        self.subir_pendientes();
        self.guardar();
    }

    pub fn miniaturas(&mut self) {
        let imagenes = self.imagenes.as_ref();
        for a in self.hilos.values_mut().flat_map(|e| &mut e.adjuntos) {
            Self::miniatura(imagenes, a);
        }
    }

    pub fn llego_adjunto(&mut self, v: Vuelta, ahora: f64) {
        match v {
            Vuelta::Avance(id, va) => {
                if let Some(Subida::Subiendo(cuanto, _)) = self.adjunto(&id).map(|a| &mut a.paso) {
                    *cuanto = va;
                }
            }
            Vuelta::Convertido {
                id,
                ruta,
                nombre,
                tam,
            } => {
                let Some(a) = self.adjunto(&id) else {
                    let _ = std::fs::remove_file(ruta);
                    return;
                };
                a.borrar_copia();
                (a.ruta, a.propia, a.nombre, a.tam) = (Some(ruta), true, nombre, tam);
                a.mini = None;
                self.miniaturas();
                self.guardar();
            }
            Vuelta::Subido { id, como } => {
                match (self.adjunto(&id), como) {
                    (Some(a), Ok(subido)) => a.paso = Subida::Listo(subido),
                    (Some(a), Err(por)) => a.paso = Subida::Fallo(por.to_string()),
                    // Se lo sacó mientras subía.
                    (None, _) => return,
                }
                self.soltar(ahora);
                self.guardar();
            }
            _ => {}
        }
    }

    /// Manda los mensajes que ya tienen sus archivos, en el orden en que se escribieron.
    pub fn soltar(&mut self, ahora: f64) {
        let claves: Vec<ThreadKey> = self
            .hilos
            .iter()
            .filter(|(_, e)| !e.volviendo)
            .filter(|(_, e)| e.envios.iter().any(|x| x.salida.is_some()))
            .map(|(k, _)| k.clone())
            .collect();
        for key in claves {
            while self.soltar_uno(&key, ahora) {}
        }
    }

    fn soltar_uno(&mut self, key: &ThreadKey, ahora: f64) -> bool {
        let Some(e) = self.hilos.get_mut(key) else {
            return false;
        };
        let Some(i) = e.envios.iter().position(|x| x.salida.is_some()) else {
            return false;
        };
        let envio = &mut e.envios[i];
        let fallo = envio.adjuntos.iter().find_map(|a| match &a.paso {
            Subida::Fallo(por) => Some(format!("'{}' was not uploaded: {por}", a.nombre)),
            _ => None,
        });
        let listos: Option<Vec<Attachment>> = envio
            .adjuntos
            .iter()
            .map(|a| match &a.paso {
                Subida::Listo(l) => {
                    let mut l = l.clone();
                    l.placed = a.imagen.then(|| a.ficha.clone());
                    Some(l)
                }
                _ => None,
            })
            .collect();
        let por = match (fallo, listos) {
            (Some(por), _) => por,
            (None, None) => return false,
            (None, Some(listos)) => {
                let tarea = match envio.salida.take() {
                    Some(Salida::Mensaje(mut m)) => {
                        m.attachments = listos;
                        Pending::message(&key.thread, &m).map(|pending| {
                            envio.id = pending.id().to_owned();
                            Tarea::Mensaje {
                                key: key.clone(),
                                pending,
                                dudoso: false,
                            }
                        })
                    }
                    Some(Salida::Hilo(mut l)) => {
                        l.mensaje.attachments = listos;
                        Ok(Tarea::Lanzar(l))
                    }
                    None => return false,
                };
                match (tarea, self.equipos.get(&key.environment)) {
                    (Ok(t), Some(eq)) => {
                        envio.desde = ahora;
                        eq.obrero.encolar(t);
                        self.version += 1;
                        return true;
                    }
                    (Err(por), _) => por.to_string(),
                    (_, None) => "This server is not connected.".into(),
                }
            }
        };
        let envio = e.envios.remove(i);
        e.devolver_envio(envio);
        e.error = Some(por);
        self.version += 1;
        true
    }

    /// Ya va en un mensaje: las copias no hacen más falta.
    pub fn se_mandaron(envio: &mut Envio) {
        for a in envio.adjuntos.drain(..) {
            a.borrar_copia();
        }
    }

    fn descartar(&self, entorno: &str, a: &Adjunto) {
        a.cortar();
        if let (Some(s), Some(eq)) = (a.en_el_servidor(), self.equipos.get(entorno)) {
            eq.obrero.ya(Tarea::Descartar(s.id.clone()));
        }
    }

    /// Lo que llevaba un borrador que no vuelve.
    pub fn soltar_adjuntos(&self, entorno: &str, e: &Estado) {
        for a in &e.adjuntos {
            self.descartar(entorno, a);
            a.borrar_copia();
        }
    }

    /// El borrador pasa a otra PC: hay que subir todo de nuevo ahí.
    pub fn mudar_adjuntos(&self, entorno: &str, e: &mut Estado) {
        for a in &mut e.adjuntos {
            self.descartar(entorno, a);
            // Otro nombre: lo que conteste la subida anterior ya no es de este.
            (a.id, a.paso, a.antes) = (t3_wire::new_id(), Subida::Espera, None);
        }
    }
}

impl App {
    /// Si hay un mensaje a la vista que pueda llevar archivos.
    pub fn puede_adjuntar(&self) -> bool {
        let Some(key) = &self.activo else {
            return false;
        };
        !self.sin_destino()
            && self.nuevos.paleta.is_none()
            && !self.devices.abierta
            && self.pregunta().is_none()
            && self.ped.interno.is_none()
            && self.escrito().edicion.is_none()
            && !matches!(
                self.comp.traba(key),
                Some(Traba::SoloLectura | Traba::Empezando)
            )
    }

    /// El clip.
    pub fn elegir_adjuntos(&mut self, tx: &mut Tx) {
        let que = FileDialogOptions {
            title: "Attach files".into(),
            confirm_label: Some("Attach".into()),
            ..Default::default()
        };
        // Contesta cuando se cierra: puede haberse cambiado de hilo.
        let key = self.activo.clone();
        tx.pick_files(que, move |s: &mut App, elegidos, tx| {
            match elegidos {
                Ok(Some(elegidos)) if s.activo == key => s.adjuntar_elegidos(elegidos),
                Ok(_) => {}
                Err(e) => s.escrito_mut().error = Some(format!("Could not choose files: {e}")),
            }
            s.a_escribir(tx);
        });
    }

    fn adjuntar_elegidos(&mut self, elegidos: Vec<FileHandle>) {
        let rutas = elegidos.iter().map(|f| f.path().map(Path::to_owned));
        if let Some(rutas) = rutas.collect::<Option<Vec<_>>>() {
            return self.adjuntar(&rutas);
        }
        let Some(key) = self.activo.clone().filter(|_| self.puede_adjuntar()) else {
            return;
        };
        let max = self.maximo(&key);
        let obrero = self.comp.equipos.get(&key.environment).map(|e| &e.obrero);
        if let (Some(obrero), Some(carpeta)) = (obrero, self.comp.carpeta.clone()) {
            obrero.ya(Tarea::Copiar {
                key,
                elegidos,
                max,
                carpeta,
            });
        }
    }

    /// Lo más grande que acepta el servidor de ese hilo.
    fn maximo(&self, key: &ThreadKey) -> Option<u64> {
        let config = self.comp.config(&key.environment)?;
        Some(attachments::max_file_bytes(&config))
    }

    /// Agrega estos archivos a lo que se está escribiendo.
    pub fn adjuntar(&mut self, rutas: &[PathBuf]) {
        let Some(key) = self.activo.clone().filter(|_| self.puede_adjuntar()) else {
            return;
        };
        let max = self.maximo(&key);
        let nuevos = rutas.iter().map(|r| Adjunto::de_ruta(r, max)).collect();
        self.comp.sumar(&key, nuevos);
    }

    /// Pegar archivos o una imagen. `false`: es texto, y lo pega el campo.
    pub fn pegar(&mut self, que: &ClipboardContent) -> bool {
        if !que.files().is_empty() {
            if self.avisar_si_no_entra() {
                self.adjuntar(que.files());
            }
            return true;
        }
        if !named(que.text()).is_empty() {
            let texto = self.traer_fotos(que.text());
            fichas::pegar(&mut self.escrito_mut().texto, &texto);
            self.escribio();
            return true;
        }
        let Some(imagen) = que.image() else {
            return false;
        };
        let junto = al_lado_de_la_imagen(que);
        if junto != Junto::Planilla && self.avisar_si_no_entra() {
            self.adjuntar_hecho("image.png", imagen.png().to_vec());
        }
        junto == Junto::Nada
    }

    /// Pegar sin tener el cursor en ningún campo: va al mensaje, como en T3.
    pub fn pegar_suelto(&mut self, que: &ClipboardContent, tx: &mut Tx) {
        if que.is_empty() {
            // Una foto copiada en el celular tarda en llegar.
            self.escrito_mut().error = Some(
                "There was nothing to paste. If you just copied it on another device, paste again \
                 in a moment."
                    .into(),
            );
            return;
        }
        let t = &mut self.escrito_mut().texto;
        t.set_caret(t.text.len());
        if !self.pegar(que) && !que.text().is_empty() {
            self.escrito_mut().texto.insert(que.text());
            self.escribio();
        }
        tx.focus(ESCRIBIR, false);
    }

    /// Si ahora se le puede agregar un archivo al mensaje. Si no, lo dice.
    fn avisar_si_no_entra(&mut self) -> bool {
        let si = self.puede_adjuntar();
        if !si {
            self.escrito_mut().error = Some("Files can't be attached here right now.".into());
        }
        si
    }

    /// Un texto cortado de otro borrador trae consigo sus fotos. Las que ya no están quedan
    /// nombradas nomás.
    fn traer_fotos(&mut self, texto: &str) -> String {
        let puede = self.escrito().edicion.is_none();
        if let Some(key) = self.activo.clone().filter(|_| puede) {
            let aca = &self.escrito().adjuntos;
            let carpeta = self.comp.carpeta.clone();
            let copiar = |a: &Adjunto| {
                let bytes = std::fs::read(a.ruta.as_ref()?).ok()?;
                let f = FileHandle::from_bytes(&a.nombre, bytes);
                let copia = copiar(&f, None, carpeta.as_ref()?).ok()?;
                let ficha = a.ficha.clone();
                Some(Ok(Adjunto { ficha, ..copia }))
            };
            let copias = named(texto).into_iter().filter_map(|(_, que)| {
                let Named::Image { context, .. } = que else {
                    return None;
                };
                if aca.iter().any(|a| a.ficha == context) {
                    return None;
                }
                let todos = self.comp.hilos.values().flat_map(|e| &e.adjuntos);
                todos
                    .into_iter()
                    .find(|a| a.ficha == context)
                    .and_then(copiar)
            });
            let copias: Vec<_> = copias.collect();
            if !copias.is_empty() {
                self.comp.sumar_arriba(&key, copias);
            }
        }
        con_sus_fotos(texto, &self.escrito().adjuntos)
    }

    /// Agrega un archivo que no está en el disco.
    pub fn adjuntar_hecho(&mut self, nombre: &str, bytes: Vec<u8>) {
        if let Some(key) = self.activo.clone().filter(|_| self.puede_adjuntar()) {
            self.adjuntar_a(&key, vec![(nombre.to_owned(), bytes)]);
        }
    }

    /// Lo mismo, en el borrador de ese hilo aunque no se esté viendo.
    pub fn adjuntar_a(&mut self, key: &ThreadKey, hechos: Vec<(String, Vec<u8>)>) {
        let nuevos = self.hechos(key, hechos);
        self.comp.sumar(key, nuevos);
    }

    /// Un texto con fotos: cada nombre entre corchetes que sea el de una queda como esa foto.
    pub fn poner_con_fotos(&mut self, key: &ThreadKey, texto: &str, fotos: Vec<(String, Vec<u8>)>) {
        let nuevas = self.hechos(key, fotos);
        let antes = self.comp.estado(Some(key)).adjuntos.len();
        self.comp.sumar_arriba(key, nuevas);
        let e = self.comp.estado_mut(Some(key));
        let mut texto = texto.to_owned();
        for a in &e.adjuntos[antes..] {
            let tronco = a.nombre.rsplit_once('.').map_or(&*a.nombre, |x| x.0);
            let foto = Named::Image {
                context: a.ficha.clone(),
                label: tronco.to_owned(),
            };
            texto = texto.replace(&format!("[{tronco}]"), &foto.text());
        }
        let error = e.error.clone();
        match &mut e.edicion {
            _ if texto.is_empty() => {}
            Some(ed) => ed.apartado = juntar(&ed.apartado, &texto),
            None => self.poner_en(key, &texto),
        }
        self.comp.estado_mut(Some(key)).error = error;
        self.comp.guardar();
    }

    fn hechos(
        &self,
        key: &ThreadKey,
        hechos: Vec<(String, Vec<u8>)>,
    ) -> Vec<Result<Adjunto, String>> {
        let max = self.maximo(key);
        let carpeta = self.comp.carpeta.clone();
        let uno = |(nombre, bytes): (String, Vec<u8>)| match &carpeta {
            Some(c) => copiar(&FileHandle::from_bytes(&nombre, bytes), max, c),
            None => Err(format!("'{nombre}' could not be saved.")),
        };
        hechos.into_iter().map(uno).collect()
    }

    pub fn sacar_adjunto(&mut self, id: &str) {
        let Some(key) = self.activo.clone() else {
            return;
        };
        let e = self.escrito_mut();
        if let Some(i) = e.adjuntos.iter().position(|a| a.id == id) {
            let a = e.adjuntos.remove(i);
            e.error = None;
            fichas::sacar(
                &mut e.texto,
                |que| matches!(que, Named::Image { context, .. } if *context == a.ficha),
            );
            self.comp.descartar(&key.environment, &a);
            a.borrar_copia();
            self.comp.guardar();
        }
    }

    pub fn reintentar_adjunto(&mut self, id: &str) {
        let todos = &mut self.escrito_mut().adjuntos;
        if let Some(a) = todos.iter_mut().find(|a| a.id == id) {
            a.paso = Subida::Espera;
            self.comp.subir_pendientes();
        }
    }

    /// Lo escrito y sus archivos salen juntos, cuando esté todo subido.
    pub fn sale(&mut self, id: String, texto: String, salida: Salida) {
        let desde = self.reloj;
        let e = self.escrito_mut();
        e.error = None;
        e.texto.clear();
        let mut adjuntos = std::mem::take(&mut e.adjuntos);
        for a in &mut adjuntos {
            // Mandar vuelve a probar lo que no se pudo subir.
            if matches!(a.paso, Subida::Fallo(_)) {
                a.paso = Subida::Espera;
            }
        }
        let mut envio = Envio::nuevo(id, texto, adjuntos, salida, desde);
        envio.responde = e.responde.take();
        envio.de_cero = std::mem::take(&mut e.de_cero);
        e.envios.push(envio);
        self.comp.subir_pendientes();
        self.comp.soltar(desde);
        self.comp.guardar();
        self.avisos.pedir_permiso();
    }
}

/// Una foto que el mensaje no lleva queda nombrada como texto.
pub fn con_sus_fotos(texto: &str, adjuntos: &[Adjunto]) -> String {
    let (mut todo, mut desde) = (String::new(), 0);
    for (r, que) in named(texto) {
        if let Named::Image { context, label } = &que
            && !adjuntos.iter().any(|a| a.ficha == *context)
        {
            todo.push_str(&texto[desde..r.start]);
            todo.push_str(label);
            desde = r.end;
        }
    }
    todo + &texto[desde..]
}

impl Envio {
    /// Espera que se suban sus archivos.
    pub fn subiendo(&self) -> bool {
        self.salida.is_some() && self.paso == Paso::Enviando
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tamanos() {
        assert_eq!(tamano(0), "0 bytes");
        assert_eq!(tamano(1), "1 KB");
        assert_eq!(tamano(1024 * 1024 - 100), "1.0 MB");
        assert_eq!(tamano(5 * 1024 * 1024 / 2), "2.5 MB");
    }

    #[test]
    fn que_se_puede_adjuntar() {
        let raiz = std::env::temp_dir().join(format!("t4-adjuntos-{}", t3_wire::new_id()));
        std::fs::create_dir_all(&raiz).unwrap();
        let probar = |nombre: &str, que: &[u8], max| {
            let r = raiz.join(nombre);
            std::fs::write(&r, que).unwrap();
            Adjunto::de_ruta(&r, Some(max)).map(|a| a.imagen)
        };
        let png = b"\x89PNG\r\n\x1a\n0000";
        assert_eq!(probar("a.png", png, 0), Ok(true));
        assert_eq!(probar("a.txt", b"hola", 10), Ok(false));
        assert!(
            probar("a.txt", b"hola", 0)
                .unwrap_err()
                .contains("does not support")
        );
        assert!(
            probar("a.txt", b"hola", 3)
                .unwrap_err()
                .contains("too large")
        );
        assert!(probar("vacio.txt", b"", 10).unwrap_err().contains("empty"));
        assert!(
            probar("a.tiff", b"II*", 10)
                .unwrap_err()
                .contains("supported image")
        );
        assert!(
            Adjunto::de_ruta(&raiz, None)
                .unwrap_err()
                .contains("folder")
        );
        // Sin saber cuánto acepta el servidor, la copia va entera.
        let pesa = MAX_ACHICABLE as usize + 10;
        let grande = FileHandle::from_bytes("a.bin", vec![1; pesa]);
        let copia = copiar(&grande, None, &raiz).unwrap();
        assert_eq!(copia.tam, pesa as u64);
        assert!(copiar(&grande, Some(10), &raiz).is_err());
        // Lo que ningún borrador usa se borra.
        let queda = Adjunto::de_ruta(&raiz.join("a.png"), None).unwrap();
        limpiar(&raiz, [&queda].into_iter());
        assert_eq!(std::fs::read_dir(&raiz).unwrap().count(), 1);
        std::fs::remove_dir_all(raiz).unwrap();
    }
}
