//! Lo que cambió en la carpeta del hilo, en el panel de la derecha: contra su rama base, sin
//! guardar en un commit, en un commit o en un turno. Acá se pide y se recuerda; se dibuja en
//! `cambios_ver.rs`.
//!
//! Comportamiento de `apps/web/src/components/DiffPanel.tsx`, `diffPanelStore.ts` y
//! `components/diffs/` de T3 Code (MIT).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use opencode_code_view::DiffDocState;
use rune::{Key, KeyEvent, TextEdit, Tx, WakeKey};
use rune_kit::diff::{DiffMode, Expand, FileDiff, FileStatus, Side, parse};
use serde::{Deserialize, Serialize};
use t3_actions::Server;
use t3_actions::review::{self, Base, Change, Commit, Scope, Source, Stat, TurnDiff};
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::archivos::Archivo;
use crate::barra_acciones::motivo;
use crate::panel::Contenido;

const DESPERTAR: WakeKey = WakeKey::new(0x7434_0041);
/// Entre una lectura y la siguiente, cuando la carpeta cambia seguido.
const ENTRE: f64 = 1.0;
/// Hasta acá se piden todos los parches de entrada; si no, los que se abren.
const POCOS: usize = 100;
const POCAS_LINEAS: u64 = 10_000;
/// Cada cuánto se muestran los parches que van llegando.
const TANDA: Duration = Duration::from_millis(120);
/// Rune abre lo que se saltea de a 20 líneas y T3, de a 100.
const PASOS: usize = 5;
const DE_A: u32 = 100;
/// Cuánto se espera a que se deje de escribir para buscar ramas.
const PAUSA: f64 = 0.15;

pub const BUSCAR: &str = "cambios-buscar-rama";
pub const ROLLO: &str = "cambios-diff";
/// Las filas del visor, como las llama Rune.
const FILAS: &str = "scroll/rows";

/// Qué se está comparando en un hilo.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Alcance {
    #[default]
    Rama,
    SinGuardar,
    UltimoTurno,
    /// Por el id de su corrida.
    Turno(String),
    Commit(String),
}

/// Lo que se recuerda entre una vez y otra.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Ajustes {
    /// Con qué arranca un hilo: `unstaged`, `latest`, o la rama.
    pub alcance: String,
    pub partido: bool,
    pub sin_ajuste: bool,
    pub ancho_arbol: Option<f32>,
    #[serde(skip)]
    pub arbol: bool,
    pub con_espacios: bool,
    #[serde(skip)]
    pub sin_pruebas: bool,
}

#[derive(Default)]
struct DelHilo {
    alcance: Option<Alcance>,
    base: Option<String>,
    /// Los que no están como de entrada: abiertos o plegados a mano.
    tocados: HashSet<String>,
}

/// En qué anda el parche de un archivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parche {
    Falta,
    Pidiendo,
    Listo { cortado: bool },
    Falla,
}

/// Un archivo cambiado.
pub struct Uno {
    pub stat: Stat,
    pub parche: Parche,
    pub prueba: bool,
    /// `None` mientras lo tiene el visor.
    diff: Option<FileDiff>,
    /// El archivo entero de ahora, para lo que el parche se saltea.
    texto: Option<Arc<str>>,
    /// Se volvió a leer la carpeta: si se abre otro hueco, hay que pedirlo de nuevo.
    texto_viejo: bool,
    pidio_texto: bool,
    /// Lo que se abrió de lo salteado, para repetirlo cuando el visor se rearma.
    huecos: Vec<(usize, Expand)>,
}

impl Uno {
    fn nuevo(stat: Stat, diff: FileDiff, parche: Parche) -> Self {
        Self {
            prueba: review::is_test(&stat.path),
            stat,
            parche,
            diff: Some(diff),
            texto: None,
            texto_viejo: false,
            pidio_texto: false,
            huecos: Vec::new(),
        }
    }

    pub fn cambio(&self) -> Change {
        self.stat.change.unwrap_or(Change::Edited)
    }
}

/// Lo que se comparó.
#[derive(Clone, Debug, PartialEq)]
enum Que {
    Git(Scope),
    Turno(u64),
}

