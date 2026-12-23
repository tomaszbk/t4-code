//! Un hilo abierto. Todo lo que tarda (leer la copia, la red, interpretar, armar el transcript)
//! pasa en hilos de trabajo; la interfaz solo recoge lo ya hecho de un buzón, sin esperar nunca.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use opencode_kit::model::{Attachment, set_user_files};
use rune::Waker;
use serde_json::{Value, json};
use t3_state::projection::VisibleItem;
use t3_state::sidebar::ThreadKey;
use t3_state::{Link, LinkState, Live, Options, Phase, Projection, Thread};
use t3_transcript::{Adjunto, Hilo, NADA};

use t3_state::cache::{load_thread, save_thread};

/// Lo último que se sabe de un hilo.
struct Novedad {
    proyeccion: Option<Projection>,
    /// El transcript ya armado, si hubo que empezarlo de cero.
    hilo: Option<Hilo>,
    fase: Phase,
    error: Option<String>,
    hay_vieja: bool,
}

enum Tarea {
    Vieja,
    Item(String),
    /// Y cuántas veces ya falló.
    Imagen(Adjunto, u8),
}

enum Respuesta {
    Vieja(bool),
    Item(String, bool),
    Imagen(Adjunto, Arc<[u8]>),
    SinImagen(Adjunto, u8),
}

#[derive(Default)]
struct Dentro {
    novedad: Option<Novedad>,
    respuestas: Vec<Respuesta>,
    /// Ítems pedidos enteros: el servidor los manda recortados. Con su `updatedAt`.
    enteros: HashMap<String, Arc<Value>>,
    vivo: Option<Arc<Live>>,
    cerrado: bool,
}

struct Buzon {
    dentro: Mutex<Dentro>,
    avisar: Waker,
    /// Despierta al que sigue el hilo.
    seguir: SyncSender<()>,
}

impl Buzon {
    fn tomar(&self) -> MutexGuard<'_, Dentro> {
        self.dentro.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Abierto {
    pub key: ThreadKey,
    pub hilo: Option<Hilo>,
    pub proyeccion: Option<Projection>,
    pub fase: Phase,
    pub error: Option<String>,
    pub hay_vieja: bool,
    pub cargando_vieja: bool,
    pub carpeta: String,
    /// Desde que se abrió: cuándo hubo algo para mostrar.
    pub primero: Option<Duration>,
    abierto: Instant,
    buzon: Arc<Buzon>,
    tareas: Sender<Tarea>,
    /// Lo ya pedido. `RefCell` porque se pide mientras se dibuja.
    pedidos: RefCell<HashSet<String>>,
    fallidos: HashSet<String>,
    /// Sube con cada respuesta, para que las filas que esperaban se dibujen de nuevo.
    respuestas: u64,
    abiertas: u64,
    /// Desde qué ítem no se muestra: se pidió volver ahí y el servidor todavía no terminó.
    tapa: Option<String>,
    tapados: Vec<VisibleItem>,
}

impl Drop for Abierto {
    fn drop(&mut self) {
        self.buzon.tomar().cerrado = true;
        let _ = self.buzon.seguir.try_send(());
    }
}

impl Abierto {
    /// Empieza a seguir un hilo. No espera nada: lo primero llega por el buzón.
    pub fn nuevo(
        key: ThreadKey,
        link: Link,
        copias: PathBuf,
        avisar: Waker,
    ) -> std::io::Result<Self> {
        let (seguir, aviso) = sync_channel(1);
        let buzon = Arc::new(Buzon {
            dentro: Mutex::default(),
            avisar,
            seguir,
        });
        let (tareas, cola) = channel();
        let cola = Arc::new(Mutex::new(cola));
        // Dos, para que una imagen pesada no demore el detalle de una fila.
        for _ in 0..2 {
            let (link, buzon, cola, hilo) = (
                link.clone(),
                buzon.clone(),
                cola.clone(),
                key.thread.clone(),
            );
            std::thread::Builder::new()
                .name("t4-pedidos".into())
                .spawn(move || atender(&link, &hilo, &buzon, &cola))?;
        }
        let (b, k) = (buzon.clone(), key.clone());
        std::thread::Builder::new()
            .name("t4-hilo".into())
            .spawn(move || seguir_hilo(link, &k, &copias, &b, &aviso))?;
        let mut abierto = Self::vacio(key);
        abierto.buzon = buzon;
        abierto.tareas = tareas;
        Ok(abierto)
    }

