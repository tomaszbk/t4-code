//! Los archivos de la carpeta del hilo, en el panel de la derecha: el árbol, y una pestaña por
//! archivo abierto, que se puede editar. Acá se pide y se recuerda; se dibuja en `carpeta_ver.rs`.
//!
//! Comportamiento de `apps/web/src/components/files/` y `rightPanelStore.ts` de T3 Code (MIT).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rune::{Image, Key, KeyEvent, TextEdit, Tx, WakeKey};
use rune_kit::code_editor::{CodeLayoutHandle, SourceAnchor, line_col_to_byte};
use serde::{Deserialize, Serialize};
use serde_json::json;
use t3_actions::files::{self, Contents, Item, parent, revision};
use t3_actions::mentions::{Named, base_name};
use t3_actions::{Failure, Server};
use t3_state::sidebar::ThreadKey;

use crate::app::App;
use crate::archivos::Archivo;
use crate::barra_acciones::motivo;
use crate::cambios::natural;
use crate::compositor::ESCRIBIR;
use crate::fichas;
use crate::panel::Contenido;

const DESPERTAR: WakeKey = WakeKey::new(0x7434_0042);
/// Cuántas carpetas se piden a la vez.
const JUNTAS: usize = 4;
/// Al abrir una carpeta que solo tiene otra, se abre también esa, hasta acá.
const EN_FILA: usize = 16;
/// Cuánto se espera a que se deje de escribir: para buscar, y para guardar.
const PAUSA: f64 = 0.12;
const GUARDAR: f64 = 0.5;
/// Cada cuánto se prueba de nuevo lo que no se pudo guardar por un corte.
const REINTENTO: f64 = 2.0;
/// Dos clics más juntos que esto son uno doble.
const DOBLE: f64 = 0.4;
/// Con el programa por cerrarse, cuánto se espera a que termine de guardar.
const AL_CERRAR: Duration = Duration::from_secs(2);
/// Más que esto, dibujado como Markdown tarda demasiado.
const MARKDOWN: usize = 256 * 1024;
const NO_GUARDO: &str = "Could not save file";

pub const BUSCAR: &str = "archivos-buscar";
pub const CODIGO: &str = "archivo-codigo";

/// Lo que se recuerda entre una vez y otra.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Ajustes {
    pub sin_ajuste: bool,
    /// Los `.md` se ven dibujados, y no como texto.
    pub dibujado: bool,
    pub sin_arbol: bool,
    pub ancho_arbol: Option<f32>,
}

/// Una fila del árbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hoja {
    pub ruta: String,
    /// Con las carpetas que solo tienen otra adentro: `src/red`.
    pub dice: String,
    pub nivel: usize,
    pub carpeta: bool,
    pub ignorada: bool,
    pub abierta: bool,
}

/// Una carpeta de un servidor.
type Raiz = (Arc<str>, String);

/// El árbol de una carpeta. Solo se sabe lo que hay en las que se abrieron.
#[derive(Default)]
struct Arbol {
    listas: HashMap<String, Vec<Item>>,
    pidiendo: HashSet<String>,
    /// Se leyeron antes del último cambio.
    vencidas: HashSet<String>,
    fallas: HashMap<String, String>,
    abiertas: HashSet<String>,
    /// Recién abiertas: cuántas más se pueden abrir con cada una.
    en_fila: HashMap<String, usize>,
    /// Se pidió abrir todas: también las que vayan apareciendo.
    todas: bool,
}

impl Arbol {
    /// Las que se ven y todavía no se leyeron, de arriba para abajo.
    fn faltan(&self) -> Vec<String> {
        let mut v = Vec::new();
        let mut cola = VecDeque::from([""]);
        while let Some(r) = cola.pop_front() {
            let hay = self.listas.get(r);
            if (hay.is_none() && !self.fallas.contains_key(r)) || self.vencidas.contains(r) {
                v.push(r.to_owned());
            }
            let hijas = hay.into_iter().flatten().filter(|i| i.is_folder);
            cola.extend(
                hijas
                    .map(|i| &*i.path)
                    .filter(|p| self.abiertas.contains(*p)),
            );
        }
        v.retain(|r| !self.pidiendo.contains(r));
        v
    }

    fn abrir(&mut self, ruta: &str) {
        // Las que comparten su renglón también, o no se volverían a leer.
        let mut en = parent(ruta);
        while !en.is_empty() && self.abiertas.insert(en.into()) {
            en = parent(en);
        }
        if self.abiertas.insert(ruta.into()) {
            self.fallas.remove(ruta);
            self.en_fila.insert(ruta.into(), EN_FILA);
            self.seguir(ruta);
        }
    }

    /// Abre la única carpeta que hay en una recién abierta.
    fn seguir(&mut self, ruta: &str) {
        let Some(lista) = self.listas.get(ruta) else {
            return;
        };
        let Some(quedan) = self.en_fila.remove(ruta) else {
            return;
        };
        if let [unica] = &lista[..]
            && unica.is_folder
            && !unica.is_ignored
            && quedan > 0
        {
            let unica = unica.path.clone();
            if self.abiertas.insert(unica.clone()) {
                self.en_fila.insert(unica.clone(), quedan - 1);
                self.seguir(&unica);
            }
        }
    }

    fn llego(&mut self, ruta: &str, r: Result<Vec<Item>, String>) {
        self.pidiendo.remove(ruta);
        self.vencidas.remove(ruta);
        let mut lista = match r {
            Ok(l) => l,
            Err(por) => {
                self.fallas.insert(ruta.into(), por);
                return;
            }
        };
        self.fallas.remove(ruta);
        // Carpetas primero.
        lista.sort_by(|a, b| {
            let orden = b.is_folder.cmp(&a.is_folder);
            orden.then_with(|| natural(base_name(&a.path), base_name(&b.path)))
        });
        let ido = |r: &String| {
            let Some(resto) = r.strip_prefix(ruta) else {
                return false;
            };
            let resto = match ruta.is_empty() {
                true => resto,
                false => match resto.strip_prefix('/') {
                    Some(r) => r,
                    None => return false,
                },
            };
            let hija = resto.split('/').next().unwrap_or_default();
            let mut hijas = lista.iter().filter(|i| i.is_folder);
            !resto.is_empty() && !hijas.any(|i| base_name(&i.path) == hija)
        };
        self.listas.retain(|r, _| !ido(r));
        self.fallas.retain(|r, _| !ido(r));
        self.vencidas.retain(|r| !ido(r));
        self.abiertas.retain(|r| !ido(r));
        if self.todas {
            let mas = lista.iter().filter(|i| i.is_folder && !i.is_ignored);
            self.abiertas.extend(mas.map(|i| i.path.clone()));
        }
        self.listas.insert(ruta.into(), lista);
        self.seguir(ruta);
    }