#[derive(Clone, Debug, PartialEq)]
struct Pedido {
    key: ThreadKey,
    carpeta: String,
    que: Que,
    sin_espacios: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Estado {
    #[default]
    Cargando,
    Listo,
    /// No hay qué mostrar, y por qué.
    Nada(String),
    Falla(String),
}

/// Una comparación recién leída.
#[derive(Default)]
struct Llegada {
    fuente: Option<Source>,
    archivos: Vec<(Stat, FileDiff, Parche)>,
    cortado: bool,
}

type Pieza = (String, Result<(FileDiff, bool), String>);

enum Aviso {
    Lista(u64, Result<Llegada, String>),
    /// Los que llegaron, y si no falta ninguno de los pedidos.
    Parches(u64, Vec<Pieza>, bool),
    Texto(u64, String, Option<String>),
    Commits(String, Result<(Vec<Commit>, bool), String>),
    Bases(u64, Result<Vec<Base>, String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Costado {
    Turnos,
    Commits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Alcance(Option<Costado>),
    Base,
}

/// Una fila del árbol de archivos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hoja {
    /// Su ruta, lo que se lee, y cuán adentro está.
    Carpeta(String, String, usize),
    /// Su lugar en [`Cambios::archivos`].
    Archivo(usize, usize),
}

/// Los commits de una comparación, con la carpeta y la base de las que salieron.
type Commits = Option<(String, Result<(Vec<Commit>, bool), String>)>;

pub struct Cambios {
    pub ajustes: Ajustes,
    pub estado: Estado,
    pub doc: DiffDocState,
    pub archivos: Vec<Uno>,
    /// Los que se muestran: el lugar en `archivos` de cada uno del visor.
    pub vistos: Vec<usize>,
    pub fuente: Option<Source>,
    pub cortado: bool,
    pub menu: Option<Menu>,
    /// El lado del que se eligen líneas para copiar.
    pub lado: Side,
    pub busca: TextEdit,
    pub commits: Commits,
    pub bases: Vec<Base>,
    pub buscando: bool,
    pub elegido: Option<String>,
    pub plegadas: HashSet<String>,
    pub arbol: Vec<Hoja>,
    hilos: HashMap<ThreadKey, DelHilo>,
    pedido: Option<Pedido>,
    /// Lo que se pidió antes de cambiar de comparación no sirve.
    turno: Arc<AtomicU64>,
    pub leyendo: bool,
    pidiendo: bool,
    vencido: bool,
    a_la_vista: bool,
    /// Se piden todos los parches, estén abiertos o no.
    todos: bool,
    /// De entrada van abiertos. Se elige en Settings.
    abiertos: bool,
    desde: f64,
    movidas: u64,
    busqueda: u64,
    buscar_a: Option<f64>,
    buzon: (Sender<Aviso>, Receiver<Aviso>),
}

impl Default for Cambios {
    fn default() -> Self {
        Self {
            ajustes: Ajustes::default(),
            estado: Estado::Cargando,
            doc: DiffDocState::new(Vec::new()),
            archivos: Vec::new(),
            vistos: Vec::new(),
            fuente: None,
            cortado: false,
            menu: None,
            lado: Side::New,
            busca: TextEdit::default(),
            commits: None,
            bases: Vec::new(),
            buscando: false,
            elegido: None,
            plegadas: HashSet::new(),
            arbol: Vec::new(),
            hilos: HashMap::new(),
            pedido: None,
            turno: Arc::default(),
            leyendo: false,
            pidiendo: false,
            vencido: false,
            a_la_vista: false,
            todos: false,
            abiertos: false,
            desde: f64::MIN,
            movidas: 0,
            busqueda: 0,
            buscar_a: None,
            buzon: channel(),
        }
    }
}

/// Un archivo sin su parche todavía.
fn vacio(s: &Stat) -> FileDiff {
    let mut d = FileDiff::from_texts(s.path.clone(), "", "").into_patch_only();
    let antes = s.previous.clone().unwrap_or_else(|| s.path.clone());
    (d.old_path, d.new_path) = (Some(antes), Some(s.path.clone()));
    match s.change {
        Some(Change::New) => (d.old_path, d.status) = (None, FileStatus::Added),
        Some(Change::Deleted) => (d.new_path, d.status) = (None, FileStatus::Deleted),
        Some(Change::Moved | Change::MovedAndEdited) => d.status = FileStatus::Renamed,
        _ => d.status = FileStatus::Modified,
    }
    d
}

fn contado(d: &FileDiff) -> Stat {
    let change = match d.status {
        FileStatus::Added => Change::New,
        FileStatus::Deleted => Change::Deleted,
        FileStatus::Renamed if d.hunks.is_empty() => Change::Moved,
        FileStatus::Renamed => Change::MovedAndEdited,
        _ => Change::Edited,
    };
    let previous = d.old_path.clone().filter(|p| p != d.path());
    Stat {
        path: d.path().into(),
        previous,
        change: Some(change),
        added: d.additions() as u64,
        removed: d.deletions() as u64,
    }
}

/// Como `localeCompare` con `numeric` y sin distinguir mayúsculas: `a2` va antes que `a10`.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let numeros = |c: Option<&char>| c.is_some_and(char::is_ascii_digit);
        if numeros(x.peek()) && numeros(y.peek()) {
            let numero = |i: &mut std::iter::Peekable<std::str::Chars>| {
                let mut n = String::new();
                while let Some(c) = i.next_if(char::is_ascii_digit) {
                    n.push(c);
                }
                let sin = n.trim_start_matches('0');
                (sin.len(), sin.to_owned())
            };
            match numero(&mut x).cmp(&numero(&mut y)) {
                Ordering::Equal => continue,
                otro => return otro,
            }
        }
        let (p, q) = match (x.next(), y.next()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) => (p, q),
        };
        match p.to_lowercase().cmp(q.to_lowercase()) {
            Ordering::Equal => {}
            otro => return otro,
        }
    }
}

fn leer(server: &Server, p: &Pedido) -> Result<Llegada, String> {
    let del_parche = |texto: &str, cortado: bool, stats: &[Stat]| -> Vec<_> {
        let todos = parse(texto).into_iter();
        let con_stat = todos.map(|d| {
            let suyo = stats.iter().find(|s| s.path == d.path());
            let stat = suyo.cloned().unwrap_or_else(|| contado(&d));
            (stat, d.into_patch_only(), Parche::Listo { cortado })
        });
        con_stat.collect()
    };
    let mut l = match &p.que {
        Que::Turno(n) => {
            let hilo = &p.key.thread;
            let parche = server.turn_diff(hilo, *n, p.sin_espacios);
            let parche = parche.map_err(|e| motivo(&e))?;
            Llegada {
                fuente: None,
                archivos: del_parche(&parche.text, false, &[]),
                cortado: parche.truncated,
            }
        }
        Que::Git(que) => {
            let fuente = server.review(&p.carpeta, que, p.sin_espacios);
            let Some(f) = fuente.map_err(|e| motivo(&e))? else {
                return Ok(Llegada::default());
            };
            let faltan = f.pending();
            let archivos = match faltan.is_empty() {
                true => del_parche(&f.patch, false, f.files.as_deref().unwrap_or(&[])),
                false => {
                    let todos = faltan.iter();
                    todos
                        .map(|s| (s.clone(), vacio(s), Parche::Falta))
                        .collect()
                }
            };
            Llegada {
                cortado: f.truncated && faltan.is_empty(),
                archivos,
                fuente: Some(f),
            }
        }
    };
    l.archivos.sort_by(|a, b| natural(&a.0.path, &b.0.path));
    Ok(l)
}

