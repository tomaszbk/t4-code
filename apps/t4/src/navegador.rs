//! El navegador integrado: las pestañas de cada hilo y lo que se hace con ellas.
//!
//! El navegador corre en el servidor de T3. Acá se guarda qué pestañas hay, se siguen los avisos y se
//! mantiene conectada solo la que se está viendo. Lo que se dibuja está en `navegador_vista.rs` y lo
//! que habla con el servidor, en `navegador_red.rs`.
//!
//! Las reglas salen de `components/preview/`, `previewStateStore.ts` y `agentOpenedPreviews.ts` de T3
//! Code (MIT); la entrada, de la prueba 0D.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rune::{FileDialogOptions, Ime, Key, KeyEvent, NativeSurface, TextEdit, Tx, WakeKey, Waker};
use serde::{Deserialize, Serialize};
use t3_state::Link;
use t3_state::sidebar::ThreadKey;
use t3_wire::auth::Platform;
use t3_wire::preview::{
    Adjust, Control, Controller, Dialog, End, Input, KeyAction, List, LocalServer, MouseAction,
    MouseButton, NavStatus, Notice, Offered, Options, Preview, SelectMenu, Tab, TabEvent, ZOOM,
};

use crate::app::App;
use crate::barra::abrir_url;
use crate::iconos as i;
use crate::navegador_cuadros::Pintor;
use crate::navegador_enlace::Enlace;
use crate::navegador_red::{self as red, Aviso, Conexion, DeVista, Locales, Salida, ahora};
use crate::navegador_teclas as teclas;
use crate::navegador_url as url_;
use crate::panel::{Cara, Contenido};
use crate::sesiones::Sesiones;

pub use crate::navegador_vista::{flotantes, girando, vista};

pub const PAGINA: &str = "navegador-pagina";
pub const DIRECCION: &str = "navegador-direccion";

/// Los mismos tiempos que el cliente web, para no reiniciar la captura en cada paso del arrastre.
const CADA_TAMANO: f64 = 0.15;
const TOPE_DESPUES: f64 = 0.3;
const CADA_PREGUNTA: f64 = 0.12;
/// Lo que acepta el servidor en un solo mensaje `text`.
const TEXTO_MAX: usize = 10_000;
/// Cuánto tiene que estar quieto quien usa la página para cambiar la calidad: es reconectar.
const QUIETO: f64 = 0.8;
/// Mientras se usó la página hace menos que esto, una pestaña del agente no la tapa.
const EN_USO: f64 = 5.0;
const SIN_IMAGEN: f64 = 10.0;
const DURA_AVISO: f64 = 8.0;
/// Con más, las que hace más que no se ven sueltan su último cuadro.
const CON_CUADRO: usize = 6;
const RECIENTES: usize = 8;
const RELOJ: WakeKey = WakeKey::new(0x7434_0013);

/// Una página visitada, para volver a abrirla desde una pestaña vacía.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reciente {
    pub url: String,
    #[serde(default)]
    pub titulo: String,
}

pub enum Estado {
    /// Recién abierta, sin dirección. Existe solo de este lado.
    Vacia,
    /// Hace falta permiso para bajar Chromium. Guarda la dirección que se iba a abrir.
    Permiso(String),
    Abriendo(String),
    NoAbrio(String, String),
    /// Existe en el servidor.
    Lista(Box<Tab>),
}

/// Por qué la imagen no se ve, si no es que está conectando.
#[derive(Clone, Debug, PartialEq)]
pub enum Problema {
    /// Chromium todavía no está. Lo dice el servidor, con cuánto falta.
    Espera(String),
    /// Hay que correr algo a mano en esa máquina.
    Preparar {
        que: String,
        comando: String,
    },
    Rendida(String),
}

/// Lo que pide la página y hay que contestar con archivos.
#[derive(Clone)]
pub struct PideArchivos {
    pub id: String,
    pub varios: bool,
}

/// Lo que vive mientras la imagen está conectada.
pub struct Viva {
    id: u64,
    conexion: Conexion,
    preview: Option<Arc<Preview>>,
    abierta: f64,
    pub control: Option<Control>,
    pub problema: Option<Problema>,
    /// Se cortó y se está volviendo a conectar.
    pub cortada: bool,
    pub menu: Option<SelectMenu>,
    pub archivos: Option<PideArchivos>,
    /// El tamaño de la página según el servidor, en px CSS.
    pub pagina: (f32, f32),
    /// Dónde está el puntero del agente.
    pub agente: Option<(f32, f32)>,
    /// La forma del cursor es de texto. El servidor no la manda: se le pregunta si ahí se escribe.
    pub sobre_texto: bool,
    pregunta: Option<(f32, f32)>,
    pregunto: f64,
    tamano: (u32, u32),
    tamano_en: f64,
    tope: (u32, u32),
    botones: u8,
    apretadas: HashMap<String, Input>,
    /// Lo que se va a mandar en cuanto se tenga el control.
    pendiente: Option<Input>,
    /// Hay que cambiar la calidad cuando no moleste.
    cambiar: bool,
}

pub struct Pestana {
    pub id: u64,
    pub hilo: ThreadKey,
    pub estado: Estado,
    pub direccion: TextEdit,
    pub viva: Option<Viva>,
    pub pintor: Option<Pintor>,
    vista_en: f64,
    /// Lo que se escribe en un diálogo de la página.
    pub respuesta: TextEdit,
    pub usuario: TextEdit,
    pub clave: TextEdit,
    pub detalles: bool,
}

impl Pestana {
    pub fn tab(&self) -> Option<&Tab> {
        match &self.estado {
            Estado::Lista(t) => Some(t),
            _ => None,
        }
    }

    pub fn url(&self) -> &str {
        match &self.estado {
            Estado::Vacia => "",
            Estado::Permiso(u) | Estado::Abriendo(u) | Estado::NoAbrio(u, _) => u,
            Estado::Lista(t) => &t.nav_status.url,
        }
    }

    pub fn dialogo(&self) -> Option<&Dialog> {
        self.viva.as_ref()?.control.as_ref()?.dialog.as_ref()
    }

    pub fn controla(&self) -> Option<Controller> {
        Some(self.viva.as_ref()?.control.as_ref()?.controller)
    }

    pub fn en_control(&self) -> bool {
        self.preview().is_some_and(|p| p.in_control())
    }

    fn preview(&self) -> Option<&Arc<Preview>> {
        self.viva.as_ref()?.preview.as_ref()
    }

    pub fn mandar(&self, i: &Input) -> bool {
        self.preview().is_some_and(|p| p.send(i))
    }

    /// Lo que se escriba reemplaza la dirección entera.
    pub fn elegir_direccion(&mut self) {
        let fin = self.direccion.text.len();
        self.direccion.set_selection(0, fin);
    }

    pub fn cargando(&self) -> bool {
        match &self.estado {
            Estado::Abriendo(_) => true,
            Estado::Lista(t) => t.nav_status.tag == "Loading",
            _ => false,
        }
    }

    /// Cuánto se achica la página al dibujarla. Solo si alguien le puso un tamaño fijo; cuando
    /// sigue a la ventana va siempre 1 a 1, también mientras llega el cuadro del tamaño nuevo.
    pub fn achique(&self, sala: (f32, f32)) -> f32 {
        let Some(v) = &self.viva else { return 1.0 };
        if v.pagina.0 <= 0.0 || self.tab().is_none_or(Tab::follows_size) {
            return 1.0;
        }
        (sala.0 / v.pagina.0).min(sala.1 / v.pagina.1).min(1.0)
    }
}

struct Entorno {
    link: Link,
    plataforma: Option<Platform>,
    epoca: String,
    enlace: Arc<Mutex<Enlace>>,
    escuchando: bool,
    locales: Option<Locales>,
    servidores: Vec<LocalServer>,
}

#[derive(Default)]
struct Lista {
    revision: u64,
    pedida: bool,
    /// Llegó en esta conexión.
    al_dia: bool,
    /// Llegó alguna vez: lo que aparezca después es nuevo.
    hubo: bool,
    /// Lo que cambió mientras se esperaba la lista.
    guardados: Vec<(u64, TabEvent)>,
}

/// Un aviso abajo del panel.
pub struct Cartel {
    pub id: u64,
    pub texto: String,
    /// Un archivo para guardar: la pestaña que lo ofreció y cuál es.
    pub archivo: Option<(u64, Offered)>,
    hasta: f64,
}

