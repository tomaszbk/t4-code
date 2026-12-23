//! Empezar un hilo: se elige la PC y el proyecto, y queda un borrador que se escribe en el compositor de
//! siempre. El hilo se crea recién con el primer mensaje.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/hooks/useHandleNewThread.ts`,
//! `apps/web/src/lib/moveDraftToProject.ts`, `apps/web/src/components/CommandPalette.tsx` y
//! `packages/client-runtime/src/state/{filesystem,projects}.ts`. Se dibuja en `nuevo_ver.rs`.
//!
//! ```text
//!  ⌘N ─► elegir proyecto ─► borrador ─(primer mensaje)─► obrero: guarda, crea ─► hilo
//!            │   ▲                                            │
//!            ▼   │                                            └─(se cortó)─► en duda, como un mensaje
//!      sumar una carpeta
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;

use rune::{Key, KeyEvent, TextEdit, Tx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_actions::{Branch, Folder, Project, Selection, Workspace};
use t3_state::sidebar::{Connection, ThreadKey};

use crate::almacen::{Almacen, leer};
use crate::app::App;
use crate::borradores::{Escritor, NuevoGuardado};
use crate::compositor::{ESCRIBIR, Estado};
use crate::obrero::{Tarea, Vuelta};

/// El campo de la hoja donde se elige.
pub const ELEGIR: &str = "elegir-buscar";
const ARCHIVO: &str = "new-thread.json";
/// Cuántos proyectos usados se recuerdan, el último primero.
const RECIENTES: usize = 50;

/// Un hilo que todavía no existe.
#[derive(Clone, Debug)]
pub struct Nuevo {
    /// Su fila, como la da el servidor.
    pub proyecto: Arc<Value>,
    /// El modelo del hilo que se estaba mirando, o el último usado.
    pub previo: Option<Selection>,
    /// Dónde trabaja. `None`: todavía no se sabe.
    pub carpeta: Option<Workspace>,
    /// La eligió el usuario: lo que diga el servidor no la cambia.
    elegida: bool,
    /// `None`: todavía no se sabe. Vacía: no es un repositorio.
    pub ramas: Option<Vec<Branch>>,
    pub preguntado: bool,
    /// Cuándo se empezó.
    pub desde: i64,
}

impl Nuevo {
    fn en(proyecto: Arc<Value>, previo: Option<Selection>) -> Nuevo {
        Nuevo {
            proyecto,
            previo,
            carpeta: None,
            elegida: false,
            ramas: None,
            preguntado: false,
            desde: jiff::Timestamp::now().as_millisecond(),
        }
    }

    pub fn leer(g: NuevoGuardado) -> Nuevo {
        let carpeta = match g.copia {
            Some((base, from_origin)) => Workspace::Worktree { base, from_origin },
            None => Workspace::Project,
        };
        Nuevo {
            elegida: g.elegida,
            carpeta: g.elegida.then_some(carpeta),
            desde: g.desde,
            ..Nuevo::en(
                Arc::new(g.proyecto),
                g.previo.as_ref().and_then(Selection::read),
            )
        }
    }

    pub fn guardado(&self) -> NuevoGuardado {
        NuevoGuardado {
            proyecto: (*self.proyecto).clone(),
            previo: self.previo.as_ref().map(Selection::json),
            elegida: self.elegida,
            desde: self.desde,
            copia: match &self.carpeta {
                Some(Workspace::Worktree { base, from_origin }) if self.elegida => {
                    Some((base.clone(), *from_origin))
                }
                _ => None,
            },
            ..Default::default()
        }
    }

    pub fn id(&self) -> &str {
        campo(&self.proyecto, "id")
    }

    pub fn titulo(&self) -> &str {
        campo(&self.proyecto, "title")
    }

    pub fn raiz(&self) -> &str {
        campo(&self.proyecto, "workspaceRoot")
    }

    /// Lo que contestó el servidor. `None`: no se pudo saber, y se averigua al mandar.
    pub fn averiguado(&mut self, como: Option<(Workspace, Vec<Branch>)>) {
        let Some((carpeta, ramas)) = como else { return };
        self.ramas = Some(ramas);
        if !self.elegida {
            self.carpeta = Some(carpeta);
        }
    }

    /// La rama que tiene puesta la carpeta del proyecto.
    pub fn rama_actual(&self) -> Option<&str> {
        let ramas = self.ramas.as_ref()?;
        ramas.iter().find(|r| r.current).map(|r| &*r.name)
    }
}

pub fn campo<'a>(fila: &'a Value, cual: &str) -> &'a str {
    fila[cual].as_str().unwrap_or_default()
}

