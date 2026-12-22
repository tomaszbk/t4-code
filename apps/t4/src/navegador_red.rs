//! Lo que el navegador habla con el servidor. Todo corre en hilos aparte y contesta con un
//! [`Aviso`]; el hilo de la interfaz nunca espera.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use rune::Waker;
use t3_state::Link;
use t3_state::sidebar::ThreadKey;
use t3_wire::auth::Platform;
use t3_wire::preview::{
    self, Adjust, End, Event, List, LocalServer, Notice, Options, Preview, Tab, TabEvent,
};
use t3_wire::{Canceller, Error};

use crate::navegador_cuadros::Pintor;
use crate::navegador_enlace::Enlace;

/// Cada cuánto volver a probar cuando el servidor todavía no tiene listo Chromium.
const OTRA_VEZ: Duration = Duration::from_secs(4);

pub enum Aviso {
    /// Se volvió a escuchar a este servidor: las listas de antes pueden estar viejas.
    Escuchando(Arc<str>),
    Plataforma(Arc<str>, Platform),
    Evento {
        entorno: Arc<str>,
        evento: TabEvent,
        revision: u64,
        epoca: String,
    },
    Lista(ThreadKey, Result<List, String>),
    Abierta(u64, ThreadKey, Result<Box<Tab>, String>),
    Locales(Arc<str>, Vec<LocalServer>),
    Vista(u64, DeVista),
    Guardado(Result<PathBuf, String>),
    /// Los archivos que se eligieron para contestarle a la página.
    Elegidos(u64, Vec<PathBuf>),
    /// Algo que se pidió y no salió.
    Fallo(String),
}

/// Lo que cuenta la conexión con la imagen de una pestaña.
pub enum DeVista {
    Conectada(Arc<Preview>),
    Aviso(Notice),
    PrimerCuadro,
    /// Hay que cambiar la calidad, en cuanto no moleste.
    ConvieneCambiar,
    /// Se cortó. Si no es [`End::Gone`], ya está volviendo a probar.
    Cortada(End),
    /// No abre y no vale la pena seguir probando.
    Rendida(String),
}

/// Por dónde vuelven las respuestas.
#[derive(Clone)]
pub struct Salida {
    pub tx: Sender<Aviso>,
    pub avisar: Option<Waker>,
}

impl Salida {
    fn mandar(&self, a: Aviso) -> bool {
        let entro = self.tx.send(a).is_ok();
        if let Some(w) = &self.avisar {
            w();
        }
        entro
    }
}