pub struct Navegador {
    pub pestanas: Vec<Pestana>,
    entornos: HashMap<Arc<str>, Entorno>,
    listas: HashMap<ThreadKey, Lista>,
    siguiente: u64,
    recibe: Receiver<Aviso>,
    pub salida: Salida,
    pub carteles: Vec<Cartel>,
    /// El lugar que tiene la página en la ventana, en puntos.
    pub sala: (f32, f32),
    sala_en: f64,
    escala: f32,
    /// La página tiene el teclado.
    pub foco: bool,
    /// Dónde va la ventanita del método de entrada: el servidor no dice dónde está el cursor.
    pub marca: (f32, f32),
    pub componiendo: String,
    uso: f64,
    pub menu: bool,
    /// Los pedidos de mostrar una pestaña que ya se atendieron.
    atendidos: HashSet<String>,
    /// Las que se cerraron acá y el servidor todavía puede nombrar.
    pub cerradas: HashSet<String>,
    /// Los servidores donde ya se vio andar un navegador: no hay que pedir permiso para bajarlo.
    pub con_chromium: HashSet<String>,
    pub enlaces_adentro: bool,
    pub recientes: Vec<Reciente>,
    pub bajadas: PathBuf,
    pub sesiones: Sesiones,
    sobra: TextEdit,
    html_tx: Sender<Result<(String, String), String>>,
    html_rx: Receiver<Result<(String, String), String>>,
}

impl Navegador {
    pub fn nuevo() -> Self {
        let (tx, recibe) = channel();
        let (html_tx, html_rx) = channel();
        Self {
            pestanas: Vec::new(),
            entornos: HashMap::new(),
            listas: HashMap::new(),
            siguiente: 0,
            recibe,
            salida: Salida { tx, avisar: None },
            carteles: Vec::new(),
            sala: (0.0, 0.0),
            sala_en: 0.0,
            escala: 2.0,
            foco: false,
            marca: (0.0, 0.0),
            componiendo: String::new(),
            uso: f64::MIN,
            menu: false,
            atendidos: HashSet::new(),
            cerradas: HashSet::new(),
            con_chromium: HashSet::new(),
            enlaces_adentro: false,
            recientes: Vec::new(),
            bajadas: std::env::home_dir().unwrap_or_default().join("Downloads"),
            sesiones: Sesiones::default(),
            sobra: TextEdit::new(""),
            html_tx,
            html_rx,
        }
    }

    pub fn con_avisador(&mut self, avisar: Waker) {
        self.salida.avisar = Some(avisar);
    }

    /// Empieza a escuchar las pestañas de un servidor.
    pub fn vigilar(&mut self, entorno: Arc<str>, link: Link) {
        red::vigilar(entorno.clone(), link.clone(), self.salida.clone());
        self.entornos.insert(
            entorno,
            Entorno {
                link,
                plataforma: None,
                epoca: String::new(),
                enlace: Arc::default(),
                escuchando: false,
                locales: None,
                servidores: Vec::new(),
            },
        );
    }

    /// Un servidor que se sacó: sus pestañas quedan abiertas allá.
    pub fn olvidar(&mut self, entorno: &str) {
        self.entornos.remove(entorno);
        self.pestanas.retain(|p| *p.hilo.environment != *entorno);
        self.listas.retain(|k, _| *k.environment != *entorno);
    }

    fn numero(&mut self) -> u64 {
        self.siguiente += 1;
        self.siguiente
    }

    pub fn pestana(&self, id: u64) -> Option<&Pestana> {
        self.pestanas.iter().find(|p| p.id == id)
    }

    pub fn pestana_mut(&mut self, id: u64) -> Option<&mut Pestana> {
        self.pestanas.iter_mut().find(|p| p.id == id)
    }

    fn agregar(&mut self, hilo: ThreadKey, estado: Estado) -> u64 {
        let id = self.numero();
        let mut p = Pestana {
            id,
            hilo,
            estado,
            direccion: TextEdit::new(""),
            viva: None,
            pintor: None,
            vista_en: 0.0,
            respuesta: TextEdit::new(""),
            usuario: TextEdit::new(""),
            clave: TextEdit::new("").secure(),
            detalles: false,
        };
        p.direccion = TextEdit::new(p.url());
        self.pestanas.push(p);
        id
    }

    pub fn link(&self, entorno: &str) -> Option<Link> {
        self.entornos.get(entorno).map(|e| e.link.clone())
    }

    pub fn servidores(&self, entorno: &str) -> &[LocalServer] {
        self.entornos.get(entorno).map_or(&[], |e| &e.servidores)
    }

    pub fn plataforma(&self, entorno: &str) -> Option<&Platform> {
        self.entornos.get(entorno)?.plataforma.as_ref()
    }

    pub fn enlace(&self, entorno: &str) -> Option<MutexGuard<'_, Enlace>> {
        let e = self.entornos.get(entorno)?;
        Some(e.enlace.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn avisar(&mut self, texto: impl Into<String>) {
        self.cartel(texto.into(), None);
    }

    fn cartel(&mut self, texto: String, archivo: Option<(u64, Offered)>) {
        let id = self.numero();
        // Un archivo para guardar espera más: después no hay de dónde sacarlo.
        let dura = if archivo.is_some() { 120.0 } else { DURA_AVISO };
        self.carteles.retain(|c| c.texto != texto);
        self.carteles.push(Cartel {
            id,
            texto,
            archivo,
            hasta: ahora() + dura,
        });
        if self.carteles.len() > 3 {
            self.carteles.remove(0);
        }
    }

    fn anotar_reciente(&mut self, url: &str, titulo: &str) -> bool {
        if url_::web(url).is_none() || url.len() > 2048 {
            return false;
        }
        let nuevo = Reciente {
            url: url.into(),
            titulo: titulo.into(),
        };
        if self.recientes.first() == Some(&nuevo) {
            return false;
        }
        self.recientes.retain(|r| r.url != url);
        self.recientes.insert(0, nuevo);
        self.recientes.truncate(RECIENTES);
        true
    }

    /// Lo que dijo el servidor de una pestaña. Devuelve su número si es una nueva.
    fn poner_tab(&mut self, entorno: &Arc<str>, tab: Tab, con_direccion: bool) -> Option<u64> {
        // Las de la aplicación de T3 viven en su ventana: de acá no se pueden ver.
        if tab.runtime == "desktop" || self.cerradas.contains(&tab.tab_id) {
            return None;
        }
        let hilo = ThreadKey {
            environment: entorno.clone(),
            thread: tab.thread_id.as_str().into(),
        };
        match self
            .pestanas
            .iter_mut()
            .find(|p| p.hilo == hilo && p.tab().is_some_and(|t| t.tab_id == tab.tab_id))
        {
            Some(p) => {
                if con_direccion && p.direccion.text != tab.nav_status.url {
                    p.direccion = TextEdit::new(tab.nav_status.url.as_str());
                }
                p.estado = Estado::Lista(Box::new(tab));
                None
            }
            None => Some(self.agregar(hilo, Estado::Lista(Box::new(tab)))),
        }
    }

    pub fn editar(&mut self, id: u64, campo: fn(&mut Pestana) -> &mut TextEdit) -> &mut TextEdit {
        match self.pestanas.iter_mut().find(|p| p.id == id) {
            Some(p) => campo(p),
            None => &mut self.sobra,
        }
    }
}

/// Lo que ocupa bajar Chromium en cada plataforma, en MB, de `PreviewBrowser.ts` de T3. La versión
/// exacta la fija cada servidor: por eso es un «alrededor de».
pub fn tamano_de_chromium(p: Option<&Platform>) -> Option<u32> {
    let p = p?;
    Some(match (p.os.as_str(), p.arch.as_str()) {
        ("darwin", "arm64") => 106,
        ("darwin", _) => 112,
        ("linux", "arm64") => 130,
        ("linux", _) => 132,
        ("windows" | "win32", _) => 130,
        _ => return None,
    })
}

impl App {
    /// La pestaña del navegador que se está viendo.
    pub fn navegador_a_la_vista(&self) -> Option<u64> {
        match self.a_la_vista()? {
            Contenido::Navegador(id) => Some(id),
            _ => None,
        }
    }

    pub fn crear_navegador(&mut self) -> Option<u64> {
        let hilo = self.activo.clone()?;
        Some(self.nav.agregar(hilo, Estado::Vacia))
    }

    /// Cierra la pestaña acá y en el servidor. Devuelve la que la abrió, si sigue.
    pub fn cerrar_navegador(&mut self, id: u64) -> Option<u64> {
        let n = self.nav.pestanas.iter().position(|p| p.id == id)?;
        let p = self.nav.pestanas.remove(n);
        if let Some(pintor) = &p.pintor {
            pintor.cerrar();
        }
        let tab = p.tab()?;
        self.nav.cerradas.insert(tab.tab_id.clone());
        if let Some(e) = self.nav.entornos.get(&p.hilo.environment) {
            red::cerrar(&e.link, &self.nav.salida, tab);
        }
        self.quien_abrio(tab)
    }