/// Lo que se recuerda de una vez a la otra.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Recuerdo {
    /// Servidor y proyecto, el último primero.
    pub recientes: Vec<(String, String)>,
    pub modelo: Option<Value>,
    /// Los proyectos de cada servidor, para ofrecerlos sin esperar y sin red.
    pub proyectos: BTreeMap<String, Vec<Arc<Value>>>,
}

impl Recuerdo {
    fn uso(&mut self, entorno: &str, proyecto: &str) {
        let este = (entorno.to_owned(), proyecto.to_owned());
        self.recientes.retain(|r| *r != este);
        self.recientes.insert(0, este);
        self.recientes.truncate(RECIENTES);
    }

    fn puesto(&self, entorno: &str, proyecto: &str) -> usize {
        let mut todos = self.recientes.iter();
        todos
            .position(|(e, p)| e == entorno && p == proyecto)
            .unwrap_or(usize::MAX)
    }
}

/// Qué se está eligiendo.
#[derive(Clone, Debug, PartialEq)]
pub enum Hoja {
    Proyectos,
    /// En qué PC sumar un proyecto.
    Equipos,
    Carpetas(Carpetas),
    /// De qué rama sale la copia.
    Ramas,
}

/// Buscar una carpeta en una PC. Lo escrito es la ruta.
#[derive(Clone, Debug, PartialEq)]
pub struct Carpetas {
    pub entorno: Arc<str>,
    /// La última que se pidió mirar.
    pedida: String,
    /// La última que se pudo leer, con lo que tiene adentro o por qué no.
    pub leida: Option<(String, Result<Folder, String>)>,
}

pub struct Paleta {
    pub hoja: Hoja,
    pub buscar: TextEdit,
    pub cursor: Option<usize>,
    /// Se abrió desde un borrador: lo escrito va al proyecto que se elija.
    mover: bool,
    /// Se está sumando el proyecto.
    pub ocupada: bool,
    pub falla: Option<String>,
    ramas: Vec<Branch>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Renglon {
    Proyecto(Arc<str>, Arc<Value>),
    Sumar,
    Equipo(Arc<str>, String),
    Subir(String),
    Carpeta { nombre: String, ruta: String },
    Rama(Branch),
}

#[derive(Default)]
pub struct Nuevos {
    pub paleta: Option<Paleta>,
    pub recuerdo: Recuerdo,
    escritor: Option<Escritor<Recuerdo>>,
}

impl Nuevos {
    pub fn conectar(&mut self, a: &Almacen) {
        self.recuerdo = leer(&a.raiz().join(ARCHIVO)).unwrap_or_default();
        self.escritor = Escritor::nuevo(a, ARCHIVO).ok();
    }

    pub fn terminar_de_guardar(&mut self) {
        self.escritor = None;
    }

    fn guardar(&self) {
        if let Some(e) = &self.escritor {
            e.guardar(self.recuerdo.clone());
        }
    }
}

// ---- rutas, sin importar de qué sistema es la PC ----

const BARRAS: [char; 2] = ['/', '\\'];

/// `isFilesystemBrowseQuery`: algo que se puede ir a mirar.
fn es_ruta(q: &str) -> bool {
    let unidad = q.as_bytes().get(1) == Some(&b':') && q.starts_with(|c: char| c.is_alphabetic());
    q.starts_with('/') || q.starts_with("~/") || q.starts_with("\\\\") || unidad
}

/// La carpeta y lo que sigue: `~/pro` es `~/` y `pro`.
fn partir(q: &str) -> (&str, &str) {
    q.split_at(q.rfind(BARRAS).map_or(0, |i| i + 1))
}

fn arriba(carpeta: &str) -> Option<&str> {
    let sin = carpeta.trim_end_matches(BARRAS);
    let (arriba, ultimo) = partir(sin);
    (!arriba.is_empty() && !ultimo.is_empty()).then_some(arriba)
}

fn con_barra(ruta: &str) -> String {
    let barra = if ruta.contains('\\') && !ruta.contains('/') {
        '\\'
    } else {
        '/'
    };
    match ruta.ends_with(BARRAS) {
        true => ruta.to_owned(),
        false => format!("{ruta}{barra}"),
    }
}

impl Carpetas {
    /// Las de adentro que coinciden con lo escrito, y si alguna se llama justo así.
    fn visibles(&self, q: &str) -> (Vec<&(String, String)>, bool) {
        let (dir, resto) = partir(q);
        let Some((_, Ok(f))) = self.leida.as_ref().filter(|(d, _)| d == dir) else {
            return (Vec::new(), false);
        };
        let busca = resto.to_lowercase();
        let ocultas = resto.starts_with('.');
        let mut todas: Vec<_> = f
            .entries
            .iter()
            .filter(|(n, _)| ocultas || !n.starts_with('.'))
            .filter_map(|e| Some((e.0.to_lowercase().find(&busca)?, e)))
            .collect();
        // Primero las que empiezan así.
        todas.sort_by_key(|(donde, _)| *donde > 0);
        let justo = f.entries.iter().any(|(n, _)| n == resto);
        (todas.into_iter().map(|(_, e)| e).collect(), justo)
    }

