//! El ícono de cada proyecto, como en T3: el que se eligió a mano, el que hay en su carpeta, el que
//! tenga el mismo proyecto en otra computadora, y si no la sigla de color. Las imágenes quedan en el
//! disco, así que al abrir ya están.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use rune::{El, Icon, Image, ImageCache, SurfaceFit, el, icon, text};
use serde_json::{Value, json};
use t3_actions::Server;
use t3_state::sidebar::Connection;
use t3_state::{Link, LinkState};

use crate::almacen::{Almacen, leer};
use crate::app::App;
use crate::barra::{insignia, insignia_con};
use crate::borradores::Escritor;
use crate::filtro::De;
use crate::formato;
use crate::iconos;
use crate::nuevo::campo;
use crate::tema::{Tema, letra};

const ARCHIVO: &str = "project-icons.json";
const CARPETA: &str = "project-icons";
/// El lado más grande al que se dibuja.
const LADO: f32 = 16.0;
/// Uno más pesado no se guarda.
const TOPE: usize = 4 * 1024 * 1024;
/// Cada cuánto se vuelve a mirar si cambiaron, y cuánto se espera si algo salió mal.
const CADA: f64 = 30.0 * 60.0;
const DE_NUEVO: f64 = 60.0;

/// Los nombres de los colores, en el orden de `Tema::proyectos`.
#[rustfmt::skip]
const COLORES: [&str; 18] = [
    "gray", "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky",
    "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];

#[derive(Clone)]
enum Dibujo {
    Trazo(&'static Icon, usize),
    Emoji(String),
    Letras(String, usize),
    Imagen(Image),
}

enum Aviso {
    Proyectos(Arc<str>, Vec<Arc<Value>>),
    /// El archivo donde quedó, o que ese proyecto no tiene.
    Icono(De, Option<String>),
    Fin(Arc<str>, bool),
}

/// La última vez que se le preguntó a un servidor.
struct Pregunta {
    cuando: f64,
    contesto: bool,
    /// Los proyectos que tenían hilos en la barra: uno archivado no viene en la respuesta.
    vistos: HashSet<String>,
}

pub struct Iconos {
    /// `servidor/proyecto` y su archivo.
    guardados: BTreeMap<String, String>,
    dibujos: HashMap<String, HashMap<String, Dibujo>>,
    /// Alguna imagen todavía se está leyendo.
    por_estar: bool,
    preguntado: HashMap<Arc<str>, Pregunta>,
    andando: HashSet<Arc<str>>,
    buzon: (Sender<Aviso>, Receiver<Aviso>),
    carpeta: Option<PathBuf>,
    escritor: Option<Escritor<BTreeMap<String, String>>>,
}

impl Default for Iconos {
    fn default() -> Self {
        Self {
            guardados: BTreeMap::new(),
            dibujos: HashMap::new(),
            por_estar: false,
            preguntado: HashMap::new(),
            andando: HashSet::new(),
            buzon: channel(),
            carpeta: None,
            escritor: None,
        }
    }
}

fn clave(entorno: &str, id: &str) -> String {
    format!("{entorno}/{id}")
}

/// El que se eligió a mano (`ProjectIconOverride`). De un dibujo de Lucide que no está
/// en la app queda el color, que es lo que muestra T3 en el teléfono.
fn elegido(fila: &Value) -> Option<Dibujo> {
    let i = &fila["projectIcon"];
    let color = || {
        let suyo = i["color"].as_str()?;
        COLORES.iter().position(|c| *c == suyo)
    };
    let letras = |de: &str| i[de].as_str().filter(|t| !t.trim().is_empty());
    match i["kind"].as_str()? {
        "emoji" => Some(Dibujo::Emoji(letras("emoji")?.to_owned())),
        "monogram" => Some(Dibujo::Letras(letras("text")?.to_owned(), color()?)),
        "lucide" => {
            if let Some(d) = i["name"].as_str().and_then(iconos::lucide) {
                return Some(Dibujo::Trazo(d, color()?));
            }
            let puestas = letras("monogramText").or_else(|| letras("monogram"));
            let sigla = || formato::sigla(campo(fila, "title"));
            let dice = puestas.map_or_else(sigla, str::to_owned);
            Some(Dibujo::Letras(dice, color()?))
        }
        _ => None,
    }
}

/// Le pone el nombre de lo que tiene adentro: si cambia, es otro archivo.
fn guardar(carpeta: &Path, bytes: &[u8]) -> Option<String> {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    let nombre = format!("{:016x}", h.finish());
    let ruta = carpeta.join(&nombre);
    if !ruta.exists() {
        std::fs::create_dir_all(carpeta).ok()?;
        let a_medias = carpeta.join(format!("{nombre}.part"));
        std::fs::write(&a_medias, bytes).ok()?;
        std::fs::rename(&a_medias, &ruta).ok()?;
    }
    Some(nombre)
}

/// `None` si no se pudo saber.
fn traer(server: &Server, fila: &Value, carpeta: &Path) -> Option<Option<String>> {
    let mut que = json!({ "_tag": "project-favicon", "cwd": campo(fila, "workspaceRoot") });
    if let Some(ruta) = fila["faviconPath"].as_str().filter(|r| !r.is_empty()) {
        que["path"] = ruta.into();
    }
    let u = server.asset_url(que).ok()?;
    let sesion = server.link().session();
    let camino = u.url.strip_prefix(sesion.base())?;
    if no_tiene(camino) {
        return Some(None);
    }
    let bytes = crate::hilo::bajar(&sesion, camino)?;
    if bytes.is_empty() || bytes.len() > TOPE {
        return Some(None);
    }
    guardar(carpeta, &bytes).map(Some)
}

/// Lo que contesta el servidor cuando en la carpeta no hay ninguno.
fn no_tiene(camino: &str) -> bool {
    let sin = camino.split(['?', '#']).next().unwrap_or_default();
    sin.rsplit('/').next() == Some("project-favicon-missing")
}

fn preguntar(
    link: Link,
    entorno: Arc<str>,
    a_la_vista: HashSet<String>,
    carpeta: PathBuf,
    sale: Sender<Aviso>,
    avisar: rune::Waker,
) {
    let server = Server::new(link.clone());
    let mandar = |a: Aviso| {
        let _ = sale.send(a);
        avisar();
    };
    let Ok(todos) = server.projects() else {
        return mandar(Aviso::Fin(entorno, false));
    };
    let mut filas: Vec<_> = todos.into_iter().map(|p| Arc::new(p.row)).collect();
    mandar(Aviso::Proyectos(entorno.clone(), filas.clone()));
    // Primero los que se están viendo en la barra.
    filas.sort_by_key(|f| !a_la_vista.contains(campo(f, "id")));
    let mut bien = true;
    for f in filas.iter().filter(|f| elegido(f).is_none()) {
        match traer(&server, f, &carpeta) {
            Some(hay) => {
                let de = (entorno.to_string(), campo(f, "id").to_owned());
                mandar(Aviso::Icono(de, hay));
            }
            // Con la conexión sana falló ese solo, como uno sin su carpeta: se insiste más adelante.
            None if matches!(link.state(), LinkState::Connected) => {}
            None => {
                bien = false;
                break;
            }
        }
    }
    mandar(Aviso::Fin(entorno, bien));
}

impl Iconos {
    pub fn conectar(&mut self, a: &Almacen, servidores: &[(Arc<str>, String)]) {
        let carpeta = a.raiz().join(CARPETA);
        self.guardados = leer(&a.raiz().join(ARCHIVO)).unwrap_or_default();
        // Los de una computadora que se sacó no se guardan más.
        self.guardados.retain(|k, _| {
            let mut suyas = servidores.iter();
            suyas.any(|(id, _)| k.strip_prefix(&**id).is_some_and(|r| r.starts_with('/')))
        });
        self.escritor = Escritor::nuevo(a, ARCHIVO).ok();
        // Los que ya no son de nadie.
        let usados: HashSet<&str> = self.guardados.values().map(String::as_str).collect();
        for e in std::fs::read_dir(&carpeta).into_iter().flatten().flatten() {
            if e.file_name().to_str().is_none_or(|n| !usados.contains(n)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        self.carpeta = Some(carpeta);
    }

    pub fn terminar_de_guardar(&mut self) {
        self.escritor = None;
    }

    fn anotar(&mut self, de: &De, archivo: Option<String>) -> bool {
        let k = clave(&de.0, &de.1);
        let antes = match archivo.clone() {
            Some(a) => self.guardados.insert(k, a),
            None => self.guardados.remove(&k),
        };
        if antes == archivo {
            return false;
        }
        if let Some(e) = &self.escritor {
            e.guardar(self.guardados.clone());
        }
        true
    }

    /// Cambiaron los proyectos de ese servidor: se le vuelve a preguntar.
    pub fn vencer(&mut self, entorno: &str) {
        self.preguntado.remove(entorno);
    }

    fn imagen(&self, c: Option<&ImageCache>, entorno: &str, id: &str) -> Option<Dibujo> {
        let archivo = self.guardados.get(&clave(entorno, id))?;
        let ruta = self.carpeta.as_ref()?.join(archivo);
        Some(Dibujo::Imagen(c?.file_scaled(ruta, LADO, 3.0)))
    }

    fn se_esta_leyendo(&self) -> bool {
        let todos = self.dibujos.values().flat_map(HashMap::values);
        todos
            .filter_map(|d| match d {
                Dibujo::Imagen(i) => Some(i),
                _ => None,
            })
            .any(|i| !i.is_ready() && i.error().is_none())
    }
}

impl App {
    /// Decide qué se dibuja para cada proyecto.
    pub fn rehacer_iconos(&mut self) {
        let suyos = &self.nuevos.recuerdo.proyectos;
        let imagenes = self.comp.imagenes.as_ref();
        let mut dibujos: HashMap<String, HashMap<String, Dibujo>> = HashMap::new();
        for p in &self.filtro.todos {
            let propio: Vec<Option<Dibujo>> =
                p.de.iter()
                    .map(|(entorno, id)| {
                        let mut filas = suyos.get(entorno)?.iter();
                        let fila = filas.find(|f| campo(f, "id") == id)?;
                        elegido(fila).or_else(|| self.iconos.imagen(imagenes, entorno, id))
                    })
                    .collect();
            let alguno = propio.iter().flatten().next().cloned();
            for ((entorno, id), d) in p.de.iter().zip(propio) {
                if let Some(d) = d.or_else(|| alguno.clone()) {
                    let de = dibujos.entry(entorno.clone()).or_default();
                    de.insert(id.clone(), d);
                }
            }
        }
        self.iconos.dibujos = dibujos;
        self.iconos.por_estar = self.iconos.se_esta_leyendo();
        // Las filas se guardan dibujadas.
        self.barra.version += 1;
    }

    pub fn poll_iconos(&mut self, lista: bool) -> bool {
        let mut cambio = false;
        while let Ok(a) = self.iconos.buzon.1.try_recv() {
            match a {
                Aviso::Proyectos(entorno, filas) => self.llegaron_proyectos(&entorno, filas),
                Aviso::Icono(de, archivo) => cambio |= self.iconos.anotar(&de, archivo),
                Aviso::Fin(entorno, bien) => {
                    self.iconos.andando.remove(&entorno);
                    if let Some(p) = self.iconos.preguntado.get_mut(&entorno) {
                        (p.cuando, p.contesto) = (self.reloj, bien);
                    }
                }
            }
        }
        if self.iconos.por_estar && !self.iconos.se_esta_leyendo() {
            cambio = true;
        }
        if cambio {
            self.rehacer_iconos();
        }
        self.preguntar_iconos(lista);
        cambio
    }

    /// Le pregunta a cada servidor conectado que haga falta.
    fn preguntar_iconos(&mut self, lista: bool) {
        let Some(carpeta) = self.iconos.carpeta.clone() else {
            return;
        };
        let lado = self.barra.lado.clone();
        for e in &lado.environments {
            if e.link != Connection::Online || self.iconos.andando.contains(&e.id) {
                continue;
            }
            let ids = || {
                let filas = lado.shelves.iter().flat_map(|s| &s.rows);
                filas
                    .filter(|r| r.key.environment == e.id)
                    .map(|r| r.project_id.clone())
                    .collect::<HashSet<_>>()
            };
            if let Some(p) = self.iconos.preguntado.get(&e.id) {
                let pasaron = self.reloj - p.cuando;
                // Un proyecto que se creó desde otro lado.
                let nuevo = || lista && !ids().is_subset(&p.vistos);
                if pasaron < DE_NUEVO || p.contesto && pasaron < CADA && !nuevo() {
                    continue;
                }
            }
            let Some(link) = self.enlaces.get(&e.id).cloned() else {
                continue;
            };
            let (id, vistos) = (e.id.clone(), ids());
            let primero = vistos.clone();
            let (sale, avisar) = (self.iconos.buzon.0.clone(), self.avisador());
            let carpeta = carpeta.clone();
            let va = std::thread::Builder::new()
                .name("t4-iconos".into())
                .spawn(move || preguntar(link, id, primero, carpeta, sale, avisar));
            let pregunta = Pregunta {
                cuando: self.reloj,
                contesto: false,
                vistos,
            };
            self.iconos.preguntado.insert(e.id.clone(), pregunta);
            if va.is_ok() {
                self.iconos.andando.insert(e.id.clone());
            }
        }
    }

    /// El cuadrito del proyecto: su ícono, o la sigla.
    pub fn icono_de(&self, entorno: &str, id: &str, nombre: &str, tam: f32, t: &Tema) -> El {
        let suyo = self.iconos.dibujos.get(entorno).and_then(|d| d.get(id));
        match suyo {
            Some(Dibujo::Imagen(m)) if m.is_ready() && m.error().is_none() => el()
                .size(tam, tam)
                .radius(tam * 0.25)
                .clip_rounded(tam * 0.25)
                .child(el().size(tam, tam).pixels_fit(m.pixels(), SurfaceFit::Fit)),
            Some(Dibujo::Trazo(d, n)) => icon(d, tam).color(t.proyecto_n(*n)),
            Some(Dibujo::Emoji(e)) => el()
                .size(tam, tam)
                .center()
                .child(text(e.clone()).font(letra(tam * 0.8, tam, 400.0))),
            Some(Dibujo::Letras(dice, n)) => insignia_con(dice.clone(), t.proyecto_n(*n), tam),
            _ => insignia(nombre, tam, t),
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::medir::Banco;
    use crate::pruebas::{clic, cuadros, nueva};
    use crate::{devices_pruebas, inventada};

    /// Cuatro cuadros de colores.
    const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><path fill="#e11" d="M0 0h1v1H0z"/><path fill="#1a1" d="M1 0h1v1H1z"/><path fill="#22f" d="M0 1h1v1H0z"/><path fill="#fa0" d="M1 1h1v1H1z"/></svg>"##;

    fn fila(id: &str, titulo: &str, repo: &str, icono: Value) -> Arc<Value> {
        let repo = json!({ "canonicalKey": repo, "displayName": titulo });
        Arc::new(
            json!({ "id": id, "title": titulo, "workspaceRoot": format!("/u/yo/{titulo}"),
                         "repositoryIdentity": repo, "projectIcon": icono }),
        )
    }

    /// Dos computadoras con el mismo proyecto, y otro que solo está en una.
    fn con_dos(nombre: &str, propio: Value) -> Banco {
        let casa = std::env::temp_dir().join(format!("t4-iconos-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&casa);
        nueva(|s| {
            s.servidores = vec![("a".into(), "Laptop".into()), ("b".into(), "Torre".into())];
            let almacen = Almacen::en(casa).unwrap();
            s.iconos.conectar(&almacen, &s.servidores);
            s.comp.imagenes = Some(ImageCache::new(Arc::new(|| {})));
            let p = &mut s.nuevos.recuerdo.proyectos;
            p.insert("a".into(), vec![fila("p", "atlas", "x/atlas", propio)]);
            let otros = vec![
                fila("q", "atlas", "x/atlas", Value::Null),
                fila("r", "relay", "x/relay", Value::Null),
            ];
            p.insert("b".into(), otros);
            let mut lado = inventada::variada(s.ahora_ms());
            for r in lado.shelves.iter_mut().flat_map(|e| &mut e.rows) {
                let r = Arc::make_mut(r);
                let de = match r.project == "relay" {
                    true => ("b", "r"),
                    false => ("a", "p"),
                };
                (r.key.environment, r.project_id) = (de.0.into(), de.1.into());
            }
            s.congelar(Arc::new(lado));
            s.rehacer_filtro();
        })
    }

    fn que(rt: &Banco, entorno: &str, id: &str) -> &'static str {
        let todos = &rt.state().iconos.dibujos;
        match todos.get(entorno).and_then(|d| d.get(id)) {
            None => "sigla",
            Some(Dibujo::Trazo(..)) => "trazo",
            Some(Dibujo::Emoji(_)) => "emoji",
            Some(Dibujo::Letras(..)) => "letras",
            Some(Dibujo::Imagen(i)) if i.is_ready() && i.error().is_none() => "imagen",
            Some(Dibujo::Imagen(_)) => "nada",
        }
    }

    fn llega(rt: &mut Banco, entorno: &str, id: &str, bytes: Option<&[u8]>) {
        let i = &rt.state().iconos;
        let archivo = bytes.map(|b| guardar(i.carpeta.as_ref().unwrap(), b).unwrap());
        let de = (entorno.to_owned(), id.to_owned());
        i.buzon.0.send(Aviso::Icono(de, archivo)).unwrap();
        for _ in 0..100 {
            rt.update(|_, tx| tx.request_poll());
            cuadros(rt, 1);
            if bytes.is_none() || !rt.state().iconos.por_estar {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cuadros(rt, 2);
    }

    #[test]
    fn el_que_llega_se_ve_y_vale_para_el_mismo_proyecto_en_otra_computadora() {
        let mut rt = con_dos("llega", Value::Null);
        assert_eq!(que(&rt, "a", "p"), "sigla");
        let antes = rt.state().barra.version;
        llega(&mut rt, "b", "q", Some(SVG));
        assert_eq!(que(&rt, "b", "q"), "imagen");
        assert_eq!(que(&rt, "a", "p"), "imagen", "es el mismo repositorio");
        assert_eq!(que(&rt, "b", "r"), "sigla");
        assert_ne!(rt.state().barra.version, antes, "las filas se redibujan");
        if std::env::var_os("T4_CAPTURAS").is_some() {
            devices_pruebas::guardar_foto(&mut rt, "iconos-proyecto");
            clic(&mut rt, "filtrar");
            devices_pruebas::guardar_foto(&mut rt, "iconos-proyecto-filtro");
        }

        // Al abrir de nuevo ya está, sin preguntarle a nadie.
        let archivo = rt.state().iconos.guardados["b/q"].clone();
        rt.update(|s, _| s.iconos.terminar_de_guardar());
        let carpeta = rt.state().iconos.carpeta.clone().unwrap();
        std::fs::write(carpeta.join("de-nadie"), "x").unwrap();
        let almacen = Almacen::en(carpeta.parent().unwrap().into()).unwrap();
        let mut otro = Iconos::default();
        otro.conectar(&almacen, &rt.state().servidores);
        assert_eq!(otro.guardados["b/q"], archivo);
        assert!(carpeta.join(&archivo).exists() && !carpeta.join("de-nadie").exists());
        otro.conectar(&almacen, &[]);
        assert!(otro.guardados.is_empty(), "esa computadora se sacó");

        // Lo borraron de la carpeta.
        llega(&mut rt, "b", "q", None);
        assert_eq!(que(&rt, "a", "p"), "sigla");
    }

    #[test]
    fn gana_el_elegido_a_mano_y_uno_que_no_se_entiende_no_rompe() {
        let mut rt = con_dos("elegido", json!({ "kind": "emoji", "emoji": "🚀" }));
        llega(&mut rt, "a", "p", Some(SVG));
        assert_eq!(que(&rt, "a", "p"), "emoji");
        llega(&mut rt, "b", "r", Some(b"esto no es una imagen"));
        assert_eq!(que(&rt, "b", "r"), "nada", "se dibuja la sigla");
    }

    #[test]
    fn los_elegidos_se_leen_de_todas_las_formas() {
        let de = |i: Value| match elegido(&json!({ "title": "Mi App", "projectIcon": i })) {
            None => "nada".to_owned(),
            Some(Dibujo::Emoji(e)) => e,
            Some(Dibujo::Trazo(d, n)) => format!("{} {n}", d.name),
            Some(Dibujo::Letras(t, n)) => format!("{t} {n}"),
            Some(Dibujo::Imagen(_)) => unreachable!(),
        };
        for (icono, es) in [
            (
                json!({ "kind": "lucide", "name": "message-square-dashed", "color": "gray" }),
                "message-square-dashed 0",
            ),
            (json!(null), "nada"),
            (json!({ "kind": "emoji", "emoji": "🚀" }), "🚀"),
            (
                json!({ "kind": "monogram", "text": "ZZ", "color": "rose" }),
                "ZZ 17",
            ),
            (
                json!({ "kind": "lucide", "name": "rocket", "color": "red" }),
                "MA 1",
            ),
            (
                json!({ "kind": "lucide", "name": "cohete", "color": "gray", "monogram": "Q" }),
                "Q 0",
            ),
            (
                json!({ "kind": "monogram", "text": "ZZ", "color": "otro" }),
                "nada",
            ),
            (json!({ "kind": "uno nuevo" }), "nada"),
        ] {
            assert_eq!(de(icono.clone()), es, "{icono}");
        }
        assert!(no_tiene("/api/assets/abc/project-favicon-missing?x=1"));
        assert!(!no_tiene("/api/assets/abc/favicon.svg"));
    }

    /// Deja dos proyectos en el servidor de prueba, uno con un ícono en su carpeta.
    #[test]
    #[ignore = "necesita un servidor de prueba"]
    fn iconos_en_vivo() {
        use crate::pruebas::con_servidor::{abrir_en, casa, esperar};
        let sesion = Almacen::en(casa()).unwrap().servidores().unwrap()[0].sesion();
        assert!(!sesion.base().contains("3773"));
        let server = Server::new(Link::open(sesion).unwrap());
        let mut ids = Vec::new();
        for (nombre, dibujo) in [("con-icono", Some(SVG)), ("sin-icono", None)] {
            let carpeta = casa().join(nombre);
            std::fs::create_dir_all(&carpeta).unwrap();
            if let Some(d) = dibujo {
                std::fs::write(carpeta.join("favicon.svg"), d).unwrap();
            }
            let p = server
                .add_project(carpeta.to_str().unwrap(), false)
                .unwrap();
            ids.push(p.id.to_string());
        }
        let _ = std::fs::remove_file(casa().join(ARCHIVO));
        let _ = std::fs::remove_dir_all(casa().join(CARPETA));
        let mut rt = abrir_en(&casa());
        let e = rt.state().servidores[0].0.to_string();
        esperar(&mut rt, "el ícono", |rt| que(rt, &e, &ids[0]) == "imagen");
        esperar(&mut rt, "el resto", |rt| {
            rt.state().iconos.andando.is_empty()
        });
        // Se mira lo guardado: las dos carpetas pueden ser del mismo repositorio.
        let guardados = &rt.state().iconos.guardados;
        assert!(guardados.contains_key(&clave(&e, &ids[0])));
        assert!(!guardados.contains_key(&clave(&e, &ids[1])));
        assert!(rt.state().iconos.preguntado.values().all(|p| p.contesto));
    }
}
