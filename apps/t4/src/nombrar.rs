//! Los menús que se abren al escribir `/`, `@` y `$`. Se dibujan en `nombrar_ver.rs`; qué se ofrece y
//! en qué orden lo deciden `t3_actions::{slash, mentions}`.
//!
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/chat/{useComposerTriggerState,
//! useComposerMenuItems,composerMenuHighlight,composerCommandKey,ChatComposer,AddSecretDialog}.ts*`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rune::{Key, KeyEvent, SecretInput, SecretString, TextEdit, Tx, WakeKey};
use serde_json::Value;
use t3_actions::config::{ProviderCommand, Skill};
use t3_actions::mentions::{self, Entry, Kind, Named, ThreadName, Trigger};
use t3_actions::slash::{self, SlashItem, SlashPlace};
use t3_actions::{Config, Failure};
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::compositor::{ESCRIBIR, Menu};
use crate::fichas;
use crate::nombre_modelo;
use crate::nuevo::campo;
use crate::obrero::{Tarea, Vuelta};

const DESPERTAR: WakeKey = WakeKey::new(0x7434_0030);
/// `PROJECT_PATH_SEARCH_DEBOUNCE_MS`.
const PAUSA: f64 = 0.12;
/// `PROVIDER_WORKSPACE_SNAPSHOT_TTL_MS`: cada cuánto se vuelve a mirar qué skills tiene una carpeta.
const FRESCO: f64 = 300.0;
pub const VALOR: &str = "clave-valor";
pub const NOMBRE: &str = "clave-nombre";

/// Algo del menú.
#[derive(Clone, Debug, PartialEq)]
pub enum Opcion {
    /// `/model`.
    Modelo,
    /// `/secret`.
    Clave,
    /// `/fork`.
    Bifurcar,
    /// `/clear`.
    DeCero,
    Comando(ProviderCommand),
    Skill(Skill),
    Hilo(ThreadName),
    /// Un modelo que se nombra, no que se elige.
    UnModelo {
        agente: String,
        modelo: String,
        driver: String,
        nombre: String,
        de: String,
    },
    Proyecto {
        titulo: String,
        ruta: String,
    },
    Archivo(Entry),
}

impl Opcion {
    pub fn id(&self) -> String {
        match self {
            Opcion::Modelo => "/model".into(),
            Opcion::Clave => "/secret".into(),
            Opcion::Bifurcar => "/fork".into(),
            Opcion::DeCero => "/clear".into(),
            Opcion::Comando(c) => format!("/{}", c.name),
            Opcion::Skill(s) => format!("skill-{}", s.name),
            Opcion::Hilo(h) => format!("hilo-{}", h.id),
            Opcion::UnModelo { agente, modelo, .. } => format!("modelo-{agente}-{modelo}"),
            Opcion::Proyecto { ruta, .. } => format!("proyecto-{ruta}"),
            Opcion::Archivo(e) => format!("archivo-{}", e.path),
        }
    }
}

/// Lo que se encontró en una carpeta.
#[derive(Default)]
struct Archivos {
    carpeta: String,
    busca: String,
    todos: Vec<Entry>,
}

/// Una clave que se está sumando al mensaje. No pasa por el borrador.
pub struct NuevaClave {
    pub key: ThreadKey,
    pub valor: SecretInput,
    pub nombre: TextEdit,
    /// Lo escribió la persona: ya no se cambia solo.
    pub tocado: bool,
    pub guardando: bool,
    pub falla: Option<String>,
}

#[derive(Default)]
pub struct Nombrar {
    de: Option<ThreadKey>,
    abierto: Option<Trigger>,
    /// Se cerró con Escape: no se vuelve a abrir en el mismo lugar.
    descartado: Option<Trigger>,
    pub opciones: Vec<Opcion>,
    /// La opción marcada, y con qué búsqueda se la marcó.
    marcada: Option<(String, String)>,
    archivos: Archivos,
    /// Lo último que se pidió, `(carpeta, búsqueda)`, y si todavía no contestaron.
    pedido: Option<(String, String)>,
    esperando: bool,
    pedir_en: Option<f64>,
    /// Cuándo se miró cada carpeta por última vez, y si ya contestaron.
    catalogos: HashMap<(String, String), (f64, bool)>,
    /// Con qué se calcularon las opciones.
    firma: Option<(Trigger, usize, u64, usize)>,
    version: u64,
    /// A qué servidores ya se les preguntó por sus proyectos.
    pidio: Vec<Arc<str>>,
    pub clave: Option<NuevaClave>,
}

impl Nombrar {
    pub fn que(&self) -> Option<Kind> {
        self.abierto.as_ref().map(|t| t.kind)
    }

    /// La posición de la opción marcada: la primera, si no se eligió otra para esta búsqueda.
    pub fn cual(&self) -> usize {
        let busca = self.abierto.as_ref().map(|t| &t.query);
        let marcada = self.marcada.as_ref().filter(|(_, b)| Some(b) == busca);
        marcada
            .and_then(|(id, _)| self.opciones.iter().position(|o| o.id() == *id))
            .unwrap_or(0)
    }

    pub fn marcar(&mut self, n: usize) {
        if let (Some(o), Some(t)) = (self.opciones.get(n), &self.abierto) {
            self.marcada = Some((o.id(), t.query.clone()));
        }
    }

    fn cerrar(&mut self) {
        self.abierto = None;
        self.opciones.clear();
        self.firma = None;
        self.pedir_en = None;
    }

    /// Qué decir cuando no hay nada para elegir.
    pub fn sin_nada(&self) -> &'static str {
        let mirando = self.catalogos.values().any(|(_, listo)| !listo);
        match self.que() {
            Some(Kind::Path) if self.esperando || self.pedir_en.is_some() => {
                "Searching workspace files..."
            }
            Some(Kind::Path) => "No matching files or folders.",
            _ if mirando => "Searching workspace skills...",
            Some(Kind::Skill) => "No skills found. Try / to browse provider commands.",
            _ => "No matching command.",
        }
    }
}

