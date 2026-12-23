//! Correr un comando de una respuesta sin salir de ella: lo que escribe se ve debajo del bloque, y
//! en los detalles del hilo se lo puede frenar.
//!
//! En la PC del hilo corre en una terminal del servidor, así sigue aunque se cierre la app y se la
//! ve desde las otras. En esta PC, si es otra, corre como un programa de la app.
//!
//! El Markdown se dibuja sin el estado de la app: lo que necesita se le deja en [`MOSTRADO`].

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rune::Tx;
use t3_actions::Server;
use t3_actions::terminal::{Input, Known, Output, Terminal};
use t3_state::sidebar::ThreadKey;
use terminal::types::CellFlags;
use terminal::{Rgb, TerminalTheme, VtCore};

use crate::app::App;
use crate::correr_aca::Aca;

/// Los renglones que se guardan de lo que escribe.
const RENGLONES: u16 = 400;
/// El alto que se le dice al programa.
const ALTO: u16 = 24;
/// Los comandos terminados que se siguen mostrando.
const GUARDADOS: usize = 40;
/// Cómo empiezan los ids de sus terminales en el servidor.
const PREFIJO: &str = "t4-run-";
/// Lo que escribe `clear`: hasta ahí, es lo que dice la terminal al abrirse.
const LIMPIA: &str = "\x1b[2J";
/// Cuánto se espera ese `clear` antes de mostrar lo que haya.
const ESPERA: Duration = Duration::from_secs(5);
/// Desde acá la historia pudo perder el principio.
const LARGA: usize = 400 * 1024;
/// Cuánto se insiste en frenar uno de una PC que no contesta.
const INSISTE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Estado {
    Corriendo,
    /// Con qué código, si se sabe.
    Termino(Option<i32>),
    Frenado,
    Falla(String),
}

/// Lo que llega de un comando.
pub enum Llega {
    /// Todo lo que escribió, desde cero.
    Historia(String),
    Texto(Vec<u8>),
    /// Alguien limpió la terminal: lo que sigue va desde cero.
    Limpia(String),
    Termino(Option<i32>),
    Cerrada,
    Falla(String),
}

/// Quién lo corre. Soltarlo deja de mirarlo; el de acá, además, termina.
enum Mango {
    Servidor {
        id: String,
        teclas: Sender<Input>,
        _mira: Terminal,
    },
    Aca(#[expect(dead_code, reason = "soltarlo lo termina")] Aca),
    Nadie,
}

/// Un renglón de lo que escribió, y de qué color va cada parte que no lleva el del texto.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Renglones {
    pub texto: String,
    pub colores: Vec<(std::ops::Range<usize>, Rgb)>,
}

pub struct Corrida {
    /// Distingue a una de la que corrió antes en el mismo bloque.
    turno: u64,
    pub hilo: ThreadKey,
    pub comando: String,
    pub estado: Estado,
    /// En qué PC, si no es la del hilo.
    pub donde: Option<String>,
    desde: Instant,
    pub tardo: Option<Duration>,
    pantalla: Option<VtCore>,
    /// Lo que llegó antes del `clear`.
    previo: Option<String>,
    mandado: bool,
    mango: Mango,
}

impl Corrida {
    pub fn corre(&self) -> bool {
        self.estado == Estado::Corriendo
    }

    /// Si va en una terminal del servidor, su id.
    fn id(&self) -> Option<&str> {
        match &self.mango {
            Mango::Servidor { id, .. } => Some(id),
            _ => None,
        }
    }

    fn acabar(&mut self, estado: Estado) {
        if self.corre() {
            self.tardo = Some(self.desde.elapsed());
            self.estado = estado;
        }
    }

    fn escribir(&mut self, que: &[u8]) {
        if let Some(p) = &mut self.pantalla {
            p.feed(que);
            // Nadie le contesta a lo que pregunte.
            p.take_pty_writes();
            p.take_events();
        }
    }

    /// Lo de antes del `clear` no es del comando.
    fn recibir(&mut self, que: &[u8]) {
        let Some(previo) = &mut self.previo else {
            return self.escribir(que);
        };
        previo.push_str(&String::from_utf8_lossy(que));
        if let Some(n) = previo.find(LIMPIA) {
            let queda = previo.split_off(n);
            self.previo = None;
            self.escribir(queda.as_bytes());
        }
    }

    /// Si no hubo `clear`, se muestra todo.
    fn destapar(&mut self) -> bool {
        let Some(previo) = self.previo.take() else {
            return false;
        };
        self.escribir(previo.as_bytes());
        true
    }