/// Segundos desde que arrancó, para comparar momentos entre hilos.
pub fn ahora() -> f64 {
    static INICIO: OnceLock<Instant> = OnceLock::new();
    INICIO.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// El error en palabras para mostrar.
pub fn decir(e: &Error) -> String {
    match e {
        Error::Remote(v) => v["message"]
            .as_str()
            .or_else(|| v["error"]["message"].as_str())
            .unwrap_or("The server could not do this")
            .to_owned(),
        Error::Http {
            status: 401 | 403, ..
        } => "This server does not let T4 use its browser. Pair it again.".into(),
        Error::Http { status, .. } => format!("The server answered with an error ({status})"),
        _ => "The server is not reachable".into(),
    }
}

fn hilo(nombre: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(nombre.into()).spawn(f) {
        eprintln!("t4: could not start {nombre}: {e}");
    }
}

/// Escucha las pestañas de un servidor mientras dure el enlace.
pub fn vigilar(entorno: Arc<str>, link: Link, salida: Salida) {
    hilo("t4-pestanas", move || {
        let mut plataforma = false;
        while let Some(cliente) = link.client() {
            if !plataforma && let Ok(e) = t3_wire::auth::discover(link.session().base()) {
                plataforma = true;
                salida.mandar(Aviso::Plataforma(entorno.clone(), e.platform));
            }
            let eventos = preview::watch(&cliente);
            if !salida.mandar(Aviso::Escuchando(entorno.clone())) {
                return;
            }
            while let Some(Ok(item)) = eventos.next() {
                let (revision, epoca) = preview::revision(&item);
                let evento = preview::tab_event(&item);
                salida.mandar(Aviso::Evento {
                    entorno: entorno.clone(),
                    evento,
                    revision,
                    epoca,
                });
            }
            if !cliente.is_closed() {
                // Un servidor que no conoce el pedido: no insistir seguido.
                std::thread::sleep(Duration::from_secs(30));
            }
        }
    });
}

/// La búsqueda de servidores web de esa máquina. Dura mientras exista: el servidor los busca solo
/// si alguien escucha.
pub struct Locales(Arc<(AtomicBool, Mutex<Option<Canceller>>)>);

impl Locales {
    pub fn buscar(entorno: Arc<str>, link: Link, salida: Salida) -> Self {
        let estado = Arc::new((AtomicBool::new(false), Mutex::new(None)));
        let e = estado.clone();
        hilo("t4-locales", move || {
            while !e.0.load(Ordering::Acquire) {
                let Some(cliente) = link.client() else { return };
                let s = preview::watch_local_servers(&cliente);
                *e.1.lock().unwrap_or_else(PoisonError::into_inner) = Some(s.canceller());
                if e.0.load(Ordering::Acquire) {
                    return;
                }
                while let Some(Ok(item)) = s.next() {
                    let hay = preview::local_servers(&item);
                    if !salida.mandar(Aviso::Locales(entorno.clone(), hay)) {
                        return;
                    }
                }
                if !cliente.is_closed() {
                    return;
                }
            }
        });
        Self(estado)
    }
}

impl Drop for Locales {
    fn drop(&mut self) {
        self.0.0.store(true, Ordering::Release);
        let c = self.0.1.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(c) = &*c {
            c.cancel();
        }
    }
}

/// Hace un pedido suelto en su hilo.
fn pedir(
    link: &Link,
    salida: &Salida,
    f: impl FnOnce(&t3_wire::Client) -> Option<Aviso> + Send + 'static,
) {
    let (link, salida) = (link.clone(), salida.clone());
    hilo("t4-pedido", move || {
        if let Some(a) = link.client().and_then(|c| f(&c)) {
            salida.mandar(a);
        }
    });
}

pub fn listar(link: &Link, salida: &Salida, hilo: ThreadKey) {
    pedir(link, salida, move |c| {
        let r = preview::list(c, &hilo.thread).map_err(|e| decir(&e));
        Some(Aviso::Lista(hilo, r))
    });
}

/// Abre una pestaña en el servidor. Si no tiene Chromium, esto empieza a bajarlo.
pub fn abrir(link: &Link, salida: &Salida, id: u64, hilo: ThreadKey, url: String) {
    pedir(link, salida, move |c| {
        let r = preview::open(c, &hilo.thread, Some(&url));
        let r = r.map(Box::new).map_err(|e| decir(&e));
        Some(Aviso::Abierta(id, hilo, r))
    });
}

pub fn cerrar(link: &Link, salida: &Salida, tab: &Tab) {
    let (h, t) = (tab.thread_id.clone(), tab.tab_id.clone());
    // Si falla, la pestaña ya no estaba o vuelve con la próxima lista.
    pedir(link, salida, move |c| {
        let _ = preview::close(c, &h, &t);
        None
    });
}

pub fn ajustar(link: &Link, salida: &Salida, tab: &Tab, cambio: Adjust) {
    let (h, t) = (tab.thread_id.clone(), tab.tab_id.clone());
    pedir(link, salida, move |c| {
        preview::adjust(c, &h, &t, &cambio)
            .err()
            .map(|e| Aviso::Fallo(decir(&e)))
    });
}

/// El diálogo de archivos de macOS. Si se cancela no contesta nada: la página sigue esperando.
pub fn preguntar_archivos(salida: &Salida, id: u64, varios: bool) {
    let salida = salida.clone();
    hilo("t4-archivos", move || {
        let guion = format!(
            "set l to choose file{}\nif class of l is not list then set l to {{l}}\nset r to \"\"\nrepeat with f in l\nset r to r & POSIX path of f & linefeed\nend repeat\nr",
            if varios {
                " with multiple selections allowed"
            } else {
                ""
            }
        );
        let r = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", &guion])
            .output();
        match r {
            Ok(o) if o.status.success() => {
                let texto = String::from_utf8_lossy(&o.stdout);
                let rutas = texto.lines().filter(|l| !l.is_empty());
                salida.mandar(Aviso::Elegidos(id, rutas.map(PathBuf::from).collect()));
            }
            Ok(_) => {}
            Err(_) => {
                salida.mandar(Aviso::Fallo("Could not open the file picker".into()));
            }
        }
    });
}

/// Sube los archivos que pidió la página. Sin archivos, cancela el pedido.
pub fn subir(link: &Link, salida: &Salida, tab: Tab, pedido: String, rutas: Vec<PathBuf>) {
    let (link, salida) = (link.clone(), salida.clone());
    hilo("t4-subida", move || {
        let falla = match leer(&rutas) {
            Err(e) => {
                // La página queda esperando si no se le contesta.
                let _ = preview::upload(&link.session(), &tab, &pedido, &[]);
                Some(e)
            }
            Ok(a) => match preview::upload(&link.session(), &tab, &pedido, &a) {
                Ok(true) => None,
                Ok(false) if a.is_empty() => None,
                Ok(false) => Some("The page is no longer waiting for files".into()),
                Err(e) => Some(decir(&e)),
            },
        };
        if let Some(e) = falla {
            salida.mandar(Aviso::Fallo(e));
        }
    });
}

fn leer(rutas: &[PathBuf]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let (cantidad, tope) = preview::UPLOAD_LIMIT;
    if rutas.len() > cantidad {
        return Err(format!("Choose {cantidad} files at most"));
    }
    let mut total = 0;
    let mut archivos = Vec::new();
    for r in rutas {
        let nombre = r.file_name().map_or("file".into(), |n| n.to_string_lossy());
        let m = std::fs::metadata(r).map_err(|e| format!("Could not read {nombre}: {e}"))?;
        if !m.is_file() {
            return Err(format!("{nombre} is not a file"));
        }
        total += m.len();
        if total > tope {
            return Err(format!("The files are over {} MB", tope / 1_000_000));
        }
        let b = std::fs::read(r).map_err(|e| format!("Could not read {nombre}: {e}"))?;
        archivos.push((nombre.into_owned(), b));
    }
    Ok(archivos)
}

/// Baja un archivo a `carpeta`, sin pisar ninguno.
pub fn guardar(
    link: &Link,
    salida: &Salida,
    tab: Tab,
    id: String,
    nombre: String,
    carpeta: PathBuf,
) {
    let (link, salida) = (link.clone(), salida.clone());
    hilo("t4-bajada", move || {
        let r = guardar_en(&link, &tab, &id, &nombre, &carpeta);
        salida.mandar(Aviso::Guardado(r));
    });
}

fn guardar_en(
    link: &Link,
    tab: &Tab,
    id: &str,
    nombre: &str,
    carpeta: &Path,
) -> Result<PathBuf, String> {
    let error = |e: std::io::Error| format!("Could not save the file: {e}");
    std::fs::create_dir_all(carpeta).map_err(error)?;
    let parcial = carpeta.join(format!(".{}.t4-download", t3_wire::new_id()));
    let bajar = || {
        let mut f = std::fs::File::create_new(&parcial).map_err(error)?;
        preview::download(&link.session(), tab, id, &mut f).map_err(|e| decir(&e))?;
        f.flush().map_err(error)?;
        // Un enlace nuevo falla si el nombre ya existe: así nunca se pisa nada.
        for n in 0..1000 {
            let destino = carpeta.join(nombre_libre(nombre, n));
            match std::fs::hard_link(&parcial, &destino) {
                Ok(()) => return Ok(destino),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(error(e)),
            }
        }
        Err("There are too many files with this name".into())
    };
    let r = bajar();
    let _ = std::fs::remove_file(&parcial);
    r
}

/// El nombre que propuso la página, sin carpetas ni puntos adelante; con un número si está ocupado.
fn nombre_libre(nombre: &str, n: u32) -> String {
    let limpio: String = nombre
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let limpio = limpio.trim().trim_start_matches('.');
    let limpio = if limpio.is_empty() {
        "download"
    } else {
        limpio
    };
    if n == 0 {
        return limpio.to_owned();
    }
    match limpio.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() => format!("{a} ({n}).{b}"),
        _ => format!("{limpio} ({n})"),
    }
}