impl App {
    /// Mira qué hay antes del cursor y pone el menú al día. `escribio`: cambió el texto. Mover el
    /// cursor cierra un menú, pero no abre otro.
    pub fn poner_menciones(&mut self, escribio: bool, tx: &mut Tx) {
        let t = &self.escrito().texto;
        let (focus, solo) = (t.focus, t.range().0 == t.range().1);
        let aca = (solo && self.activo.is_some())
            .then(|| mentions::trigger(&t.text, focus, fichas::piso(t)))
            .flatten();
        let n = &mut self.comp.nombra;
        if n.de != self.activo {
            n.de = self.activo.clone();
            n.descartado = None;
            n.cerrar();
        }
        let mismo = |a: &Option<Trigger>| match (a, &aca) {
            (Some(a), Some(b)) => a.is_same(b),
            _ => false,
        };
        let descartado = mismo(&n.descartado);
        if !descartado {
            n.descartado = None;
        }
        let abre = !descartado && (escribio || mismo(&n.abierto));
        let Some(aca) = aca.filter(|_| abre) else {
            if n.abierto.is_some() {
                n.cerrar();
            }
            return;
        };
        n.abierto = Some(aca.clone());
        self.pedir_menciones(&aca, tx);
        let config = self.config_de_aca();
        let firma = (
            aca.clone(),
            config.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize),
            self.comp.nombra.version,
            self.proyectos_de_aca().map_or(0, Vec::len),
        );
        if self.comp.nombra.firma.as_ref() != Some(&firma) {
            self.comp.nombra.opciones = match aca.kind {
                Kind::Path => self.que_nombrar(&aca.query),
                _ => self.que_mandar(&aca, config.as_deref()),
            };
            self.comp.nombra.firma = Some(firma);
        }
    }

    fn proyectos_de_aca(&self) -> Option<&Vec<Arc<Value>>> {
        let suyos = &self.nuevos.recuerdo.proyectos;
        suyos.get(&*self.activo.as_ref()?.environment)
    }

    /// Dónde se buscan archivos y skills: donde trabaja el agente o, si no empezó, en el proyecto.
    fn carpeta_de_aca(&self) -> Option<String> {
        let a = self.abierto()?;
        if !a.carpeta.is_empty() {
            return Some(a.carpeta.clone());
        }
        let proyecto = match self.borrador() {
            Some(n) => &n.proyecto,
            None => {
                let id = campo(&a.proyeccion.as_ref()?.thread, "projectId");
                let mut suyos = self.proyectos_de_aca()?.iter();
                suyos.find(|p| campo(p, "id") == id)?
            }
        };
        let raiz = campo(proyecto, "workspaceRoot");
        (!raiz.is_empty()).then(|| raiz.to_owned())
    }

    fn config_de_aca(&self) -> Option<Arc<Config>> {
        self.comp.config(&self.activo.as_ref()?.environment)
    }

    /// Pide lo que haga falta de la carpeta: archivos después de una pausa, o las skills.
    fn pedir_menciones(&mut self, t: &Trigger, tx: &mut Tx) {
        let Some(entorno) = self.activo.as_ref().map(|k| k.environment.clone()) else {
            return;
        };
        if self.proyectos_de_aca().is_none() && !self.comp.nombra.pidio.contains(&entorno) {
            self.comp.nombra.pidio.push(entorno.clone());
            self.pedir_proyectos(&entorno);
        }
        let Some(carpeta) = self.carpeta_de_aca() else {
            return;
        };
        if t.kind == Kind::Path {
            let quiere = (carpeta, t.query.trim().to_owned());
            let n = &mut self.comp.nombra;
            if n.archivos.carpeta != quiere.0 && !n.archivos.todos.is_empty() {
                n.archivos = Archivos::default();
                n.version += 1;
            }
            if n.pedido.as_ref() != Some(&quiere) {
                n.pedido = Some(quiere);
                n.pedir_en = Some(self.reloj + PAUSA);
                n.esperando = false;
                tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(PAUSA + 0.005));
            }
            return;
        }
        let Some(p) = &self.comp.datos.proveedor else {
            return;
        };
        let clave = (p.instance.clone(), carpeta.clone());
        let visto = self.comp.nombra.catalogos.get(&clave);
        if visto.is_some_and(|(cuando, _)| self.reloj < cuando + FRESCO) {
            return;
        }
        let agente = p.instance.clone();
        if self
            .comp
            .preguntar_a(&entorno, Tarea::Skills { agente, carpeta })
        {
            let nuevo = (self.reloj, false);
            self.comp.nombra.catalogos.insert(clave, nuevo);
        }
    }

    /// Lo de `/` y `$`.
    fn que_mandar(&self, t: &Trigger, config: Option<&Config>) -> Vec<Opcion> {
        let (Some(a), Some(p)) = (self.abierto(), &self.comp.datos.proveedor) else {
            return Vec::new();
        };
        let carpeta = self.carpeta_de_aca();
        let cwd = carpeta.as_deref();
        if t.kind == Kind::Skill {
            let todas = slash::skills(p, cwd, &t.query);
            return todas.into_iter().map(Opcion::Skill).collect();
        }
        let e = self.escrito();
        let turno = &self.comp.datos.turno;
        let empezo = a.proyeccion.as_ref().is_some_and(|p| !p.runs.is_empty());
        let lugar = SlashPlace {
            cwd,
            at_start: t.at_start(&e.texto.text),
            can_compact: empezo
                && turno.active.is_none()
                && e.adjuntos.is_empty()
                && e.texto.text[t.range.end..].trim().is_empty(),
            can_store_secret: e.nuevo.is_none() && config.is_some_and(|c| c.stores_secrets),
            can_fork: self.puede_bifurcar() && e.solo_texto(),
            can_clear: self.puede_de_cero(),
        };
        let todo = slash::menu(p, lugar, &t.query).into_iter();
        let con_skills = self.ajustes.pref.show_skills_in_slash_menu;
        let todo = todo.filter(|i| con_skills || !matches!(i, SlashItem::Skill(_)));
        todo.map(|i| match i {
            SlashItem::Model => Opcion::Modelo,
            SlashItem::Secret => Opcion::Clave,
            SlashItem::Fork => Opcion::Bifurcar,
            SlashItem::Clear => Opcion::DeCero,
            SlashItem::Command(c) => Opcion::Comando(c),
            SlashItem::Skill(s) => Opcion::Skill(s),
        })
        .collect()
    }

    /// Lo de `@`: hilos, modelos, proyectos y archivos, en ese orden.
    fn que_nombrar(&self, busca: &str) -> Vec<Opcion> {
        let Some(key) = &self.activo else {
            return Vec::new();
        };
        let hilos = self.lista.as_ref().map(|l| l.titles(&key.environment));
        let hilos = hilos.unwrap_or_default().into_iter();
        let hilos = hilos
            .filter(|(id, ..)| *id != key.thread)
            .map(|(id, title, at)| ThreadName {
                id: id.to_string(),
                title,
                at,
            })
            .collect();
        let mut todo: Vec<Opcion> = mentions::threads(hilos, busca)
            .into_iter()
            .map(Opcion::Hilo)
            .collect();
        let modelos = mentions::models(&self.comp.datos.proveedores, busca).into_iter();
        todo.extend(modelos.map(|(p, m)| Opcion::UnModelo {
            agente: p.instance.clone(),
            modelo: m.slug.clone(),
            driver: p.driver.clone(),
            nombre: nombre_modelo::corto(m, &p.driver),
            de: m.group.clone().unwrap_or_else(|| p.name.clone()),
        }));
        let proyectos =
            mentions::projects(self.proyectos_de_aca().map_or(&[], Vec::as_slice), busca);
        todo.extend(proyectos.into_iter().map(|p| Opcion::Proyecto {
            titulo: campo(p, "title").to_owned(),
            ruta: campo(p, "workspaceRoot").to_owned(),
        }));
        let archivos = self.comp.nombra.archivos.todos.iter().cloned();
        todo.extend(archivos.map(Opcion::Archivo));
        todo
    }

    /// Las teclas del menú abierto. `None`: no son para él.
    pub fn tecla_de_menciones(&mut self, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        self.poner_menciones(false, tx);
        let n = &mut self.comp.nombra;
        let abierto = n.abierto.clone()?;
        let m = &ev.mods;
        let suelta = !m.shift && !m.cmd && !m.ctrl;
        let cuantas = n.opciones.len();
        match ev.key {
            Key::Escape => {
                n.descartado = Some(abierto);
                n.cerrar();
            }
            Key::Down if suelta && !m.alt && cuantas > 0 => n.marcar((n.cual() + 1) % cuantas),
            Key::Up if suelta && !m.alt && cuantas > 0 => {
                n.marcar((n.cual() + cuantas - 1) % cuantas)
            }
            Key::Enter | Key::Tab if suelta && cuantas > 0 => {
                let cual = n.cual();
                self.elegir_mencion(cual, tx);
                return Some(true);
            }
            _ => return None,
        }
        if let Some(o) = n.opciones.get(n.cual()) {
            tx.scroll_into_view(format!("mencion-{}", o.id()));
        }
        Some(true)
    }

    pub fn elegir_mencion(&mut self, cual: usize, tx: &mut Tx) {
        self.poner_menciones(false, tx);
        let n = &self.comp.nombra;
        let (Some(t), Some(que)) = (n.abierto.clone(), n.opciones.get(cual).cloned()) else {
            return;
        };
        // Los archivos que se ven pueden ser los de la búsqueda anterior.
        if matches!(que, Opcion::Archivo(_)) && n.archivos.busca != t.query.trim() {
            return;
        }
        self.comp.nombra.cerrar();
        let texto = &mut self.escrito_mut().texto;
        let mut tramo = t.range;
        // Lo que se pone termina en un espacio: que no queden dos.
        let hace = matches!(
            que,
            Opcion::Modelo | Opcion::Clave | Opcion::Bifurcar | Opcion::DeCero
        );
        if !hace && texto.text[tramo.end..].starts_with(' ') {
            tramo.end += 1;
        }
        let nombrado = match que {
            Opcion::Modelo | Opcion::Clave | Opcion::Bifurcar | Opcion::DeCero => {
                texto.set_selection(tramo.start, tramo.end);
                texto.insert("");
                self.escribio();
                match que {
                    Opcion::Modelo if self.comp.menu != Some(Menu::Modelo) => {
                        self.abrir_menu(Menu::Modelo, tx);
                    }
                    Opcion::Clave => self.abrir_clave(tx),
                    Opcion::Bifurcar => self.bifurcar_la_ultima(),
                    Opcion::DeCero => self.poner_de_cero(true),
                    _ => {}
                }
                return;
            }
            Opcion::Comando(c) => {
                texto.set_selection(tramo.start, tramo.end);
                texto.insert(&format!("/{} ", c.name));
                return self.escribio();
            }
            Opcion::Skill(s) => {
                let id = slash::skill_text(&s).trim_end().to_owned();
                fichas::meter(texto, tramo, id, &s.title);
                return self.escribio();
            }
            Opcion::Hilo(ThreadName { id, title, .. }) => Named::Thread { id, title },
            Opcion::UnModelo {
                agente: instance,
                modelo: model,
                nombre,
                ..
            } => {
                let id = Named::Model { instance, model }.text();
                fichas::meter(texto, tramo, id, &nombre);
                return self.escribio();
            }
            Opcion::Proyecto { ruta, .. } => Named::File(ruta),
            Opcion::Archivo(e) => Named::File(e.path),
        };
        fichas::meter(texto, tramo, nombrado.text(), nombrado.label());
        self.escribio();
    }

    // ---- /secret ----

    fn abrir_clave(&mut self, tx: &mut Tx) {
        let Some(key) = self.activo.clone() else {
            return;
        };
        self.comp.nombra.clave = Some(NuevaClave {
            key,
            valor: SecretInput::empty().single_line(),
            nombre: TextEdit::new(""),
            tocado: false,
            guardando: false,
            falla: None,
        });
        tx.focus_when_shown(VALOR, false);
    }

    pub fn cerrar_clave(&mut self, tx: &mut Tx) {
        if self.comp.nombra.clave.take().is_some() {
            tx.focus(ESCRIBIR, false);
        }
    }

    /// Un renglón `NOMBRE=valor` trae el nombre puesto.
    pub fn cambio_clave(&mut self) {
        if let Some(c) = &mut self.comp.nombra.clave {
            c.falla = None;
            if !c.tocado {
                let nombre = c.valor.expose_secret(|v| partir(v).0.to_owned());
                c.nombre.replace_text(nombre);
            }
        }
    }

    /// Por qué no se puede usar ese nombre.
    pub fn problema_de_nombre(&self) -> Option<&'static str> {
        let nombre = self.comp.nombra.clave.as_ref()?.nombre.text.trim();
        let repetido = |id: &str| matches!(fichas::que_es(id), Some(Named::Secret { name, .. }) if name == nombre);
        if nombre.is_empty() {
            None
        } else if !mentions::is_secret_name(nombre) {
            Some("Use letters, digits and underscores, starting with a letter or underscore.")
        } else if self.escrito().texto.pills().any(|(_, id)| repetido(id)) {
            Some("This message already has a key with that name.")
        } else {
            None
        }
    }

    pub fn clave_completa(&self) -> bool {
        let lista = |c: &NuevaClave| {
            !c.guardando
                && !c.nombre.text.trim().is_empty()
                && c.valor.expose_secret(|v| !partir(v).1.is_empty())
        };
        self.comp.nombra.clave.as_ref().is_some_and(lista) && self.problema_de_nombre().is_none()
    }

    pub fn guardar_clave(&mut self) {
        if !self.clave_completa() {
            return;
        }
        let Some(c) = &mut self.comp.nombra.clave else {
            return;
        };
        let valor = c.valor.expose_secret(|v| SecretString::from(partir(v).1));
        c.valor.set_revealed(false);
        c.falla = None;
        let tarea = Tarea::GuardarClave {
            key: c.key.clone(),
            nombre: c.nombre.text.trim().to_owned(),
            valor,
        };
        let key = c.key.clone();
        let pudo = self.comp.preguntar_a(&key.environment, tarea);
        if let Some(c) = &mut self.comp.nombra.clave {
            c.guardando = pudo;
            c.falla = (!pudo).then(|| "Environment disconnected".into());
        }
    }

    fn llego_clave(
        &mut self,
        key: ThreadKey,
        nombre: String,
        como: Result<String, Failure>,
        tx: &mut Tx,
    ) {
        let abierta = self.comp.nombra.clave.as_mut();
        let abierta = abierta.filter(|c| c.key == key && c.guardando);
        match como {
            Ok(file) => {
                // Aunque se haya cerrado: ya quedó guardada, y sin nombrarla no serviría.
                let cerrar = abierta.is_some();
                let que = Named::Secret { name: nombre, file };
                let t = &mut self.comp.estado_mut(Some(&key)).texto;
                let (a, b) = t.range();
                fichas::meter(t, a..b, que.text(), que.label());
                self.comp.guardar();
                if cerrar {
                    self.cerrar_clave(tx);
                }
            }
            Err(e) => {
                if let Some(c) = abierta {
                    c.guardando = false;
                    c.falla = Some(e.to_string());
                }
            }
        }
    }
}

