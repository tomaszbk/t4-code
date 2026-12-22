//! Ver en la lista solo los hilos de algunos proyectos, como `SidebarProjectScopeMenu.tsx` de T3 Code
//! (MIT). Cómo se juntan los proyectos sigue a `projectGrouping.ts`: el mismo repositorio en varias
//! PCs es uno solo.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{Key, KeyEvent, TextEdit, Tx};
use serde_json::Value;
use t3_state::shell::time;
use t3_state::sidebar::{Section, Sidebar};

use crate::app::App;
use crate::barra;
use crate::compositor::ESCRIBIR;
use crate::nuevo::{Renglon as DeNuevo, campo};

pub const BUSCAR: &str = "filtro-buscar";
/// Con menos filas que estas en Settled se piden más solas.
const POCAS: usize = 10;

/// Un proyecto: servidor e id.
pub type De = (String, String);

/// Un renglón del filtro, con todos los proyectos que junta.
#[derive(Clone, Debug, PartialEq)]
pub struct Proyecto {
    pub clave: String,
    pub nombre: String,
    pub de: Vec<De>,
    fijado: bool,
    usado: i64,
}

pub struct Abierto {
    pub buscar: TextEdit,
    pub mirado: usize,
}

#[derive(Default)]
pub struct Filtro {
    /// Los elegidos, por clave. Uno que ya no está se guarda igual: puede volver.
    pub elegidos: Vec<String>,
    pub todos: Vec<Proyecto>,
    pub abierto: Option<Abierto>,
    /// Recién se tocó el botón: su ayuda no sale hasta que el puntero se vaya y vuelva.
    pub callada: bool,
    cerrado: f64,
    /// Lo que había en Settled cuando se pidieron más: si no cambió, no se insiste.
    pedidas: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Renglon<'a> {
    Sumar,
    Todos,
    Uno(&'a Proyecto),
}

impl Filtro {
    /// Los elegidos que existen.
    pub fn puestos(&self) -> impl Iterator<Item = &Proyecto> {
        self.todos
            .iter()
            .filter(|p| self.elegidos.contains(&p.clave))
    }

    pub fn renglones(&self) -> Vec<Renglon<'_>> {
        let q = self.abierto.as_ref().map_or("", |a| a.buscar.text.trim());
        let q = q.to_lowercase();
        let suyos = self.todos.iter();
        let suyos = suyos.filter(|p| p.nombre.to_lowercase().contains(&q));
        let siempre = q.is_empty().then_some([Renglon::Sumar, Renglon::Todos]);
        siempre
            .into_iter()
            .flatten()
            .chain(suyos.map(Renglon::Uno))
            .collect()
    }
}

/// `deriveLogicalProjectKey`.
fn clave_de(entorno: &str, fila: &Value) -> String {
    if fila["isScratch"] == true {
        return "scratch".into();
    }
    let repo = &fila["repositoryIdentity"];
    let suya = repo["origin"]["canonicalKey"]
        .as_str()
        .or_else(|| repo["canonicalKey"].as_str());
    match suya.filter(|k| !k.is_empty()) {
        Some(k) => k.to_owned(),
        None => format!("{entorno}:{}", campo(fila, "id")),
    }
}

/// `deriveProjectGroupLabel`: el nombre que comparten, o el del repositorio.
fn nombre_de(filas: &[&Value]) -> String {
    let unico = |de: &dyn Fn(&Value) -> Option<String>| {
        let mut todos = filas.iter().filter_map(|f| de(f)).filter(|n| !n.is_empty());
        let primero = todos.next()?;
        todos.all(|n| n == primero).then_some(primero)
    };
    let repo = |f: &Value| {
        let r = &f["repositoryIdentity"];
        let de = if r["origin"].is_object() {
            &r["origin"]
        } else {
            r
        };
        de["displayName"].as_str().map(str::to_owned)
    };
    let propio = filas
        .iter()
        .find(|f| f["hasCustomTitle"] == true)
        .map(|f| campo(f, "title").to_owned());
    if filas.len() == 1 {
        return campo(filas[0], "title").to_owned();
    }
    propio
        .or_else(|| unico(&|f| Some(campo(f, "title").to_owned())))
        .or_else(|| unico(&repo))
        .unwrap_or_else(|| campo(filas[0], "title").to_owned())
}