    fn quien_abrio(&self, tab: &Tab) -> Option<u64> {
        let abrio = tab.opener_tab_id.as_deref()?;
        let p = self.nav.pestanas.iter();
        let mut p = p.filter(|p| p.tab().is_some_and(|t| t.tab_id == abrio));
        p.next().map(|p| p.id)
    }

    pub fn enfocar_navegador(&mut self, id: u64, tx: &mut Tx) {
        if let Some(p) = self.nav.pestana(id) {
            match p.estado {
                Estado::Vacia => tx.focus(DIRECCION, false),
                _ => tx.focus(PAGINA, false),
            }
        }
    }

    pub fn cara_navegador(&self, id: u64) -> Cara {
        let p = self.nav.pestana(id);
        let titulo = match p {
            None => String::new(),
            Some(p) => match (&p.estado, p.url()) {
                (Estado::Lista(t), _) if !t.nav_status.title.is_empty() => {
                    t.nav_status.title.clone()
                }
                (_, "") => "New tab".into(),
                (_, u) => url_::sitio(u),
            },
        };
        Cara {
            cargando: p.is_some_and(Pestana::cargando),
            ..Cara::nueva(titulo, &i::MUNDO)
        }
    }

    /// Va a lo que se escribió en la barra de dirección.
    pub fn ir(&mut self, id: u64, escrito: &str, tx: &mut Tx) {
        match url_::resolver(escrito, self.ajustes.pref.browser_search_engine.url()) {
            Ok(url) => self.ir_a(id, url, tx),
            Err(e) => self.nav.avisar(e),
        }
    }

    pub fn ir_a(&mut self, id: u64, url: String, tx: &mut Tx) {
        tx.request_poll();
        tx.focus(PAGINA, false);
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        p.direccion = TextEdit::new(url.as_str());
        if p.tab().is_some() {
            self.pedir_a_la_pagina(id, Input::Navigate { url });
            return;
        }
        // Abrir la primera pestaña hace que el servidor baje Chromium, así que antes se pregunta.
        if self.nav.con_chromium.contains(
            &*self
                .nav
                .pestana(id)
                .map_or("".into(), |p| p.hilo.environment.clone()),
        ) {
            self.abrir_en_el_servidor(id, url);
        } else if let Some(p) = self.nav.pestana_mut(id) {
            p.estado = Estado::Permiso(url);
        }
    }

    /// La persona aceptó que ese servidor baje el navegador.
    pub fn permitir_chromium(&mut self, id: u64, tx: &mut Tx) {
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        let (url, entorno) = (p.url().to_owned(), p.hilo.environment.to_string());
        self.nav.con_chromium.insert(entorno);
        self.abrir_en_el_servidor(id, url);
        self.anotar(tx);
    }

    pub fn abrir_en_el_servidor(&mut self, id: u64, url: String) {
        let Navegador {
            pestanas,
            entornos,
            salida,
            ..
        } = &mut self.nav;
        let Some(p) = pestanas.iter_mut().find(|p| p.id == id) else {
            return;
        };
        match entornos.get(&p.hilo.environment) {
            Some(e) => {
                red::abrir(&e.link, salida, id, p.hilo.clone(), url.clone());
                p.estado = Estado::Abriendo(url);
            }
            None => p.estado = Estado::NoAbrio(url, "This server is not connected".into()),
        }
    }

    /// Manda algo que mueve la página. Si el control lo tiene el agente, primero se toma: quien lo
    /// pidió está usando los botones del navegador.
    pub fn pedir_a_la_pagina(&mut self, id: u64, pedido: Input) {
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        if p.mandar(&pedido) {
            return;
        }
        if p.controla() == Some(Controller::AnotherViewer) {
            self.nav.avisar("Another viewer has control of this tab");
            return;
        }
        p.mandar(&Input::TakeControl);
        if let Some(v) = &mut p.viva {
            v.pendiente = Some(pedido);
        }
    }

    pub fn recargar(&mut self, id: u64, tx: &mut Tx) {
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        match &p.estado {
            Estado::NoAbrio(u, _) => {
                let u = u.clone();
                self.ir_a(id, u, tx);
            }
            Estado::Lista(t) if t.nav_status.tag == "LoadFailed" => {
                let url = t.nav_status.url.clone();
                self.pedir_a_la_pagina(id, Input::Navigate { url });
            }
            _ => self.pedir_a_la_pagina(
                id,
                Input::Reload {
                    ignore_cache: tx.mods().shift,
                },
            ),
        }
    }

    pub fn ajustar(&mut self, id: u64, cambio: Adjust) {
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        if let (Some(t), Some(e)) = (p.tab(), self.nav.entornos.get(&p.hilo.environment)) {
            red::ajustar(&e.link, &self.nav.salida, t, cambio);
        }
    }

    /// Un paso de zoom: 1 agranda, -1 achica, 0 vuelve al normal.
    pub fn zoom(&mut self, id: u64, paso: i32) {
        let Some(t) = self.nav.pestana(id).and_then(Pestana::tab) else {
            return;
        };
        let z = proximo_zoom(t.zoom_factor.unwrap_or(1.0), paso);
        self.ajustar(
            id,
            Adjust {
                zoom_factor: Some(z),
                ..Default::default()
            },
        );
    }

    pub fn abrir_afuera(&mut self, id: u64, tx: &mut Tx) {
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        // El `localhost` de otra máquina no es el de esta.
        let ajeno = url_::web(p.url()).is_some_and(|u| url_::es_local(&u))
            && self
                .nav
                .entornos
                .get(&p.hilo.environment)
                .and_then(|e| url_::web(e.link.session().base()))
                .is_some_and(|u| !url_::es_local(&u));
        if ajeno {
            self.nav
                .avisar("This address only works on the server's machine");
        } else {
            abrir_url(p.url(), tx);
        }
    }

    /// Un enlace del chat o de un Markdown. Un archivo se ve en el panel. Los PR y los issues van siempre al navegador del sistema; el resto,
    /// según la preferencia. Con una tecla apretada, siempre al del sistema.
    pub fn abrir_enlace(&mut self, url: &str, tx: &mut Tx) {
        if let Some(id) = url.strip_prefix("t3-html://") {
            self.abrir_html_render(id, "HTML preview", tx);
            return;
        }
        if self.abrir_contexto(url, tx) {
            return;
        }
        let m = tx.mods();
        let con_tecla = m.cmd || m.ctrl || m.alt || m.shift || m.logo;
        let archivo = crate::archivos::de_enlace(url).map(|(a, _)| a);
        if let Some(archivo) = archivo.or_else(|| self.enlace_de_un_archivo(url)) {
            // Uno de afuera de la carpeta no se puede ver acá.
            if con_tecla || !self.ver_archivo(&archivo, tx) {
                self.abrir_archivo(&archivo, tx);
            }
            return;
        }
        if con_tecla {
            return abrir_url(url, tx);
        }
        self.abrir_en_el_panel(url, tx);
    }

    /// Pide la dirección firmada de un `html_render` en segundo plano (sin trabar la pantalla)
    /// y la abre cuando vuelve el servidor.
    pub fn abrir_html_render(&mut self, attachment_id: &str, titulo: &str, _tx: &mut Tx) {
        let Some(key) = self.activo.clone() else {
            return;
        };
        let Some(link) = self.enlaces.get(&key.environment).cloned() else {
            return;
        };
        let id = attachment_id.to_owned();
        let titulo = titulo.to_owned();
        let nombre_archivo = nombre_archivo_html(&titulo);
        let fragmento = fragmento_tema_html(self.tema());
        let tx = self.nav.html_tx.clone();
        let avisar = self.avisar.clone();
        let _ = std::thread::Builder::new()
            .name("t4-html".into())
            .spawn(move || {
                let base = link.session().base().to_owned();
                let recurso = serde_json::json!({
                    "resource": {
                        "_tag": "attachment",
                        "attachmentId": id,
                        "fileName": nombre_archivo,
                        "mimeType": "text/html",
                        "disposition": "inline",
                    }
                });
                let resp: Option<serde_json::Value> = link
                    .client_within(Duration::from_secs(5))
                    .and_then(|c| c.call("assets.createUrl", &recurso).ok())
                    .and_then(|raw| serde_json::from_str(raw.get()).ok());
                let res = match resp.and_then(|r| {
                    r["relativeUrl"]
                        .as_str()
                        .and_then(|s| s.strip_prefix('/'))
                        .filter(|s| !s.starts_with('/'))
                        .map(str::to_owned)
                }) {
                    Some(rel) => Ok((format!("{base}/{rel}{fragmento}"), titulo)),
                    None => Err("The server did not answer.".into()),
                };
                let _ = tx.send(res);
                if let Some(a) = avisar {
                    a();
                }
            });
    }