/// El nombre y el valor de un renglón `NOMBRE=valor`, como los de un `.env`.
fn partir(v: &str) -> (&str, &str) {
    let v = v.trim();
    let linea = v.strip_prefix("export ").unwrap_or(v);
    match linea.split_once('=') {
        Some((nombre, valor)) if mentions::is_secret_name(nombre) && !valor.trim().is_empty() => {
            let valor = valor.trim();
            let comillas = |c| valor.strip_prefix(c)?.strip_suffix(c);
            let limpio = comillas('"').or_else(|| comillas('\'')).unwrap_or(valor);
            (nombre, limpio)
        }
        _ => ("", v),
    }
}

/// Lo que llegó del servidor y la búsqueda que esperaba la pausa.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let llego = std::mem::take(&mut s.comp.para_nombrar);
    let mut cambio = !llego.is_empty();
    for v in llego {
        match v {
            Vuelta::Archivos {
                carpeta,
                busca,
                como,
            } => {
                let n = &mut s.comp.nombra;
                if n.pedido.as_ref() == Some(&(carpeta.clone(), busca.clone())) {
                    n.esperando = false;
                    n.version += 1;
                    n.archivos = Archivos {
                        carpeta,
                        busca,
                        todos: como.unwrap_or_default(),
                    };
                }
            }
            Vuelta::Skills { agente, carpeta } => {
                if let Some(c) = s.comp.nombra.catalogos.get_mut(&(agente, carpeta)) {
                    c.1 = true;
                }
            }
            Vuelta::ClaveGuardada { key, nombre, como } => s.llego_clave(key, nombre, como, tx),
            _ => {}
        }
    }
    let n = &mut s.comp.nombra;
    if n.pedir_en.is_some_and(|t| s.reloj >= t) {
        n.pedir_en = None;
        if let (Some(key), Some((carpeta, busca))) = (&s.activo, n.pedido.clone()) {
            let entorno = key.environment.clone();
            let pudo = s
                .comp
                .preguntar_a(&entorno, Tarea::Archivos { carpeta, busca });
            s.comp.nombra.esperando = pudo;
        }
        cambio = true;
    } else if let Some(t) = n.pedir_en {
        tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(t - s.reloj + 0.005));
    }
    if s.comp.nombra.abierto.is_some() {
        let antes = s.comp.nombra.firma.clone();
        s.poner_menciones(false, tx);
        cambio |= antes != s.comp.nombra.firma;
    }
    cambio
}

#[cfg(test)]
mod tests {
    #[test]
    fn el_nombre_viene_con_la_clave() {
        let partir = super::partir;
        assert_eq!(partir(" abc=def== "), ("abc", "def=="));
        assert_eq!(partir("export A_B='x y'"), ("A_B", "x y"));
        assert_eq!(partir("sk-1=2"), ("", "sk-1=2"));
        assert_eq!(partir("abc="), ("", "abc="));
    }
}