    fn vencer(&mut self) {
        self.vencidas = self
            .listas
            .keys()
            .chain(self.fallas.keys())
            .cloned()
            .collect();
    }

    /// Las conocidas que se abren con el botón de abrir todas.
    fn abribles(&self) -> impl Iterator<Item = &str> {
        let todas = self.listas.values().flatten();
        todas
            .filter(|i| i.is_folder && !i.is_ignored)
            .map(|i| &*i.path)
    }

    fn todas_abiertas(&self) -> bool {
        let mut v = self.abribles().peekable();
        self.todas || (v.peek().is_some() && v.all(|r| self.abiertas.contains(r)))
    }
}

/// Las filas de un árbol, con las carpetas que solo tienen otra adentro en un renglón.
fn hojas(listas: &HashMap<String, Vec<Item>>, abierta: &dyn Fn(&str) -> bool) -> Vec<Hoja> {
    fn bajar(
        listas: &HashMap<String, Vec<Item>>,
        en: &str,
        nivel: usize,
        abierta: &dyn Fn(&str) -> bool,
        v: &mut Vec<Hoja>,
    ) {
        for i in listas.get(en).into_iter().flatten() {
            let (mut i, mut dice) = (i, base_name(&i.path).to_owned());
            while i.is_folder
                && let Some([unica]) = listas.get(&i.path).map(Vec::as_slice)
                && unica.is_folder
            {
                i = unica;
                dice = format!("{dice}/{}", base_name(&i.path));
            }
            let abierta_ = i.is_folder && abierta(&i.path);
            v.push(Hoja {
                ruta: i.path.clone(),
                dice,
                nivel,
                carpeta: i.is_folder,
                ignorada: i.is_ignored,
                abierta: abierta_,
            });
            if abierta_ {
                bajar(listas, &i.path, nivel + 1, abierta, v);
            }
        }
    }
    let mut v = Vec::new();
    bajar(listas, "", 0, abierta, &mut v);
    v
}

/// Lo encontrado, como un árbol: cada uno adentro de sus carpetas.
fn hallados(todos: &[Item]) -> HashMap<String, Vec<Item>> {
    let mut listas: HashMap<String, Vec<Item>> = HashMap::new();
    let mut puestos = HashSet::new();
    for uno in todos {
        let mut uno = uno.clone();
        while puestos.insert(uno.path.clone()) {
            let en = parent(&uno.path).to_owned();
            listas.entry(en.clone()).or_default().push(uno);
            if en.is_empty() {
                break;
            }
            uno = Item {
                path: en,
                is_folder: true,
                is_ignored: false,
            };
        }
    }
    for l in listas.values_mut() {
        l.sort_by(|a, b| {
            let orden = b.is_folder.cmp(&a.is_folder);
            orden.then_with(|| natural(base_name(&a.path), base_name(&b.path)))
        });
    }
    listas
}

/// Qué se puede mostrar de un archivo.
pub enum Que {
    Cargando,
    Texto,
    Imagen(Image),
    Falla(String),
}

/// Un archivo en su pestaña.
pub struct Abierto {
    pub id: u64,
    hilo: ThreadKey,
    raiz: Raiz,
    /// Desde la carpeta.
    pub ruta: String,
    /// La siguiente que se mire del árbol va en su lugar.
    pub previa: bool,
    pub que: Que,
    pub texto: TextEdit,
    pub plano: CodeLayoutHandle,
    /// Los bytes que tiene, si solo llegó el principio.
    pub cortado: Option<u64>,
    fijo: bool,
    /// Lo que dice en el disco, según lo último que se supo.
    disco: String,
    /// Los textos que se pueden reemplazar al guardar.
    reemplaza: Vec<String>,
    /// Cambió en el disco mientras se editaba: hay que elegir.
    pub choca: bool,
    guardar_a: Option<f64>,
    pub guardando: bool,
    /// Ya se avisó que no se puede guardar.
    avisado: bool,
    /// Por qué no se guardó la última vez, si el servidor lo dijo.
    pub por: Option<String>,
    leyendo: bool,
    /// La imagen llegó, pero todavía no se puede dibujar.
    revelando: bool,
    vencido: bool,
    /// Sube al editar y al guardar: una lectura que se pidió antes ya no vale.
    ediciones: u64,
    /// Adónde llevar la vista, contando desde cero.
    linea: Option<usize>,
}

impl Abierto {
    fn nuevo(id: u64, hilo: ThreadKey, raiz: Raiz, ruta: String, previa: bool) -> Self {
        Self {
            id,
            hilo,
            raiz,
            ruta,
            previa,
            que: Que::Cargando,
            texto: TextEdit::default(),
            plano: CodeLayoutHandle::default(),
            cortado: None,
            fijo: false,
            disco: String::new(),
            reemplaza: Vec::new(),
            choca: false,
            guardar_a: None,
            guardando: false,
            avisado: false,
            por: None,
            leyendo: false,
            revelando: false,
            vencido: true,
            ediciones: 0,
            linea: None,
        }
    }

    pub fn entorno(&self) -> &Arc<str> {
        &self.raiz.0
    }

    pub fn nombre(&self) -> &str {
        base_name(&self.ruta)
    }

    pub fn es_markdown(&self) -> bool {
        let fin = self.ruta.rsplit('.').next().unwrap_or_default();
        let fines = ["md", "mdx", "markdown", "mdown", "mkd"];
        fines.iter().any(|f| f.eq_ignore_ascii_case(fin))
    }

    /// Se puede ver dibujado.
    pub fn dibujable(&self) -> bool {
        self.es_markdown() && self.texto.text.len() <= MARKDOWN
    }