    /// Una página, en el navegador de acá adentro si se prefiere; si no, en el del sistema.
    pub fn abrir_en_el_panel(&mut self, url: &str, tx: &mut Tx) {
        let web = url_::web(url);
        let adentro = self.nav.enlaces_adentro
            && self.activo.is_some()
            && web.is_some_and(|u| !url_::es_pr_o_issue(&u) && !self.es_enlace_del_hilo(url));
        if !adentro {
            return abrir_url(url, tx);
        }
        // Si ya está abierto, se muestra esa.
        let ya = self.activo.as_ref().and_then(|k| {
            let mut p = self.nav.pestanas.iter();
            p.find(|p| p.hilo == *k && p.url() == url).map(|p| p.id)
        });
        if let Some(id) = ya {
            return self.elegir(Contenido::Navegador(id), tx);
        }
        self.nueva_del_navegador(tx);
        if let Some(id) = self.navegador_a_la_vista() {
            self.ir_a(id, url.to_owned(), tx);
        }
    }

    /// Un PR o issue que T3 ya enlazó con el hilo, aunque su dirección no se reconozca.
    fn es_enlace_del_hilo(&self, url: &str) -> bool {
        let fila = self.activo.as_ref().and_then(|k| self.barra.fila_de(k));
        fila.is_some_and(|r| {
            let mut todos = r.pull_requests.iter().chain(&r.issues);
            todos.any(|e| e.url == url)
        })
    }

    pub fn tomar_control(&mut self, id: u64, si: bool, tx: &mut Tx) {
        if si {
            tx.focus(PAGINA, false);
        }
        if let Some(p) = self.nav.pestana_mut(id) {
            if !si {
                soltar_todo(p);
            }
            p.mandar(if si {
                &Input::TakeControl
            } else {
                &Input::ReleaseControl
            });
        }
    }

    pub fn contestar(&mut self, id: u64, acepta: bool, tx: &mut Tx) {
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        let Some(d) = p.dialogo().cloned() else {
            return;
        };
        let auth = d.kind == "auth" && acepta;
        let mandado = p.mandar(&Input::Dialog {
            accept: acepta,
            prompt_text: (acepta && d.kind == "prompt").then(|| p.respuesta.text.to_string()),
            auth_challenge_id: d.auth_challenge_id.clone(),
            username: auth.then(|| p.usuario.text.to_string()),
            password: auth.then(|| p.clave.text.to_string()),
        });
        if mandado {
            p.clave = TextEdit::new("").secure();
            if let Some(c) = p.viva.as_mut().and_then(|v| v.control.as_mut()) {
                c.dialog = None;
            }
            // Se sigue escribiendo en la página.
            tx.focus(PAGINA, false);
        }
    }

    pub fn elegir_del_menu(&mut self, id: u64, index: usize, tx: &mut Tx) {
        tx.focus(PAGINA, false);
        if let Some(p) = self.nav.pestana_mut(id)
            && let Some(m) = p.viva.as_mut().and_then(|v| v.menu.take())
        {
            p.mandar(&Input::SelectMenu { id: m.id, index });
        }
    }

    /// Contesta el pedido de archivos de la página. Sin rutas, lo cancela.
    pub fn subir(&mut self, id: u64, rutas: Vec<PathBuf>) {
        let Navegador {
            pestanas,
            entornos,
            salida,
            ..
        } = &mut self.nav;
        let Some(p) = pestanas.iter_mut().find(|p| p.id == id) else {
            return;
        };
        let Some(pedido) = p.viva.as_mut().and_then(|v| v.archivos.take()) else {
            return;
        };
        if let (Some(t), Some(e)) = (p.tab(), entornos.get(&p.hilo.environment)) {
            red::subir(&e.link, salida, t.clone(), pedido.id, rutas);
        }
    }

    pub fn elegir_archivos(&mut self, id: u64, tx: &mut Tx) {
        let Some(pide) = self
            .nav
            .pestana(id)
            .and_then(|p| p.viva.as_ref()?.archivos.clone())
        else {
            return;
        };
        let varios = pide.varios;
        let opciones = FileDialogOptions::new().confirm_label("Choose");
        let sirve = move |s: &mut App, r: Result<Option<Vec<PathBuf>>, _>, _: &mut Tx| match r {
            Ok(Some(rutas)) => s.subir(id, rutas),
            Ok(None) => {}
            Err(_) => s.nav.avisar("Could not open the file picker"),
        };
        if varios {
            tx.open_files(opciones, sirve);
        } else {
            tx.open_file(opciones, move |s: &mut App, r, tx| {
                sirve(s, r.map(|r| r.map(|r| vec![r])), tx);
            });
        }
    }

    pub fn guardar_archivo(&mut self, cartel: u64) {
        let Some(n) = self.nav.carteles.iter().position(|c| c.id == cartel) else {
            return;
        };
        if let Some((id, archivo)) = self.nav.carteles.remove(n).archivo {
            self.guardar_ofrecido(id, archivo);
        }
    }

    pub fn guardar_ofrecido(&mut self, id: u64, archivo: Offered) {
        let Some(p) = self.nav.pestana(id) else {
            return self.nav.avisar("The tab that had this file is closed");
        };
        if let (Some(t), Some(e)) = (p.tab(), self.nav.entornos.get(&p.hilo.environment)) {
            red::guardar(
                &e.link,
                &self.nav.salida,
                t.clone(),
                archivo.id,
                archivo.file_name,
                self.nav.bajadas.clone(),
            );
        }
    }

    // ---- la entrada ----

    fn a_pagina(&self, p: &Pestana, x: f32, y: f32) -> (f32, f32) {
        let k = p.achique(self.nav.sala);
        (x / k, y / k)
    }

    pub fn raton(
        &mut self,
        id: u64,
        accion: MouseAction,
        (x, y): (f32, f32),
        boton: MouseButton,
        clics: u32,
        tx: &mut Tx,
    ) {
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        let (px, py) = self.a_pagina(p, x, y);
        if accion == MouseAction::Down {
            self.nav.marca = (x, y);
        }
        if accion != MouseAction::Move || boton != MouseButton::None {
            self.nav.uso = ahora();
        }
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        let Some(v) = &mut p.viva else { return };
        match accion {
            MouseAction::Down => {
                v.menu = None;
                v.botones |= boton.bit();
            }
            MouseAction::Up => v.botones &= !boton.bit(),
            MouseAction::Move if v.botones == 0 => {
                v.pregunta = Some((px, py));
            }
            MouseAction::Move => {}
        }
        let buttons = v.botones;
        p.mandar(&Input::Mouse {
            action: accion,
            x: px,
            y: py,
            button: boton,
            buttons,
            click_count: clics,
            modifiers: teclas::mods(tx.mods()),
        });
        self.preguntar_cursor(id, tx);
    }

    pub fn arrastrando(&self, id: u64) -> bool {
        self.nav
            .pestana(id)
            .and_then(|p| p.viva.as_ref())
            .is_some_and(|v| v.botones != 0)
    }

    pub fn rueda(&mut self, id: u64, w: &rune::WheelEvent) {
        if w.dx == 0.0 && w.dy == 0.0 {
            return;
        }
        self.nav.uso = ahora();
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        // La inercia de macOS llega como más eventos iguales, así que sale sola. Rune cuenta hacia
        // dónde va el contenido; el DOM, hacia dónde va la vista.
        let (x, y) = self.a_pagina(p, w.x, w.y);
        p.mandar(&Input::Wheel {
            x,
            y,
            delta_x: -w.dx,
            delta_y: -w.dy,
            modifiers: teclas::mods(w.mods),
        });
    }