struct Pedido {
    cerrar: bool,
    /// La próxima vuelta la pidió esta app: conectar ya, sin contarla como un corte.
    adrede: bool,
    opciones: Options,
}

/// La conexión con la imagen de una pestaña. Se rehace sola, y se cierra al soltarla.
pub struct Conexion(Arc<(Mutex<Pedido>, Condvar)>);

impl Drop for Conexion {
    fn drop(&mut self) {
        self.pedido().cerrar = true;
        self.0.1.notify_all();
    }
}

impl Conexion {
    fn pedido(&self) -> MutexGuard<'_, Pedido> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Volver a conectar con otra calidad. El que llama tiene que soltar su [`Preview`].
    pub fn rehacer(&self, calidad: Option<u8>, tope: (u32, u32)) {
        let mut p = self.pedido();
        p.adrede = true;
        p.opciones.quality = calidad;
        (p.opciones.max_width, p.opciones.max_height) = tope;
        drop(p);
        self.0.1.notify_all();
    }

    pub fn abrir(
        id: u64,
        link: Link,
        tab: Tab,
        opciones: Options,
        pintor: Pintor,
        enlace: Arc<Mutex<Enlace>>,
        salida: Salida,
    ) -> Self {
        let pedido = Arc::new((
            Mutex::new(Pedido {
                cerrar: false,
                adrede: false,
                opciones,
            }),
            Condvar::new(),
        ));
        let p = pedido.clone();
        hilo("t4-vista", move || {
            mantener(id, &link, &tab, &p, &pintor, &enlace, &salida);
        });
        Self(pedido)
    }
}