    /// Si lo escrito es una carpeta que todavía no existe. `None`: no se sabe.
    pub fn hay_que_crearla(&self, q: &str) -> Option<bool> {
        let (dir, resto) = partir(q);
        let (_, leida) = self.leida.as_ref().filter(|(d, _)| d == dir)?;
        Some(match resto.is_empty() {
            true => leida.is_err(),
            false => !self.visibles(q).1,
        })
    }

    pub fn leyendo(&self) -> bool {
        self.leida.as_ref().is_none_or(|(d, _)| *d != self.pedida)
    }
}

impl App {
    /// El hilo nuevo que se está viendo.
    pub fn borrador(&self) -> Option<&Nuevo> {
        self.comp.estado(self.activo.as_ref()).nuevo.as_ref()
    }

    /// La PC y el proyecto de lo que se está viendo.
    pub fn proyecto_a_la_vista(&self) -> Option<(&str, &str)> {
        let key = self.activo.as_ref()?;
        let id = match self.borrador() {
            Some(n) => n.id(),
            None => match self.abierto().and_then(|a| a.proyeccion.as_ref()) {
                Some(p) => campo(&p.thread, "projectId"),
                None => &self.barra.fila_de(key)?.project_id,
            },
        };
        Some((&key.environment, id))
    }

    pub fn nombre_de_equipo(&self, entorno: &str) -> &str {
        let mut todos = self.servidores.iter();
        todos
            .find(|(id, _)| **id == *entorno)
            .map_or("", |(_, n)| n)
    }

    pub fn conectado(&self, entorno: &str) -> bool {
        let mut todos = self.barra.lado.environments.iter();
        todos.any(|e| *e.id == *entorno && e.link == Connection::Online)
    }

    /// El botón de la barra y ⌘N.
    pub fn hilo_nuevo(&mut self, tx: &mut Tx) {
        if self.servidores.is_empty() {
            return self.abrir_devices(true, tx);
        }
        if let Some((entorno, fila)) = self.proyecto_del_filtro() {
            return self.empezar_en(&entorno, fila, false, tx);
        }
        // Con un solo proyecto no hay nada que elegir.
        if let [(id, _)] = &self.servidores[..]
            && let Some([unico]) = self.nuevos.recuerdo.proyectos.get(&**id).map(|p| &p[..])
        {
            let (id, unico) = (id.clone(), unico.clone());
            // Puede haber otros desde la última vez.
            self.pedir_proyectos(&id);
            return self.empezar_en(&id, unico, false, tx);
        }
        self.elegir_proyecto(false, tx);
    }

    /// ⌘⇧N: otro en el proyecto que se está mirando.
    pub fn hilo_nuevo_aca(&mut self, tx: &mut Tx) {
        let aca = self.activo.as_ref().and_then(|k| {
            let (_, id) = self.proyecto_a_la_vista()?;
            let suyos = self.nuevos.recuerdo.proyectos.get(&*k.environment)?;
            let fila = suyos.iter().find(|p| campo(p, "id") == id)?;
            Some((k.environment.clone(), fila.clone()))
        });
        match aca {
            Some((entorno, fila)) => self.empezar_en(&entorno, fila, false, tx),
            None => self.hilo_nuevo(tx),
        }
    }

    /// Abre la hoja para elegir. `mover`: cambia el proyecto del borrador que se ve.
    pub fn elegir_proyecto(&mut self, mover: bool, tx: &mut Tx) {
        for (id, _) in self.servidores.clone() {
            self.pedir_proyectos(&id);
        }
        self.abrir_paleta(Hoja::Proyectos, mover, tx);
    }

    fn abrir_paleta(&mut self, hoja: Hoja, mover: bool, tx: &mut Tx) {
        self.comp.menu = None;
        self.nuevos.paleta = Some(Paleta {
            hoja: hoja.clone(),
            buscar: TextEdit::new(""),
            cursor: None,
            mover,
            ocupada: false,
            falla: None,
            ramas: self
                .borrador()
                .and_then(|n| n.ramas.clone())
                .unwrap_or_default(),
        });
        self.ir_a_hoja(hoja, tx);
    }

    fn ir_a_hoja(&mut self, hoja: Hoja, tx: &mut Tx) {
        if let Some(p) = &mut self.nuevos.paleta {
            let ruta = matches!(hoja, Hoja::Carpetas(_));
            p.hoja = hoja;
            p.falla = None;
            p.buscar.replace_text(if ruta { "~/" } else { "" });
            p.cursor = (!ruta).then_some(0);
            self.a_buscar(ELEGIR, tx);
        }
    }