    pub fn tecla(&mut self, id: u64, ev: &KeyEvent, accion: KeyAction, tx: &mut Tx) -> bool {
        self.nav.uso = ahora();
        if let Key::Command(c) = ev.key {
            if es_de_la_app(ev) {
                return false;
            }
            if self.atajo_del_navegador(id, c, accion, tx) {
                return true;
            }
            if c == 'v' && !ev.mods.alt {
                // Se pega de este lado: el portapapeles del servidor es el de otra máquina.
                if accion == KeyAction::Down {
                    tx.read_clipboard(move |s: &mut App, contenido, _| {
                        let letras: Vec<char> = contenido.text().chars().collect();
                        if let Some(p) = s.nav.pestana(id) {
                            for parte in letras.chunks(TEXTO_MAX) {
                                p.mandar(&Input::Text {
                                    text: parte.iter().collect(),
                                });
                            }
                        }
                    });
                }
                return true;
            }
        }
        let Some(entrada) = teclas::input(ev, tx.physical_key(), accion) else {
            return false;
        };
        let Input::Key { code, key, .. } = &entrada else {
            return false;
        };
        let cual = if code.is_empty() { key } else { code }.clone();
        let Some(p) = self.nav.pestana_mut(id) else {
            return false;
        };
        match accion {
            KeyAction::Down => {
                p.mandar(&entrada);
                if matches!(ev.key, Key::Command(_)) {
                    // macOS no avisa que se soltó una tecla mientras Cmd sigue apretada.
                    soltar(p, &entrada);
                } else if let Some(v) = &mut p.viva {
                    v.apretadas.insert(cual, entrada);
                }
            }
            // Puede volver con otra letra si Mayúsculas se soltó antes: vale la que bajó.
            KeyAction::Up => {
                if let Some(bajo) = p.viva.as_mut().and_then(|v| v.apretadas.remove(&cual)) {
                    soltar(p, &bajo);
                }
            }
        }
        true
    }

    /// Los atajos que son del navegador y no de la página.
    pub fn atajo_del_navegador(
        &mut self,
        id: u64,
        c: char,
        accion: KeyAction,
        tx: &mut Tx,
    ) -> bool {
        if !matches!(c, 'l' | 'r' | '[' | ']' | '=' | '+' | '-' | '0' | 'f') || tx.mods().alt {
            return false;
        }
        if accion == KeyAction::Up {
            return true;
        }
        match c {
            'l' => {
                tx.focus(DIRECCION, true);
                if let Some(p) = self.nav.pestana_mut(id) {
                    p.elegir_direccion();
                }
            }
            'r' => self.recargar(id, tx),
            '[' => self.pedir_a_la_pagina(id, Input::History { delta: -1 }),
            ']' => self.pedir_a_la_pagina(id, Input::History { delta: 1 }),
            '=' | '+' => self.zoom(id, 1),
            '-' => self.zoom(id, -1),
            '0' => self.zoom(id, 0),
            // El servidor no tiene cómo buscar en la página, y T3 tampoco lo ofrece acá.
            _ => self
                .nav
                .avisar("Find on page isn't available for this page"),
        }
        true
    }

    pub fn poner_foco(&mut self, id: u64, si: bool) {
        self.nav.foco = si;
        self.nav.componiendo.clear();
        if !si && let Some(p) = self.nav.pestana_mut(id) {
            soltar_todo(p);
        }
    }

    fn preguntar_cursor(&mut self, id: u64, tx: &mut Tx) {
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        let Some(v) = &mut p.viva else { return };
        let Some((x, y)) = v.pregunta else { return };
        let falta = CADA_PREGUNTA - (ahora() - v.pregunto);
        if falta > 0.0 {
            tx.wake_after_key(RELOJ, Duration::from_secs_f64(falta));
            return;
        }
        v.pregunta = None;
        v.pregunto = ahora();
        p.mandar(&Input::Probe { x, y });
    }

    pub fn medir_sala(&mut self, sala: (f32, f32), tx: &mut Tx) {
        if self.nav.sala != sala {
            self.nav.sala = sala;
            self.nav.sala_en = ahora();
            tx.request_poll();
        }
    }

    /// El tope del cuadro en píxeles de la pantalla, según el enlace.
    fn tope(&self, entorno: &str) -> (u32, u32) {
        let k = self.nav.escala * self.nav.enlace(entorno).map_or(1.0, |e| e.tope());
        let px = |v: f32| (v.floor() * k).round().max(1.0) as u32;
        (px(self.nav.sala.0), px(self.nav.sala.1))
    }

    /// Manda el tamaño nuevo de a pasos y, cuando se queda quieto, el tope del cuadro.
    fn seguir_tamano(&mut self, id: u64, tx: &mut Tx) {
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        let tope = self.tope(&p.hilo.environment);
        let (sala, sala_en) = (self.nav.sala, self.nav.sala_en);
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        let Some(v) = &mut p.viva else { return };
        let Some(preview) = v.preview.clone() else {
            return;
        };
        let t = (sala.0.floor() as u32, sala.1.floor() as u32);
        if t.0 == 0 || t.1 == 0 {
            return;
        }
        let mut espera = |s: f64| tx.wake_after(Duration::from_secs_f64(s));
        if t != v.tamano && preview.in_control() {
            let falta = CADA_TAMANO - (ahora() - v.tamano_en);
            if falta > 0.0 {
                espera(falta);
            } else {
                preview.send(&Input::Resize {
                    width: t.0,
                    height: t.1,
                });
                v.tamano = t;
                v.tamano_en = ahora();
            }
        }
        if tope != v.tope {
            let falta = TOPE_DESPUES - (ahora() - sala_en);
            if falta > 0.0 {
                espera(falta);
            } else {
                preview.set_frame_cap(tope.0, tope.1);
                v.tope = tope;
            }
        }
    }

    // ---- el servidor ----

    fn conectar_vista(&mut self, id: u64) {
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        let (Some(tab), Some(e)) = (p.tab().cloned(), self.nav.entornos.get(&p.hilo.environment))
        else {
            return;
        };
        let tope = self.tope(&p.hilo.environment);
        let (link, enlace) = (e.link.clone(), e.enlace.clone());
        let calidad = enlace
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .calidad();
        let (salida, conexion) = (self.nav.salida.clone(), self.nav.numero());
        let avisar = salida.avisar.clone();
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        let pintor = match &p.pintor {
            Some(x) => x.clone(),
            None => {
                let superficie = NativeSurface::new();
                if let Some(w) = avisar {
                    superficie.set_waker(w);
                }
                let Ok(x) = Pintor::nuevo(superficie) else {
                    return;
                };
                p.pintor.insert(x).clone()
            }
        };
        pintor.envejecer();
        let opciones = Options {
            max_width: tope.0,
            max_height: tope.1,
            quality: calidad,
            interactive: true,
        };
        p.viva = Some(Viva {
            id: conexion,
            conexion: Conexion::abrir(conexion, link, tab, opciones, pintor, enlace, salida),
            preview: None,
            abierta: ahora(),
            control: None,
            problema: None,
            cortada: false,
            menu: None,
            archivos: None,
            pagina: (0.0, 0.0),
            agente: None,
            sobre_texto: false,
            pregunta: None,
            pregunto: 0.0,
            tamano: (0, 0),
            tamano_en: 0.0,
            tope,
            botones: 0,
            apretadas: HashMap::new(),
            pendiente: None,
            cambiar: false,
        });
    }

    /// Cambia la calidad si el enlace lo pide y nadie está en medio de algo.
    fn cambiar_calidad(&mut self, id: u64, tx: &mut Tx) {
        let quieto = ahora() - self.nav.uso;
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        let entorno = p.hilo.environment.clone();
        let dialogo = p.dialogo().is_some();
        let Some(v) = p.viva.as_mut().filter(|v| v.cambiar) else {
            return;
        };
        let ocupada = v.botones != 0 || !v.apretadas.is_empty() || dialogo;
        if ocupada || v.archivos.is_some() || v.menu.is_some() || quieto < QUIETO {
            tx.wake_after(Duration::from_secs_f64(QUIETO / 2.0));
            return;
        }
        v.cambiar = false;
        let cambio = self
            .nav
            .enlace(&entorno)
            .and_then(|mut e| e.decidir(ahora()).then(|| e.calidad()));
        let Some(calidad) = cambio else { return };
        let tope = self.tope(&entorno);
        if let Some(v) = self.nav.pestana_mut(id).and_then(|p| p.viva.as_mut()) {
            v.conexion.rehacer(calidad, tope);
            v.tope = tope;
            // Soltarla la cierra; el hilo de la conexión abre otra.
            v.preview = None;
        }
    }

