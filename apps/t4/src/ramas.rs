//! Las ramas del proyecto en el panel de la derecha: cuáles faltan unir y el dibujo de la historia.
//!
//! T3 no tiene esto ni manda los datos, así que se leen con git de la carpeta del hilo. Solo si el
//! servidor es esta misma PC: la carpeta de otra podría existir acá y ser otra cosa.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use rune::{Tx, WakeKey};
use t3_state::sidebar::{Link as Pr, Row};

use crate::app::App;
use crate::devices::es_local;
use crate::git::{self, Cambio, Falla, Rama, Repo};
use crate::panel::Contenido;

/// Cada cuánto se mira si algo cambió, con la app al frente y detrás de otra.
const CADA: f64 = 3.0;
const DETRAS: f64 = 20.0;
/// Hasta cuántos commits se traen buscando la punta de una rama vieja.
const TOPE: usize = 5_000;
/// Las ramas sin unir que se ven antes de pedir todas.
pub const PRIMERAS: usize = 6;
const DESPERTAR: WakeKey = WakeKey::new(0x7434_0040);

pub enum Fila {
    Titulo(String),
    /// Una rama sin unir, con el hilo que la usa y su PR.
    Rama(Rama, Option<Arc<Row>>, Option<Pr>),
    /// Mostrar las que faltan, o esconderlas.
    Todas(usize),
    Nota(String),
    /// Su número y su id.
    Commit(usize, String),
    Mas,
}

impl Fila {
    pub fn clave(&self) -> String {
        match self {
            Self::Titulo(t) => format!("ramas-titulo-{t}"),
            Self::Rama(r, ..) => format!("rama-{}", r.nombre),
            Self::Todas(_) => "ramas-todas".into(),
            Self::Nota(n) => format!("ramas-nota-{n}"),
            Self::Commit(_, id) => clave_de_commit(id),
            Self::Mas => "ramas-mas".into(),
        }
    }

    pub fn alto(&self) -> f32 {
        match self {
            Self::Titulo(_) => 36.0,
            Self::Rama(_, Some(_), _) => 46.0,
            Self::Rama(..) | Self::Todas(_) | Self::Nota(_) | Self::Mas => 30.0,
            Self::Commit(..) => ALTO,
        }
    }
}

fn clave_de_commit(id: &str) -> String {
    format!("commit-{id}")
}

/// El alto de un commit en el dibujo.
pub const ALTO: f32 = 28.0;

/// Dónde mirar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lugar {
    Carpeta(String),
    /// El hilo todavía no dijo dónde trabaja.
    Esperando,
    /// Está en otra computadora: su nombre.
    Lejos(String),
}

enum Aviso {
    Repo(u64, Result<Option<Repo>, Falla>),
    Cambios(String, Result<Vec<Cambio>, Falla>),
}

pub struct Ramas {
    pub lugar: Lugar,
    pub repo: Option<Arc<Repo>>,
    pub falla: Option<Falla>,
    pub filas: Vec<Fila>,
    /// Sube cuando cambian las filas.
    pub version: u64,
    /// El commit tocado.
    pub elegido: Option<String>,
    pub cambios: Option<Result<Vec<Cambio>, Falla>>,
    pub todas: bool,
    cuantos: usize,
    /// Ir hasta el elegido en cuanto esté.
    buscar: bool,
    leyendo: bool,
    /// Lo que se pidió antes de cambiar de carpeta no sirve.
    turno: u64,
    pub proximo: f64,
    /// Con qué versión de la barra se armaron las filas. `None`: hay que rehacerlas.
    con_barra: Option<u64>,
    buzon: (Sender<Aviso>, Receiver<Aviso>),
}

impl Default for Ramas {
    fn default() -> Self {
        Self {
            lugar: Lugar::Esperando,
            repo: None,
            falla: None,
            filas: Vec::new(),
            version: 0,
            elegido: None,
            cambios: None,
            todas: false,
            cuantos: git::TANDA,
            buscar: false,
            leyendo: false,
            turno: 0,
            proximo: 0.0,
            con_barra: None,
            buzon: channel(),
        }
    }
}

/// Un hilo de una rama con el PR ya unido. Git no lo sabe si se unió aplastando los commits.
pub fn unido(pr: Option<&Pr>) -> bool {
    pr.is_some_and(|p| p.state == "merged")
}

impl App {
    /// Muestra las ramas en el panel, o lo esconde si ya se ven.
    pub fn alternar_ramas(&mut self, tx: &mut Tx) {
        match self.a_la_vista() {
            Some(Contenido::Ramas) => self.abrir_panel(false, tx),
            _ => self.abrir_ramas(tx),
        }
    }