    fn renglones(&mut self) -> Renglones {
        let termino = !self.corre() && self.donde.is_none();
        let Some(p) = &mut self.pantalla else {
            return Renglones::default();
        };
        let foto = p.snapshot();
        let mut r = Renglones::default();
        for fila in &foto.screen_rows {
            for c in &fila.cells {
                if c.flags.contains(CellFlags::WIDE_SPACER_TAIL) {
                    continue;
                }
                let desde = r.texto.len();
                fila.push_cell_text(c, &mut r.texto);
                let hasta = r.texto.len();
                if c.fg == foto.fg || r.texto[desde..].trim().is_empty() {
                    continue;
                }
                match r.colores.last_mut() {
                    Some((suyo, color)) if suyo.end == desde && *color == c.fg => suyo.end = hasta,
                    _ => r.colores.push((desde..hasta, c.fg)),
                }
            }
            // Uno que sigue abajo es el mismo renglón, partido.
            if !fila.wrapped {
                r.texto.truncate(r.texto.trim_end_matches(' ').len());
                r.texto.push('\n');
            }
        }
        r.texto.truncate(r.texto.trim_end().len());
        // Bash dice que se va.
        if termino {
            for va in ["exit", "logout"] {
                let sin = r.texto.strip_suffix(va);
                if let Some(sin) = sin.filter(|s| s.is_empty() || s.ends_with('\n')) {
                    let largo = sin.trim_end().len();
                    r.texto.truncate(largo);
                    break;
                }
            }
        }
        let largo = r.texto.len();
        r.colores.retain(|(d, _)| d.end <= largo);
        r
    }
}

/// Lo que se ve de una.
pub struct Dibujo {
    pub estado: Estado,
    pub donde: Option<String>,
    pub tardo: Option<Duration>,
    pub renglones: Renglones,
    pub en_el_servidor: bool,
}

/// Lo que el Markdown necesita saber.
#[derive(Default)]
pub struct Mostrado {
    pub version: u64,
    /// Se puede correr en la PC del hilo, que se llama así.
    pub alla: Option<String>,
    /// Se puede correr en esta PC, que es otra.
    pub aca: bool,
    pub corridas: HashMap<u64, Rc<Dibujo>>,
    /// Qué corre en los bloques de las que empezaron en otro lado.
    pub comandos: HashMap<u64, String>,
}

thread_local! {
    static MOSTRADO: RefCell<Mostrado> = RefCell::default();
}

/// El dibujo de un bloque dice qué comando tiene.
pub fn anotar_comando(bloque: u64, comando: &str) {
    MOSTRADO.with_borrow_mut(|m| {
        if m.corridas.contains_key(&bloque) && !m.comandos.contains_key(&bloque) {
            m.comandos.insert(bloque, comando.to_owned());
        }
    });
}

pub fn mostrado<R>(f: impl FnOnce(&Mostrado) -> R) -> R {
    MOSTRADO.with_borrow(f)
}

/// De qué bloque, de cuál de sus turnos, y qué.
type Aviso = (u64, u64, Llega);
type Avisos = (Sender<Aviso>, Receiver<Aviso>);

#[derive(Default)]
pub struct Correr {
    /// Por bloque.
    corridas: HashMap<u64, Corrida>,
    turno: u64,
    /// Las que ya se cerraron: el servidor las nombra un rato más.
    cerradas: Arc<Mutex<HashSet<String>>>,
    avisos: Option<Avisos>,
    oscuro: bool,
    #[cfg(test)]
    pub en_otra_pc: bool,
}

impl Correr {
    fn avisos(&mut self) -> &mut Avisos {
        self.avisos.get_or_insert_with(channel)
    }

    fn cerradas(&self) -> MutexGuard<'_, HashSet<String>> {
        self.cerradas.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Las que corren en un hilo, las primeras primero.
    pub fn corriendo<'a>(
        &'a self,
        hilo: &'a ThreadKey,
    ) -> impl Iterator<Item = (u64, &'a Corrida)> {
        let suyas = self.corridas.iter();
        let mut suyas: Vec<_> = suyas
            .filter(|(_, c)| c.corre() && c.hilo == *hilo)
            .map(|(b, c)| (*b, c))
            .collect();
        suyas.sort_by_key(|(_, c)| c.turno);
        suyas.into_iter()
    }

    /// Las de esta PC terminan con la app.
    pub fn soltar_lo_de_aca(&mut self) {
        self.corridas
            .retain(|_, c| !matches!(c.mango, Mango::Aca(_)));
    }

    #[cfg(test)]
    pub fn llega(&mut self, bloque: u64, que: Llega) {
        let turno = self.corridas[&bloque].turno;
        let _ = self.avisos().0.send((bloque, turno, que));
    }
}