/// Los proyectos de todas las PCs, juntos: primero los fijados y después los usados hace menos.
fn juntar(proyectos: &[(&str, &[Arc<Value>])], usados: &HashMap<De, i64>) -> Vec<Proyecto> {
    let mut grupos: Vec<(String, Vec<&Value>, Vec<De>)> = Vec::new();
    let mut donde: HashMap<String, usize> = HashMap::new();
    for (entorno, filas) in proyectos {
        for fila in *filas {
            let clave = clave_de(entorno, fila);
            let n = *donde.entry(clave.clone()).or_insert_with(|| {
                grupos.push((clave, Vec::new(), Vec::new()));
                grupos.len() - 1
            });
            grupos[n].1.push(fila);
            grupos[n]
                .2
                .push(((*entorno).to_owned(), campo(fila, "id").to_owned()));
        }
    }
    let mut out: Vec<_> = grupos
        .into_iter()
        .map(|(clave, filas, de)| {
            let hilos = de.iter().filter_map(|d| usados.get(d)).max().copied();
            let suyo = || {
                let cambios = filas.iter().map(|f| time::parse(campo(f, "updatedAt")));
                cambios.flatten().max().unwrap_or_default()
            };
            Proyecto {
                clave,
                nombre: nombre_de(&filas),
                fijado: filas.iter().any(|f| !f["pinnedAt"].is_null()),
                usado: hilos.unwrap_or_else(suyo),
                de,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (!a.fijado, -a.usado)
            .cmp(&(!b.fijado, -b.usado))
            .then_with(|| a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase()))
    });
    out
}

/// La lista con las filas de esos proyectos nada más.
pub fn dejar(lado: &Sidebar, solo: &HashSet<De>) -> Sidebar {
    let mut lado = lado.clone();
    for s in &mut lado.shelves {
        s.rows
            .retain(|r| solo.contains(&(r.key.environment.to_string(), r.project_id.clone())));
    }
    lado
}

impl App {
    /// Rehace los proyectos que se pueden elegir, y la lista si cambió lo que deja ver.
    pub fn rehacer_filtro(&mut self) {
        let mut usados: HashMap<De, i64> = HashMap::new();
        for r in self.barra.lado.shelves.iter().flat_map(|s| &s.rows) {
            let de = (r.key.environment.to_string(), r.project_id.clone());
            let mas_nuevo = usados.entry(de).or_default();
            *mas_nuevo = (*mas_nuevo).max(r.at.unwrap_or_default());
        }
        let suyos = &self.nuevos.recuerdo.proyectos;
        let proyectos: Vec<_> = self
            .servidores
            .iter()
            .filter_map(|(id, _)| Some((&**id, suyos.get(&**id)?.as_slice())))
            .collect();
        let mut todos = juntar(&proyectos, &usados);
        if self.filtro.abierto.is_some() {
            // Con el menú abierto nada cambia de lugar bajo el puntero.
            let antes = &self.filtro.todos;
            let lugar = |p: &Proyecto| antes.iter().position(|a| a.clave == p.clave);
            todos.sort_by_key(|p| lugar(p).unwrap_or(usize::MAX));
        }
        self.filtro.todos = todos;
        let solo: HashSet<De> = self.filtro.puestos().flat_map(|p| p.de.clone()).collect();
        self.barra.filtrar((!solo.is_empty()).then_some(solo));
    }

    pub fn abrir_filtro(&mut self, tx: &mut Tx) {
        for (id, _) in self.servidores.clone() {
            self.pedir_proyectos(&id);
        }
        self.rehacer_filtro();
        let todos = self.filtro.renglones();
        // Se abre parado en el primero que esté puesto.
        let mirado = todos.iter().position(|r| match r {
            Renglon::Uno(p) => self.filtro.elegidos.contains(&p.clave),
            _ => false,
        });
        self.filtro.abierto = Some(Abierto {
            buscar: TextEdit::new(""),
            mirado: mirado.unwrap_or(1),
        });
        self.filtro.callada = true;
        tx.focus_when_shown(BUSCAR, false);
        tx.scroll_into_view(format!("filtro-{}", mirado.unwrap_or(1)));
    }