/// El árbol de los archivos de `rutas`, con las carpetas que solo tienen otra adentro en un renglón.
fn arbol(rutas: &[(usize, &str)], plegadas: &HashSet<String>) -> Vec<Hoja> {
    #[derive(Default)]
    struct Nodo {
        /// El orden en que aparecieron: carpeta por su nombre, o archivo.
        hijos: Vec<Result<String, usize>>,
        carpetas: HashMap<String, Nodo>,
    }
    let mut raiz = Nodo::default();
    for (n, ruta) in rutas {
        let mut partes: Vec<&str> = ruta.split('/').collect();
        partes.pop();
        let mut en = &mut raiz;
        for p in partes {
            if !en.carpetas.contains_key(p) {
                en.hijos.push(Ok(p.to_owned()));
            }
            en = en.carpetas.entry(p.to_owned()).or_default();
        }
        en.hijos.push(Err(*n));
    }
    fn bajar(n: &Nodo, en: &str, nivel: usize, plegadas: &HashSet<String>, v: &mut Vec<Hoja>) {
        for h in &n.hijos {
            let nombre = match h {
                Err(n) => {
                    v.push(Hoja::Archivo(*n, nivel));
                    continue;
                }
                Ok(nombre) => nombre,
            };
            let (mut dice, mut nodo) = (nombre.clone(), &n.carpetas[nombre]);
            while let [Ok(unico)] = &nodo.hijos[..] {
                dice = format!("{dice}/{unico}");
                nodo = &nodo.carpetas[unico];
            }
            let ruta = format!("{en}{dice}");
            let abierta = !plegadas.contains(&ruta);
            v.push(Hoja::Carpeta(ruta.clone(), dice, nivel));
            if abierta {
                bajar(nodo, &format!("{ruta}/"), nivel + 1, plegadas, v);
            }
        }
    }
    let mut v = Vec::new();
    bajar(&raiz, "", 0, plegadas, &mut v);
    v
}

impl Cambios {
    /// Los que se muestran, con su lugar en el visor.
    pub fn a_la_vista(&self) -> impl Iterator<Item = (usize, &Uno)> {
        let vistos = self.vistos.iter().enumerate();
        vistos.map(|(f, n)| (f, &self.archivos[*n]))
    }

    pub fn uno(&self, f: usize) -> Option<&Uno> {
        self.archivos.get(*self.vistos.get(f)?)
    }

    fn uno_mut(&mut self, f: usize) -> Option<&mut Uno> {
        self.archivos.get_mut(*self.vistos.get(f)?)
    }

    pub fn pruebas(&self) -> usize {
        self.archivos.iter().filter(|a| a.prueba).count()
    }

    pub fn total(&self) -> (u64, u64) {
        let suma = |(m, q), (_, a): (usize, &Uno)| (m + a.stat.added, q + a.stat.removed);
        self.a_la_vista().fold((0, 0), suma)
    }

    fn abierto(&self, ruta: &str) -> bool {
        let del_hilo = self.pedido.as_ref().and_then(|p| self.hilos.get(&p.key));
        del_hilo.is_some_and(|h| h.tocados.contains(ruta)) != self.abiertos
    }

    fn abrir(&mut self, rutas: &[String], abrir: bool) {
        let Some(key) = self.pedido.as_ref().map(|p| p.key.clone()) else {
            return;
        };
        let tocados = &mut self.hilos.entry(key).or_default().tocados;
        match abrir != self.abiertos {
            true => tocados.extend(rutas.iter().cloned()),
            false => rutas.iter().for_each(|r| _ = tocados.remove(r)),
        }
    }

    pub fn de_entrada_abiertos(&mut self, abiertos: bool) {
        if self.abiertos == abiertos {
            return;
        }
        self.abiertos = abiertos;
        self.hilos.values_mut().for_each(|h| h.tocados.clear());
        self.plegar_todo();
    }

    pub fn todos_plegados(&self) -> bool {
        !self.a_la_vista().any(|(_, a)| self.abierto(&a.stat.path))
    }

    /// Las carpetas del árbol, abiertas o no.
    pub fn carpetas(&self) -> Vec<String> {
        let todo = arbol(&self.rutas(), &HashSet::new());
        let carpeta = |h| match h {
            Hoja::Carpeta(ruta, ..) => Some(ruta),
            Hoja::Archivo(..) => None,
        };
        todo.into_iter().filter_map(carpeta).collect()
    }

    fn rutas(&self) -> Vec<(usize, &str)> {
        let vistos = self.vistos.iter();
        vistos
            .map(|n| (*n, &*self.archivos[*n].stat.path))
            .collect()
    }

    fn rehacer_arbol(&mut self) {
        self.arbol = arbol(&self.rutas(), &self.plegadas);
    }

    /// Cambia los archivos y vuelve a armar el visor con lo que estaba abierto.
    fn rearmar(&mut self, cambiar: impl FnOnce(&mut Vec<Uno>)) {
        for (f, d) in self.doc.take_files().into_iter().enumerate() {
            if let Some(a) = self.uno_mut(f) {
                a.diff = Some(d);
            }
        }
        cambiar(&mut self.archivos);
        let sin = self.ajustes.sin_pruebas;
        let todos = self.archivos.iter().enumerate();
        self.vistos = todos
            .filter(|(_, a)| !(sin && a.prueba))
            .map(|(n, _)| n)
            .collect();
        let vistos = self.vistos.iter();
        let archivos = &mut self.archivos;
        let diffs = vistos.map(|n| {
            let a = &mut archivos[*n];
            a.diff.take().unwrap_or_else(|| vacio(&a.stat))
        });
        let diffs = diffs.collect();
        self.doc.set_files(diffs);
        self.plegar_todo();
        for (n, a) in self.vistos.iter().zip(0..) {
            let uno = &self.archivos[*n];
            let Some(texto) = &uno.texto else { continue };
            self.doc.attach_file_text(&uno.stat.path, texto);
            for (hueco, como) in &uno.huecos {
                abrir_hueco(&mut self.doc, a, *hueco, *como);
            }
        }
        self.rehacer_arbol();
    }

    /// Cómo se llama ahora la fila del visor que se llamaba `clave` (`df2.n75`), si todavía está.
    fn fila_de_ahora(&self, clave: &str, antes: &[String]) -> Option<String> {
        let resto = clave.strip_prefix("df")?;
        let (lugar, fila) = resto.split_once('.').unwrap_or((resto, ""));
        let ruta = antes.get(lugar.parse::<usize>().ok()?)?;
        let vistos = self.vistos.iter();
        let f = vistos.map(|n| &self.archivos[*n].stat.path);
        let f = f.clone().position(|r| r == ruta)?;
        if fila.is_empty() {
            return Some(format!("df{f}"));
        }
        let lado = match fila.as_bytes()[0] {
            b'n' => Side::New,
            b'c' | b'o' => Side::Old,
            _ => return None,
        };
        let linea = fila[1..].parse().ok()?;
        self.doc.state.row_of_line(f, lado, linea)?;
        Some(format!("df{f}.{fila}"))
    }