    pub fn es_imagen(&self) -> bool {
        let fin = self.ruta.rsplit('.').next().unwrap_or_default();
        let fines = [
            "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico", "svg",
        ];
        fines.iter().any(|f| f.eq_ignore_ascii_case(fin))
    }

    pub fn sucio(&self) -> bool {
        matches!(self.que, Que::Texto) && *self.texto.text != *self.disco
    }

    /// No se puede editar: es más largo de lo que llegó, o el servidor no deja.
    pub fn fijo(&self) -> bool {
        self.fijo || self.cortado.is_some()
    }

    fn poner(&mut self, texto: String) {
        // El lugar del cursor, para que releer no lo mueva.
        let (linea, columna) = {
            let hasta = &self.texto.text[..self.texto.focus.min(self.texto.text.len())];
            let linea = hasta.matches('\n').count();
            (linea, hasta.len() - hasta.rfind('\n').map_or(0, |n| n + 1))
        };
        self.texto.replace_text(texto.clone());
        self.texto
            .set_caret(line_col_to_byte(&texto, linea, columna));
        // Si el editor cambió algo por su cuenta, guardar cambiaría lo que nadie tocó.
        self.fijo |= *self.texto.text != *texto;
        self.disco = self.texto.text.to_string();
        self.reemplaza = vec![revision(&texto)];
        self.choca = false;
        self.guardar_a = None;
    }

    fn llego(&mut self, r: Result<Contents, String>) {
        let c = match r {
            Ok(c) => c,
            // Lo que ya se ve no se pierde por una lectura que falló.
            Err(_) if matches!(self.que, Que::Texto) && self.sucio() => return,
            Err(por) => {
                self.que = Que::Falla(por);
                return;
            }
        };
        let habia = matches!(self.que, Que::Texto);
        if habia && self.sucio() {
            let nueva = revision(&c.text);
            if *c.text == *self.texto.text {
                self.poner(c.text);
            } else if !self.reemplaza.contains(&nueva) {
                self.choca = true;
                self.guardar_a = None;
            }
            return;
        }
        self.que = Que::Texto;
        self.cortado = c.is_cut.then_some(c.bytes);
        self.fijo = c.is_read_only;
        if !habia || *c.text != *self.disco {
            self.poner(c.text);
        }
    }
}

enum Aviso {
    Lista(Raiz, String, Result<Vec<Item>, String>),
    Hallados(u64, Result<(Vec<Item>, bool), String>),
    /// El archivo, cuántas ediciones tenía al pedirlo, y lo que dice.
    Texto(u64, u64, Result<Contents, String>),
    Imagen(u64, Result<Arc<[u8]>, String>),
    Guardado(u64, String, Result<(), Falla>),
}

struct Falla {
    por: String,
    cambio: bool,
    /// Pudo haber llegado.
    dudosa: bool,
}

/// Lo que se buscó.
#[derive(Default)]
pub struct Busqueda {
    pub hallados: Vec<Item>,
    pub mas: bool,
    pub falla: Option<String>,
}

/// El menú de una fila.
#[derive(Clone, Debug)]
pub struct Menu {
    pub ruta: String,
    pub carpeta: bool,
    pub donde: [f32; 2],
}

pub struct Carpeta {
    pub ajustes: Ajustes,
    pub busca: TextEdit,
    pub busqueda: Option<Busqueda>,
    pub buscando: bool,
    pub hojas: Vec<Hoja>,
    pub menu: Option<Menu>,
    /// Eligiendo con qué abrir el archivo.
    pub programas: bool,
    raiz: Option<Raiz>,
    arbol: Arbol,
    /// Las que quedaron abiertas en las otras carpetas.
    abiertas: HashMap<Raiz, HashSet<String>>,
    pub abiertos: Vec<Abierto>,
    proximo: u64,
    turno: u64,
    buscar_a: Option<f64>,
    movidas: u64,
    a_la_vista: bool,
    en_linea: bool,
    clic: Option<(String, f64)>,
    /// La fila que hay que traer a la vista cuando esté.
    mostrar: Option<String>,
    /// Guardando todo para cerrar la app: lo que falle lo dice esa pregunta.
    cerrando: bool,
    buzon: (Sender<Aviso>, Receiver<Aviso>),
}

impl Default for Carpeta {
    fn default() -> Self {
        Self {
            ajustes: Ajustes::default(),
            busca: TextEdit::default(),
            busqueda: None,
            buscando: false,
            hojas: Vec::new(),
            menu: None,
            programas: false,
            raiz: None,
            arbol: Arbol::default(),
            abiertas: HashMap::new(),
            abiertos: Vec::new(),
            proximo: 0,
            turno: 0,
            buscar_a: None,
            movidas: 0,
            a_la_vista: false,
            en_linea: false,
            clic: None,
            mostrar: None,
            cerrando: false,
            buzon: channel(),
        }
    }
}

impl Carpeta {
    pub fn abierto(&self, id: u64) -> Option<&Abierto> {
        self.abiertos.iter().find(|a| a.id == id)
    }

    pub fn abierto_mut(&mut self, id: u64) -> Option<&mut Abierto> {
        self.abiertos.iter_mut().find(|a| a.id == id)
    }

    pub fn filtrando(&self) -> bool {
        !self.busca.text.trim().is_empty()
    }

    /// Todavía no se sabe qué hay.
    pub fn cargando(&self) -> bool {
        match self.filtrando() {
            true => self.buscando || self.buscar_a.is_some(),
            false => !self.arbol.listas.contains_key("") && self.falla().is_none(),
        }
    }

    pub fn leyendo(&self) -> bool {
        !self.arbol.pidiendo.is_empty() || self.buscando
    }

    pub fn falla(&self) -> Option<&str> {
        let de_busqueda = self.busqueda.as_ref().and_then(|b| b.falla.as_deref());
        de_busqueda.or_else(|| self.arbol.fallas.values().next().map(String::as_str))
    }

    pub fn cargando_carpeta(&self, ruta: &str) -> bool {
        self.arbol.pidiendo.contains(ruta) && !self.arbol.listas.contains_key(ruta)
    }