    pub fn pedir_proyectos(&mut self, entorno: &Arc<str>) {
        if let Some(l) = self.enlaces.get(entorno) {
            self.comp.reconectar(entorno, l);
        }
        self.comp
            .preguntar_a(entorno, Tarea::Proyectos(entorno.clone()));
    }

    pub fn cerrar_paleta(&mut self, tx: &mut Tx) {
        if self.nuevos.paleta.take().is_some() && !self.sin_destino() {
            self.a_escribir(tx);
        }
    }

    /// Escape, o borrar sin nada escrito: a la hoja anterior.
    pub fn volver_en_paleta(&mut self, tx: &mut Tx) {
        let varias = self.servidores.len() > 1;
        match self.nuevos.paleta.as_ref().map(|p| &p.hoja) {
            Some(Hoja::Carpetas(_)) if varias => self.ir_a_hoja(Hoja::Equipos, tx),
            Some(Hoja::Carpetas(_) | Hoja::Equipos) => self.ir_a_hoja(Hoja::Proyectos, tx),
            _ => self.cerrar_paleta(tx),
        }
    }

    /// Lo que se ofrece, cada uno con el título que lleva arriba si empieza un grupo.
    pub fn renglones(&self) -> Vec<(Option<String>, Renglon)> {
        let Some(p) = &self.nuevos.paleta else {
            return Vec::new();
        };
        let q = p.buscar.text.trim().to_lowercase();
        match &p.hoja {
            Hoja::Proyectos => self.renglones_de_proyectos(&q),
            Hoja::Equipos => {
                let todos = self.servidores.iter();
                todos
                    .filter(|(_, n)| n.to_lowercase().contains(&q))
                    .enumerate()
                    .map(|(i, (id, n))| {
                        let titulo = (i == 0).then(|| "Add a project on".to_owned());
                        (titulo, Renglon::Equipo(id.clone(), n.clone()))
                    })
                    .collect()
            }
            Hoja::Carpetas(c) => {
                let q = p.buscar.text.as_str();
                let (dir, _) = partir(q);
                // `~/` no dice qué hay arriba: lo dice la ruta que contestó el servidor.
                let de_verdad = match &c.leida {
                    Some((d, Ok(f))) if d == dir && arriba(dir).is_none() => f.path.as_str(),
                    _ => dir,
                };
                let subir = arriba(de_verdad).map(|r| Renglon::Subir(r.to_owned()));
                let adentro = c.visibles(q).0.into_iter().map(|(n, r)| Renglon::Carpeta {
                    nombre: n.clone(),
                    ruta: r.clone(),
                });
                subir
                    .into_iter()
                    .chain(adentro)
                    .map(|r| (None, r))
                    .collect()
            }
            Hoja::Ramas => {
                let todas = p.ramas.iter();
                todas
                    .filter(|r| r.name.to_lowercase().contains(&q))
                    .enumerate()
                    .map(|(i, r)| {
                        let titulo = (i == 0).then(|| "New worktree from".to_owned());
                        (titulo, Renglon::Rama(r.clone()))
                    })
                    .collect()
            }
        }
    }

    fn renglones_de_proyectos(&self, q: &str) -> Vec<(Option<String>, Renglon)> {
        let r = &self.nuevos.recuerdo;
        let mut equipos: Vec<_> = self.servidores.iter().collect();
        // La PC del último elegido va primero.
        equipos.sort_by_key(|(id, _)| r.recientes.iter().position(|(e, _)| **e == **id));
        equipos.sort_by_key(|(id, _)| !r.recientes.iter().any(|(e, _)| **e == **id));
        let varias = equipos.len() > 1;
        let mut out = Vec::new();
        for (id, nombre) in equipos {
            let suyos = r.proyectos.get(&**id).into_iter().flatten();
            let mut suyos: Vec<_> = suyos
                .filter(|p| {
                    let ruta = campo(p, "workspaceRoot").trim_end_matches(BARRAS);
                    let donde =
                        format!("{} {} {nombre}", campo(p, "title"), partir(ruta).1).to_lowercase();
                    q.split_whitespace().all(|palabra| donde.contains(palabra))
                })
                .collect();
            suyos.sort_by_cached_key(|p| {
                let titulo = campo(p, "title").to_lowercase();
                (r.puesto(id, campo(p, "id")), titulo)
            });
            for (i, p) in suyos.into_iter().enumerate() {
                let titulo = if varias { nombre.as_str() } else { "Projects" };
                out.push((
                    (i == 0).then(|| titulo.to_owned()),
                    Renglon::Proyecto(id.clone(), p.clone()),
                ));
            }
        }
        if q.is_empty() {
            out.push((None, Renglon::Sumar));
        }
        out
    }