    /// Pliega cada uno según lo que se abrió en el hilo.
    fn plegar_todo(&mut self) {
        for (f, n) in self.vistos.iter().enumerate() {
            let abierto = self.abierto(&self.archivos[*n].stat.path);
            self.doc.state.set_collapsed(f, !abierto);
        }
    }

    fn empezar(&mut self, p: Option<Pedido>) {
        self.turno.fetch_add(1, Relaxed);
        self.pedido = p;
        self.estado = Estado::Cargando;
        (self.leyendo, self.pidiendo, self.vencido) = (false, false, true);
        (self.fuente, self.cortado, self.elegido) = (None, false, None);
        self.desde = f64::MIN;
        self.vistos.clear();
        self.archivos.clear();
        self.arbol.clear();
        self.doc.set_files(Vec::new());
    }

    fn llego(&mut self, l: Result<Llegada, String>) {
        self.leyendo = false;
        let l = match l {
            Ok(l) => l,
            Err(e) => {
                // Con algo a la vista, una relectura que falla no lo borra.
                if self.estado != Estado::Listo {
                    self.estado = Estado::Falla(e);
                }
                return;
            }
        };
        let turno = matches!(self.pedido.as_ref().map(|p| &p.que), Some(Que::Turno(_)));
        self.estado = match l.archivos.is_empty() {
            false => Estado::Listo,
            true if turno || l.fuente.is_some() => {
                Estado::Nada("No net changes in this selection.".into())
            }
            true => Estado::Nada("No patch available for this selection.".into()),
        };
        let lineas = |(s, ..): &(Stat, FileDiff, Parche)| s.added + s.removed;
        self.todos =
            l.archivos.len() <= POCOS && l.archivos.iter().map(lineas).sum::<u64>() <= POCAS_LINEAS;
        (self.fuente, self.cortado) = (l.fuente, l.cortado);
        let mismos = self.archivos.len() == l.archivos.len()
            && self.archivos.iter().zip(&l.archivos).all(|(a, n)| {
                // Un parche que falta se pide aparte y se compara cuando llega.
                a.stat == n.0 && n.2 == Parche::Falta
            });
        if mismos {
            for a in &mut self.archivos {
                a.parche = Parche::Falta;
                (a.texto_viejo, a.pidio_texto) = (true, false);
            }
            return;
        }
        self.rearmar(|archivos| {
            let mut antes: HashMap<String, Uno> = archivos
                .drain(..)
                .map(|a| (a.stat.path.clone(), a))
                .collect();
            let nuevos = l.archivos.into_iter().map(|(stat, diff, parche)| {
                let viejo = antes.remove(&stat.path);
                let mut uno = Uno::nuevo(stat, diff, parche);
                if let Some(v) = viejo {
                    // Hasta que llegue el nuevo se sigue viendo el de antes.
                    if parche == Parche::Falta || v.diff == uno.diff {
                        (uno.diff, uno.texto, uno.huecos) = (v.diff, v.texto, v.huecos);
                        uno.texto_viejo = true;
                    }
                }
                uno
            });
            archivos.extend(nuevos);
        });
    }

    fn llegaron(&mut self, piezas: Vec<Pieza>) {
        let mut nuevos: HashMap<String, FileDiff> = HashMap::new();
        for (ruta, como) in piezas {
            let Some(n) = self.archivos.iter().position(|a| a.stat.path == ruta) else {
                continue;
            };
            match como {
                Err(_) => self.archivos[n].parche = Parche::Falla,
                Ok((diff, cortado)) => {
                    self.archivos[n].parche = Parche::Listo { cortado };
                    let f = self.vistos.iter().position(|v| *v == n);
                    let visto = f.and_then(|f| self.doc.files().get(f));
                    if visto.or(self.archivos[n].diff.as_ref()) != Some(&diff) {
                        nuevos.insert(ruta, diff);
                    }
                }
            }
        }
        if nuevos.is_empty() {
            return;
        }
        self.rearmar(|archivos| {
            for a in archivos {
                if let Some(d) = nuevos.remove(&a.stat.path) {
                    a.diff = Some(d);
                    (a.texto, a.pidio_texto) = (None, false);
                    a.huecos.clear();
                }
            }
        });
    }

    fn llego_texto(&mut self, ruta: &str, texto: Option<String>) {
        let Some(n) = self.archivos.iter().position(|a| a.stat.path == ruta) else {
            return;
        };
        let f = self.vistos.iter().position(|v| *v == n);
        let uno = &mut self.archivos[n];
        uno.pidio_texto = false;
        let Some(texto) = texto else {
            // Con el de antes a la vista, lo abierto queda como está.
            if uno.texto.is_none() {
                uno.huecos.clear();
                self.doc.text_failed(ruta);
            }
            return;
        };
        uno.texto_viejo = false;
        let antes = uno.texto.replace(texto.as_str().into());
        let Some(f) = f else { return };
        match antes {
            Some(antes) if *antes == *texto => {}
            // Lo abierto salió del texto de antes.
            Some(_) => self.rearmar(|_| {}),
            None => {
                self.doc.attach_file_text(ruta, &texto);
                for (hueco, como) in &self.archivos[n].huecos {
                    abrir_hueco(&mut self.doc, f, *hueco, *como);
                }
            }
        }
    }

    /// Los que hay que pedir ahora.
    fn faltan(&self) -> Vec<Stat> {
        let quiere =
            |a: &&Uno| a.parche == Parche::Falta && (self.todos || self.abierto(&a.stat.path));
        let todos = self.archivos.iter().filter(quiere);
        todos.map(|a| a.stat.clone()).collect()
    }

    /// Para las pruebas: lo que hubiera contestado el servidor.
    #[cfg(test)]
    pub fn de_prueba(&mut self, parche: &str) {
        let archivos = parse(parche).into_iter();
        let archivos = archivos.map(|d| (contado(&d), d, Parche::Listo { cortado: false }));
        let l = Llegada {
            fuente: Some(Source::default()),
            archivos: archivos.collect(),
            cortado: false,
        };
        let turno = self.turno.load(Relaxed);
        let _ = self.buzon.0.send(Aviso::Lista(turno, Ok(l)));
    }