/// Un bloque, por el nombre que le da el hilo: es el mismo en todas las PC.
pub fn bloque(nombre: &str) -> u64 {
    let mut h = DefaultHasher::new();
    nombre.hash(&mut h);
    h.finish()
}

/// De qué bloque es una terminal, si es de un comando.
pub fn de_terminal(id: &str) -> Option<u64> {
    let (bloque, _) = id.strip_prefix(PREFIJO)?.split_once('-')?;
    u64::from_str_radix(bloque, 16).ok()
}

/// Lo que se teclea. `clear` borra lo que la terminal dijo hasta ahí, y `exit` sale con el código
/// del comando.
fn linea(comando: &str) -> String {
    format!("clear; {comando}{}exit\r", une(comando))
}

/// Lo que va entre un comando y el que sigue: `&` y `;` ya separan, si no los escapa una barra.
fn une(comando: &str) -> &'static str {
    let sin = comando.strip_suffix(['&', ';']);
    let barras = |s: &str| s.len() - s.trim_end_matches('\\').len();
    match sin {
        Some(sin) if barras(sin) % 2 == 0 => " ",
        _ => "; ",
    }
}

/// El comando de un bloque de código, si se puede correr con un clic: lo que se lee tiene que ser
/// lo que se corre. Los de varios renglones van uno atrás del otro; los que siguen en el de abajo
/// (un `if`, un texto entre comillas) no.
pub fn comando_de(lenguaje: Option<&str>, codigo: &str) -> Option<String> {
    let shell = matches!(
        lenguaje?,
        "sh" | "bash" | "zsh" | "fish" | "shell" | "powershell" | "pwsh"
    );
    let escondido = |c: char| {
        c.is_control() && c != '\n'
            || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
                | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}'
                | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}')
    };
    if !shell || codigo.contains(escondido) {
        return None;
    }
    let mut todos = Vec::new();
    for renglon in codigo.lines() {
        let r = sin_comentario(renglon)?.trim();
        if !r.is_empty() {
            todos.push(r);
        }
    }
    let varios = todos.len() > 1;
    if todos.is_empty() || todos.iter().any(|r| r.ends_with('\\')) {
        return None;
    }
    let ultimo = todos.last().is_some_and(|r| queda_abierto(r));
    if ultimo || varios && todos.iter().any(|r| sigue_abajo(r)) {
        return None;
    }
    let mut comando = String::new();
    for r in todos {
        if !comando.is_empty() {
            comando.push_str(une(&comando));
        }
        comando.push_str(r);
    }
    Some(comando)
}

/// Un renglón sin su comentario. `None`: deja una comilla abierta.
fn sin_comentario(renglon: &str) -> Option<&str> {
    let (mut comilla, mut escapa, mut empieza) = (None, false, true);
    for (n, c) in renglon.char_indices() {
        let antes = std::mem::replace(&mut empieza, c.is_whitespace() || c == ';');
        if std::mem::take(&mut escapa) {
            continue;
        }
        match (comilla, c) {
            (None | Some('"'), '\\') => escapa = true,
            (None, '\'' | '"' | '`') => comilla = Some(c),
            (Some(q), c) if q == c => comilla = None,
            (None, '#') if antes => return Some(&renglon[..n]),
            _ => {}
        }
    }
    comilla.is_none().then_some(renglon)
}

/// Falta lo que va después.
fn queda_abierto(r: &str) -> bool {
    r.ends_with(['|', '{', '(']) || r.ends_with("&&")
}

fn sigue_abajo(r: &str) -> bool {
    let primera = r.split([' ', ';', '(']).next().unwrap_or_default();
    let abre = matches!(
        primera,
        "if" | "then"
            | "else"
            | "elif"
            | "fi"
            | "for"
            | "while"
            | "until"
            | "do"
            | "done"
            | "case"
            | "esac"
            | "function"
            | "begin"
            | "end"
            | "switch"
            | "select"
    );
    abre || r.contains("<<")
        || r.starts_with(['}', ')', '|', '&'])
        || r.ends_with('[')
        || queda_abierto(r)
        || r.ends_with("; do")
        || r.ends_with("; then")
}