    /// La imagen de `id`, si es la conexión que manda el aviso.
    fn de_vista(&mut self, conexion: u64, que: DeVista, tx: &mut Tx) {
        let Some(n) = self
            .nav
            .pestanas
            .iter()
            .position(|p| p.viva.as_ref().is_some_and(|v| v.id == conexion))
        else {
            return;
        };
        let p = &mut self.nav.pestanas[n];
        let (id, entorno) = (p.id, p.hilo.environment.to_string());
        let Some(v) = p.viva.as_mut() else { return };
        match que {
            DeVista::Conectada(preview) => {
                v.preview = Some(preview);
                v.cortada = false;
                v.tamano = (0, 0);
                v.botones = 0;
                v.apretadas.clear();
            }
            DeVista::PrimerCuadro => {
                v.problema = None;
                if self.nav.con_chromium.insert(entorno) {
                    self.anotar(tx);
                }
            }
            DeVista::ConvieneCambiar => v.cambiar = true,
            DeVista::Cortada(End::Gone) => self.se_cerro(id),
            DeVista::Cortada(_) => {
                v.preview = None;
                v.control = None;
                v.menu = None;
                v.archivos = None;
                v.agente = None;
                v.botones = 0;
                v.apretadas.clear();
                v.cortada = true;
            }
            DeVista::Rendida(e) => {
                v.preview = None;
                v.problema = Some(Problema::Rendida(e));
            }
            DeVista::Aviso(a) => self.de_pagina(id, a, tx),
        }
    }

    fn de_pagina(&mut self, id: u64, aviso: Notice, tx: &mut Tx) {
        let Some(p) = self.nav.pestana_mut(id) else {
            return;
        };
        let antes = p.dialogo().and_then(|d| d.dialog_id.clone());
        let habia = p.dialogo().is_some();
        let Some(v) = p.viva.as_mut() else { return };
        match aviso {
            Notice::Viewport { width, height } => v.pagina = (width, height),
            Notice::Control(c) => {
                if let Some(d) = &c.dialog
                    && (!habia || d.dialog_id != antes)
                {
                    p.respuesta = TextEdit::new(d.default_value.as_str());
                    p.usuario = TextEdit::new("");
                    p.clave = TextEdit::new("").secure();
                    let campo = match d.kind.as_str() {
                        "prompt" => Some("dialogo-respuesta"),
                        "auth" => Some("dialogo-usuario"),
                        _ => None,
                    };
                    if let Some(c) = campo {
                        tx.focus_when_shown(c, true);
                    }
                } else if c.dialog.is_none() && habia {
                    tx.focus(PAGINA, false);
                }
                let mia = c.controller == Controller::You;
                if c.controller != Controller::Agent {
                    v.agente = None;
                }
                if !mia {
                    v.menu = None;
                    v.archivos = None;
                }
                v.control = Some(c);
                if mia && let Some(i) = v.pendiente.take() {
                    p.mandar(&i);
                }
            }
            Notice::SelectMenu(m) => v.menu = Some(m),
            Notice::SelectMenuClosed { id } => {
                if v.menu.as_ref().is_some_and(|m| m.id == id) {
                    v.menu = None;
                }
            }
            Notice::Clipboard { text } => tx.copy(text),
            Notice::Probe { editable, .. } => v.sobre_texto = editable,
            Notice::Pointer { x, y, .. } => v.agente = Some((x, y)),
            Notice::HostSetup { need, command } => {
                v.problema = Some(Problema::Preparar {
                    que: need,
                    comando: command,
                });
            }
            Notice::Unavailable { message } => v.problema = Some(Problema::Espera(message)),
            // La pestaña nueva llega por el otro canal, con quién la abrió.
            Notice::Popup { .. } => {}
            Notice::Download {
                id: archivo,
                file_name,
                size_bytes,
            } => {
                let texto = format!("Downloaded {file_name} ({})", tamano(size_bytes));
                self.nav.cartel(
                    texto,
                    Some((
                        id,
                        Offered {
                            id: archivo,
                            file_name,
                        },
                    )),
                );
            }
            Notice::FileChooser { id, multiple, .. } => {
                v.archivos = Some(PideArchivos {
                    id,
                    varios: multiple,
                });
            }
            Notice::FileChooserClosed { id } => {
                if v.archivos.as_ref().is_some_and(|a| a.id == id) {
                    v.archivos = None;
                }
            }
            Notice::FrameCapSupported | Notice::Unknown => {}
        }
    }

    /// El servidor cerró la pestaña, o la cerró otro.
    fn se_cerro(&mut self, id: u64) {
        let Some(n) = self.nav.pestanas.iter().position(|p| p.id == id) else {
            return;
        };
        let p = self.nav.pestanas.remove(n);
        if let Some(x) = &p.pintor {
            x.cerrar();
        }
        let sigue = p.tab().and_then(|t| self.quien_abrio(t));
        if let Some(h) = self.panel.hilos.get_mut(&p.hilo) {
            h.quitar(Contenido::Navegador(id), sigue.map(Contenido::Navegador));
        }
    }

    /// Suma al panel una pestaña que apareció en el servidor, y la muestra si corresponde.
    fn aparecio(&mut self, id: u64, nueva: bool) {
        let Some(p) = self.nav.pestana(id) else {
            return;
        };
        let Some(t) = p.tab() else { return };
        let hilo = p.hilo.clone();
        let pedido = t.reveal_request.clone();
        let popup = self.quien_abrio(t);
        let sin_pedir = nueva && (t.reveal == Some(true) || popup.is_some());
        let pide = pedido
            .as_ref()
            .is_some_and(|r| self.nav.atendidos.insert(r.id.clone()));
        // Las que ya estaban al llegar no abren nada: se ven al abrir el panel.
        let mostrar = sin_pedir || (pide && self.nav.listas.get(&hilo).is_some_and(|l| l.hubo));
        let fuerza = pide && pedido.is_some_and(|r| r.force);
        let es_el_activo = self.activo.as_ref() == Some(&hilo);
        // El popup lo abrió la página que se está usando: no es una interrupción.
        let en_uso = es_el_activo
            && popup.is_none()
            && self.navegador_a_la_vista().is_some_and(|v| v != id)
            && ahora() - self.nav.uso < EN_USO;
        let c = Contenido::Navegador(id);
        let h = self.panel.hilos.entry(hilo).or_default();
        h.agregar(c, false);
        if mostrar && (!en_uso || fuerza) {
            h.abierto = true;
            h.activa = Some(c);
        }
    }

    fn poner_lista(&mut self, hilo: ThreadKey, lista: List, tx: &mut Tx) {
        let foco = tx.focused() == Some(DIRECCION);
        let primera = {
            let l = self.nav.listas.entry(hilo.clone()).or_default();
            l.pedida = false;
            l.al_dia = true;
            l.revision = lista.revision;
            !std::mem::replace(&mut l.hubo, true)
        };
        if let Some(e) = self.nav.entornos.get_mut(&hilo.environment) {
            e.epoca = lista.server_epoch;
        }
        let siguen: HashSet<String> = lista.sessions.iter().map(|t| t.tab_id.clone()).collect();
        let se_fueron: Vec<u64> = self
            .nav
            .pestanas
            .iter()
            .filter(|p| p.hilo == hilo && p.tab().is_some_and(|t| !siguen.contains(&t.tab_id)))
            .map(|p| p.id)
            .collect();
        for id in se_fueron {
            self.se_cerro(id);
        }
        // Una pestaña del navegador del servidor prueba que ya lo tiene.
        if lista.sessions.iter().any(|t| t.runtime == "server")
            && self.nav.con_chromium.insert(hilo.environment.to_string())
        {
            self.anotar(tx);
        }
        for t in lista.sessions {
            if let Some(id) = self.nav.poner_tab(&hilo.environment, t, !foco) {
                self.aparecio(id, !primera);
            }
        }
        let guardados = self
            .nav
            .listas
            .get_mut(&hilo)
            .map(|l| std::mem::take(&mut l.guardados));
        for (revision, e) in guardados.into_iter().flatten() {
            self.evento(&hilo.environment, e, revision, tx);
        }
    }