    /// Un hilo sin red: para pruebas y mediciones, y para mostrar un error al abrir.
    pub fn quieto(key: ThreadKey, p: Projection) -> Self {
        let mut a = Self::vacio(key);
        a.recibir(Novedad {
            hilo: Some(Hilo::nuevo(&p)),
            proyeccion: Some(p),
            fase: Phase::Live,
            error: None,
            hay_vieja: false,
        });
        a
    }

    pub fn vacio(key: ThreadKey) -> Self {
        let avisar: Waker = Arc::new(|| {});
        Self {
            key,
            hilo: None,
            proyeccion: None,
            fase: Phase::Offline,
            error: None,
            hay_vieja: false,
            cargando_vieja: false,
            carpeta: String::new(),
            primero: None,
            abierto: Instant::now(),
            buzon: Arc::new(Buzon {
                dentro: Mutex::default(),
                avisar,
                seguir: sync_channel(1).0,
            }),
            tareas: channel().0,
            pedidos: RefCell::default(),
            fallidos: HashSet::new(),
            respuestas: 0,
            abiertas: 0,
            tapa: None,
            tapados: Vec::new(),
        }
    }

    pub fn trabajando(&self) -> bool {
        self.hilo.as_ref().is_some_and(Hilo::trabajando)
    }

    /// Recoge lo que haya. Dice si cambió algo de lo que se ve.
    pub fn poner_al_dia(&mut self) -> bool {
        let (novedad, respuestas) = {
            let Ok(mut d) = self.buzon.dentro.try_lock() else {
                // Alguien está dejando algo justo ahora: al terminar avisa.
                return false;
            };
            (d.novedad.take(), std::mem::take(&mut d.respuestas))
        };
        let mut cambio = !respuestas.is_empty();
        for r in respuestas {
            self.respuestas += 1;
            match r {
                Respuesta::Vieja(mas) => self.cargando_vieja &= mas,
                // Lo que falló no se pide de nuevo solo: hay que reabrir el hilo.
                Respuesta::Item(id, false) => _ = self.fallidos.insert(id),
                Respuesta::Item(id, true) => _ = self.pedidos.get_mut().remove(&id),
                Respuesta::Imagen(a, bytes) => self.poner_imagen(&a, bytes),
                Respuesta::SinImagen(a, fallas) => self.reintentar_imagen(a, fallas),
            }
        }
        if let Some(n) = novedad {
            cambio |= self.recibir(n);
        }
        cambio
    }

    fn recibir(&mut self, n: Novedad) -> bool {
        let antes = (
            self.fase,
            self.error.take(),
            self.hay_vieja,
            self.trabajando(),
        );
        self.fase = n.fase;
        self.error = n.error;
        self.hay_vieja = n.hay_vieja;
        let mut cambio = false;
        if let Some(mut nuevo) = n.hilo {
            if let Some(viejo) = &self.hilo {
                nuevo.reemplaza_a(viejo);
            }
            self.hilo = Some(nuevo);
            self.cargando_vieja = false;
            self.primero.get_or_insert_with(|| self.abierto.elapsed());
            cambio = true;
        }
        if let (Some(h), Some(mut p)) = (&mut self.hilo, n.proyeccion) {
            self.tapados = cortar(&mut p, self.tapa.as_deref());
            cambio |= h.sync(&p) != NADA;
            for a in h.adjuntos_nuevos() {
                if a.mime.starts_with("image/") {
                    let _ = self.tareas.send(Tarea::Imagen(a, 0));
                }
            }
            // Donde trabaja el agente; si no se sabe, la carpeta propia del hilo.
            self.carpeta = p
                .provider_sessions
                .last()
                .and_then(|s| s["cwd"].as_str())
                .or(p.thread["worktreePath"].as_str())
                .unwrap_or_default()
                .to_owned();
            self.proyeccion = Some(p);
            // Que se vuelvan a revisar las filas abiertas.
            self.abiertas = 0;
        }
        cambio
            || antes
                != (
                    self.fase,
                    self.error.clone(),
                    self.hay_vieja,
                    self.trabajando(),
                )
    }