impl App {
    fn tema_de_corridas(&self, oscuro: bool) -> TerminalTheme {
        use opencode_feature_terminal_surface::TerminalSurfaceHost;
        self.terminal_theme(oscuro)
    }

    /// Los caracteres que entran en el ancho del chat.
    fn columnas_de_corrida(&self) -> u16 {
        let ancho = self.columna().ancho.min(768.0) - 26.0;
        (ancho / 7.25).floor().clamp(20.0, 200.0) as u16
    }

    fn corrida(&mut self, hilo: ThreadKey, comando: String, oscuro: bool) -> Corrida {
        self.corre.turno += 1;
        let columnas = self.columnas_de_corrida();
        let pantalla = VtCore::new(columnas, RENGLONES, 0, self.tema_de_corridas(oscuro));
        Corrida {
            turno: self.corre.turno,
            hilo,
            comando,
            estado: Estado::Corriendo,
            donde: None,
            desde: Instant::now(),
            tardo: None,
            pantalla: pantalla.ok(),
            previo: None,
            mandado: false,
            mango: Mango::Nadie,
        }
    }

    /// Por dónde avisa lo que corre.
    fn avisa_de(&mut self, bloque: u64, turno: u64) -> impl Fn(Llega) + Send + Sync + 'static {
        let (avisos, avisar) = (self.corre.avisos().0.clone(), self.avisar.clone());
        move |que| {
            let _ = avisos.send((bloque, turno, que));
            if let Some(a) = &avisar {
                a();
            }
        }
    }

    /// En la PC del hilo, en la carpeta donde trabaja.
    pub fn correr_alla(&mut self, bloque: u64, comando: &str) {
        let Some(key) = self.hilo_con_terminal().cloned() else {
            return;
        };
        let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let n = ahora.map_or(0, |d| d.as_millis());
        let id = format!("{PREFIJO}{bloque:016x}-{n:x}");
        self.mirar_corrida(bloque, &key, id, Some(comando));
    }

    /// Sin comando, es una que ya estaba corriendo.
    fn mirar_corrida(&mut self, bloque: u64, key: &ThreadKey, id: String, comando: Option<&str>) {
        let oscuro = self.tema().oscuro;
        let lugar = self.lugar_de_terminal(key, &id);
        let dice = comando.unwrap_or_default().to_owned();
        let mut c = self.corrida(key.clone(), dice, oscuro);
        c.previo = Some(String::new());
        c.mandado = comando.is_none();
        let avisa = self.avisa_de(bloque, c.turno);
        match lugar {
            Some((link, lugar)) => {
                let (teclas, de) = channel();
                let _ = teclas.send(Input::Size(self.columnas_de_corrida(), ALTO));
                let mira = Terminal::open(link, lugar, de, move |sale| {
                    avisa(match sale {
                        Output::Start(todo) => Llega::Historia(todo),
                        Output::Text(t) => Llega::Texto(t.into_bytes()),
                        Output::Cleared(sigue) => Llega::Limpia(sigue),
                        Output::Exited(codigo) => Llega::Termino(codigo),
                        Output::Closed => Llega::Cerrada,
                        Output::Error(por) => Llega::Falla(por),
                    });
                });
                match mira {
                    Ok(_mira) => c.mango = Mango::Servidor { id, teclas, _mira },
                    Err(e) => c.acabar(Estado::Falla(e.to_string())),
                }
            }
            // Una prueba, sin servidor.
            None if cfg!(test) => c.previo = None,
            None => c.acabar(Estado::Falla("This computer is offline.".into())),
        }
        self.guardar_corrida(bloque, c);
    }

    /// En esta PC, cuando el hilo es de otra.
    pub fn correr_aca(&mut self, bloque: u64, comando: &str) {
        let Some(key) = self.hilo_con_terminal().cloned() else {
            return;
        };
        let oscuro = self.tema().oscuro;
        let mut c = self.corrida(key, comando.to_owned(), oscuro);
        c.donde = Some("This PC".into());
        c.previo = Some(String::new());
        let avisa = self.avisa_de(bloque, c.turno);
        let carpeta = self.la_misma_carpeta_aca();
        match Aca::abrir(comando, &carpeta, (self.columnas_de_corrida(), ALTO), avisa) {
            Ok(a) => c.mango = Mango::Aca(a),
            Err(e) => c.acabar(Estado::Falla(e.to_string())),
        }
        self.guardar_corrida(bloque, c);
    }

    fn guardar_corrida(&mut self, bloque: u64, c: Corrida) {
        self.frenar(bloque);
        let todas = &mut self.corre.corridas;
        todas.insert(bloque, c);
        if todas.len() > GUARDADOS {
            let vieja = todas.iter().filter(|(_, c)| !c.corre());
            let vieja = vieja.min_by_key(|(_, c)| c.turno).map(|(b, _)| *b);
            vieja.map(|b| todas.remove(&b));
        }
        self.mostrar_corridas();
    }

    /// El proyecto del hilo en esta PC, si está; si no, la carpeta de la persona.
    fn la_misma_carpeta_aca(&self) -> String {
        let ultima = |r: &str| {
            let r = r.trim_end_matches(['/', '\\']);
            r.rsplit(['/', '\\']).next().unwrap_or_default().to_owned()
        };
        let suya = self.raiz_del_hilo().map(|r| ultima(&r));
        let todos = self.nuevos.recuerdo.proyectos.iter();
        let de_aca = todos.filter(|(e, _)| self.es_esta_pc(&(&***e).into()));
        let mut raices = de_aca.flat_map(|(_, p)| p).filter_map(|p| {
            let r = p["workspaceRoot"].as_str()?;
            (suya.as_deref() == Some(&*ultima(r)) && std::path::Path::new(r).is_dir())
                .then(|| r.to_owned())
        });
        raices
            .next()
            .unwrap_or_else(|| std::env::var("HOME").unwrap_or_else(|_| "/".into()))
    }

    pub fn frenar(&mut self, bloque: u64) {
        if let Some(c) = self.corre.corridas.get_mut(&bloque) {
            c.acabar(Estado::Frenado);
            self.cerrar_corrida(bloque);
            self.mostrar_corridas();
        }
    }

    /// Saca lo que escribió, y lo frena si seguía.
    pub fn olvidar_corrida(&mut self, bloque: u64) {
        self.frenar(bloque);
        self.corre.corridas.remove(&bloque);
        self.mostrar_corridas();
    }

    /// Lo termina donde corre. Lo que escribió queda acá.
    fn cerrar_corrida(&mut self, bloque: u64) {
        let Some(c) = self.corre.corridas.get_mut(&bloque) else {
            return;
        };
        if let Mango::Servidor { id, .. } = std::mem::replace(&mut c.mango, Mango::Nadie) {
            let (cerradas, avisar) = (self.corre.cerradas.clone(), self.avisar.clone());
            let mut todas = cerradas.lock().unwrap_or_else(PoisonError::into_inner);
            todas.insert(id.clone());
            drop(todas);
            if let Some(l) = self.enlaces.get(&c.hilo.environment).cloned() {
                let hilo = c.hilo.thread.clone();
                std::thread::spawn(move || {
                    // Sin conexión se insiste: allá sigue corriendo.
                    let desde = Instant::now();
                    while let Err(e) = Server::new(l.clone()).close_terminal(&hilo, &id) {
                        if desde.elapsed() < INSISTE {
                            std::thread::sleep(Duration::from_secs(1));
                            continue;
                        }
                        eprintln!("t4: could not close {id}: {e}");
                        // Si sigue, vuelve a aparecer como que corre, y se la puede frenar.
                        let mut c = cerradas.lock().unwrap_or_else(PoisonError::into_inner);
                        c.remove(&id);
                        drop(c);
                        if let Some(a) = &avisar {
                            a();
                        }
                        break;
                    }
                });
            }
        }
    }

    /// Sigue en el cajón: por si pide algo que hay que contestar.
    pub fn corrida_a_la_terminal(&mut self, bloque: u64, tx: &mut Tx) {
        let Some(c) = self.corre.corridas.get(&bloque) else {
            return;
        };
        if let Some(id) = c.id().map(str::to_owned) {
            let hilo = c.hilo.clone();
            self.corre.corridas.remove(&bloque);
            self.traer_terminal(&hilo, &id, tx);
            self.mostrar_corridas();
        }
    }

    /// Las que corren en el hilo abierto y no se están mirando: de antes de abrir la app, o de otra.
    fn encontrar_corridas(&mut self) -> bool {
        let Some(key) = self.hilo_con_terminal().cloned() else {
            return false;
        };
        let hay: Vec<Known> = self.terminales_de(&key);
        // Las de otro hilo no están en esta lista.
        let del_hilo = |id: &str| {
            let b = de_terminal(id).and_then(|b| self.corre.corridas.get(&b));
            b.is_none_or(|c| c.hilo == key)
        };
        self.corre
            .cerradas()
            .retain(|id| !del_hilo(id) || hay.iter().any(|k| k.id == *id));
        let mut cambio = false;
        for k in hay {
            let Some(bloque) = de_terminal(&k.id) else {
                continue;
            };
            let sabida = self.corre.cerradas().contains(&k.id)
                || self.esta_en_el_cajon(&key, &k.id)
                || (self.corre.corridas.get(&bloque))
                    .is_some_and(|c| c.corre() || c.id() == Some(&k.id));
            if !sabida {
                self.mirar_corrida(bloque, &key, k.id, None);
                cambio = true;
            }
        }
        cambio
    }

    pub fn poll_corridas(&mut self) -> bool {
        let mut cambio = self.encontrar_corridas();
        let mut cerrar = Vec::new();
        while let Ok((bloque, turno, que)) = self.corre.avisos().1.try_recv() {
            let Some(c) = self.corre.corridas.get_mut(&bloque) else {
                continue;
            };
            if c.turno != turno || !c.corre() {
                continue;
            }
            cambio = true;
            match que {
                Llega::Texto(t) => c.recibir(&t),
                Llega::Limpia(sigue) => {
                    if c.previo.is_none() {
                        c.escribir(b"\x1bc");
                        c.escribir(sigue.as_bytes());
                    }
                }
                Llega::Historia(todo) => {
                    let habia = c.mandado && c.previo.is_none();
                    // El servidor arrancó de nuevo: esta terminal ya no es la del comando.
                    if habia && todo.len() < LARGA && !todo.contains(LIMPIA) {
                        c.acabar(Estado::Frenado);
                        cerrar.push(bloque);
                        continue;
                    }
                    c.escribir(b"\x1bc");
                    c.previo = (todo.len() < LARGA).then(String::new);
                    c.recibir(todo.as_bytes());
                    if !std::mem::replace(&mut c.mandado, true)
                        && let Mango::Servidor { teclas, .. } = &c.mango
                    {
                        let _ = teclas.send(Input::Keys(linea(&c.comando).into_bytes()));
                    }
                }
                Llega::Termino(codigo) => {
                    c.destapar();
                    c.acabar(Estado::Termino(codigo));
                    cerrar.push(bloque);
                }
                Llega::Cerrada => {
                    c.acabar(Estado::Frenado);
                    cerrar.push(bloque);
                }
                Llega::Falla(por) => {
                    c.acabar(Estado::Falla(por));
                    cerrar.push(bloque);
                }
            }
        }
        for c in self.corre.corridas.values_mut() {
            if c.corre() && c.desde.elapsed() > ESPERA {
                cambio |= c.destapar();
            }
        }
        for b in cerrar {
            self.cerrar_corrida(b);
        }
        let oscuro = self.tema().oscuro;
        if self.corre.oscuro != oscuro {
            self.corre.oscuro = oscuro;
            let tema = self.tema_de_corridas(oscuro);
            for c in self.corre.corridas.values_mut() {
                if let Some(p) = &mut c.pantalla {
                    p.set_theme(tema.clone());
                }
            }
            cambio = true;
        }
        let (alla, aca) = self.donde_se_corre();
        cambio |= mostrado(|m| m.alla != alla || m.aca != aca);
        if cambio {
            self.mostrar_corridas();
        }
        cambio
    }

    fn donde_se_corre(&self) -> (Option<String>, bool) {
        let Some(key) = self.hilo_con_terminal() else {
            return (None, false);
        };
        let nombre = self.nombre_de_equipo(&key.environment).to_owned();
        let otra = !self.es_esta_pc(&key.environment);
        #[cfg(test)]
        let otra = otra || self.corre.en_otra_pc;
        (Some(nombre), otra && Aca::SE_PUEDE)
    }

    /// Deja a la vista del Markdown cómo está todo.
    fn mostrar_corridas(&mut self) {
        let (alla, aca) = self.donde_se_corre();
        let suyas = self.corre.corridas.iter_mut();
        let corridas = suyas.map(|(b, c)| {
            let d = Dibujo {
                estado: c.estado.clone(),
                donde: c.donde.clone(),
                tardo: c.tardo,
                renglones: c.renglones(),
                en_el_servidor: c.id().is_some(),
            };
            (*b, Rc::new(d))
        });
        let corridas = corridas.collect();
        MOSTRADO.with_borrow_mut(|m| {
            *m = Mostrado {
                version: m.version + 1,
                alla,
                aca,
                corridas,
                comandos: std::mem::take(&mut m.comandos),
            }
        });
    }
}