    pub fn abrir_ramas(&mut self, tx: &mut Tx) {
        self.panel.menu = false;
        if let Some(h) = self.del_hilo_mut() {
            h.abierto = true;
            h.agregar(Contenido::Ramas, true);
        }
        self.ramas.proximo = 0.0;
        tx.request_poll();
    }

    fn lugar_de_ramas(&self) -> Lugar {
        let Some(key) = &self.activo else {
            return Lugar::Esperando;
        };
        let nuevo = self.borrador().map(|n| n.raiz());
        let suya = || Some(&*self.abierto()?.carpeta);
        let Some(carpeta) = nuevo.or_else(suya).filter(|c| !c.is_empty()) else {
            return Lugar::Esperando;
        };
        // Sin enlace es una prueba: no hay otra PC.
        let enlace = self.enlaces.get(&key.environment);
        match enlace.is_none_or(|l| es_local(l.session().base())) {
            true => Lugar::Carpeta(carpeta.to_owned()),
            false => Lugar::Lejos(self.nombre_de_equipo(&key.environment).to_owned()),
        }
    }

    /// El hilo que trabaja en una rama y el PR que le corresponde.
    fn hilo_de_rama(&self, r: &Rama) -> (Option<Arc<Row>>, Option<Pr>) {
        let Some(key) = &self.activo else {
            return (None, None);
        };
        let todos = || self.barra.lado.shelves.iter().flat_map(|s| &s.rows);
        let proyecto = todos().find(|f| f.key == *key).map(|f| &*f.project_id);
        let proyecto = proyecto.or_else(|| self.borrador()?.proyecto["id"].as_str());
        let corta = match r.remota {
            true => r.nombre.split_once('/').map_or(&*r.nombre, |c| c.1),
            false => &*r.nombre,
        };
        let suyo = |f: &&Arc<Row>| {
            f.key.environment == key.environment
                && match (&f.worktree, &r.carpeta) {
                    (Some(a), Some(b)) => a == b,
                    _ => Some(&*f.project_id) == proyecto && f.branch.as_deref() == Some(corta),
                }
        };
        let suyos: Vec<_> = todos().filter(suyo).collect();
        let hilo = suyos.iter().max_by_key(|f| (f.key == *key, f.at));
        let prs = || suyos.iter().flat_map(|f| &f.pull_requests);
        // Uno abierto manda: la rama siguió después de un PR ya unido.
        let pr = prs().find(|p| matches!(&*p.state, "open" | "draft"));
        let pr = pr
            .or_else(|| prs().find(|p| unido(Some(p))))
            .or_else(|| prs().next());
        (hilo.map(|h| Arc::clone(h)), pr.cloned())
    }

    fn filas_de_ramas(&self) -> Vec<Fila> {
        let Some(repo) = &self.ramas.repo else {
            return Vec::new();
        };
        let mut v = Vec::new();
        let con_hilo = |r: &Rama| {
            let (hilo, pr) = self.hilo_de_rama(r);
            Fila::Rama(r.clone(), hilo, pr)
        };
        let faltan = repo.ramas.iter().filter(|r| r.sin_unir);
        let mut faltan: Vec<Fila> = faltan.map(con_hilo).collect();
        let con_pr_unido = |f: &Fila| matches!(f, Fila::Rama(_, _, pr) if unido(pr.as_ref()));
        faltan.sort_by_key(con_pr_unido);
        let cuantas = faltan.iter().filter(|f| !con_pr_unido(f)).count();
        if let Some(p) = &repo.principal {
            v.push(Fila::Titulo(match cuantas {
                0 => format!("Everything is merged into {p}"),
                n => format!("Not merged into {p} · {n}"),
            }));
        }
        let total = faltan.len();
        if !self.ramas.todas {
            faltan.truncate(PRIMERAS);
        }
        v.extend(faltan);
        if total > PRIMERAS {
            v.push(Fila::Todas(total));
        }
        let unidas = repo
            .ramas
            .iter()
            .filter(|r| !r.sin_unir && !r.remota && Some(&r.nombre) != repo.principal.as_ref());
        match unidas.count() {
            0 => {}
            1 => v.push(Fila::Nota("1 more branch here is already merged".into())),
            n => v.push(Fila::Nota(format!(
                "{n} more branches here are already merged"
            ))),
        }
        if !repo.commits.is_empty() {
            v.push(Fila::Titulo("History".into()));
        }
        let commits = repo.commits.iter().enumerate();
        v.extend(commits.map(|(n, c)| Fila::Commit(n, c.id.clone())));
        if repo.hay_mas {
            v.push(Fila::Mas);
        }
        v
    }