    pub fn hay_carpetas(&self) -> bool {
        self.arbol.listas.values().flatten().any(|i| i.is_folder)
    }

    pub fn todas_abiertas(&self) -> bool {
        self.arbol.todas_abiertas()
    }

    fn rehacer(&mut self) {
        self.hojas = match (&self.busqueda, self.filtrando()) {
            (Some(b), true) => hojas(&hallados(&b.hallados), &|_| true),
            // Lo de siempre, hasta que llegue lo primero que se encuentre.
            _ => hojas(&self.arbol.listas, &|r| self.arbol.abiertas.contains(r)),
        };
    }

    fn cambiar_raiz(&mut self, raiz: Raiz) {
        if let Some(antes) = self.raiz.take() {
            let abiertas = std::mem::take(&mut self.arbol.abiertas);
            self.abiertas.insert(antes, abiertas);
        }
        self.arbol = Arbol {
            abiertas: self.abiertas.remove(&raiz).unwrap_or_default(),
            ..Arbol::default()
        };
        self.raiz = Some(raiz);
        self.sin_busqueda();
        self.menu = None;
        self.rehacer();
    }

    fn sin_busqueda(&mut self) {
        self.busca.replace_text("");
        self.busqueda = None;
        self.buscar_a = None;
        self.buscando = false;
        self.turno += 1;
    }

    /// Abre las carpetas en las que está, para que se vea en el árbol.
    fn revelar(&mut self, ruta: &str) {
        self.sin_busqueda();
        let mut en = parent(ruta);
        while !en.is_empty() {
            self.arbol.abiertas.insert(en.into());
            self.arbol.fallas.remove(en);
            en = parent(en);
        }
        self.mostrar = Some(ruta.into());
        self.rehacer();
    }

    /// Lo que respondería el servidor.
    #[cfg(test)]
    pub fn de_prueba(&mut self, ruta: &str, lista: &[(&str, bool)]) {
        let uno = |(path, is_folder): &(&str, bool)| Item {
            path: (*path).into(),
            is_folder: *is_folder,
            is_ignored: path.ends_with("target"),
        };
        self.arbol.llego(ruta, Ok(lista.iter().map(uno).collect()));
        self.rehacer();
    }

    #[cfg(test)]
    pub fn hallados_de_prueba(&mut self, todos: &[&str], mas: bool) {
        self.buscar_a = None;
        self.buscando = false;
        let uno = |path: &&str| Item {
            path: (*path).into(),
            ..Item::default()
        };
        self.busqueda = Some(Busqueda {
            hallados: todos.iter().map(uno).collect(),
            mas,
            falla: None,
        });
        self.rehacer();
    }

    #[cfg(test)]
    pub fn texto_de_prueba(&mut self, id: u64, texto: &str) {
        let a = self.abierto_mut(id).unwrap();
        (a.leyendo, a.vencido) = (false, false);
        a.llego(Ok(Contents {
            text: texto.into(),
            bytes: texto.len() as u64,
            ..Contents::default()
        }));
    }

    #[cfg(test)]
    pub fn falla_de_prueba(&mut self, id: u64, por: &str) {
        let a = self.abierto_mut(id).unwrap();
        (a.leyendo, a.vencido) = (false, false);
        a.llego(Err(por.into()));
    }

    #[cfg(test)]
    pub fn por_guardar(&self, id: u64) -> bool {
        self.abierto(id).unwrap().guardar_a.is_some()
    }
}

/// La ruta desde `carpeta`, si está adentro. Sin `.` ni `..`.
pub fn desde(carpeta: &str, ruta: &str) -> Option<String> {
    let carpeta = carpeta.trim_end_matches('/');
    let ruta = match ruta.starts_with(['/', '~']) {
        true => ruta.strip_prefix(carpeta)?.strip_prefix('/')?,
        false => ruta,
    };
    let mut v: Vec<&str> = Vec::new();
    for p in ruta.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                v.pop()?;
            }
            p => v.push(p),
        }
    }
    (!v.is_empty()).then(|| v.join("/"))
}

fn no_leyo(f: &Failure) -> String {
    files::unreadable(f).map_or_else(|| motivo(f), str::to_owned)
}

impl App {
    fn raiz_a_la_vista(&self) -> Option<Raiz> {
        let entorno = self.activo.as_ref()?.environment.clone();
        let carpeta = self.trabaja_en().carpeta;
        (!carpeta.is_empty()).then_some((entorno, carpeta))
    }

    /// El archivo de la pestaña que se está viendo.
    pub fn archivo_a_la_vista(&self) -> Option<&Abierto> {
        match self.a_la_vista()? {
            Contenido::Archivo(id) => self.carpeta.abierto(id),
            _ => None,
        }
    }

    pub fn se_ven_archivos(&self) -> bool {
        matches!(
            self.a_la_vista(),
            Some(Contenido::Archivos | Contenido::Archivo(_))
        )
    }

    /// La pestaña del árbol solo.
    pub fn abrir_archivos(&mut self, tx: &mut Tx) {
        self.panel.menu = false;
        if let Some(h) = self.del_hilo_mut() {
            h.abierto = true;
            h.agregar(Contenido::Archivos, true);
        }
        if !self.angosta() {
            tx.focus_when_shown(BUSCAR, true);
        }
        tx.request_poll();
    }