    fn pedir_una_vez(&self, clave: &str, tarea: impl FnOnce() -> Tarea) {
        if self.pedidos.borrow_mut().insert(clave.to_owned()) {
            let _ = self.tareas.send(tarea());
        }
    }

    /// Pide un ítem entero, una sola vez.
    pub fn pedir_item(&self, id: &str) {
        self.pedir_una_vez(id, || Tarea::Item(id.to_owned()));
    }

    /// Si se está esperando un ítem. `None` si no se pidió o ya llegó; `Some(false)` si falló.
    pub fn pidiendo(&self, id: &str) -> Option<bool> {
        self.pedidos
            .borrow()
            .contains(id)
            .then(|| !self.fallidos.contains(id))
    }

    /// Cambia cuando empieza o termina un pedido.
    pub fn version_pedidos(&self) -> u64 {
        self.respuestas + self.pedidos.borrow().len() as u64
    }

    /// Los comandos y herramientas llegan sin su salida: se pide la de las filas abiertas.
    pub fn pedir_abiertas(&mut self, version: u64, abierta: impl Fn(&str) -> bool) {
        if std::mem::replace(&mut self.abiertas, version) == version {
            return;
        }
        for v in self.proyeccion.iter().flat_map(|p| &p.visible_turn_items) {
            if v.item["outputOmitted"] == true
                && let Some(id) = v.item["id"].as_str()
                && abierta(id)
            {
                self.pedir_item(id);
            }
        }
    }

    /// Saca de la vista lo que hay desde ese ítem, o lo devuelve con `None`. Dice si cambió algo.
    pub fn tapar(&mut self, desde: Option<&str>) -> bool {
        if self.tapa.as_deref() == desde {
            return false;
        }
        self.tapa = desde.map(str::to_owned);
        let (Some(h), Some(p)) = (&mut self.hilo, &mut self.proyeccion) else {
            return false;
        };
        p.visible_turn_items.append(&mut self.tapados);
        self.tapados = cortar(p, desde);
        h.sync(p) != NADA
    }

    pub fn cargar_vieja(&mut self) -> bool {
        if !self.hay_vieja || self.cargando_vieja {
            return false;
        }
        self.cargando_vieja = true;
        let _ = self.tareas.send(Tarea::Vieja);
        true
    }

    /// Se cortó la red o el servidor todavía no la tenía: se vuelve a pedir, cada vez más espaciado.
    fn reintentar_imagen(&self, a: Adjunto, fallas: u8) {
        if fallas >= 5 {
            return;
        }
        let tareas = self.tareas.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1 << fallas));
            let _ = tareas.send(Tarea::Imagen(a, fallas + 1));
        });
    }

    fn poner_imagen(&mut self, a: &Adjunto, bytes: Arc<[u8]>) {
        let mut archivos = opencode_kit::model::user_files(&a.mensaje).to_vec();
        if let Some(f) = archivos.get_mut(a.lugar) {
            f.bytes = bytes;
        } else {
            archivos.push(Attachment {
                mime: a.mime.clone(),
                name: a.nombre.clone(),
                bytes,
                ..Attachment::default()
            });
        }
        set_user_files(&a.mensaje, archivos);
        if let Some(h) = &mut self.hilo {
            h.tocar(&a.mensaje);
        }
    }
}