    /// Como un servidor de verdad: primero la lista y, después, los parches.
    #[cfg(test)]
    pub fn de_a_partes(&mut self, parche: &str) {
        let todos = parse(parche);
        let lista = todos.iter().map(contado);
        let l = Llegada {
            fuente: Some(Source::default()),
            archivos: lista
                .map(|s| (s.clone(), vacio(&s), Parche::Falta))
                .collect(),
            cortado: false,
        };
        let turno = self.turno.load(Relaxed);
        let _ = self.buzon.0.send(Aviso::Lista(turno, Ok(l)));
        let piezas = todos.into_iter();
        let piezas = piezas.map(|d| (d.path().to_owned(), Ok((d, false))));
        let aviso = Aviso::Parches(turno, piezas.collect(), true);
        let _ = self.buzon.0.send(aviso);
    }

    #[cfg(test)]
    pub fn texto_de_prueba(&mut self, ruta: &str, texto: &str) {
        let turno = self.turno.load(Relaxed);
        let aviso = Aviso::Texto(turno, ruta.into(), Some(texto.into()));
        let _ = self.buzon.0.send(aviso);
    }
}

/// Abre hasta cien líneas de las salteadas, o todas.
fn abrir_hueco(doc: &mut DiffDocState, f: usize, hueco: usize, como: Expand) {
    let veces = if como == Expand::All { 1 } else { PASOS };
    for _ in 0..veces {
        doc.state.expand(f, hueco, como);
    }
}

impl App {
    /// Cmd+D: muestra los cambios en el panel, o lo esconde si ya se ven.
    pub fn alternar_cambios(&mut self, tx: &mut Tx) {
        match self.a_la_vista() {
            Some(Contenido::Cambios) => self.abrir_panel(false, tx),
            _ => self.abrir_cambios(tx),
        }
    }

    pub fn abrir_cambios(&mut self, tx: &mut Tx) {
        self.panel.menu = false;
        if let Some(h) = self.del_hilo_mut() {
            h.abierto = true;
            h.agregar(Contenido::Cambios, true);
        }
        tx.request_poll();
    }

    pub fn turnos_con_cambios(&self) -> Vec<TurnDiff> {
        let p = self.abierto().and_then(|a| a.proyeccion.as_ref());
        p.map(review::turns).unwrap_or_default()
    }

    fn cambios_del_hilo(&mut self) -> Option<&mut DelHilo> {
        let key = self.activo.clone()?;
        Some(self.cambios.hilos.entry(key).or_default())
    }

    pub fn alcance(&self) -> Alcance {
        let suyo = self.activo.as_ref();
        let suyo = suyo.and_then(|k| self.cambios.hilos.get(k)?.alcance.clone());
        suyo.unwrap_or(match &*self.cambios.ajustes.alcance {
            "unstaged" => Alcance::SinGuardar,
            "latest" if !self.turnos_con_cambios().is_empty() => Alcance::UltimoTurno,
            _ => Alcance::Rama,
        })
    }

    /// Lo que se eligió comparar. `None`: la que elija el servidor.
    pub fn base_elegida(&self) -> Option<&str> {
        self.cambios
            .hilos
            .get(self.activo.as_ref()?)?
            .base
            .as_deref()
    }

    pub fn elegir_alcance(&mut self, a: Alcance, tx: &mut Tx) {
        self.cambios.menu = None;
        // Tocar el commit elegido vuelve a la rama.
        let a = match a {
            Alcance::Commit(_) if a == self.alcance() => Alcance::Rama,
            a => a,
        };
        let fabrica = match &a {
            Alcance::Rama => Some("branch"),
            Alcance::SinGuardar => Some("unstaged"),
            Alcance::UltimoTurno => Some("latest"),
            _ => None,
        };
        if let Some(f) = fabrica {
            self.cambios.ajustes.alcance = f.into();
            self.anotar(tx);
        }
        let cambia = a != self.alcance();
        if let Some(h) = self.cambios_del_hilo() {
            if cambia {
                h.tocados.clear();
            }
            h.alcance = Some(a);
        }
        tx.request_poll();
    }

    pub fn elegir_base(&mut self, base: Option<String>, tx: &mut Tx) {
        self.cambios.menu = None;
        if let Some(h) = self.cambios_del_hilo() {
            h.base = base;
            h.alcance = Some(Alcance::Rama);
        }
        tx.focus(crate::barra::LISTA, false);
        tx.request_poll();
    }

    pub fn alternar_menu_de_cambios(&mut self, m: Menu, tx: &mut Tx) {
        let misma = matches!(
            (self.cambios.menu, m),
            (Some(Menu::Alcance(_)), Menu::Alcance(_)) | (Some(Menu::Base), Menu::Base)
        );
        if misma {
            return self.cerrar_menu_de_cambios(tx);
        }
        self.cambios.menu = Some(m);
        if m == Menu::Base {
            self.cambios.busca = TextEdit::default();
            self.cambios.buscar_a = Some(self.reloj);
            tx.focus(BUSCAR, true);
        }
        tx.request_poll();
    }

    pub fn cerrar_menu_de_cambios(&mut self, tx: &mut Tx) {
        if self.cambios.menu.take() == Some(Menu::Base) {
            tx.focus(crate::barra::LISTA, false);
        }
    }

    /// Al pasar por un renglón del menú se abre, o se cierra, el de al lado.
    pub fn costado_de_alcance(&mut self, c: Option<Costado>, tx: &mut Tx) {
        let antes = match self.cambios.menu {
            Some(Menu::Alcance(antes)) => antes,
            _ => return,
        };
        if antes == c {
            return tx.live_only();
        }
        self.cambios.menu = Some(Menu::Alcance(c));
        if c == Some(Costado::Commits) {
            self.pedir_commits();
        }
    }

    fn servidor_de_cambios(&self) -> Option<Server> {
        let enlace = self.enlaces.get(&self.activo.as_ref()?.environment)?;
        Some(Server::new(enlace.clone()))
    }