    fn leer_ramas(&mut self) {
        let Lugar::Carpeta(c) = &self.ramas.lugar else {
            return;
        };
        self.ramas.leyendo = true;
        let (carpeta, cuantos) = (PathBuf::from(c), self.ramas.cuantos);
        let (antes, turno) = (self.ramas.repo.clone(), self.ramas.turno);
        let (sale, avisar) = (self.ramas.buzon.0.clone(), self.avisar.clone());
        std::thread::spawn(move || {
            let r = git::leer(&carpeta, cuantos, antes.as_deref());
            let _ = sale.send(Aviso::Repo(turno, r));
            if let Some(a) = avisar {
                a();
            }
        });
    }

    pub fn elegir_commit(&mut self, id: &str) {
        let r = &mut self.ramas;
        if r.elegido.as_deref() == Some(id) {
            r.elegido = None;
            return;
        }
        r.elegido = Some(id.to_owned());
        r.cambios = None;
        let commit = r
            .repo
            .as_ref()
            .and_then(|x| x.commits.iter().find(|c| c.id == id));
        let (Some(commit), Lugar::Carpeta(c)) = (commit.cloned(), &r.lugar) else {
            return;
        };
        let (carpeta, sale) = (PathBuf::from(c), r.buzon.0.clone());
        let avisar = self.avisar.clone();
        std::thread::spawn(move || {
            let cambios = git::cambios(&carpeta, &commit);
            let _ = sale.send(Aviso::Cambios(commit.id, cambios));
            if let Some(a) = avisar {
                a();
            }
        });
    }

    /// Lleva el dibujo hasta la punta de una rama.
    pub fn ir_a_rama(&mut self, punta: &str, tx: &mut Tx) {
        if self.ramas.elegido.as_deref() != Some(punta) {
            self.elegir_commit(punta);
        }
        self.ramas.buscar = true;
        self.buscar_elegido(tx);
    }

    fn buscar_elegido(&mut self, tx: &mut Tx) {
        let r = &mut self.ramas;
        let (Some(id), Some(repo)) = (&r.elegido, &r.repo) else {
            r.buscar = false;
            return;
        };
        if repo.commits.iter().any(|c| c.id == *id) {
            r.buscar = false;
            tx.scroll_center_in("ramas-rollo", clave_de_commit(id));
            if r.cambios.is_none() {
                let id = r.elegido.take().unwrap_or_default();
                self.elegir_commit(&id);
            }
        } else if repo.hay_mas && r.cuantos < TOPE {
            r.cuantos = TOPE;
            r.proximo = 0.0;
            tx.request_poll();
        } else if !r.leyendo {
            r.buscar = false;
        }
    }

    pub fn mas_historia(&mut self, tx: &mut Tx) {
        self.ramas.cuantos += git::TANDA * 2;
        self.ramas.proximo = 0.0;
        tx.request_poll();
    }

    pub fn todas_las_ramas(&mut self, tx: &mut Tx) {
        self.ramas.todas = !self.ramas.todas;
        self.ramas.con_barra = None;
        tx.request_poll();
    }

    pub fn poll_ramas(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        while let Ok(a) = self.ramas.buzon.1.try_recv() {
            let r = &mut self.ramas;
            match a {
                Aviso::Repo(turno, _) if turno != r.turno => continue,
                Aviso::Repo(_, sale) => {
                    r.leyendo = false;
                    match sale {
                        Ok(None) if r.falla.is_none() => continue,
                        Ok(None) => r.falla = None,
                        Ok(Some(repo)) => {
                            r.falla = None;
                            r.repo = Some(Arc::new(repo));
                        }
                        Err(e) if r.falla.as_ref() == Some(&e) => continue,
                        Err(e) => {
                            r.falla = Some(e);
                            r.repo = None;
                        }
                    }
                    r.con_barra = None;
                }
                Aviso::Cambios(id, c) if r.elegido.as_ref() == Some(&id) => r.cambios = Some(c),
                Aviso::Cambios(..) => continue,
            }
            cambio = true;
        }
        if self.a_la_vista() != Some(Contenido::Ramas) {
            return cambio;
        }
        let lugar = self.lugar_de_ramas();
        if lugar != self.ramas.lugar {
            self.ramas = Ramas {
                lugar,
                turno: self.ramas.turno + 1,
                version: self.ramas.version + 1,
                ..Ramas::default()
            };
            cambio = true;
        }
        if self.ramas.con_barra != Some(self.barra.version) {
            self.ramas.filas = self.filas_de_ramas();
            self.ramas.con_barra = Some(self.barra.version);
            self.ramas.version += 1;
            cambio = true;
        }
        if !self.ramas.leyendo && self.reloj >= self.ramas.proximo {
            self.leer_ramas();
            let cada = if self.avisos.detras() { DETRAS } else { CADA };
            self.ramas.proximo = self.reloj + cada;
        }
        if self.ramas.buscar && !self.ramas.leyendo {
            self.buscar_elegido(tx);
        }
        let falta = (self.ramas.proximo - self.reloj).max(0.05);
        tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(falta));
        cambio
    }
}