    /// Un archivo de la carpeta del hilo, en su pestaña. Se ve también en el árbol.
    pub fn abrir_en_pestana(
        &mut self,
        ruta: &str,
        previa: bool,
        linea: Option<u32>,
        tx: &mut Tx,
    ) -> Option<u64> {
        let (hilo, raiz) = (self.activo.clone()?, self.raiz_a_la_vista()?);
        if self.carpeta.raiz.as_ref() != Some(&raiz) {
            self.carpeta.cambiar_raiz(raiz.clone());
        }
        let c = &mut self.carpeta;
        let mio = |a: &&mut Abierto| a.hilo == hilo && a.raiz == raiz && a.ruta == ruta;
        let linea = linea.map(|n| n.max(1) as usize - 1);
        let ya = c.abiertos.iter_mut().find(mio).map(|a| {
            a.previa &= previa;
            a.linea = linea.or(a.linea);
            a.id
        });
        let id = ya.unwrap_or_else(|| {
            c.proximo += 1;
            let id = c.proximo;
            let mut a = Abierto::nuevo(id, hilo.clone(), raiz, ruta.into(), previa);
            a.linea = linea;
            c.abiertos.push(a);
            id
        });
        // Una sola se mira de paso: la nueva va en el lugar de la anterior.
        let h = self.panel.hilos.entry(hilo).or_default();
        let de_paso = h.pestanas.iter().copied().find(|p| match p {
            Contenido::Archivo(n) => {
                *n != id && previa && self.carpeta.abierto(*n).is_some_and(|a| a.previa)
            }
            _ => false,
        });
        h.abierto = true;
        h.poner(
            Contenido::Archivo(id),
            de_paso.or(Some(Contenido::Archivos)),
        );
        h.quitar(Contenido::Archivos, None);
        if let Some(Contenido::Archivo(n)) = de_paso {
            self.cerrar_archivo(n);
        }
        self.panel.menu = false;
        tx.request_poll();
        Some(id)
    }

    pub fn proyecto_abierto(&self) -> String {
        if let Some(n) = self.borrador() {
            return n.titulo().to_owned();
        }
        let r = self.fila_abierta();
        r.map(|r| r.project.to_string()).unwrap_or_default()
    }

    /// Un enlace de un Markdown que se ve dibujado, contando desde su carpeta.
    pub fn enlace_de_un_archivo(&self, url: &str) -> Option<Archivo> {
        let a = self.archivo_a_la_vista()?;
        let ajeno = url.starts_with(['#', '/']) || url.split('/').next()?.contains(':');
        if ajeno || !self.carpeta.ajustes.dibujado || !a.dibujable() {
            return None;
        }
        let ruta = url.split(['#', '?']).next()?;
        let ruta = format!("{}/{ruta}", parent(&a.ruta));
        desde("", ruta.trim_start_matches('/')).map(Archivo::nuevo)
    }

    /// Uno nombrado en el chat. `false`: está afuera de la carpeta, y acá no se puede ver.
    pub fn ver_archivo(&mut self, a: &Archivo, tx: &mut Tx) -> bool {
        let Some((_, carpeta)) = self.raiz_a_la_vista() else {
            return false;
        };
        let Some(ruta) = desde(&carpeta, &a.ruta) else {
            return false;
        };
        if a.ruta.ends_with('/') {
            self.abrir_archivos(tx);
            self.poll_raiz();
            self.carpeta.revelar(&ruta);
            self.carpeta.arbol.abrir(&ruta);
            self.carpeta.rehacer();
            return true;
        }
        if self.abrir_en_pestana(&ruta, true, a.linea, tx).is_some() {
            self.carpeta.revelar(&ruta);
        }
        true
    }

    /// Un clic en una fila del árbol.
    pub fn tocar_hoja(&mut self, ruta: &str, carpeta: bool, tx: &mut Tx) {
        let c = &mut self.carpeta;
        c.menu = None;
        if carpeta {
            if c.filtrando() {
                return;
            }
            if c.arbol.abiertas.remove(ruta) {
                c.arbol.todas = false;
                c.arbol.en_fila.remove(ruta);
            } else {
                c.arbol.abrir(ruta);
            }
            c.rehacer();
            return tx.request_poll();
        }
        let ahora = self.reloj;
        let antes = c.clic.replace((ruta.into(), ahora));
        let doble = antes.is_some_and(|(r, t)| r == ruta && ahora - t < DOBLE);
        self.abrir_en_pestana(ruta, !doble, None, tx);
        // Queda para escribir, si es texto.
        self.a_buscar(CODIGO, tx);
    }

    /// La pestaña deja de estar de paso.
    pub fn fijar_archivo(&mut self, id: u64) {
        if let Some(a) = self.carpeta.abierto_mut(id) {
            a.previa = false;
        }
    }

    pub fn plegar_arbol(&mut self, tx: &mut Tx) {
        let c = &mut self.carpeta;
        c.arbol.todas = !c.arbol.todas_abiertas();
        c.arbol.en_fila.clear();
        if c.arbol.todas {
            let todas: Vec<String> = c.arbol.abribles().map(str::to_owned).collect();
            c.arbol.abiertas.extend(todas);
        } else {
            c.arbol.abiertas.clear();
        }
        c.rehacer();
        tx.request_poll();
    }

    /// Una carpeta de las migas: la muestra en el árbol.
    pub fn mostrar_carpeta(&mut self, ruta: &str, tx: &mut Tx) {
        self.carpeta.ajustes.sin_arbol = false;
        self.carpeta.revelar(ruta);
        self.carpeta.arbol.abrir(ruta);
        self.carpeta.rehacer();
        self.anotar(tx);
    }

    pub fn releer_archivos(&mut self, tx: &mut Tx) {
        self.vencer_archivos();
        tx.request_poll();
    }

    fn vencer_archivos(&mut self) {
        let c = &mut self.carpeta;
        c.arbol.vencer();
        for a in &mut c.abiertos {
            a.vencido = true;
        }
        if c.filtrando() {
            c.buscar_a = Some(self.reloj);
        }
    }

    pub fn escribio_al_buscar(&mut self, tx: &mut Tx) {
        let c = &mut self.carpeta;
        match c.filtrando() {
            true => c.buscar_a = Some(self.reloj + PAUSA),
            false => c.sin_busqueda(),
        }
        c.rehacer();
        tx.request_poll();
    }

    /// Con un archivo abierto y el árbol escondido, primero lo muestra.
    pub fn buscar_archivos(&mut self, tx: &mut Tx) {
        self.carpeta.ajustes.sin_arbol = false;
        if !self.angosta() {
            tx.focus_when_shown(BUSCAR, true);
        }
    }

    // ---- editar y guardar ----

    pub fn edito_archivo(&mut self, id: u64, tx: &mut Tx) {
        let ahora = self.reloj;
        let Some(a) = self.carpeta.abierto_mut(id) else {
            return;
        };
        a.ediciones += 1;
        a.previa = false;
        a.guardar_a = (a.sucio() && !a.choca).then_some(ahora + GUARDAR);
        tx.request_poll();
    }