    fn avisar_o_nada(&self) -> rune::Waker {
        self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}))
    }

    /// De qué carpeta y contra qué base es la lista de commits.
    fn clave_de_commits(&self) -> String {
        let base = self.base_elegida().unwrap_or_default();
        format!("{}\n{base}", self.trabaja_en().carpeta)
    }

    /// La lista de commits, si es de esta carpeta.
    pub fn commits_de_cambios(&self) -> Option<&Result<(Vec<Commit>, bool), String>> {
        let (de, lista) = self.cambios.commits.as_ref()?;
        (*de == self.clave_de_commits()).then_some(lista)
    }

    fn pedir_commits(&mut self) {
        let Some(server) = self.servidor_de_cambios() else {
            return;
        };
        let (carpeta, base) = (
            self.trabaja_en().carpeta,
            self.base_elegida().map(str::to_owned),
        );
        let clave = self.clave_de_commits();
        let (sale, avisar) = (self.cambios.buzon.0.clone(), self.avisar_o_nada());
        std::thread::spawn(move || {
            let todos = server.review_commits(&carpeta, base.as_deref());
            let _ = sale.send(Aviso::Commits(clave, todos.map_err(|e| motivo(&e))));
            avisar();
        });
    }

    pub fn escribio_rama(&mut self, tx: &mut Tx) {
        self.cambios.buscar_a = Some(self.reloj + PAUSA);
        tx.request_poll();
    }

    fn pedir_bases(&mut self) {
        let Some(server) = self.servidor_de_cambios() else {
            return;
        };
        let c = &mut self.cambios;
        c.busqueda += 1;
        c.buscando = true;
        let (n, busca) = (c.busqueda, c.busca.text.clone());
        let cabeza = c.fuente.as_ref().and_then(|f| f.head.clone());
        let cabeza = cabeza.unwrap_or_default();
        let (carpeta, sale) = (self.trabaja_en().carpeta, self.cambios.buzon.0.clone());
        let avisar = self.avisar_o_nada();
        std::thread::spawn(move || {
            let todas = server.bases(&carpeta, &busca, &cabeza);
            let _ = sale.send(Aviso::Bases(n, todas.map_err(|e| motivo(&e))));
            avisar();
        });
    }

    /// Las que coinciden con lo escrito, mientras llega la respuesta del servidor.
    pub fn bases_a_la_vista(&self) -> Vec<&Base> {
        let busca = self.cambios.busca.text.trim().to_lowercase();
        let tiene = |n: &Option<String>| {
            n.as_ref()
                .is_some_and(|n| n.to_lowercase().contains(&busca))
        };
        let todas = self.cambios.bases.iter();
        todas
            .filter(|b| tiene(&b.local) || tiene(&b.remote))
            .collect()
    }

    pub fn releer_cambios(&mut self, tx: &mut Tx) {
        self.cambios.vencido = true;
        self.cambios.desde = f64::MIN;
        for a in &mut self.cambios.archivos {
            if a.parche == Parche::Falla {
                a.parche = Parche::Falta;
            }
        }
        tx.request_poll();
    }

    /// Abre o cierra un archivo.
    pub fn plegar_cambio(&mut self, f: usize, tx: &mut Tx) {
        let c = &mut self.cambios;
        let Some(ruta) = c.uno(f).map(|a| a.stat.path.clone()) else {
            return;
        };
        tx.instant();
        let pegado = c.doc.sticky_file() == Some(f);
        let abierto = c.doc.collapsed(f);
        c.abrir(&[ruta], abierto);
        c.doc.state.set_collapsed(f, !abierto);
        // Con su cabecera pegada arriba, al cerrarlo quedaría lejos de donde se tocó.
        if pegado {
            c.doc.state.scroll_to_file(f, tx);
        }
        tx.request_poll();
    }

    pub fn plegar_cambios(&mut self, tx: &mut Tx) {
        tx.instant();
        let c = &mut self.cambios;
        let abrir = c.todos_plegados();
        let rutas = c.a_la_vista().map(|(_, a)| a.stat.path.clone());
        let rutas: Vec<_> = rutas.collect();
        c.abrir(&rutas, abrir);
        c.plegar_todo();
        tx.request_poll();
    }

    /// Desde el árbol: lo abre y lo trae a la vista.
    pub fn ir_a_cambio(&mut self, n: usize, tx: &mut Tx) {
        let c = &mut self.cambios;
        let Some(f) = c.vistos.iter().position(|v| *v == n) else {
            return;
        };
        c.elegido = Some(c.archivos[n].stat.path.clone());
        if c.doc.collapsed(f) {
            self.plegar_cambio(f, tx);
        }
        self.cambios.doc.state.scroll_to_file(f, tx);
    }

    pub fn plegar_carpeta(&mut self, ruta: &str) {
        let c = &mut self.cambios;
        if !c.plegadas.remove(ruta) {
            c.plegadas.insert(ruta.into());
        }
        c.rehacer_arbol();
    }

    pub fn plegar_carpetas(&mut self) {
        let c = &mut self.cambios;
        let todas = c.carpetas();
        let abiertas = !todas.iter().any(|r| c.plegadas.contains(r));
        c.plegadas = match abiertas {
            true => todas.into_iter().collect(),
            false => HashSet::new(),
        };
        c.rehacer_arbol();
    }

    pub fn partir_cambios(&mut self, partido: bool, tx: &mut Tx) {
        self.cambios.ajustes.partido = partido;
        self.cambios.poner_vista();
        self.anotar(tx);
    }

    pub fn ajustar_cambios(&mut self, tx: &mut Tx) {
        self.cambios.ajustes.sin_ajuste ^= true;
        self.cambios.poner_vista();
        self.anotar(tx);
    }

    pub fn alternar_espacios(&mut self, tx: &mut Tx) {
        self.cambios.ajustes.con_espacios ^= true;
        self.anotar(tx);
        tx.request_poll();
    }

    pub fn esconder_pruebas(&mut self, tx: &mut Tx) {
        self.cambios.ajustes.sin_pruebas ^= true;
        self.sin_mover_la_vista(tx, |c| c.rearmar(|_| {}));
    }

    /// El visor nombra sus filas por el lugar del archivo: si entran o salen otros antes, hay que
    /// decirle dónde quedó lo que se estaba mirando.
    fn sin_mover_la_vista(&mut self, tx: &mut Tx, cambiar: impl FnOnce(&mut Cambios)) {
        let rutas = |c: &Cambios| -> Vec<String> {
            let vistos = c.vistos.iter();
            vistos.map(|n| c.archivos[*n].stat.path.clone()).collect()
        };
        let antes = rutas(&self.cambios);
        cambiar(&mut self.cambios);
        if antes.is_empty() || antes == rutas(&self.cambios) {
            return;
        }
        let leer = move |s: &mut App, filas: Vec<rune::ScrollAnchor>, tx: &mut Tx| {
            let queda = filas.iter().find_map(|a| {
                let clave = s.cambios.fila_de_ahora(&a.key, &antes)?;
                Some(rune::ScrollAnchor::new(clave, a.local_offset))
            });
            if let Some(mut queda) = queda.filter(|q| filas[0].key != q.key) {
                queda.key.insert_str(0, "rows/");
                tx.scroll_to_anchor(queda);
            }
        };
        tx.read_anchors(FILAS, 200, leer);
    }

    /// Las que tapan un hueco: de arriba, de abajo, o todas.
    pub fn abrir_salteadas(&mut self, f: usize, hueco: usize, como: Expand, tx: &mut Tx) {
        let c = &mut self.cambios;
        let como = match c.doc.hidden(f, hueco) {
            Some(n) if n <= DE_A => Expand::All,
            _ => como,
        };
        let Some(uno) = c.uno_mut(f) else { return };
        uno.huecos.push((hueco, como));
        tx.instant();
        let hay = uno.texto.is_some();
        let pedir = !(hay && !uno.texto_viejo) && !std::mem::replace(&mut uno.pidio_texto, true);
        let stat = uno.stat.clone();
        if hay {
            abrir_hueco(&mut c.doc, f, hueco, como);
        }
        if !pedir {
            return;
        }
        self.pedir_texto(stat);
    }

    /// Un turno guarda solo su parche: lo salteado no se puede abrir.
    pub fn se_puede_abrir(&self) -> bool {
        let que = self.cambios.pedido.as_ref().map(|p| &p.que);
        self.cambios.fuente.is_some() && !matches!(que, Some(Que::Turno(_)))
    }

    fn pedir_texto(&mut self, stat: Stat) {
        let c = &self.cambios;
        let (Some(server), Some(p), Some(fuente)) = (
            self.servidor_de_cambios(),
            c.pedido.clone(),
            c.fuente.clone(),
        ) else {
            return;
        };
        let Que::Git(que) = p.que else { return };
        let (turno, sale) = (c.turno.load(Relaxed), c.buzon.0.clone());
        let avisar = self.avisar_o_nada();
        std::thread::spawn(move || {
            let r = server.review_contents(&p.carpeta, &que, &fuente, &stat);
            // El nuevo; de uno borrado no hay nada salteado que mirar.
            let texto = r.ok().map(|(_, nuevo)| nuevo);
            let _ = sale.send(Aviso::Texto(turno, stat.path, texto));
            avisar();
        });
    }

    pub fn abrir_cambiado(&mut self, f: usize, tx: &mut Tx) {
        let Some(ruta) = self.cambios.uno(f).map(|a| a.stat.path.clone()) else {
            return;
        };
        self.abrir_archivo(&Archivo::nuevo(ruta), tx);
    }

    /// Qué hay que comparar ahora, o por qué no se puede.
    fn pedido_de_cambios(&self) -> Result<Pedido, Option<String>> {
        let key = self.activo.clone().ok_or(None)?;
        let carpeta = self.trabaja_en().carpeta;
        if carpeta.is_empty() {
            return Err(None);
        }
        let sin_git = "Turn diffs are unavailable because this project is not a git repository.";
        if self.detalles.visto.as_ref().is_some_and(|v| !v.es_repo) {
            return Err(Some(sin_git.into()));
        }
        let turno = |id: Option<&str>| {
            let todos = self.turnos_con_cambios();
            let suyo = todos.iter().find(|t| id.is_none_or(|id| t.run == id));
            suyo.map(|t| Que::Turno(t.number))
                .ok_or(Some("No completed turns yet.".to_owned()))
        };
        let que = match self.alcance() {
            Alcance::Rama => Que::Git(Scope::Branch(self.base_elegida().map(Into::into))),
            Alcance::SinGuardar => Que::Git(Scope::Uncommitted),
            Alcance::Commit(sha) => Que::Git(Scope::Commit(sha)),
            Alcance::UltimoTurno => turno(None)?,
            Alcance::Turno(id) => turno(Some(&id))?,
        };
        Ok(Pedido {
            key,
            carpeta,
            que,
            sin_espacios: !self.cambios.ajustes.con_espacios,
        })
    }

    fn leer_cambios(&mut self) {
        let (Some(server), Some(p)) = (self.servidor_de_cambios(), self.cambios.pedido.clone())
        else {
            return;
        };
        self.cambios.leyendo = true;
        self.cambios.vencido = false;
        self.cambios.desde = self.reloj;
        let (turno, sale) = (
            self.cambios.turno.load(Relaxed),
            self.cambios.buzon.0.clone(),
        );
        let avisar = self.avisar_o_nada();
        std::thread::spawn(move || {
            let _ = sale.send(Aviso::Lista(turno, leer(&server, &p)));
            avisar();
        });
    }

    fn pedir_parches(&mut self) {
        let c = &self.cambios;
        let faltan = c.faltan();
        let (Some(server), Some(p), Some(fuente)) = (
            self.servidor_de_cambios(),
            c.pedido.clone(),
            c.fuente.clone(),
        ) else {
            return;
        };
        let Que::Git(que) = p.que else { return };
        if faltan.is_empty() {
            return;
        }
        let juntos = self.comp.config(&p.key.environment);
        let juntos = juntos.is_some_and(|c| c.has("reviewFileGroups"));
        let avisar = self.avisar_o_nada();
        let c = &mut self.cambios;
        c.pidiendo = true;
        for a in &mut c.archivos {
            if faltan.iter().any(|s| s.path == a.stat.path) {
                a.parche = Parche::Pidiendo;
            }
        }
        let (vigente, sale) = (c.turno.clone(), c.buzon.0.clone());
        let turno = vigente.load(Relaxed);
        std::thread::spawn(move || {
            let mut van: Vec<Pieza> = Vec::new();
            let mut ultima = Instant::now();
            server.review_patches(
                &p.carpeta,
                &que,
                &fuente,
                &faltan,
                (p.sin_espacios, juntos),
                |stat, r| {
                    let r = r.map_err(|e| motivo(&e)).map(|p| {
                        let mut todos = parse(&p.text).into_iter();
                        let suyo = todos.find(|d| d.path() == stat.path);
                        let suyo = suyo.map(FileDiff::into_patch_only);
                        (suyo.unwrap_or_else(|| vacio(stat)), p.truncated)
                    });
                    van.push((stat.path.clone(), r));
                    if ultima.elapsed() >= TANDA {
                        ultima = Instant::now();
                        let _ = sale.send(Aviso::Parches(turno, std::mem::take(&mut van), false));
                        avisar();
                    }
                    vigente.load(Relaxed) == turno
                },
            );
            let _ = sale.send(Aviso::Parches(turno, van, true));
            avisar();
        });
    }

    pub fn poll_cambios(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = self.recibir_cambios(tx);
        let se_ve = self.a_la_vista() == Some(Contenido::Cambios) && !self.devices.abierta;
        let aparece = se_ve && !self.cambios.a_la_vista;
        self.cambios.a_la_vista = se_ve;
        if !se_ve {
            self.cambios.menu = None;
            return cambio;
        }
        match self.pedido_de_cambios() {
            Err(por) => {
                let estado = por.map_or(Estado::Cargando, Estado::Nada);
                if self.cambios.pedido.is_some() || self.cambios.estado != estado {
                    self.cambios.empezar(None);
                    self.cambios.vencido = false;
                    self.cambios.estado = estado;
                    cambio = true;
                }
                return cambio;
            }
            Ok(p) if self.cambios.pedido.as_ref() != Some(&p) => {
                self.cambios.empezar(Some(p));
                self.cambios.poner_vista();
                cambio = true;
            }
            Ok(_) => {}
        }
        let movidas = self.detalles.movidas();
        self.cambios.vencido |= aparece || movidas != self.cambios.movidas;
        self.cambios.movidas = movidas;
        let c = &self.cambios;
        if c.vencido && !c.leyendo && !c.pidiendo {
            let falta = c.desde + ENTRE - self.reloj;
            if falta > 0.0 {
                tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(falta));
            } else {
                self.leer_cambios();
            }
        }
        if !self.cambios.pidiendo && !self.cambios.leyendo {
            self.pedir_parches();
        }
        if let Some(cuando) = self.cambios.buscar_a {
            if cuando <= self.reloj {
                self.cambios.buscar_a = None;
                self.pedir_bases();
            } else {
                let falta = Duration::from_secs_f64(cuando - self.reloj);
                tx.wake_after_key(DESPERTAR, falta);
            }
        }
        cambio | self.cambios.doc.poll_highlights()
    }

    fn recibir_cambios(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        while let Ok(a) = self.cambios.buzon.1.try_recv() {
            let c = &mut self.cambios;
            let vigente = c.turno.load(Relaxed);
            match a {
                Aviso::Lista(t, l) if t == vigente => {
                    self.sin_mover_la_vista(tx, |c| c.llego(l));
                }
                Aviso::Parches(t, piezas, fin) if t == vigente => {
                    c.pidiendo &= !fin;
                    c.llegaron(piezas);
                }
                Aviso::Texto(t, ruta, texto) if t == vigente => c.llego_texto(&ruta, texto),
                Aviso::Commits(de, todos) => c.commits = Some((de, todos)),
                Aviso::Bases(n, todas) if n == c.busqueda => {
                    c.buscando = false;
                    c.bases = todas.unwrap_or_default();
                }
                _ => continue,
            }
            cambio = true;
        }
        cambio
    }
}