    /// El borrador de ese proyecto que ya tenga algo escrito.
    pub fn con_borrador(&self, entorno: &str, proyecto: &str) -> bool {
        self.borrador_de(entorno, proyecto)
            .is_some_and(|k| self.comp.estado(Some(&k)).con_algo())
    }

    fn borrador_de(&self, entorno: &str, proyecto: &str) -> Option<ThreadKey> {
        let mut todos = self.comp.nuevos();
        todos
            .find(|(k, n)| {
                // Uno que se está creando ya no se toca.
                *k.environment == *entorno
                    && n.id() == proyecto
                    && self.comp.estado(Some(k)).envios.is_empty()
            })
            .map(|(k, _)| k.clone())
    }

    pub fn escribio_en_paleta(&mut self) {
        let Some(p) = &mut self.nuevos.paleta else {
            return;
        };
        p.falla = None;
        p.cursor = (!matches!(p.hoja, Hoja::Carpetas(_))).then_some(0);
        match &p.hoja {
            Hoja::Carpetas(_) => self.mirar_carpeta(),
            Hoja::Ramas => {
                let busca = p.buscar.text.trim().to_owned();
                if let (Some(key), Some(n)) = (self.activo.clone(), self.borrador()) {
                    let carpeta = n.raiz().to_owned();
                    let entorno = key.environment.clone();
                    self.comp.preguntar_a(
                        &entorno,
                        Tarea::Ramas {
                            key,
                            carpeta,
                            busca,
                        },
                    );
                }
            }
            _ => {}
        }
    }

    /// Pide lo que hay en la carpeta escrita, si no es la que ya se pidió.
    fn mirar_carpeta(&mut self) {
        let Some(Paleta {
            hoja: Hoja::Carpetas(c),
            buscar,
            ..
        }) = &mut self.nuevos.paleta
        else {
            return;
        };
        let (dir, _) = partir(&buscar.text);
        if !es_ruta(&buscar.text) || c.pedida == dir {
            return;
        }
        c.pedida = dir.to_owned();
        let (entorno, ruta) = (c.entorno.clone(), c.pedida.clone());
        self.comp
            .preguntar_a(&entorno.clone(), Tarea::Mirar { entorno, ruta });
    }

    fn mover_en_paleta(&mut self, cuanto: isize, tx: &mut Tx) {
        let cuantos = self.renglones().len();
        let Some(p) = &mut self.nuevos.paleta else {
            return;
        };
        if cuantos == 0 {
            return;
        }
        p.cursor = match (p.cursor, cuanto > 0) {
            (None, true) => Some(0),
            // Buscando una carpeta, desde la primera se vuelve a la ruta.
            (None | Some(0), false) if matches!(p.hoja, Hoja::Carpetas(_)) => None,
            (c, _) => Some(
                c.unwrap_or(0)
                    .saturating_add_signed(cuanto)
                    .min(cuantos - 1),
            ),
        };
        if let Some(c) = p.cursor {
            tx.scroll_into_view(format!("elegir-{c}"));
        }
    }