/// Sigue un hilo hasta que se cierra: la copia primero, después el servidor.
fn seguir_hilo(
    link: Link,
    key: &ThreadKey,
    copias: &std::path::Path,
    buzon: &Buzon,
    aviso: &Receiver<()>,
) {
    let id = key.thread.to_string();
    let hilo = match load_thread(copias, key) {
        Some(copia) => Thread::from_saved(id, Options::default(), copia),
        None => Thread::new(id, Options::default()),
    };
    let mut primero = None;
    publicar(&hilo, buzon, &mut primero);
    let seguir = buzon.seguir.clone();
    let vivo = match Live::open(link, hilo, move || {
        // Si ya hay un aviso esperando, alcanza con ese.
        let _ = seguir.try_send(());
    }) {
        Ok(v) => Arc::new(v),
        Err(e) => {
            if let Some(n) = &mut buzon.tomar().novedad {
                n.error = Some(e.to_string());
            }
            return (buzon.avisar)();
        }
    };
    buzon.tomar().vivo = Some(vivo.clone());
    let mut guardado = (vivo.read(Thread::sequence), Instant::now());
    let mut ultimo = Instant::now();
    let guardar = || {
        if let Err(e) = vivo.read(|t| save_thread(copias, key, t)) {
            eprintln!("t4: could not save a copy of the thread: {e}");
        }
    };
    loop {
        let llego = aviso.recv_timeout(Duration::from_secs(1));
        if buzon.tomar().cerrado || llego == Err(RecvTimeoutError::Disconnected) {
            // Corta el ciclo entre el buzón y la conexión.
            buzon.tomar().vivo = None;
            if vivo.read(Thread::sequence) != guardado.0 {
                guardar();
            }
            return;
        }
        if llego.is_ok() {
            ultimo = Instant::now();
            vivo.read(|t| publicar(t, buzon, &mut primero));
        }
        let (secuencia, al_dia) = vivo.read(|t| (t.sequence(), t.phase() == Phase::Live));
        // La copia lleva todo el hilo: mientras llega texto se guarda cada tanto, y al parar, enseguida.
        let toca = ultimo.elapsed() >= Duration::from_secs(5)
            || guardado.1.elapsed() >= Duration::from_secs(60);
        if al_dia && secuencia != guardado.0 && toca {
            guardar();
            guardado = (secuencia, Instant::now());
        }
    }
}

fn cortar(p: &mut Projection, desde: Option<&str>) -> Vec<VisibleItem> {
    let items = &mut p.visible_turn_items;
    let i = desde.and_then(|id| items.iter().position(|v| v.item["id"] == id));
    i.map_or_else(Vec::new, |i| items.split_off(i))
}

fn publicar(t: &Thread, buzon: &Buzon, primero: &mut Option<Arc<str>>) {
    let mut proyeccion = t.projection().cloned();
    if let Some(p) = &mut proyeccion {
        let d = buzon.tomar();
        for v in p
            .visible_turn_items
            .iter_mut()
            .filter(|v| v.item["outputOmitted"] == true)
        {
            if let Some(entero) = v.item["id"].as_str().and_then(|id| d.enteros.get(id))
                && entero["updatedAt"] == v.item["updatedAt"]
            {
                v.item = entero.clone();
            }
        }
    }
    // Un principio distinto es historia vieja o un hilo nuevo: se arma acá, y no en la interfaz.
    let hilo = proyeccion.as_ref().and_then(|p| {
        let id = p
            .visible_turn_items
            .first()
            .and_then(|v| v.item["id"].as_str())
            .unwrap_or_default();
        (primero.as_deref() != Some(id)).then(|| {
            *primero = Some(id.into());
            Hilo::nuevo(p)
        })
    });
    let mut d = buzon.tomar();
    let sin_tomar = d.novedad.take().and_then(|n| n.hilo);
    d.novedad = Some(Novedad {
        proyeccion,
        hilo: hilo.or(sin_tomar),
        fase: t.phase(),
        error: t.error().map(str::to_owned),
        hay_vieja: t.older().is_some(),
    });
    drop(d);
    (buzon.avisar)();
}