    fn evento(&mut self, entorno: &Arc<str>, evento: TabEvent, revision: u64, tx: &mut Tx) {
        let de = match &evento {
            TabEvent::Opened { snapshot }
            | TabEvent::Navigated { snapshot }
            | TabEvent::Resized { snapshot } => &snapshot.thread_id,
            TabEvent::Failed { thread_id, .. } | TabEvent::Closed { thread_id, .. } => thread_id,
            TabEvent::Unknown => return,
        };
        let hilo = ThreadKey {
            environment: entorno.clone(),
            thread: de.as_str().into(),
        };
        let l = self.nav.listas.entry(hilo.clone()).or_default();
        if l.pedida {
            l.guardados.push((revision, evento));
            return;
        }
        if revision > 0 && revision <= l.revision {
            return;
        }
        l.revision = l.revision.max(revision);
        let foco = tx.focused() == Some(DIRECCION);
        let buscar = |s: &Self, tab: &str| {
            let mut p = s.nav.pestanas.iter();
            p.find(|p| p.hilo == hilo && p.tab().is_some_and(|t| t.tab_id == tab))
                .map(|p| p.id)
        };
        match evento {
            TabEvent::Opened { snapshot }
            | TabEvent::Navigated { snapshot }
            | TabEvent::Resized { snapshot } => {
                let (nav, cual) = (snapshot.nav_status.clone(), snapshot.tab_id.clone());
                // La que se acaba de abrir desde acá espera su respuesta, que dice cuál es.
                let propia = self
                    .nav
                    .pestanas
                    .iter()
                    .any(|p| p.hilo == hilo && matches!(p.estado, Estado::Abriendo(_)))
                    && buscar(self, &cual).is_none();
                if propia && snapshot.automation_owner.is_none() && snapshot.opener_tab_id.is_none()
                {
                    return;
                }
                match self.nav.poner_tab(entorno, *snapshot, !foco) {
                    Some(id) => self.aparecio(id, true),
                    None => {
                        if let Some(id) = buscar(self, &cual) {
                            self.aparecio(id, false);
                        }
                    }
                }
                if nav.tag == "Success" && self.nav.anotar_reciente(&nav.url, &nav.title) {
                    self.anotar(tx);
                }
            }
            TabEvent::Failed {
                tab_id,
                url,
                title,
                description,
                download,
                can_go_back,
                can_go_forward,
                ..
            } => {
                let id = buscar(self, &tab_id);
                if let Some(p) = id.and_then(|id| self.nav.pestana_mut(id))
                    && let Estado::Lista(t) = &mut p.estado
                {
                    t.can_go_back = can_go_back.unwrap_or(t.can_go_back);
                    t.can_go_forward = can_go_forward.unwrap_or(t.can_go_forward);
                    if !foco {
                        p.direccion = TextEdit::new(url.as_str());
                    }
                    t.nav_status = NavStatus {
                        tag: "LoadFailed".into(),
                        url,
                        title,
                        description,
                        download,
                    };
                }
            }
            TabEvent::Closed { tab_id, .. } => {
                self.nav.cerradas.remove(&tab_id);
                if let Some(id) = buscar(self, &tab_id) {
                    self.se_cerro(id);
                }
            }
            TabEvent::Unknown => {}
        }
    }

    fn se_abrio(&mut self, id: u64, hilo: &ThreadKey, r: Result<Box<Tab>, String>) {
        let Some(p) = self.nav.pestana_mut(id) else {
            // Se cerró mientras se abría.
            if let (Ok(t), Some(e)) = (r, self.nav.entornos.get(&hilo.environment)) {
                self.nav.cerradas.insert(t.tab_id.clone());
                red::cerrar(&e.link, &self.nav.salida, &t);
            }
            return;
        };
        let t = match r {
            Ok(t) => t,
            Err(e) => {
                p.estado = Estado::NoAbrio(p.url().to_owned(), e);
                return;
            }
        };
        // Pudo haber llegado antes en una lista, como si fuera de otro.
        let doble = self
            .nav
            .pestanas
            .iter()
            .find(|p| p.hilo == *hilo && p.tab().is_some_and(|x| x.tab_id == t.tab_id));
        if let Some(doble) = doble.map(|p| p.id) {
            self.se_cerro(doble);
        }
        if let Some(p) = self.nav.pestana_mut(id) {
            p.estado = Estado::Lista(t);
        }
        // Los cambios que llegaron antes que la respuesta no se sabía de quién eran.
        if let Some(l) = self.nav.listas.get_mut(hilo) {
            l.al_dia = false;
        }
    }

    /// Lo que hace el navegador en cada vuelta.
    pub fn poner_al_dia_navegador(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        self.nav.escala = tx.scale();
        while let Ok(res) = self.nav.html_rx.try_recv() {
            cambio = true;
            match res {
                Ok((url, titulo)) => {
                    if let Some(abrir) = crate::ABRIR_HTML.get() {
                        abrir(&titulo, &url);
                    } else {
                        self.abrir_en_el_panel(&url, tx);
                    }
                }
                Err(msg) => {
                    self.acciones
                        .cartel("Could not open HTML preview", msg, self.reloj);
                }
            }
        }
        while let Ok(a) = self.nav.recibe.try_recv() {
            cambio = true;
            match a {
                Aviso::Escuchando(entorno) => {
                    for (k, l) in &mut self.nav.listas {
                        if k.environment == entorno {
                            l.al_dia = false;
                        }
                    }
                    if let Some(e) = self.nav.entornos.get_mut(&entorno) {
                        e.escuchando = true;
                    }
                }
                Aviso::Plataforma(entorno, p) => {
                    if let Some(e) = self.nav.entornos.get_mut(&entorno) {
                        e.plataforma = Some(p);
                    }
                }
                Aviso::Evento {
                    entorno,
                    evento,
                    revision,
                    epoca,
                } => {
                    let otra = self.nav.entornos.get(&entorno).is_some_and(|e| {
                        !e.epoca.is_empty() && !epoca.is_empty() && e.epoca != epoca
                    });
                    if otra {
                        // El servidor arrancó de nuevo: sus revisiones empiezan otra vez.
                        for (k, l) in &mut self.nav.listas {
                            if k.environment == entorno {
                                (l.revision, l.al_dia) = (0, false);
                            }
                        }
                        if let Some(e) = self.nav.entornos.get_mut(&entorno) {
                            e.epoca = epoca;
                        }
                    }
                    self.evento(&entorno, evento, revision, tx);
                }
                Aviso::Lista(hilo, Ok(l)) => self.poner_lista(hilo, l, tx),
                Aviso::Lista(hilo, Err(_)) => {
                    if let Some(l) = self.nav.listas.get_mut(&hilo) {
                        // Se vuelve a pedir con la próxima conexión.
                        (l.pedida, l.al_dia) = (false, true);
                        l.guardados.clear();
                    }
                }
                Aviso::Abierta(id, hilo, r) => self.se_abrio(id, &hilo, r),
                Aviso::Locales(entorno, hay) => {
                    let base = self.nav.entornos.get(&entorno).map(|e| e.link.session());
                    // El propio T3 no es una página para abrir.
                    let propio = base
                        .and_then(|s| url_::web(s.base()))
                        .and_then(|u| u.port_or_known_default());
                    if let Some(e) = self.nav.entornos.get_mut(&entorno) {
                        e.servidores = hay;
                        e.servidores.retain(|s| Some(s.port) != propio);
                    }
                }
                Aviso::Vista(conexion, que) => self.de_vista(conexion, que, tx),
                Aviso::Guardado(Ok(ruta)) => {
                    let n = ruta.file_name().unwrap_or_default().to_string_lossy();
                    let texto = format!("Saved {n} to Downloads");
                    self.nav.avisar(texto);
                }
                Aviso::Guardado(Err(e)) | Aviso::Fallo(e) => self.nav.avisar(e),
                Aviso::Navegadores(hay) => self.nav.sesiones.hay = Some(hay),
                Aviso::SesionesListas(e, r) => self.sesiones_listas(&e, r),
                Aviso::SesionesPuestas(r) => self.sesiones_puestas(r),
            }
        }
        cambio |= self.seguir_lo_visible(tx);
        let t = ahora();
        let habia = self.nav.carteles.len();
        self.nav.carteles.retain(|c| c.hasta > t);
        cambio |= habia != self.nav.carteles.len();
        if let Some(h) = self.nav.carteles.iter().map(|c| c.hasta).reduce(f64::min) {
            tx.wake_after(Duration::from_secs_f64((h - t).max(0.01)));
        }
        cambio
    }

    /// Conecta la pestaña que se ve y desconecta las demás. Con el panel cerrado no queda ninguna.
    fn seguir_lo_visible(&mut self, tx: &mut Tx) -> bool {
        let mut cambio = false;
        let visible = self.navegador_a_la_vista();
        // Las pestañas del hilo abierto, una vez por conexión.
        if let Some(k) = self.activo.clone()
            && let Some(e) = self.nav.entornos.get(&k.environment)
            && e.escuchando
        {
            let l = self.nav.listas.entry(k.clone()).or_default();
            if !l.al_dia && !l.pedida {
                l.pedida = true;
                red::listar(&e.link, &self.nav.salida, k);
            }
        }
        for p in &mut self.nav.pestanas {
            if p.viva.is_some() && Some(p.id) != visible {
                soltar_todo(p);
                p.viva = None;
                cambio = true;
            }
        }
        let vacia = visible
            .and_then(|id| self.nav.pestana(id))
            .filter(|p| matches!(p.estado, Estado::Vacia))
            .map(|p| p.hilo.environment.clone());
        let salida = self.nav.salida.clone();
        for (k, e) in &mut self.nav.entornos {
            let busca = vacia.as_ref() == Some(k);
            if busca && e.locales.is_none() {
                e.locales = Some(Locales::buscar(k.clone(), e.link.clone(), salida.clone()));
            } else if !busca {
                e.locales = None;
            }
        }
        let Some(id) = visible else {
            return cambio;
        };
        let sala = self.nav.sala;
        if let Some(p) = self.nav.pestana_mut(id) {
            p.vista_en = ahora();
            if p.viva.is_none() && p.tab().is_some() && sala.0 >= 1.0 && sala.1 >= 1.0 {
                self.conectar_vista(id);
                cambio = true;
            }
        }
        self.soltar_cuadros(id);
        self.seguir_tamano(id, tx);
        self.preguntar_cursor(id, tx);
        self.cambiar_calidad(id, tx);
        if let Some(p) = self.nav.pestana(id)
            && let Some(v) = &p.viva
            && !p.pintor.as_ref().is_some_and(Pintor::al_dia)
        {
            // Para decir que no llega ninguna imagen.
            let falta = SIN_IMAGEN - (ahora() - v.abierta);
            if falta > 0.0 {
                tx.wake_after(Duration::from_secs_f64(falta + 0.01));
            } else {
                cambio = true;
            }
        }
        cambio
    }