fn mantener(
    id: u64,
    link: &Link,
    tab: &Tab,
    pedido: &(Mutex<Pedido>, Condvar),
    pintor: &Pintor,
    enlace: &Arc<Mutex<Enlace>>,
    salida: &Salida,
) {
    let mirar = || pedido.0.lock().unwrap_or_else(PoisonError::into_inner);
    let decir_vista = |v: DeVista| salida.mandar(Aviso::Vista(id, v));
    let (mut cortes, mut rechazos) = (0u32, 0);
    loop {
        let opciones = {
            let mut p = mirar();
            if p.cerrar {
                return;
            }
            p.adrede = false;
            p.opciones.clone()
        };
        let (termino, fin) = channel();
        let (pintor_, salida_, enlace_) = (pintor.clone(), salida.clone(), enlace.clone());
        let (mut entrada, mut hubo) = ((0, Duration::ZERO), false);
        let abierta = Preview::connect(&link.session(), tab, &opciones, move |e| match e {
            Event::Transfer { bytes, elapsed } => entrada = (bytes, elapsed),
            Event::Frame(jpeg) => {
                let conviene = {
                    let mut e = enlace_.lock().unwrap_or_else(PoisonError::into_inner);
                    e.anotar(entrada.0, entrada.1, jpeg.len());
                    e.conviene(ahora()).is_some()
                };
                pintor_.poner(jpeg);
                if !std::mem::replace(&mut hubo, true) {
                    salida_.mandar(Aviso::Vista(id, DeVista::PrimerCuadro));
                }
                // Con cada cuadro, y no una vez: al decidir puede que ya no haga falta, y más tarde sí.
                if conviene {
                    salida_.mandar(Aviso::Vista(id, DeVista::ConvieneCambiar));
                }
            }
            Event::Notice(n) => {
                salida_.mandar(Aviso::Vista(id, DeVista::Aviso(n)));
            }
            Event::End(e) => drop(termino.send(e)),
        });
        let desde = Instant::now();
        let espera = match abierta {
            Ok(p) => {
                rechazos = 0;
                if mirar().cerrar || !decir_vista(DeVista::Conectada(Arc::new(p))) {
                    return;
                }
                let como = fin.recv().unwrap_or(End::Disconnected);
                {
                    let p = mirar();
                    if p.cerrar {
                        return;
                    }
                    if p.adrede {
                        continue;
                    }
                }
                let no_esta_listo = como == End::Unavailable;
                let murio = como == End::Gone;
                decir_vista(DeVista::Cortada(como));
                if murio {
                    return;
                }
                if desde.elapsed() > Duration::from_secs(5) {
                    cortes = 0;
                }
                if no_esta_listo {
                    OTRA_VEZ
                } else {
                    demora(&mut cortes)
                }
            }
            Err(e) => {
                if matches!(
                    e,
                    Error::Http {
                        status: 401 | 403,
                        ..
                    }
                ) {
                    rechazos += 1;
                    if rechazos >= 3 {
                        decir_vista(DeVista::Rendida(decir(&e)));
                        return;
                    }
                }
                decir_vista(DeVista::Cortada(End::Disconnected));
                demora(&mut cortes)
            }
        };
        let p = mirar();
        drop(
            pedido
                .1
                .wait_timeout_while(p, espera, |p| !p.cerrar && !p.adrede),
        );
    }
}

/// Como el cliente web: 500 ms y el doble cada vez, hasta 10 segundos.
fn demora(cortes: &mut u32) -> Duration {
    let d = Duration::from_millis(500 << (*cortes).min(5)).min(Duration::from_secs(10));
    *cortes += 1;
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_de_archivo() {
        assert_eq!(nombre_libre("informe.pdf", 0), "informe.pdf");
        assert_eq!(nombre_libre("informe.pdf", 2), "informe (2).pdf");
        assert_eq!(nombre_libre("sin punto", 1), "sin punto (1)");
        assert_eq!(nombre_libre("../../.zshrc", 0), "_.._.zshrc");
        assert_eq!(nombre_libre(".zshrc", 0), "zshrc");
        assert_eq!(nombre_libre("a/b\\c:d\n.txt", 0), "a_b_c_d_.txt");
        assert_eq!(nombre_libre("...", 0), "download");
    }

    #[test]
    fn la_espera_crece_hasta_diez_segundos() {
        let mut n = 0;
        let v: Vec<u64> = (0..7).map(|_| demora(&mut n).as_millis() as u64).collect();
        assert_eq!(v, [500, 1000, 2000, 4000, 8000, 10_000, 10_000]);
    }
}