/// Espera una conexión mientras el hilo siga abierto: sin eso, cada hilo cerrado con la PC apagada
/// dejaba a quien pide esperando para siempre.
fn conexion(link: &Link, buzon: &Buzon) -> Option<t3_wire::Client> {
    while !buzon.tomar().cerrado && !matches!(link.state(), LinkState::Closed) {
        if let Some(c) = link.client_within(Duration::from_secs(1)) {
            return Some(c);
        }
    }
    None
}

/// Atiende de a uno los pedidos de un hilo.
fn atender(link: &Link, hilo: &str, buzon: &Buzon, cola: &Mutex<Receiver<Tarea>>) {
    loop {
        let tarea = cola.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(tarea) = tarea else { return };
        if buzon.tomar().cerrado {
            return;
        }
        let pedir = |metodo: &str, cuerpo: &Value| -> Option<Value> {
            let r = conexion(link, buzon)?.call(metodo, cuerpo).ok()?;
            serde_json::from_str(r.get()).ok()
        };
        let respuesta = match tarea {
            Tarea::Vieja => {
                let vivo = buzon.tomar().vivo.clone();
                Respuesta::Vieja(vivo.is_some_and(|v| v.load_older().unwrap_or(false)))
            }
            Tarea::Item(id) => {
                let r = pedir(
                    "orchestration.getTurnItem",
                    &json!({"threadId": hilo, "itemId": id}),
                );
                let hay = r.as_ref().is_some_and(|r| r["item"].is_object());
                if let Some(mut r) = r.filter(|_| hay) {
                    let mut item = r["item"].take();
                    // Aunque el servidor no lo tenga entero, no se vuelve a pedir.
                    item["outputOmitted"] = false.into();
                    buzon.tomar().enteros.insert(id.clone(), Arc::new(item));
                    let _ = buzon.seguir.try_send(());
                }
                Respuesta::Item(id, hay)
            }
            Tarea::Imagen(a, fallas) => {
                let mut recurso = json!({
                    "_tag": "attachment",
                    "attachmentId": a.id,
                    "disposition": "inline",
                });
                if !a.nombre.trim().is_empty() {
                    recurso["fileName"] = a.nombre.clone().into();
                }
                if !a.mime.trim().is_empty() {
                    recurso["mimeType"] = a.mime.clone().into();
                }
                let r = pedir("assets.createUrl", &json!({ "resource": recurso }));
                let bytes = r.and_then(|r| bajar(&link.session(), r["relativeUrl"].as_str()?));
                match bytes {
                    Some(b) => Respuesta::Imagen(a, b),
                    None => Respuesta::SinImagen(a, fallas),
                }
            }
        };
        buzon.tomar().respuestas.push(respuesta);
        (buzon.avisar)();
    }
}

/// Baja un adjunto con su dirección firmada, que ya da permiso por sí sola.
pub(crate) fn bajar(sesion: &t3_wire::Session, camino: &str) -> Option<Arc<[u8]>> {
    const TOPE: u64 = 32 * 1024 * 1024;
    // Solo del mismo servidor.
    let camino = camino.strip_prefix('/').filter(|c| !c.starts_with('/'))?;
    let agente: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    let r = agente
        .get(format!("{}/{camino}", sesion.base()))
        .call()
        .ok()?;
    let mut bytes = Vec::new();
    r.into_body()
        .into_reader()
        .take(TOPE)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes.into())
}