    /// Los últimos cuadros ocupan memoria: solo los guardan las que se vieron hace poco.
    fn soltar_cuadros(&mut self, visible: u64) {
        let con = |p: &&Pestana| p.pintor.is_some() && p.id != visible;
        while self.nav.pestanas.iter().filter(con).count() >= CON_CUADRO {
            let vieja = self
                .nav
                .pestanas
                .iter_mut()
                .filter(|p| p.pintor.is_some() && p.id != visible)
                .min_by(|a, b| a.vista_en.total_cmp(&b.vista_en));
            if let Some(x) = vieja.and_then(|p| p.pintor.take()) {
                x.cerrar();
            }
        }
    }
}

impl Viva {
    /// Pasó un rato sin que llegue ningún cuadro.
    pub fn demorada(&self) -> bool {
        ahora() - self.abierta >= SIN_IMAGEN
    }
}

/// El texto compuesto (´ + e, ~ + n, o un teclado japonés) llega por acá y no como tecla.
pub fn componer(s: &mut App, ime: &Ime, _: &mut Tx) -> bool {
    if !s.nav.foco {
        return false;
    }
    let Some(id) = s.navegador_a_la_vista() else {
        return false;
    };
    s.nav.uso = ahora();
    match ime {
        Ime::Preedit(texto, ..) => s.nav.componiendo = texto.clone(),
        Ime::Commit(texto) => {
            s.nav.componiendo.clear();
            if let Some(p) = s.nav.pestana(id) {
                p.mandar(&Input::Text {
                    text: texto.clone(),
                });
            }
        }
        _ => s.nav.componiendo.clear(),
    }
    true
}

/// Los atajos que siguen siendo de la app con el teclado en la página, como en T3.
fn es_de_la_app(ev: &KeyEvent) -> bool {
    let Key::Command(c) = ev.key else {
        return false;
    };
    let m = ev.mods;
    match c {
        'b' | '∫' | 'e' | '´' if m.alt => true,
        'j' => m.shift,
        'b' | 'k' | 't' | 'w' | '1'..='9' => !m.shift && !m.alt,
        _ => false,
    }
}

fn soltar(p: &Pestana, bajo: &Input) {
    if let Input::Key {
        key,
        code,
        key_code,
        modifiers,
        ..
    } = bajo
    {
        p.mandar(&Input::Key {
            action: KeyAction::Up,
            key: key.clone(),
            code: code.clone(),
            key_code: *key_code,
            text: None,
            modifiers: *modifiers,
        });
    }
}

/// Que no quede ninguna tecla apretada en la página cuando se la deja.
fn soltar_todo(p: &mut Pestana) {
    let apretadas = p
        .viva
        .as_mut()
        .map(|v| std::mem::take(&mut v.apretadas))
        .unwrap_or_default();
    for bajo in apretadas.values() {
        soltar(p, bajo);
    }
}

fn proximo_zoom(ahora: f32, paso: i32) -> f32 {
    match paso.signum() {
        1 => ZOOM.iter().find(|z| **z > ahora + 0.005),
        -1 => ZOOM.iter().rev().find(|z| **z < ahora - 0.005),
        _ => return 1.0,
    }
    .copied()
    .unwrap_or(ahora)
}

fn tamano(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// Tarjeta inline para un `html_render`: nunca se pliega dentro de "Worked for", y tocarla
/// pide su dirección firmada en segundo plano para abrirla.
pub fn tarjeta_html(p: &session_view::palette::Pal, raw: &str) -> Option<rune::El> {
    let v: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let id = v["id"].as_str()?.trim().to_owned();
    if id.is_empty() {
        return None;
    }
    let titulo = v["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("HTML preview")
        .to_owned();
    let titulo_clic = titulo.clone();
    let id_clic = id.clone();
    let icono = rune::el()
        .size(32.0, 32.0)
        .radius(8.0)
        .fill(p.hover)
        .center()
        .shrink_by(0.0)
        .child(rune::icon(&i::MUNDO, 16.0).color(p.text));
    let textos = rune::col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            rune::text(titulo.clone())
                .font(crate::tema::sm(500.0))
                .color(p.text)
                .truncate(),
        )
        .child(
            rune::text("HTML preview")
                .font(crate::tema::xs(400.0))
                .color(p.muted),
        );
    let abrir = rune::row()
        .gap(4.0)
        .center_y()
        .shrink_by(0.0)
        .child(
            rune::text("Open")
                .font(crate::tema::xs(500.0))
                .color(p.muted),
        )
        .child(rune::icon(&i::AFUERA, 13.0).color(p.muted));
    Some(
        rune::row()
            .key(format!("html-render-{id}"))
            .role("button")
            .label(format!("{titulo} — Open HTML preview"))
            .focusable(true)
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(10.0)
            .radius(10.0)
            .fill(p.layer1)
            .border(1.0, p.border)
            .center_y()
            .cursor(rune::Cursor::Pointer)
            .hover_fill(p.hover)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                s.abrir_html_render(&id_clic, &titulo_clic, tx);
            })
            .child(icono)
            .child(textos)
            .child(abrir),
    )
}

fn nombre_archivo_html(titulo: &str) -> String {
    let mut limpio = String::new();
    let mut espacio = true;
    for c in titulo.chars() {
        let malo = matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            || c.is_control()
            || c.is_whitespace();
        if malo {
            if !espacio {
                limpio.push(' ');
                espacio = true;
            }
        } else {
            limpio.push(c);
            espacio = false;
        }
        if limpio.chars().count() >= 120 {
            break;
        }
    }
    let limpio = limpio.trim();
    format!("{}.html", if limpio.is_empty() { "Page" } else { limpio })
}

fn hex_color(c: rune::Color) -> String {
    let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", u(c.r), u(c.g), u(c.b))
}

fn fragmento_tema_html(t: &crate::tema::Tema) -> String {
    let c = &t.c;
    let payload = serde_json::json!({
        "appearance": if t.oscuro { "dark" } else { "light" },
        "variables": {
            "--background": hex_color(c.background),
            "--foreground": hex_color(c.foreground),
            "--muted": hex_color(c.muted),
            "--muted-foreground": hex_color(c.muted_foreground),
            "--card": hex_color(c.card),
            "--card-foreground": hex_color(c.foreground),
            "--popover": hex_color(c.card),
            "--popover-foreground": hex_color(c.foreground),
            "--secondary": hex_color(c.muted),
            "--secondary-foreground": hex_color(c.foreground),
            "--border": hex_color(c.border),
            "--input": hex_color(c.input),
            "--ring": hex_color(c.primary),
            "--primary": hex_color(c.primary),
            "--primary-foreground": hex_color(c.background),
            "--accent": hex_color(c.primary),
        }
    });
    let encoded: String =
        url::form_urlencoded::byte_serialize(payload.to_string().as_bytes()).collect();
    format!("#t3-theme={encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_zoom_va_por_los_pasos_de_t3() {
        assert_eq!(proximo_zoom(1.0, 1), 1.1);
        assert_eq!(proximo_zoom(1.0, -1), 0.9);
        assert_eq!(proximo_zoom(0.33, -1), 0.25);
        assert_eq!(proximo_zoom(5.0, 1), 5.0);
        assert_eq!(proximo_zoom(3.0, 0), 1.0);
    }

    #[test]
    fn tamanos() {
        assert_eq!(tamano(12), "12 B");
        assert_eq!(tamano(48_300), "48 KB");
        assert_eq!(tamano(2_450_000), "2.5 MB");
    }
}