    pub fn cerrar_filtro(&mut self, tx: &mut Tx) {
        self.filtro.cerrado = self.reloj;
        if self.filtro.abierto.take().is_some() && !self.sin_destino() {
            tx.focus(ESCRIBIR, false);
        }
    }

    pub fn puntero_en_filtro(&mut self, encima: bool) {
        // Al cerrarse el menú, el puntero que ya estaba encima vuelve a entrar: no cuenta.
        let recien = self.reloj < self.filtro.cerrado + 0.3;
        if self.filtro.abierto.is_none() && !(encima && recien) {
            self.filtro.callada = false;
        }
    }

    pub fn escribio_en_filtro(&mut self) {
        if let Some(a) = &mut self.filtro.abierto {
            a.mirado = usize::from(a.buscar.text.trim().is_empty());
        }
    }

    pub fn filtrar(&mut self, claves: Vec<String>, tx: &mut Tx) {
        self.filtro.elegidos = claves;
        self.filtro.pedidas = None;
        self.rehacer_filtro();
        self.barra.cursor = None;
        tx.scroll_to_y("barra-rollo", 0.0);
        self.anotar(tx);
    }

    /// `sumar`: con mayúsculas, se agrega o se saca y el menú sigue abierto.
    pub fn elegir_en_filtro(&mut self, n: usize, sumar: bool, tx: &mut Tx) {
        let clave = match self.filtro.renglones().get(n) {
            None => return,
            Some(Renglon::Sumar) => {
                self.filtro.abierto = None;
                self.elegir_proyecto(false, tx);
                return self.elegir_renglon(DeNuevo::Sumar, tx);
            }
            Some(Renglon::Todos) => None,
            Some(Renglon::Uno(p)) => Some(p.clave.clone()),
        };
        match clave {
            Some(k) if sumar => {
                let mut elegidos = self.filtro.elegidos.clone();
                match elegidos.iter().position(|e| *e == k) {
                    Some(i) => drop(elegidos.remove(i)),
                    None => elegidos.push(k),
                }
                self.filtrar(elegidos, tx);
            }
            uno => {
                self.filtrar(uno.into_iter().collect(), tx);
                self.cerrar_filtro(tx);
            }
        }
    }

    pub fn tecla_en_filtro(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let cuantos = self.filtro.renglones().len();
        let Some(a) = &mut self.filtro.abierto else {
            return false;
        };
        let n = a.mirado;
        match &ev.key {
            Key::Enter if tx.key_repeat() => return true,
            Key::Enter if ev.mods.cmd || ev.mods.ctrl || ev.mods.alt => return true,
            Key::Enter => {
                // Con mayúsculas solo se suman proyectos.
                let uno = matches!(self.filtro.renglones().get(n), Some(Renglon::Uno(_)));
                if uno || !ev.mods.shift {
                    self.elegir_en_filtro(n, ev.mods.shift, tx);
                }
                return true;
            }
            Key::Escape | Key::Tab => {
                self.cerrar_filtro(tx);
                return true;
            }
            _ if cuantos == 0 => return matches!(ev.key, Key::Up | Key::Down),
            // Da la vuelta, como en T3.
            Key::Down => a.mirado = (n + 1) % cuantos,
            Key::Up => a.mirado = (n + cuantos - 1) % cuantos,
            Key::PageDown => a.mirado = (n + 8).min(cuantos - 1),
            Key::PageUp => a.mirado = n.saturating_sub(8),
            _ => return false,
        }
        tx.scroll_into_view(format!("filtro-{}", a.mirado));
        true
    }