    /// Gana lo que se escribió, diga lo que diga el archivo.
    pub fn pisar_archivo(&mut self, id: u64) {
        self.escribir_archivo(id, true);
    }

    /// Gana el disco.
    pub fn soltar_edicion(&mut self, id: u64, tx: &mut Tx) {
        if let Some(a) = self.carpeta.abierto_mut(id) {
            let disco = a.disco.clone();
            a.texto.replace_text(disco);
            (a.choca, a.guardar_a, a.vencido) = (false, None, true);
            a.ediciones += 1;
        }
        tx.request_poll();
    }

    fn servidor_de_archivos(&self, entorno: &str) -> Option<Server> {
        Some(Server::new(self.enlaces.get(entorno)?.clone()))
    }

    fn escribir_archivo(&mut self, id: u64, pisar: bool) {
        let entorno = self.carpeta.abierto(id).map(|a| a.raiz.0.clone());
        let server = entorno.and_then(|e| self.servidor_de_archivos(&e));
        let avisar = self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}));
        let sale = self.carpeta.buzon.0.clone();
        let (Some(a), Some(server)) = (self.carpeta.abierto_mut(id), server) else {
            return;
        };
        a.guardar_a = None;
        if a.guardando || !a.sucio() || a.fijo() || (a.choca && !pisar) {
            return;
        }
        a.guardando = true;
        let (carpeta, ruta) = (a.raiz.1.clone(), a.ruta.clone());
        let (texto, reemplaza) = (a.texto.text.to_string(), a.reemplaza.clone());
        std::thread::spawn(move || {
            let reemplaza = (!pisar).then_some(&reemplaza[..]);
            let r = server.write_file(&carpeta, &ruta, &texto, reemplaza);
            let r = r.map_err(|f| Falla {
                por: motivo(&f),
                cambio: files::changed_on_disk(&f),
                dudosa: f.refusal().is_none(),
            });
            let _ = sale.send(Aviso::Guardado(id, texto, r));
            avisar();
        });
    }

    fn guardado(&mut self, id: u64, texto: String, r: Result<(), Falla>, tx: &mut Tx) {
        let (ahora, cerrando) = (self.reloj, self.carpeta.cerrando);
        let Some(a) = self.carpeta.abierto_mut(id) else {
            return;
        };
        a.guardando = false;
        a.por = None;
        a.ediciones += 1;
        match r {
            Ok(()) => {
                a.reemplaza = vec![revision(&texto)];
                (a.disco, a.choca, a.avisado) = (texto, false, false);
                a.guardar_a = a.sucio().then_some(ahora + GUARDAR);
            }
            Err(f) => {
                let por = match f.cambio {
                    true => format!(
                        "{} changed on disk while you were editing. Open it again to choose which version to keep.",
                        a.ruta
                    ),
                    false => f.por,
                };
                a.choca |= f.cambio;
                a.por = (!f.cambio && !f.dudosa).then(|| por.clone());
                if f.dudosa {
                    // Pudo haber llegado: que no parezca un cambio de otro.
                    let nueva = revision(&texto);
                    if !a.reemplaza.contains(&nueva) {
                        a.reemplaza.push(nueva);
                    }
                    a.guardar_a = Some(ahora + REINTENTO);
                }
                let ya = std::mem::replace(&mut a.avisado, true);
                // Con la pregunta a la vista no hace falta también un cartel.
                let se_ve = self.archivo_a_la_vista().is_some_and(|a| a.id == id);
                if !(cerrando || f.cambio && se_ve || f.dudosa && ya) {
                    self.acciones.cartel(NO_GUARDO, por, self.reloj);
                }
            }
        }
        self.soltar_cerrados();
        tx.request_poll();
    }

    /// Lo que falta guardar se guarda ya. La pestaña ya no está; el archivo se olvida al terminar.
    pub fn cerrar_archivo(&mut self, id: u64) {
        self.escribir_archivo(id, false);
        self.soltar_cerrados();
    }

    /// Olvida los que ya no tienen pestaña, salvo los que tienen algo sin guardar.
    fn soltar_cerrados(&mut self) {
        let hilos = &self.panel.hilos;
        self.carpeta.abiertos.retain(|a| {
            let suyo = Contenido::Archivo(a.id);
            let hay = hilos
                .get(&a.hilo)
                .is_some_and(|h| h.pestanas.contains(&suyo));
            hay || a.guardando || a.sucio()
        });
    }

    /// Guarda ya todo lo escrito y dice si quedó en el disco. Es para cerrar la app, así que espera,
    /// pero no más que [`AL_CERRAR`].
    pub fn guardar_todo(&mut self, tx: &mut Tx) -> bool {
        let hasta = Instant::now() + AL_CERRAR;
        let (mut no, mut otros) = (HashSet::new(), Vec::new());
        self.carpeta.cerrando = true;
        loop {
            // Puede faltar otra vez el que se estaba guardando: se siguió escribiendo.
            let faltan = self.carpeta.abiertos.iter();
            let faltan = faltan.filter(|a| a.sucio() && !a.guardando && !no.contains(&a.id));
            for id in faltan.map(|a| a.id).collect::<Vec<_>>() {
                self.escribir_archivo(id, false);
                if self.carpeta.abierto(id).is_some_and(|a| !a.guardando) {
                    no.insert(id);
                }
            }
            if !self.carpeta.abiertos.iter().any(|a| a.guardando) {
                break;
            }
            let queda = hasta.saturating_duration_since(Instant::now());
            match self.carpeta.buzon.1.recv_timeout(queda) {
                Ok(Aviso::Guardado(id, texto, r)) => {
                    if r.is_err() {
                        no.insert(id);
                    }
                    self.guardado(id, texto, r, tx);
                }
                Ok(otro) => otros.push(otro),
                Err(_) => break,
            }
        }
        self.carpeta.cerrando = false;
        // Si al final no se cierra, siguen haciendo falta.
        for otro in otros {
            let _ = self.carpeta.buzon.0.send(otro);
        }
        self.sin_guardar().next().is_none()
    }

    /// Los que tienen algo que todavía no está en el disco.
    pub fn sin_guardar(&self) -> impl Iterator<Item = &Abierto> {
        let todos = self.carpeta.abiertos.iter();
        todos.filter(|a| a.sucio() || a.guardando)
    }

    /// Va al primero que no se pudo guardar, aunque su pestaña ya no esté.
    pub fn ir_a_lo_sin_guardar(&mut self, tx: &mut Tx) {
        let Some((id, hilo)) = self.sin_guardar().next().map(|a| (a.id, a.hilo.clone())) else {
            return;
        };
        self.abrir(&hilo, tx);
        let h = self.panel.hilos.entry(hilo).or_default();
        h.abierto = true;
        h.agregar(Contenido::Archivo(id), true);
        self.a_buscar(CODIGO, tx);
        tx.request_poll();
    }

    // ---- lo que se hace con un archivo ----

    pub fn copiar_ruta(&mut self, ruta: &str, tx: &mut Tx) {
        self.carpeta.menu = None;
        if let Some((_, carpeta)) = self.raiz_a_la_vista() {
            tx.copy(format!("{}/{ruta}", carpeta.trim_end_matches('/')));
        }
    }

    pub fn copiar_mencion(&mut self, ruta: &str, tx: &mut Tx) {
        self.carpeta.menu = None;
        tx.copy(Named::File(ruta.into()).text());
    }

    /// Lo nombra al final de lo que se está escribiendo.
    pub fn sumar_al_chat(&mut self, ruta: &str, tx: &mut Tx) {
        self.carpeta.menu = None;
        self.descubrir_chat();
        let texto = &mut self.escrito_mut().texto;
        let mut todo = fichas::entero(texto);
        if !todo.is_empty() && !todo.ends_with(char::is_whitespace) {
            todo.push(' ');
        }
        todo.push_str(&Named::File(ruta.into()).text());
        todo.push(' ');
        fichas::poner(texto, &todo);
        texto.set_caret(texto.text.len());
        self.escribio();
        tx.focus_when_shown(ESCRIBIR, false);
    }

    pub fn abrir_afuera_con(&mut self, ruta: &str, programa: &'static str, tx: &mut Tx) {
        self.carpeta.menu = None;
        self.carpeta.programas = false;
        self.elegir_programa(programa, tx);
        self.abrir_archivo(&Archivo::nuevo(ruta.into()), tx);
    }

    // ---- el servidor ----

    fn poll_raiz(&mut self) -> bool {
        match self.raiz_a_la_vista() {
            Some(r) if self.carpeta.raiz.as_ref() != Some(&r) => {
                self.carpeta.cambiar_raiz(r);
                true
            }
            _ => false,
        }
    }

    pub fn poll_carpeta(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = self.recibir_archivos(tx);
        self.guardar_los_que_tocan(tx);
        let se_ve = self.se_ven_archivos() && !self.devices.abierta;
        let aparece = se_ve && !self.carpeta.a_la_vista;
        self.carpeta.a_la_vista = se_ve;
        if !se_ve {
            let c = &mut self.carpeta;
            (c.menu, c.programas) = (None, false);
            return cambio;
        }
        cambio |= self.poll_raiz();
        let en_linea = match &self.carpeta.raiz {
            Some((entorno, _)) => self.conectado(entorno),
            None => return cambio,
        };
        let vuelve = en_linea && !std::mem::replace(&mut self.carpeta.en_linea, en_linea);
        let movidas = self.detalles.movidas();
        if aparece || vuelve || movidas != self.carpeta.movidas {
            self.carpeta.movidas = movidas;
            self.vencer_archivos();
        }
        self.pedir_carpetas();
        self.pedir_archivo();
        self.pedir_busqueda(tx);
        self.ir_a_la_linea(tx);
        let c = &mut self.carpeta;
        for a in &mut c.abiertos {
            let lista = matches!(&a.que, Que::Imagen(i) if i.is_ready());
            cambio |= a.revelando && lista;
            a.revelando &= !lista;
        }
        if let Some(r) = c.mostrar.take_if(|r| c.hojas.iter().any(|h| h.ruta == *r)) {
            tx.scroll_into_view(crate::carpeta_ver::clave(&r));
        }
        cambio
    }

    fn guardar_los_que_tocan(&mut self, tx: &mut Tx) {
        let ahora = self.reloj;
        let cuando = self.carpeta.abiertos.iter();
        let cuando: Vec<(u64, f64)> = cuando.filter_map(|a| Some((a.id, a.guardar_a?))).collect();
        for (id, cuando) in cuando {
            if cuando <= ahora {
                self.escribir_archivo(id, false);
            } else {
                tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(cuando - ahora));
            }
        }
    }

    fn pedir_carpetas(&mut self) {
        let Some(raiz) = self.carpeta.raiz.clone() else {
            return;
        };
        let Some(server) = self.servidor_de_archivos(&raiz.0) else {
            return;
        };
        let libres = JUNTAS.saturating_sub(self.carpeta.arbol.pidiendo.len());
        for ruta in self.carpeta.arbol.faltan().into_iter().take(libres) {
            self.carpeta.arbol.pidiendo.insert(ruta.clone());
            let server = Server::new(server.link().clone());
            let sale = self.carpeta.buzon.0.clone();
            let avisar = self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}));
            let raiz = raiz.clone();
            std::thread::spawn(move || {
                let r = server.list_folder(&raiz.1, &ruta).map_err(|f| motivo(&f));
                let _ = sale.send(Aviso::Lista(raiz, ruta, r));
                avisar();
            });
        }
    }

    fn pedir_archivo(&mut self) {
        let Some(Contenido::Archivo(id)) = self.a_la_vista() else {
            return;
        };
        let borrador = self.borrador().is_some();
        let entorno = self.carpeta.abierto(id).map(|a| a.raiz.0.clone());
        let Some(server) = entorno.and_then(|e| self.servidor_de_archivos(&e)) else {
            return;
        };
        let sale = self.carpeta.buzon.0.clone();
        let avisar = self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}));
        let Some(a) = self.carpeta.abierto_mut(id) else {
            return;
        };
        if !a.vencido || a.leyendo || a.guardando {
            return;
        }
        (a.vencido, a.leyendo) = (false, true);
        let (carpeta, ruta, ediciones) = (a.raiz.1.clone(), a.ruta.clone(), a.ediciones);
        let (es_imagen, hilo) = (a.es_imagen(), a.hilo.thread.clone());
        std::thread::spawn(move || {
            let aviso = match es_imagen {
                false => {
                    let r = server.read_file(&carpeta, &ruta).map_err(|f| no_leyo(&f));
                    Aviso::Texto(id, ediciones, r)
                }
                true => {
                    let entera = format!("{}/{ruta}", carpeta.trim_end_matches('/'));
                    let que = match borrador {
                        true => {
                            json!({ "_tag": "draft-workspace-file", "cwd": carpeta, "path": entera })
                        }
                        false => {
                            json!({ "_tag": "workspace-file", "threadId": &*hilo, "path": entera })
                        }
                    };
                    let no = || "Unable to load image.".to_owned();
                    let r = server.asset_url(que).map_err(|_| no()).and_then(|u| {
                        let sesion = server.link().session();
                        let camino = u.url.strip_prefix(sesion.base()).unwrap_or_default();
                        crate::hilo::bajar(&sesion, camino).ok_or_else(no)
                    });
                    Aviso::Imagen(id, r)
                }
            };
            let _ = sale.send(aviso);
            avisar();
        });
    }

    fn pedir_busqueda(&mut self, tx: &mut Tx) {
        let Some(cuando) = self.carpeta.buscar_a else {
            return;
        };
        if cuando > self.reloj {
            let falta = Duration::from_secs_f64(cuando - self.reloj);
            return tx.wake_after_key(DESPERTAR, falta);
        }
        let Some((entorno, carpeta)) = self.carpeta.raiz.clone() else {
            return;
        };
        let Some(server) = self.servidor_de_archivos(&entorno) else {
            return;
        };
        let avisar = self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}));
        let c = &mut self.carpeta;
        c.buscar_a = None;
        c.buscando = true;
        c.turno += 1;
        let (turno, que, sale) = (c.turno, c.busca.text.trim().to_owned(), c.buzon.0.clone());
        std::thread::spawn(move || {
            let r = server.find_files(&carpeta, &que).map_err(|f| motivo(&f));
            let _ = sale.send(Aviso::Hallados(turno, r));
            avisar();
        });
    }

    fn recibir_archivos(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        while let Ok(a) = self.carpeta.buzon.1.try_recv() {
            cambio = true;
            let c = &mut self.carpeta;
            match a {
                Aviso::Lista(raiz, ruta, r) => {
                    if c.raiz.as_ref() == Some(&raiz) {
                        c.arbol.llego(&ruta, r);
                        c.rehacer();
                    }
                }
                Aviso::Hallados(turno, r) if turno == c.turno => {
                    c.buscando = false;
                    c.busqueda = Some(match r {
                        Ok((hallados, mas)) => Busqueda {
                            hallados,
                            mas,
                            falla: None,
                        },
                        Err(por) => Busqueda {
                            falla: Some(por),
                            ..Busqueda::default()
                        },
                    });
                    c.rehacer();
                }
                Aviso::Hallados(..) => {}
                Aviso::Texto(id, ediciones, r) => {
                    let Some(a) = c.abierto_mut(id) else {
                        continue;
                    };
                    a.leyendo = false;
                    // Se guardó o se escribió mientras venía: puede ser de antes.
                    if a.ediciones == ediciones && !a.guardando {
                        a.llego(r);
                    } else {
                        a.vencido = true;
                    }
                }
                Aviso::Imagen(id, r) => {
                    let Some(a) = c.abierto_mut(id) else {
                        continue;
                    };
                    a.leyendo = false;
                    a.que = match (r, &self.comp.imagenes) {
                        (Ok(b), Some(i)) => Que::Imagen(i.load(b)),
                        (Err(por), _) => Que::Falla(por),
                        (Ok(_), None) => Que::Falla("Unable to load image.".into()),
                    };
                    a.revelando = matches!(a.que, Que::Imagen(_));
                }
                Aviso::Guardado(id, texto, r) => self.guardado(id, texto, r, tx),
            }
        }
        cambio
    }

    /// Lleva el cursor y la vista a la línea pedida, cuando ya se sabe dónde quedó.
    fn ir_a_la_linea(&mut self, tx: &mut Tx) {
        let alto = self.alto.get() - 52.0 - 40.0;
        let Some(Contenido::Archivo(id)) = self.a_la_vista() else {
            return;
        };
        let dibujado = self.carpeta.ajustes.dibujado;
        let Some(a) = self.carpeta.abierto_mut(id) else {
            return;
        };
        let Some(linea) = a.linea.filter(|_| matches!(a.que, Que::Texto)) else {
            return;
        };
        if dibujado && a.dibujable() {
            a.linea = None;
            return;
        }
        let byte = line_col_to_byte(&a.texto.text, linea, 0);
        a.texto.set_caret(byte);
        if !a.plano.is_wrap_settled() {
            // Falta que se dibuje una vez.
            tx.wake_after_key(DESPERTAR, Duration::from_millis(16));
            return;
        }
        a.linea = None;
        // Al medio de lo que se ve.
        let ancla = SourceAnchor::at_line_col(linea, 0, ((alto - 20.0) / 2.0).max(0.0));
        a.plano
            .scroll_to_anchor(tx, format!("{CODIGO}/scroll"), ancla);
    }
}

/// Escape cierra el menú o vacía la búsqueda, y ⌘F busca un archivo.
pub fn tecla(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.se_ven_archivos() || s.devices.abierta {
        return false;
    }
    let en = tx.focused().map(|f| f.to_string());
    let c = &mut s.carpeta;
    match ev.key {
        Key::Escape if c.menu.is_some() || c.programas => {
            (c.menu, c.programas) = (None, false);
            true
        }
        Key::Escape if en.as_deref() == Some(BUSCAR) => {
            if c.filtrando() {
                c.sin_busqueda();
                c.rehacer();
            } else {
                tx.focus(crate::barra::LISTA, false);
            }
            true
        }
        Key::Command('f') if en.as_deref() != Some(ESCRIBIR) => {
            s.buscar_archivos(tx);
            true
        }
        _ => false,
    }
}