    pub fn tecla_en_paleta(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(p) = &self.nuevos.paleta else {
            return false;
        };
        let carpetas = matches!(p.hoja, Hoja::Carpetas(_));
        match &ev.key {
            Key::Down => self.mover_en_paleta(1, tx),
            Key::Up => self.mover_en_paleta(-1, tx),
            Key::PageDown => self.mover_en_paleta(8, tx),
            Key::PageUp => self.mover_en_paleta(-8, tx),
            Key::Escape => self.volver_en_paleta(tx),
            Key::Backspace if p.buscar.text.is_empty() => self.volver_en_paleta(tx),
            Key::Enter if tx.key_repeat() => {}
            Key::Enter if carpetas && (ev.mods.cmd || p.cursor.is_none()) => self.sumar_carpeta(),
            Key::Enter => {
                let cual = p.cursor.and_then(|c| self.renglones().into_iter().nth(c));
                if let Some((_, r)) = cual {
                    self.elegir_renglon(r, tx);
                }
            }
            Key::Tab if carpetas => {
                let unica = match &self.renglones()[..] {
                    [.., (_, r @ Renglon::Carpeta { .. })] => {
                        let cuantas = self.renglones();
                        let carpetas = cuantas
                            .iter()
                            .filter(|(_, r)| matches!(r, Renglon::Carpeta { .. }));
                        (carpetas.count() == 1).then(|| r.clone())
                    }
                    _ => None,
                };
                if let Some(r) = unica {
                    self.elegir_renglon(r, tx);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn elegir_renglon(&mut self, r: Renglon, tx: &mut Tx) {
        let Some(p) = &mut self.nuevos.paleta else {
            return;
        };
        if p.ocupada {
            return;
        }
        match r {
            Renglon::Proyecto(entorno, fila) => {
                let mover = p.mover;
                self.empezar_en(&entorno, fila, mover, tx);
            }
            Renglon::Sumar => match &self.servidores[..] {
                [(unica, _)] => {
                    let unica = unica.clone();
                    self.buscar_carpeta(unica, tx);
                }
                _ => self.ir_a_hoja(Hoja::Equipos, tx),
            },
            Renglon::Equipo(entorno, _) => self.buscar_carpeta(entorno, tx),
            Renglon::Subir(ruta) => self.entrar_en(&ruta),
            Renglon::Carpeta { nombre, .. } => {
                let ruta = format!("{}{nombre}", partir(&p.buscar.text).0);
                self.entrar_en(&con_barra(&ruta));
            }
            Renglon::Rama(rama) => {
                let desde_remoto = self
                    .comp_config()
                    .zip(self.borrador())
                    .is_some_and(|(c, n)| c.worktrees_from_origin(Some(&n.proyecto)));
                self.elegir_carpeta(Workspace::Worktree {
                    from_origin: desde_remoto && !rama.is_remote,
                    base: rama.name,
                });
                self.cerrar_paleta(tx);
            }
        }
    }

    fn comp_config(&self) -> Option<Arc<t3_actions::Config>> {
        self.comp.config(&self.activo.as_ref()?.environment)
    }

    fn entrar_en(&mut self, ruta: &str) {
        if let Some(p) = &mut self.nuevos.paleta {
            p.buscar.replace_text(ruta);
            p.cursor = None;
            p.falla = None;
        }
        self.mirar_carpeta();
    }

    fn buscar_carpeta(&mut self, entorno: Arc<str>, tx: &mut Tx) {
        let inicio = self.comp.config(&entorno).and_then(|c| {
            let base = c.settings["addProjectBaseDirectory"].as_str()?.trim();
            es_ruta(base).then(|| con_barra(base))
        });
        let hoja = Hoja::Carpetas(Carpetas {
            entorno,
            pedida: String::new(),
            leida: None,
        });
        self.ir_a_hoja(hoja, tx);
        self.entrar_en(&inicio.unwrap_or_else(|| "~/".into()));
    }

    /// Suma la carpeta escrita como proyecto.
    pub fn sumar_carpeta(&mut self) {
        let Some(p) = &mut self.nuevos.paleta else {
            return;
        };
        let Hoja::Carpetas(c) = &p.hoja else { return };
        let ruta = p.buscar.text.trim().to_owned();
        if p.ocupada {
            return;
        }
        if !es_ruta(&ruta) {
            p.falla = Some("Type a full path, like ~/projects/app.".into());
            return;
        }
        // Sin saber si existe, no se crea nada: lo dice el servidor.
        let crear = c.hay_que_crearla(&ruta) == Some(true);
        let entorno = c.entorno.clone();
        p.falla = None;
        p.ocupada = true;
        let hay = self.comp.preguntar_a(
            &entorno.clone(),
            Tarea::Sumar {
                entorno,
                ruta,
                crear,
            },
        );
        if !hay && let Some(p) = &mut self.nuevos.paleta {
            p.ocupada = false;
            p.falla = Some("This server is not connected.".into());
        }
    }

    /// Abre el borrador de ese proyecto. Si tenía uno sin mandar, vuelve a ese. Con `mover`, lo escrito
    /// en el que se está viendo va al proyecto nuevo.
    pub fn empezar_en(&mut self, entorno: &Arc<str>, fila: Arc<Value>, mover: bool, tx: &mut Tx) {
        if self.devices.abierta {
            self.abrir_devices(false, tx);
        }
        self.nuevos.paleta = None;
        let id = campo(&fila, "id").to_owned();
        self.nuevos.recuerdo.uso(entorno, &id);
        self.nuevos.guardar();
        let previo = self.modelo_previo();
        let suyo = self.borrador_de(entorno, &id);
        let ocupado = suyo
            .as_ref()
            .is_some_and(|k| self.comp.estado(Some(k)).con_algo());
        let lleva = mover && !ocupado && self.escrito().con_algo() && suyo != self.activo;
        let key = if lleva && let Some(viejo) = self.activo.clone() {
            if let Some(vacio) = suyo {
                self.comp.sacar_borrador(&vacio);
            }
            let mut e = self.comp.sacar_borrador(&viejo).unwrap_or_default();
            if viejo.environment != *entorno {
                // Otra PC tiene otros agentes.
                e.sin_elegir();
                self.comp.mudar_adjuntos(&viejo.environment, &mut e);
            }
            e.error = None;
            e.nuevo = Some(Nuevo::en(fila, previo));
            let key = ThreadKey {
                environment: entorno.clone(),
                thread: viejo.thread,
            };
            self.comp.poner_borrador(key.clone(), e);
            self.hilos.retain(|a| a.key != key);
            key
        } else if let Some(suyo) = suyo {
            let e = self.comp.estado_mut(Some(&suyo));
            if !e.con_algo() && self.activo.as_ref() != Some(&suyo) {
                // Vacío: vale lo que diga la configuración ahora.
                e.sin_elegir();
                e.nuevo = Some(Nuevo::en(fila, previo));
            }
            suyo
        } else {
            let key = ThreadKey {
                environment: entorno.clone(),
                thread: t3_wire::new_id().into(),
            };
            let mut nuevo = Estado::default();
            nuevo.nuevo = Some(Nuevo::en(fila, previo));
            self.comp.poner_borrador(key.clone(), nuevo);
            key
        };
        self.comp.guardar();
        self.barra.cursor = None;
        self.poner_activo(key);
        self.anotar(tx);
        if !self.angosta() {
            tx.focus_when_shown(ESCRIBIR, false);
        }
        tx.request_poll();
    }

    /// El modelo que pasa al hilo nuevo si el proyecto no tiene el suyo.
    fn modelo_previo(&self) -> Option<Selection> {
        match self.borrador() {
            Some(n) => n.previo.clone(),
            None => self.comp.datos.eleccion.clone().map(|s| {
                let de = self.activo.as_ref().map_or("", |k| &k.environment);
                self.comp.sin_lugar(de, s)
            }),
        }
        .or_else(|| Selection::read(self.nuevos.recuerdo.modelo.as_ref()?))
    }

    pub fn recordar_modelo(&mut self, s: &Selection) {
        self.nuevos.recuerdo.modelo = Some(s.json());
        self.nuevos.guardar();
    }

    pub fn elegir_carpeta(&mut self, donde: Workspace) {
        self.comp.menu = None;
        if let Some(n) = &mut self.escrito_mut().nuevo {
            n.carpeta = Some(donde);
            n.elegida = true;
            self.comp.guardar();
        }
    }

    /// Una copia aparte, de la rama principal.
    pub fn elegir_copia(&mut self) {
        let config = self.comp_config();
        let Some(n) = self.borrador() else { return };
        let Some(rama) = n.ramas.iter().flatten().next() else {
            return;
        };
        let del_remoto = config.is_some_and(|c| c.worktrees_from_origin(Some(&n.proyecto)));
        let donde = Workspace::Worktree {
            from_origin: del_remoto && !rama.is_remote,
            base: rama.name.clone(),
        };
        self.elegir_carpeta(donde);
    }

    pub fn elegir_rama(&mut self, tx: &mut Tx) {
        self.abrir_paleta(Hoja::Ramas, false, tx);
    }

    pub fn llegaron_proyectos(&mut self, entorno: &str, filas: Vec<Arc<Value>>) {
        let r = &mut self.nuevos.recuerdo;
        if r.proyectos.get(entorno) != Some(&filas) {
            r.proyectos.insert(entorno.to_owned(), filas);
            self.nuevos.guardar();
            self.iconos.vencer(entorno);
            self.rehacer_filtro();
        }
    }

    fn llego(&mut self, v: Vuelta, tx: &mut Tx) {
        match v {
            Vuelta::Proyectos(entorno, Ok(todos)) => {
                let filas = todos.into_iter().map(|p| Arc::new(p.row)).collect();
                self.llegaron_proyectos(&entorno, filas);
            }
            // Se sigue ofreciendo lo que se conocía.
            Vuelta::Proyectos(_, Err(_)) => {}
            Vuelta::Carpeta {
                entorno,
                ruta,
                como,
            } => {
                if let Some(Paleta {
                    hoja: Hoja::Carpetas(c),
                    ..
                }) = &mut self.nuevos.paleta
                    && c.entorno == entorno
                    && c.pedida == ruta
                {
                    c.leida = Some((ruta, como.map_err(|e| e.to_string())));
                }
            }
            Vuelta::Sumado(entorno, como) => self.sumado(entorno, como, tx),
            Vuelta::Ramas { key, busca, ramas } => {
                if let Some(p) = &mut self.nuevos.paleta
                    && p.hoja == Hoja::Ramas
                    && self.activo.as_ref() == Some(&key)
                    && p.buscar.text.trim() == busca
                {
                    p.ramas = ramas;
                }
            }
            _ => {}
        }
    }

    fn sumado(
        &mut self,
        entorno: Arc<str>,
        como: Result<Project, t3_actions::Failure>,
        tx: &mut Tx,
    ) {
        let proyecto = match como {
            Ok(p) => Arc::new(p.row),
            Err(por) => {
                if let Some(p) = &mut self.nuevos.paleta {
                    p.ocupada = false;
                    p.falla = Some(por.to_string());
                }
                return;
            }
        };
        let suyos = self
            .nuevos
            .recuerdo
            .proyectos
            .entry(entorno.to_string())
            .or_default();
        if !suyos.iter().any(|p| p["id"] == proyecto["id"]) {
            suyos.push(proyecto.clone());
        }
        // Si se cerró la hoja mientras tanto, el proyecto queda y no se cambia de lugar.
        match self.nuevos.paleta.as_ref().map(|p| p.mover) {
            Some(mover) => self.empezar_en(&entorno, proyecto, mover, tx),
            None => self.nuevos.guardar(),
        }
    }
}

/// Lo que llegó para elegir, y los borradores que ya son hilos.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let llegado = std::mem::take(&mut s.comp.para_nuevo);
    let mut cambio = !llegado.is_empty();
    for v in llegado {
        s.llego(v, tx);
    }
    // Lo creó otro intento, o la app se cerró justo después de crearlo.
    let ya: Vec<ThreadKey> = s
        .comp
        .nuevos()
        .map(|(k, _)| k)
        .filter(|k| s.titulo(k).is_some())
        .cloned()
        .collect();
    for k in ya {
        s.comp.ya_existe(&k);
    }
    for k in std::mem::take(&mut s.comp.lanzados) {
        cambio = true;
        s.hilos.retain(|a| a.key != k);
        if s.activo.as_ref() == Some(&k) {
            s.poner_activo(k);
            s.anotar(tx);
        }
    }
    cambio
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rutas() {
        assert_eq!(partir("~/pro"), ("~/", "pro"));
        assert_eq!(partir("C:\\u\\pro"), ("C:\\u\\", "pro"));
        assert_eq!(arriba("/a/b/"), Some("/a/"));
        assert_eq!(arriba("/a/"), Some("/"));
        assert_eq!((arriba("/"), arriba("~/")), (None, None));
        assert_eq!(con_barra("C:\\u"), "C:\\u\\");
        assert_eq!(con_barra("/a/"), "/a/");
        assert!(es_ruta("~/") && es_ruta("/") && es_ruta("D:") && !es_ruta("atlas"));
    }

    #[test]
    fn carpetas_de_una_carpeta() {
        let entradas = ["Atlas", "beta-atlas", ".oculta", "otra"];
        let c = Carpetas {
            entorno: "e".into(),
            pedida: "~/".into(),
            leida: Some((
                "~/".into(),
                Ok(Folder {
                    path: "/u/yo".into(),
                    entries: entradas
                        .map(|n| (n.to_owned(), format!("/u/yo/{n}")))
                        .into(),
                }),
            )),
        };
        let nombres =
            |q: &str| -> Vec<String> { c.visibles(q).0.iter().map(|(n, _)| n.clone()).collect() };
        assert_eq!(nombres("~/"), ["Atlas", "beta-atlas", "otra"]);
        assert_eq!(nombres("~/atl"), ["Atlas", "beta-atlas"]);
        assert_eq!(nombres("~/.o"), [".oculta"]);
        assert!(nombres("/otro/lado").is_empty());
        assert_eq!(c.hay_que_crearla("~/otra"), Some(false));
        assert_eq!(c.hay_que_crearla("~/nueva"), Some(true));
        assert_eq!(c.hay_que_crearla("~/"), Some(false));
        assert_eq!(c.hay_que_crearla("~/otra/"), None, "todavía no se la miró");
    }

    #[test]
    fn el_ultimo_va_primero() {
        let mut r = Recuerdo::default();
        r.uso("e", "a");
        r.uso("e", "b");
        r.uso("e", "a");
        assert_eq!(r.recientes.len(), 2);
        assert!(r.puesto("e", "a") < r.puesto("e", "b"));
        assert_eq!(r.puesto("otro", "a"), usize::MAX);
    }

    #[test]
    fn un_borrador_se_guarda_y_vuelve() {
        let mut n = Nuevo::en(
            Arc::new(serde_json::json!({ "id": "p", "title": "Atlas" })),
            Some(Selection::new("a", "b")),
        );
        n.averiguado(Some((Workspace::Project, Vec::new())));
        // Lo que dijo el servidor se vuelve a preguntar; lo elegido, no.
        assert_eq!(Nuevo::leer(n.guardado()).carpeta, None);
        let copia = Workspace::Worktree {
            base: "main".into(),
            from_origin: true,
        };
        (n.carpeta, n.elegida) = (Some(copia.clone()), true);
        let vuelve = serde_json::to_string(&n.guardado()).unwrap();
        let mut vuelve = Nuevo::leer(serde_json::from_str(&vuelve).unwrap());
        vuelve.averiguado(Some((Workspace::Project, Vec::new())));
        assert_eq!(vuelve.carpeta, Some(copia));
        assert_eq!((vuelve.id(), &vuelve.previo), ("p", &n.previo));
    }
}