impl Cambios {
    pub fn poner_vista(&mut self) {
        let modo = match self.ajustes.partido {
            true => DiffMode::Split,
            false => DiffMode::Unified,
        };
        self.doc.set_mode(modo);
        self.doc.set_wrap(!self.ajustes.sin_ajuste);
    }
}

/// Escape cierra el menú.
pub fn tecla(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.cambios.menu.is_some() && ev.key == Key::Escape {
        s.cerrar_menu_de_cambios(tx);
        return true;
    }
    false
}

/// Cuántas veces se movió algo en la carpeta, sin contar la primera lectura de cada mirada.
#[derive(Clone, Default)]
pub struct Movidas {
    cuantas: Arc<AtomicU64>,
    vista: Arc<Mutex<bool>>,
}

impl Movidas {
    /// Una mirada nueva: su primera lectura no es un cambio.
    pub fn de_nuevo(&self) -> Self {
        Self {
            cuantas: self.cuantas.clone(),
            vista: Arc::default(),
        }
    }

    pub fn una(&self) {
        let mut vista = self.vista.lock().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut *vista, true) {
            self.sumar();
        }
    }

    pub fn sumar(&self) {
        self.cuantas.fetch_add(1, Relaxed);
    }

    pub fn total(&self) -> u64 {
        self.cuantas.load(Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_archivos_van_en_orden_natural() {
        let mut v = vec![
            "src/a10.rs",
            "src/A2.rs",
            "README.md",
            "src/b/c.rs",
            "src/a2.rs",
        ];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(
            v,
            [
                "README.md",
                "src/A2.rs",
                "src/a2.rs",
                "src/a10.rs",
                "src/b/c.rs"
            ]
        );
        assert_eq!(natural("a007", "a7"), Ordering::Less);
        assert_eq!(natural("a", "ab"), Ordering::Less);
    }

    #[test]
    fn el_arbol_junta_las_carpetas_que_solo_tienen_otra() {
        let rutas = [
            (0, "a.txt"),
            (1, "src/ui/x/b.rs"),
            (2, "src/ui/x/c.rs"),
            (3, "src/ui/y.rs"),
        ];
        let ver = |plegadas: &[&str]| {
            let plegadas = plegadas.iter().map(|p| (*p).to_owned()).collect();
            let todo = arbol(&rutas, &plegadas).into_iter();
            let dice = todo.map(|h| match h {
                Hoja::Carpeta(_, dice, n) => format!("{n}{dice}/"),
                Hoja::Archivo(f, n) => format!("{n}{f}"),
            });
            dice.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(ver(&[]), "00 0src/ui/ 1x/ 21 22 13");
        assert_eq!(ver(&["src/ui/x"]), "00 0src/ui/ 1x/ 13");
        assert_eq!(ver(&["src/ui"]), "00 0src/ui/");
    }

    #[test]
    fn la_primera_lectura_de_la_carpeta_no_es_un_cambio() {
        let m = Movidas::default().de_nuevo();
        m.una();
        assert_eq!(m.total(), 0);
        m.una();
        assert_eq!(m.total(), 1);
        let otra = m.de_nuevo();
        otra.una();
        assert_eq!(m.total(), 1);
    }
}