    /// Con un solo proyecto a la vista, un hilo nuevo va ahí: en la PC del que se está mirando si es
    /// de ese proyecto (`resolveScopedNewThreadProjectRef`).
    pub fn proyecto_del_filtro(&self) -> Option<(Arc<str>, Arc<Value>)> {
        let mut puestos = self.filtro.puestos();
        let (Some(p), None) = (puestos.next(), puestos.next()) else {
            return None;
        };
        let visto = self.proyecto_a_la_vista();
        let del_visto = |d: &&De| visto.is_some_and(|(e, id)| *d.0 == *e && *d.1 == *id);
        let (entorno, id) = p.de.iter().find(del_visto).or(p.de.first())?;
        let suyos = self.nuevos.recuerdo.proyectos.get(entorno)?;
        let fila = suyos.iter().find(|f| campo(f, "id") == id)?;
        Some((entorno.as_str().into(), fila.clone()))
    }

    /// El hilo que se abrió no entra en el filtro: se vuelven a ver todos.
    pub fn mostrar_aunque_no_entre(&mut self, tx: &mut Tx) {
        let buscando = !self.barra.buscar.text.trim().is_empty();
        if let Some(k) = &self.activo
            && !buscando
            && self.barra.tapado(k)
        {
            self.filtrar(Vec::new(), tx);
        }
    }

    /// Las viejas de Settled vienen de a páginas y de todos los proyectos: si del elegido llegaron
    /// pocas, se piden más.
    pub fn completar_filtro(&mut self) {
        let Some(ahora) = self.barra.settled_a_medias(POCAS) else {
            return;
        };
        if self.filtro.pedidas.replace(ahora) != Some(ahora) {
            self.pedir_mas();
        }
    }

    /// Qué decir si del filtro no queda ninguno arriba.
    pub fn filtro_vacio(&self) -> String {
        let cerrados = self
            .barra
            .filas
            .iter()
            .any(|f| matches!(f, barra::Fila::Seccion(Section::Settled, n, _) if *n > 0));
        let puestos: Vec<_> = self.filtro.puestos().collect();
        match (&puestos[..], cerrados) {
            ([p], true) => format!("No active threads in {}", p.nombre),
            ([p], false) => format!("No threads in {} yet", p.nombre),
            (_, true) => "No active threads in these projects".into(),
            (_, false) => "No threads in these projects yet".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(id: &str, titulo: &str, mas: Value) -> Arc<Value> {
        let mut v = json!({ "id": id, "title": titulo, "workspaceRoot": "/x" });
        let todo = mas.as_object().unwrap().clone();
        v.as_object_mut().unwrap().extend(todo);
        Arc::new(v)
    }

    #[test]
    fn el_mismo_repositorio_es_uno_solo() {
        let repo = |n: &str| json!({ "repositoryIdentity": { "canonicalKey": n, "displayName": "yo/Atlas" } });
        let a = [p("1", "atlas", repo("g/atlas")), p("2", "relay", json!({}))];
        let b = [
            p("9", "atlas-dos", repo("g/atlas")),
            p("8", "relay", json!({})),
        ];
        let todos = juntar(&[("a", &a), ("b", &b)], &HashMap::new());
        let dicen: Vec<_> = todos.iter().map(|t| (&*t.nombre, t.de.len())).collect();
        assert_eq!(dicen, [("relay", 1), ("relay", 1), ("yo/Atlas", 2)]);
    }

    #[test]
    fn primero_los_fijados_y_despues_los_usados() {
        let a = [
            p(
                "1",
                "uno",
                json!({ "updatedAt": "2026-01-02T00:00:00.000Z" }),
            ),
            p(
                "2",
                "dos",
                json!({ "updatedAt": "2026-01-03T00:00:00.000Z" }),
            ),
            p(
                "3",
                "tres",
                json!({ "pinnedAt": "2026-01-01T00:00:00.000Z" }),
            ),
        ];
        let usados = HashMap::from([(("a".to_owned(), "1".to_owned()), i64::MAX)]);
        let todos = juntar(&[("a", &a)], &usados);
        let dicen: Vec<_> = todos.iter().map(|t| &*t.nombre).collect();
        assert_eq!(dicen, ["tres", "uno", "dos"]);
    }
}
