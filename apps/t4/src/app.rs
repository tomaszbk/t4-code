//! El estado de la app y lo que hace en cada cuadro.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use opencode_kit::model::ModelRef;
use rune::{Cx, El, Icon, Key, KeyEvent, TextEdit, Tx, WakeKey, Waker, el, row};
use rune_knobs::Knobs;
use session_view::ViewState;
use session_view::detail::Detail;
use t3_state::sidebar::{Connection, Sidebar, ThreadKey};
use t3_state::{Link, Phase};

use crate::actualizar::Actualizar;
use crate::ajustes::{self, Ajustes};
use crate::almacen::{Almacen, INTERFAZ, Interfaz};
use crate::avisos::Avisos;
use crate::barra::{self, ANCHOS, Barra, Fila};
use crate::barra_acciones::{self, Acciones};
use crate::borradores::Escritor;
use crate::buscar::Buscar;
use crate::cambios::Cambios;
use crate::carpeta::Carpeta;
use crate::compositor::{self, Compositor};
use crate::detalles::Detalles;
use crate::devices::{self, Devices};
use crate::eco::Eco;
use crate::filtro::Filtro;
use crate::hilo::Abierto;
use crate::historial::Historial;
use crate::iconos;
use crate::inventada;
use crate::navegador::Navegador;
use crate::nombrar;
use crate::nuevo::{self, Nuevos};
use crate::panel::{self, Panel};
use crate::pedidos::{self, Pedidos};
use crate::ramas::Ramas;
use crate::tema::{Tema, tema};
use crate::terminales::{self, Terminales};
use crate::uso::{self, Uso};
use t3_state::shell::family::Asking;
use t3_state::shells::Shells;

/// Desde acá para abajo, una cosa por vez. La ventana de la Mac no baja de 720.
const ANGOSTA: f32 = 700.0;
/// Un celular acostado es ancho, pero no entra más que parado. La de la Mac no baja de 480.
const BAJA: f32 = 480.0;
const APRETADA: f32 = 220.0;
/// Cuánto se agranda todo en una pantalla angosta: la letra de los mensajes queda en 16.
const LUPA: f32 = 1.15;
/// Los hilos que siguen al día aunque no se vean, para volver sin esperar.
const VIVOS: usize = 4;
const RELOJ: WakeKey = WakeKey::new(0x7434_0001);
const GUARDAR: WakeKey = WakeKey::new(0x7434_0002);
const LUGAR: WakeKey = WakeKey::new(0x7434_0003);

pub struct App {
    pub barra: Barra,
    pub activo: Option<ThreadKey>,
    /// El primero es el último que se abrió.
    pub hilos: Vec<Abierto>,
    pub vista: ViewState,
    pub knobs: Knobs,
    pub detalle: Detail,
    /// Lo que dice la fila del turno en marcha: "Working for 21s".
    pub trabajo: rune::LiveText,
    pub comp: Compositor,
    /// Elegir dónde empieza un hilo.
    pub nuevos: Nuevos,
    /// Lo que los agentes le piden al usuario.
    pub ped: Pedidos,
    /// Bloques de código en los que se cambió el ajuste de línea.
    pub envolver: std::collections::HashMap<String, bool>,
    pub panel: Panel,
    pub detalles: Detalles,
    /// A qué proyectos se limita la lista.
    pub filtro: Filtro,
    pub iconos: crate::iconos_proyecto::Iconos,
    /// La tarjeta de lo que se señala.
    pub globos: crate::globos::Globos,
    /// Buscar adentro del hilo.
    pub buscar: Buscar,
    /// La respuesta a la que se está yendo: de qué hilo, y el mensaje.
    pub va_a: Option<(ThreadKey, String)>,
    pub tirado: Option<crate::borradores_ver::Tirado>,
    pub foto_pedida: Option<crate::fotos::Pedida>,
    /// Se abrió desde lo que se está escribiendo.
    pub foto_a_la_vista: bool,
    pub citar: crate::citar::Citar,
    pub nav: Navegador,
    pub ramas: Ramas,
    pub cambios: Cambios,
    pub carpeta: Carpeta,
    pub term: Terminales,
    pub corre: crate::correr::Correr,
    pub devices: Devices,
    pub eco: Eco,
    pub uso: Uso,
    pub precarga: crate::precarga::Precarga,
    pub donde: crate::donde::Donde,
    pub ajustes: Ajustes,
    pub actualizar: Actualizar,
    pub avisos: Avisos,
    /// Lo que se le hace a un hilo desde la barra.
    pub acciones: Acciones,
    pub historial: Historial,
    /// Lo decide cada dibujo, siguiendo al sistema.
    oscuro: Cell<bool>,
    /// Segundos desde que arrancó, y la hora de ese momento.
    pub reloj: f64,
    base_ms: i64,
    tic: i64,
    pub almacen: Option<Almacen>,
    /// Los servidores de la app, en orden: id y nombre.
    pub servidores: Vec<(Arc<str>, String)>,
    pub enlaces: HashMap<Arc<str>, Link>,
    pub lista: Option<Shells>,
    pub hay_lista: Arc<AtomicBool>,
    pub dictado: crate::dictado::Dictado,
    pub reunion: crate::reunion::Reunion,
    #[cfg(target_os = "macos")]
    pub anotar: crate::anotar::Anotar,
    pub avisar: Option<Waker>,
    /// Por qué no se pudo leer la carpeta de datos.
    falla: Option<String>,
    /// Cuándo guardar cómo quedó la ventana.
    guardar: Option<f64>,
    pub guarda_interfaz: Option<Escritor<Interfaz>>,
    pub guarda_panel: Option<Escritor<crate::panel_guardado::Guardado>>,
    /// Se pidió cerrar la app y hay archivos que no se pueden guardar.
    pub pregunta_al_salir: bool,
    /// Traer a la vista la fila del hilo abierto en cuanto esté en la barra.
    mostrar_fila: bool,
    /// El tema pedido a mano; si no, el del sistema.
    pub forzado: Option<bool>,
    /// El alto de la ventana, si cambió desde el último cuadro.
    alto_ventana: Cell<Option<f32>>,
    /// El alto de la ventana en el último cuadro.
    pub alto: Cell<f32>,
    /// Píxeles por punto.
    pub escala: Cell<f32>,
    /// Cuánto está agrandada la vista.
    pub lupa: Cell<f32>,
    /// Lo que tapan los bordes del celular y su teclado.
    orillas: Cell<[f32; 4]>,
    /// Hay con qué escribir: en un celular, el teclado está a la vista.
    pub teclado: Cell<bool>,
    baja: Cell<bool>,
    /// El ancho, igual.
    pub ancho: Cell<f32>,
    /// Si dibuja por GPU o por CPU (clave en Android con respaldo por software).
    pub render_tier: Cell<Option<rune::RenderTier>>,
    /// Enlaces e hilos compartidos con los descargadores de fotos del chat.
    pub medios: Arc<std::sync::Mutex<crate::medios::Medios>>,
    /// Para las pruebas, que no tienen lista: quién espera algo.
    #[cfg(test)]
    pub familia: Vec<Asking>,
}

impl App {
    /// Vacía, sin leer nada del disco ni conectarse.
    pub fn vacia() -> Self {
        opencode_i18n::set_locale("en");
        crate::mensajes::preparar();
        Self {
            barra: Barra::nueva(None, []),
            activo: None,
            hilos: Vec::new(),
            vista: ViewState::default(),
            knobs: terminales::letra(terminales::TAMANO),
            comp: Compositor::default(),
            nuevos: Nuevos::default(),
            ped: Pedidos::default(),
            detalle: crate::mensajes::detalle(),
            trabajo: rune::LiveText::new("Working..."),
            envolver: Default::default(),
            panel: Panel::nuevo(None),
            detalles: Detalles::default(),
            filtro: Filtro::default(),
            iconos: Default::default(),
            globos: Default::default(),
            buscar: Buscar::default(),
            va_a: None,
            tirado: None,
            foto_pedida: None,
            foto_a_la_vista: false,
            citar: crate::citar::Citar::default(),
            nav: Navegador::nuevo(),
            ramas: Ramas::default(),
            cambios: Cambios::default(),
            carpeta: Carpeta::default(),
            term: Terminales::default(),
            corre: crate::correr::Correr::default(),
            devices: Devices::default(),
            eco: Eco::default(),
            uso: Uso::default(),
            precarga: Default::default(),
            donde: Default::default(),
            ajustes: Ajustes::default(),
            actualizar: Actualizar::default(),
            avisos: Avisos::default(),
            acciones: Acciones::default(),
            historial: Historial::default(),
            oscuro: Cell::new(true),
            reloj: 0.0,
            base_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64),
            tic: 0,
            almacen: None,
            servidores: Vec::new(),
            enlaces: HashMap::new(),
            lista: None,
            hay_lista: Arc::default(),
            dictado: Default::default(),
            reunion: Default::default(),
            #[cfg(target_os = "macos")]
            anotar: Default::default(),
            avisar: None,
            falla: None,
            guardar: None,
            guarda_interfaz: None,
            guarda_panel: None,
            pregunta_al_salir: false,
            mostrar_fila: false,
            forzado: None,
            alto_ventana: Cell::new(None),
            alto: Cell::new(820.0),
            escala: Cell::new(1.0),
            lupa: Cell::new(1.0),
            orillas: Cell::default(),
            teclado: Cell::default(),
            baja: Cell::default(),
            // Un aviso puede abrir un hilo antes del primer cuadro.
            ancho: Cell::new(if crate::TECLAS { 1280.0 } else { 0.0 }),
            render_tier: Cell::new(None),
            medios: Default::default(),
            #[cfg(test)]
            familia: Vec::new(),
        }
    }

    /// Lee la carpeta de datos y empieza a conectarse, sin esperar a la red.
    pub fn conectar(&mut self, almacen: Almacen, avisar: Waker) -> std::io::Result<()> {
        let i = almacen.interfaz();
        self.barra = Barra::nueva(
            i.ancho_barra,
            i.plegadas.unwrap_or_else(barra::plegadas_de_fabrica),
        );
        self.detalles.cerrados = i.detalles_cerrados;
        self.detalles.programa = i.programa;
        self.term.recordar(i.alto_terminal, i.con_terminal);
        self.uso.recordar(&i.uso);
        self.ajustes.pref = i.ajustes;
        self.devices.dichos = i.aparatos;
        self.actualizar.omitida = i.version_omitida;
        #[cfg(target_os = "macos")]
        {
            self.anotar.repedido = i.pantalla_repedida;
        }
        self.mirar_reloj_del_sistema();
        self.avisar = Some(avisar.clone());
        opencode_code_view::register_syntax_waker(avisar.clone());
        self.guarda_interfaz = Some(Escritor::nuevo(&almacen, INTERFAZ)?);
        self.leer_panel(&almacen, avisar.clone())?;
        for s in almacen.servidores()? {
            self.enlazar(&s)?;
        }
        self.almacen = Some(almacen.clone());
        self.encender_eco();
        self.preparar_actualizar();
        self.reunion.recordar(&almacen);
        self.abrir_lista()?;
        self.traer_vinculadas();
        self.comp.conectar(
            &almacen,
            self.avisar.clone().unwrap_or_else(|| Arc::new(|| {})),
        );
        self.nuevos.conectar(&almacen);
        self.iconos.conectar(&almacen, &self.servidores);
        self.filtro.elegidos = i.proyectos_a_la_vista;
        self.rehacer_filtro();
        for entorno in self.comp.con_pendientes() {
            if let Some(l) = self.enlaces.get(&entorno) {
                self.comp.reconectar(&entorno, l);
            }
        }
        if let Some((entorno, hilo)) = i.hilo {
            let key = ThreadKey {
                environment: entorno.into(),
                thread: hilo.into(),
            };
            if self.enlaces.contains_key(&key.environment) {
                self.poner_activo(key);
            }
        }
        Ok(())
    }

    /// Pone una lista fija y deja de mirar la de los servidores.
    pub fn congelar(&mut self, lado: Arc<Sidebar>) {
        self.lista = None;
        self.barra.poner(lado);
    }

    pub fn ahora_ms(&self) -> i64 {
        self.base_ms + (self.reloj * 1000.0) as i64
    }

    /// Pone al día la fila del turno en marcha del hilo abierto, sin redibujar la vista.
    pub fn poner_trabajo(&self) {
        let desde = self
            .abierto()
            .and_then(|a| a.hilo.as_ref()?.trabaja_desde());
        if let Some(desde) = desde {
            self.trabajo
                .set_instant(session_view::turns::working_for(self.ahora_ms() - desde));
        }
    }

    pub fn tema(&self) -> &'static Tema {
        if self.angosta() {
            crate::tema::tema_movil(self.oscuro.get())
        } else {
            tema(self.oscuro.get())
        }
    }

    pub fn abierto(&self) -> Option<&Abierto> {
        let k = self.activo.as_ref()?;
        self.hilos.iter().find(|a| a.key == *k)
    }

    /// El hilo que session-view nombra solo por su id.
    pub fn de_sesion(&self, id: &str) -> Option<&Abierto> {
        self.abierto()
            .filter(|a| *a.key.thread == *id)
            .or_else(|| self.hilos.iter().find(|a| *a.key.thread == *id))
    }

    pub fn de_sesion_mut(&mut self, id: &str) -> Option<&mut Abierto> {
        let activo = self.activo.clone().filter(|k| *k.thread == *id);
        self.hilos.iter_mut().find(|a| {
            activo
                .as_ref()
                .map_or(*a.key.thread == *id, |k| a.key == *k)
        })
    }

    /// Abre un hilo de la barra. El primer cuadro ya muestra algo: lo que quedó en memoria, la
    /// copia del disco o el estado de carga.
    pub fn abrir(&mut self, key: &ThreadKey, tx: &mut Tx) {
        if self.devices.abierta {
            self.abrir_devices(false, tx);
        }
        self.barra.cursor = Some(barra::clave(key));
        self.dejar_la_barra();
        tx.focus(barra::LISTA, false);
        if self.activo.as_ref() != Some(key) {
            self.poner_activo(key.clone());
            self.volver_a_su_lugar(false, tx);
            self.anotar(tx);
        }
        self.volver_a_la_terminal(tx);
    }

    /// Saca lo que tape al hilo: lo que se abre encima, o el panel en su lugar.
    pub fn mostrar_el_chat(&mut self, tx: &mut Tx) {
        self.abrir_ajustes(false, tx);
        self.abrir_uso(false, tx);
        if self.devices.abierta {
            self.abrir_devices(false, tx);
        }
        self.nuevos.paleta = None;
        self.reunion.abierta = false;
        if self.chat_tapado() {
            self.descubrir_chat();
        }
    }

    /// Un hilo que se dejó a mitad de lectura vuelve ahí en cuanto está la fila que se leía. Si la
    /// copia es más corta, se pide historia vieja hasta encontrarla o hasta que no quede.
    pub fn volver_a_su_lugar(&mut self, llego: bool, tx: &mut Tx) -> bool {
        let Some(id) = self.activo.as_ref().map(|k| k.thread.clone()) else {
            return false;
        };
        let Some(fila) = self.vista.ends.due_row(&id).map(str::to_owned) else {
            return false;
        };
        let Some((a, h)) = self.abierto().and_then(|a| Some((a, a.hilo.as_ref()?))) else {
            return false;
        };
        if session_view::timeline::has_row(self, h.transcript(), &fila) {
            self.vista.ends.land(&id, tx);
            return true;
        }
        if a.fase == Phase::Live && !a.hay_vieja {
            self.vista.ends.forget(&id);
            return true;
        }
        if llego {
            self.vista.ends.progress(&id);
        }
        if !self.vista.ends.wait(&id, self.reloj) {
            return true;
        }
        if let Some(a) = self.de_sesion_mut(&id) {
            a.cargar_vieja();
        }
        tx.wake_after_key(LUGAR, Duration::from_millis(100));
        false
    }

    pub fn poner_activo(&mut self, key: ThreadKey) {
        self.mostrar_fila = true;
        self.dejar_la_barra();
        let id = key.thread.clone();
        match self.hilos.iter().position(|a| a.key == key) {
            Some(i) => {
                let a = self.hilos.remove(i);
                self.hilos.insert(0, a);
            }
            None => {
                // Un hilo que no existe no tiene nada que seguir.
                let raiz = self
                    .comp
                    .estado(Some(&key))
                    .nuevo
                    .as_ref()
                    .map(|n| n.raiz().to_owned());
                let nuevo = match (
                    self.enlaces.get(&key.environment),
                    &self.almacen,
                    &self.avisar,
                ) {
                    (Some(l), Some(al), Some(av)) if raiz.is_none() => {
                        Abierto::nuevo(key.clone(), l.clone(), al.copias(), av.clone())
                    }
                    _ => Ok(Abierto::vacio(key.clone())),
                };
                let nuevo = nuevo.unwrap_or_else(|e| {
                    let mut a = Abierto::vacio(key.clone());
                    a.error = Some(e.to_string());
                    a
                });
                self.hilos.insert(0, nuevo);
                self.hilos.truncate(VIVOS);
                if let Some(raiz) = raiz {
                    self.hilos[0].carpeta = raiz;
                }
            }
        }
        self.comp.abrir(&key, self.enlaces.get(&key.environment));
        self.historial.anotar(&key);
        self.activo = Some(key);
        self.refrescar_medios();
        // Vuelve a donde se había quedado, o al final si estaba al final.
        self.vista.ends.reopen(&id);
    }

    /// El título de un hilo, tenga fila en la barra o no.
    pub fn titulo(&self, key: &ThreadKey) -> Option<String> {
        self.lista.as_ref()?.title(key)
    }

    /// Los subagentes de un hilo que esperan algo del usuario.
    pub fn esperan(&self, key: &ThreadKey) -> Vec<Asking> {
        #[cfg(test)]
        if self.lista.is_none() {
            return self.familia.clone();
        }
        let lista = self.lista.as_ref();
        lista.map_or_else(Vec::new, |l| l.asking(key))
    }

    /// Avisa que hay una lista nueva, como lo haría la red.
    #[cfg(test)]
    pub fn llego_lista(&self) {
        self.hay_lista.store(true, Ordering::Relaxed);
    }

    /// Si la app está emparejada con ese servidor.
    pub fn conoce(&self, entorno: &str) -> bool {
        let abierto = self.activo.as_ref();
        self.enlaces.contains_key(entorno) || abierto.is_some_and(|k| *k.environment == *entorno)
    }

    /// Se probó conectar con ese servidor y no se pudo.
    pub fn no_llega(&self, entorno: &str) -> bool {
        let enlace = self.enlaces.get(entorno);
        enlace.is_none_or(|l| l.failure().is_some())
    }

    pub fn reintentar(&mut self, tx: &mut Tx) {
        if let Some(k) = self.activo.clone() {
            if let Some(l) = self.enlaces.get(&k.environment) {
                l.retry();
            }
            self.hilos.retain(|a| a.key != k);
            self.poner_activo(k);
            tx.request_poll();
        }
    }

    pub fn nombre_modelo(&self, id: &str) -> String {
        let m = ModelRef {
            id: id.into(),
            provider: String::new(),
            variant: String::new(),
        };
        m.display()
    }

    /// Recién instalada: todavía no se conectó a ninguna computadora.
    pub fn sin_equipos(&self) -> bool {
        self.servidores.is_empty() && self.almacen.is_some()
    }

    /// Qué decir en la barra cuando no hay ninguna fila.
    pub fn sin_filas(&self) -> (&'static str, &'static str) {
        let e = &self.barra.lado.environments;
        if !self.barra.buscar.text.trim().is_empty() {
            ("No results", "No thread matches your search.")
        } else if e.is_empty() {
            ("No servers", "Pair one to see its threads here.")
        } else if e.iter().any(|e| e.link == Connection::Connecting) {
            ("Loading threads", "")
        } else if e.iter().all(|e| e.link != Connection::Online) {
            ("Not connected", "Threads show up when the server is back.")
        } else {
            ("No threads yet", "")
        }
    }

    /// Qué decir a la derecha cuando no hay un hilo elegido.
    pub fn sin_hilo(&self) -> (&'static Icon, &'static str, String) {
        if let Some(f) = &self.falla {
            (&iconos::ALERTA, "Could not read the data folder", f.clone())
        } else if self.barra.lado.environments.is_empty() && self.enlaces.is_empty() {
            (
                &iconos::SERVIDOR,
                "Connect to T3 Code",
                "Your threads and agents live there.".into(),
            )
        } else {
            (
                &iconos::MENSAJE,
                "Pick a thread",
                "Choose one from the sidebar to read it.".into(),
            )
        }
    }

    /// Pone al día los enlaces y carpetas visibles para el descargador de fotos del chat.
    pub fn refrescar_medios(&self) {
        self.medios
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .refrescar(&self.enlaces, self.activo.as_ref(), &self.hilos);
    }

    pub fn pedir_mas(&mut self) {
        if let Some(l) = &self.lista {
            l.more_settled();
        }
    }

    pub fn busco(&mut self) {
        self.barra.rehacer();
        self.barra.cursor = None;
        if !self.barra.buscar.text.trim().is_empty() {
            self.barra.mover(1);
        }
    }

    pub fn plegar(&mut self, clave: &str, tx: &mut Tx) {
        self.barra.cursor = Some(clave.to_owned());
        self.barra.plegar(clave);
        tx.keep_on_screen(clave.to_owned());
        if let Some(fila) = self.barra.para_ver(clave) {
            tx.scroll_into_view(fila);
        }
        self.anotar(tx);
    }

    pub fn ajustar_ancho(&mut self, ancho: f32) {
        self.barra.ancho = ancho.round().clamp(*ANCHOS.start(), *ANCHOS.end());
        self.guardar = Some(self.reloj + 0.5);
    }

    /// La pantalla de un celular: entra una sola cosa, y la barra es la primera.
    pub fn angosta(&self) -> bool {
        self.ancho.get() < ANGOSTA || self.baja.get()
    }

    /// Escape frena el turno. En una pantalla angosta es el botón Atrás, y solo vuelve.
    pub fn escape_frena(&self) -> bool {
        !self.angosta()
    }

    /// Acostado y con el teclado a la vista queda lugar para escribir y nada más.
    pub fn apretada(&self) -> bool {
        self.angosta() && self.alto.get() < APRETADA
    }

    /// El ancho de algo que flota, sin salirse de la pantalla.
    pub fn cabe(&self, ancho: f32) -> f32 {
        ancho.min(self.ancho.get() - 16.0)
    }

    /// Deja lo que va sobre un velo lejos de los bordes del celular y del teclado.
    pub fn a_salvo(&self, velo: El) -> El {
        let [arriba, derecha, abajo, izquierda] = self.orillas.get();
        velo.pt(arriba).pr(derecha).pb(abajo).pl(izquierda)
    }

    pub fn a_salvo_de_arriba(&self) -> f32 {
        self.orillas.get()[0]
    }

    /// Lo que tapan abajo el teclado y la barra de gestos: uno o la otra.
    pub fn tapado_abajo(&self) -> [f32; 2] {
        const TECLADO: f32 = 100.0;
        match self.orillas.get()[2] {
            alto if alto > TECLADO => [alto, 0.0],
            alto => [0.0, alto],
        }
    }

    /// Hacia dónde se abre lo que sale de un renglón de un menú: al costado no hay lugar.
    pub fn al_lado(&self) -> rune::Side {
        match self.angosta() {
            true => rune::Side::Bottom,
            false => rune::Side::Right,
        }
    }

    /// En una pantalla angosta, sin nada elegido, no hay otra cosa para mostrar.
    pub fn barra_a_la_vista(&self) -> bool {
        let nada = self.activo.is_none() && !self.devices.abierta;
        !self.barra.oculta || (self.angosta() && nada)
    }

    /// Lo que la barra le saca a lo demás.
    pub fn ancho_barra(&self) -> f32 {
        match self.barra.oculta || self.angosta() {
            true => 0.0,
            false => self.barra.ancho,
        }
    }

    /// Se eligió algo: en una pantalla angosta ocupa el lugar de la barra.
    pub fn dejar_la_barra(&mut self) {
        self.barra.oculta |= self.angosta();
    }

    /// Se maneja con el dedo: enfocar un campo levanta el teclado, así que solo lo hace tocarlo.
    pub fn con_dedo(&self) -> bool {
        !crate::TECLAS || self.angosta()
    }

    /// El foco vuelve a donde se escribe. En una pantalla angosta no, que levantaría el teclado.
    pub fn a_escribir(&self, tx: &mut Tx) {
        if !self.con_dedo() {
            tx.focus(compositor::ESCRIBIR, false);
        }
    }

    /// Lo mismo con el buscador de algo que recién se abre.
    pub fn a_buscar(&self, donde: &'static str, tx: &mut Tx) {
        if !self.con_dedo() {
            tx.focus_when_shown(donde, false);
        }
    }

    /// Un paso para atrás en una pantalla angosta: el panel, el hilo que lanzó a este, la barra.
    pub fn atras(&mut self, tx: &mut Tx) {
        if self.devices.abierta {
            self.abrir_devices(false, tx);
            self.mostrar_barra(true, tx);
        } else if self.panel_abierto() {
            self.abrir_panel(false, tx);
        } else if self.cajon_abierto().is_some() {
            self.alternar_terminal(tx);
            tx.blur();
        } else if self.ped.padre.is_some() {
            self.volver_al_padre(tx);
        } else {
            // Lo que se deja pudo cambiar de lugar en la lista.
            self.mostrar_fila = true;
            self.mostrar_barra(true, tx);
        }
    }

    /// Si no, el campo se queda con el primer Atrás para dejar de estar elegido.
    pub fn atras_desde_un_campo(&mut self, tx: &mut Tx) -> bool {
        let vuelve = self.angosta();
        if vuelve {
            tx.blur();
            self.atras(tx);
        }
        vuelve
    }

    pub fn mostrar_barra(&mut self, si: bool, tx: &mut Tx) {
        self.barra.oculta = !si;
        tx.request_poll();
    }

    /// Deja para dentro de un rato guardar cómo quedó la ventana.
    /// Se guarda la próxima vez que se mire.
    pub fn guardar_luego(&mut self) {
        self.guardar = Some(self.reloj + 0.5);
    }

    pub fn anotar(&mut self, tx: &mut Tx) {
        self.guardar_luego();
        tx.request_poll();
    }

    pub fn guardar_ya(&mut self) {
        self.guardar = None;
        self.guardar_panel();
        let Some(escritor) = &self.guarda_interfaz else {
            return;
        };
        let mut plegadas: Vec<String> = self.barra.plegadas.iter().cloned().collect();
        plegadas.sort();
        escritor.guardar(Interfaz {
            ancho_barra: Some(self.barra.ancho),
            plegadas: Some(plegadas),
            hilo: self
                .activo
                .as_ref()
                .map(|k| (k.environment.to_string(), k.thread.to_string())),
            detalles_cerrados: self.detalles.cerrados.clone(),
            programa: self.detalles.programa.clone(),
            proyectos_a_la_vista: self.filtro.elegidos.clone(),
            alto_terminal: Some(self.term.alto),
            con_terminal: self.term.abiertos(),
            uso: self.uso.guardado(),
            ajustes: self.ajustes.pref.clone(),
            aparatos: self.devices.dichos.clone(),
            version_omitida: self.actualizar.omitida.clone(),
            #[cfg(target_os = "macos")]
            pantalla_repedida: self.anotar.repedido,
            #[cfg(not(target_os = "macos"))]
            pantalla_repedida: false,
        });
    }

    /// Intro sobre la fila del cursor.
    pub fn entrar(&mut self, tx: &mut Tx) {
        match self.barra.bajo_cursor() {
            Some(Fila::Mas(_)) => self.pedir_mas(),
            Some(f @ (Fila::Seccion(..) | Fila::Grupo { .. })) => {
                let k = f.clave().into_owned();
                self.plegar(&k, tx);
            }
            Some(f) => {
                if let Some(k) = f.key().cloned() {
                    self.abrir(&k, tx);
                }
            }
            None => {}
        }
    }

    fn teclas_de_lista(&mut self, k: &Key, tx: &mut Tx) -> bool {
        let pagina = 8;
        match k {
            Key::Up => self.barra.mover(-1),
            Key::Down => self.barra.mover(1),
            Key::PageUp => self.barra.mover(-pagina),
            Key::PageDown => self.barra.mover(pagina),
            Key::Home => self.barra.mover(isize::MIN / 2),
            Key::End => self.barra.mover(isize::MAX / 2),
            Key::Enter => self.entrar(tx),
            Key::Left | Key::Right => {
                let abrir = *k == Key::Right;
                match self.barra.bajo_cursor() {
                    Some(
                        f @ (Fila::Seccion(_, _, abierta)
                        | Fila::Grupo {
                            abierto: abierta, ..
                        }),
                    ) if *abierta != abrir => {
                        let k = f.clave().into_owned();
                        self.plegar(&k, tx);
                    }
                    Some(_) => {}
                    None => return false,
                }
            }
            _ => return false,
        }
        if let Some(c) = &self.barra.cursor {
            tx.scroll_into_view(c.clone());
        }
        true
    }

    /// Abre la fila número `n` de las que son hilos.
    fn abrir_numero(&mut self, n: usize, tx: &mut Tx) -> bool {
        let key = self
            .barra
            .filas
            .iter()
            .filter_map(Fila::hilo)
            .nth(n)
            .map(|r| r.key.clone());
        if let Some(k) = &key {
            self.abrir(k, tx);
        }
        key.is_some()
    }

    /// `resolveAdjacentThreadId`: el de arriba o el de abajo en la barra, y en la punta da la vuelta.
    fn abrir_vecino(&mut self, arriba: bool, tx: &mut Tx) {
        let hilos: Vec<_> = self.barra.filas.iter().filter_map(Fila::hilo).collect();
        let aca = hilos
            .iter()
            .position(|r| Some(&r.key) == self.activo.as_ref());
        let n = match (aca, arriba) {
            (None | Some(0), true) => hilos.len().checked_sub(1),
            (None, false) => Some(0),
            (Some(n), true) => Some(n - 1),
            (Some(n), false) => Some((n + 1) % hilos.len()),
        };
        let otro = n.filter(|n| aca != Some(*n));
        if let Some(k) = otro.and_then(|n| hilos.get(n)).map(|r| r.key.clone()) {
            self.abrir(&k, tx);
        }
    }
}

pub fn setup(s: &mut App, avisar: Waker) {
    s.vista.setup(avisar.clone(), rune::is_headless());
    crate::medios::conectar(s.medios.clone(), &mut s.vista.media);
    crate::html_vista::conectar(s.medios.clone(), avisar.clone());
    #[cfg(target_os = "macos")]
    crate::html_macos::instalar();
    s.forzado = match arg("--theme").as_deref() {
        Some("dark") => Some(true),
        Some("light") => Some(false),
        _ => None,
    };
    if !rune::is_headless() {
        s.avisos.encender(avisar.clone());
    }
    if hay("--demo") {
        s.barra.poner(Arc::new(inventada::variada(s.ahora_ms())));
        return;
    }
    s.eco.programa = t4_eco::Eco::find();
    if let Err(e) = Almacen::abrir().and_then(|a| s.conectar(a, avisar)) {
        s.falla = Some(e.to_string());
    }
}

/// Lo que sigue a `nombre` en la línea de comandos.
pub fn arg(nombre: &str) -> Option<String> {
    let mut args = std::env::args();
    args.by_ref().find(|a| a == nombre)?;
    args.next()
}

fn hay(nombre: &str) -> bool {
    std::env::args().any(|a| a == nombre)
}

pub fn poll(s: &mut App, ahora: f64, tx: &mut Tx) -> bool {
    s.reloj = ahora;
    let mut cambio = false;
    let ms = s.ahora_ms();
    let vencio = s.barra.lado.refresh_at.is_some_and(|r| r <= ms);
    let lista = s.hay_lista.swap(false, Ordering::Relaxed);
    if let Some(l) = &s.lista
        && (lista || vencio)
    {
        let avisos = l.alerts(ms);
        let habia = s.barra.filas.len();
        cambio |= s.barra.poner(l.sidebar(ms));
        // Una tanda de hilos aparece entera; uno que cambia de lugar se desliza.
        if s.barra.filas.len() > habia + 5 {
            tx.instant();
        }
        s.mirar_avisos(avisos);
        s.completar_filtro();
    }
    if s.mostrar_fila
        && let Some(k) = &s.activo
        && s.barra.fila_de(k).is_some()
    {
        s.mostrar_fila = false;
        s.mostrar_aunque_no_entre(tx);
        let k = s.activo.as_ref().expect("se acaba de ver");
        tx.scroll_into_view(barra::clave(k));
    }
    let abiertas = s.vista.expanded.mutation_rev();
    let expandidas = &s.vista.expanded;
    let mut llego = false;
    for (i, a) in s.hilos.iter_mut().enumerate() {
        let tapo = a.tapar(s.comp.estado(Some(&a.key)).tapado.as_deref());
        let nuevo = a.poner_al_dia() | tapo;
        if i == 0 {
            llego = nuevo;
            a.pedir_abiertas(abiertas + 1, |id| {
                expandidas.contains(&session_view::tools::key(id))
            });
        }
    }
    if llego {
        s.refrescar_medios();
    }
    cambio |= llego;
    cambio |= compositor::poll(s, tx);
    cambio |= nuevo::poll(s, tx);
    cambio |= nombrar::poll(s, tx);
    cambio |= crate::acciones::poll(s, tx);
    cambio |= pedidos::poll(s, lista, tx);
    cambio |= s.volver_a_su_lugar(llego, tx);
    if s.chat_tapado() || s.angosta() && s.barra_a_la_vista() {
        // Un campo que se deja de dibujar con el teclado lo reclama al volver a mostrarse.
        s.escrito_mut().texto.focused = false;
        if tx.focused() == Some(compositor::ESCRIBIR) {
            tx.blur();
        }
    }
    cambio |= s.poll_busqueda(tx);
    s.poll_cita(tx);
    cambio |= s.poll_fotos(tx);
    cambio |= crate::html_vista::poll();
    cambio |= s.poll_borradores();
    cambio |= s.poner_al_dia_navegador(tx);
    cambio |= s.poll_ramas(tx);
    cambio |= s.poll_terminales(tx);
    cambio |= s.poll_corridas();
    cambio |= s.poll_reunion(tx);
    cambio |= s.poll_dictado(tx);
    cambio |= s.poll_eco();
    cambio |= s.poll_devices(tx);
    cambio |= s.poll_uso(tx);
    cambio |= s.poll_ajustes();
    cambio |= s.poll_proveedores();
    s.poll_precarga();
    s.poll_donde();
    cambio |= s.poll_iconos(lista);
    cambio |= s.poll_avisos(tx);
    cambio |= s.poll_acciones(tx);
    cambio |= s.poll_detalles();
    cambio |= s.poll_cambios(tx);
    cambio |= s.poll_carpeta(tx);
    cambio |= s.poll_actualizar();
    s.poll_salir(tx);
    if let Some(alto) = s.alto_ventana.take() {
        cambio |= s.barra.poner_alto(alto, s.angosta());
    }
    if let Some(cuando) = s.guardar {
        if ahora >= cuando {
            s.guardar_ya();
        } else {
            tx.wake_after_key(GUARDAR, Duration::from_secs_f64(cuando - ahora));
        }
    }
    s.poner_trabajo();
    // Las horas de la barra: cada segundo si algo está trabajando; si no, cada minuto.
    let trabaja = s.abierto().is_some_and(Abierto::trabajando);
    let paso = if trabaja || s.barra.con_segundos() || !s.ped.esperan.is_empty() {
        1_000
    } else {
        60_000
    };
    let falta = paso - ms.rem_euclid(paso);
    tx.wake_after_key(RELOJ, Duration::from_millis(falta as u64 + 5));
    cambio |= std::mem::replace(&mut s.tic, ms / paso) != ms / paso;
    cambio | session_view::poll(s, ahora, tx)
}

pub fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if let Some(tomada) = barra_acciones::tecla(s, ev, tx) {
        return tomada;
    }
    // Lo de atrás no recibe teclas. Escape lo atiende la ventana.
    if s.reunion.abierta {
        return false;
    }
    if let Some(tomada) = ajustes::tecla(s, ev, tx) {
        return tomada;
    }
    if let Some(tomada) = uso::tecla(s, ev, tx) {
        return tomada;
    }
    if devices::tecla(s, ev, tx) {
        return true;
    }
    if let Some(tomada) = terminales::tecla(s, ev, tx) {
        return tomada;
    }
    if crate::carpeta::tecla(s, ev, tx) || crate::cambios::tecla(s, ev, tx) {
        return true;
    }
    if !s.devices.abierta && panel::atajo(s, ev, tx) {
        return true;
    }
    if s.atajo_de_busqueda(ev, tx) {
        return true;
    }
    let en = tx.focused().map(|f| f.to_string());
    let buscando = en.as_deref() == Some(barra::BUSCAR);
    match &ev.key {
        Key::Command('k') => {
            s.barra.oculta = false;
            tx.focus(barra::BUSCAR, true);
            return true;
        }
        Key::Command('b') => {
            s.barra.oculta = !s.barra.oculta;
            return true;
        }
        Key::Command(c @ ('[' | ']' | '{' | '}')) if ev.mods.shift => {
            s.abrir_vecino(matches!(c, '[' | '{'), tx);
            return true;
        }
        Key::Tab if ev.mods.ctrl => {
            s.abrir_vecino(ev.mods.shift, tx);
            return true;
        }
        Key::Command('o') if ev.mods.shift => {
            if !tx.key_repeat() && s.nuevos.paleta.is_none() {
                s.hilo_nuevo(tx);
            }
            return true;
        }
        Key::Command(c @ ('[' | ']')) => {
            s.recorrer(*c == '[', tx);
            return true;
        }
        Key::Command('n') => {
            if !tx.key_repeat() && s.nuevos.paleta.is_none() {
                match ev.mods.shift {
                    true => s.hilo_nuevo_aca(tx),
                    false => s.hilo_nuevo(tx),
                }
            }
            return true;
        }
        Key::Command('u') if ev.mods.shift => {
            if !tx.key_repeat() {
                s.siguiente_que_me_necesita(tx);
            }
            return true;
        }
        Key::Command(n @ '1'..='9') => return s.abrir_numero(*n as usize - '1' as usize, tx),
        Key::Escape if s.vista.diagram.is_open() => {
            session_view::diagram::close(s, tx);
            return true;
        }
        // Lo que manda el botón de atrás de Android. Antes que limpiar una búsqueda que no se ve.
        Key::Escape if s.angosta() && !s.barra_a_la_vista() => {
            s.atras(tx);
            return true;
        }
        Key::Escape if buscando || !s.barra.buscar.text.is_empty() => {
            s.barra.buscar = TextEdit::new("");
            s.barra.rehacer();
            s.barra.cursor = s.activo.as_ref().map(barra::clave);
            tx.focus(barra::LISTA, false);
            return true;
        }
        _ => {}
    }
    // Lo que se teclea no va a un compositor que no se ve.
    let se_ve = !s.devices.abierta && !s.chat_tapado();
    if !buscando && se_ve && s.atajo_de_compositor(ev, tx) {
        return true;
    }
    if buscando
        && !matches!(
            ev.key,
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Enter
        )
    {
        return false;
    }
    (buscando || en.as_deref() == Some(barra::LISTA)) && s.teclas_de_lista(&ev.key, tx)
}

pub fn ver(s: &App, cx: &mut Cx<App>) -> El {
    session_view::scroller::set_device_scale(cx.env().scale);
    s.render_tier.set(cx.render_tier());
    s.oscuro
        .set(s.tema_elegido().unwrap_or_else(|| cx.system_dark()));
    // `cx.window_width/height()` ya vienen divididos por `cx.zoom()`; `safe_area` y `keyboard_inset` no.
    let [s_arriba, s_derecha, s_abajo, s_izquierda] = cx.safe_area();
    let s_abajo = s_abajo.max(cx.keyboard_inset());
    let lupa_antes = s.lupa.get();
    let w_crudo = cx.window_width() * lupa_antes - s_izquierda - s_derecha;
    let h_crudo = cx.window_height() * lupa_antes;
    let angosta = w_crudo < ANGOSTA || h_crudo < BAJA;
    let lupa = if angosta { LUPA } else { 1.0 };
    s.lupa.set(lupa);
    cx.zoom(lupa);
    let orillas = [s_arriba, s_derecha, s_abajo, s_izquierda].map(|o| o / lupa);
    s.orillas.set(orillas);
    s.teclado.set(crate::TECLAS || cx.keyboard_inset() > 0.0);
    let [arriba, derecha, abajo, izquierda] = orillas;
    let factor = lupa_antes / lupa;
    let win_w = cx.window_width() * factor;
    let win_h = cx.window_height() * factor;
    s.baja.set(h_crudo < BAJA);
    let alto = (win_h - arriba - abajo).max(0.0);
    s.alto_ventana.set(Some(alto));
    s.alto.set(alto);
    s.escala.set(cx.env().scale);
    s.term.superficie.a11y_active.set(cx.a11y_active());
    s.ancho.set((win_w - izquierda - derecha).max(0.0));
    let t = s.tema();
    cx.help_look(crate::tema::globo(t));
    if (s.barra.alto_esperado(angosta) - alto).abs() > 0.5
        && let Some(avisar) = &s.avisar
    {
        avisar();
    }
    crate::compositor_ver::medir(s, cx);
    let luces = cx.titlebar_inset();
    let mut l = row().key("ventana").w_full().h_full().fill(t.c.background);
    if s.barra_a_la_vista() {
        l = l.child(barra::ver(s, luces));
        if s.angosta() {
            return raiz(s, l, orillas, cx);
        }
    }
    if s.devices.abierta {
        l = l.child(crate::devices_ver::ver(s, luces));
        return raiz(s, l, orillas, cx);
    }
    let panel = panel::ver(s, cx, luces);
    if panel.is_none() || !s.chat_tapado() {
        l = l.child(crate::chat::ver(s, luces));
    }
    l = l.children(panel);
    raiz(s, l, orillas, cx)
}

/// La ventana con lo que flota encima.
fn raiz(s: &App, l: El, orillas: [f32; 4], cx: &mut Cx<App>) -> El {
    let t = s.tema();
    let [arriba, derecha, abajo, izquierda] = orillas;
    let fondo = match s.angosta() && s.barra_a_la_vista() {
        true => t.barra,
        false => t.c.background,
    };
    let banda_arriba = (s.angosta() && arriba > 0.0).then(|| {
        el().key("orilla-arriba")
            .pin(Some(0.0), Some(0.0), None, None)
            .w_full()
            .h(arriba)
            .fill(t.encabezado)
    });
    let f_panel = panel::flotantes(s);
    let f_soltar = crate::adjuntos_ver::soltar(s);
    let f_detalles = crate::detalles_ver::flotantes(s);
    let f_menus = crate::compositor_ver::menus(s);
    let f_dictado = crate::dictado_ver::flotante(s);
    let f_citar = crate::citar_ver::flotante(s, cx);
    let f_paleta = crate::nuevo_ver::paleta(s);
    let f_clave = crate::nombrar_ver::clave(s);
    let f_volver = crate::acciones_ver::volver(s);
    let f_sv = session_view::overlays(s, &t.pal, cx);
    let f_filtro = crate::filtro_ver::flotante(s);
    let f_globos = crate::globos::flotante(s);
    let f_devices = crate::devices_ver::flotantes(s);
    let f_uso = crate::uso_ver::flotante(s);
    let f_reunion = crate::reunion_ver::flotante(s);
    let f_ajustes = crate::ajustes_ver::flotante(s);
    let f_barra = crate::barra_acciones_ver::flotantes(s);
    let f_term = crate::terminales_ver::flotantes(s, cx);
    let f_salir = crate::salir::dialogo(s);

    let angosta = s.angosta();
    let tapado = s.devices.abierta
        || s.chat_tapado()
        || (angosta && s.barra_a_la_vista())
        || s.abierto().is_none()
        || s.borrador().is_some()
        || !f_panel.is_empty()
        || f_soltar.is_some()
        || !f_detalles.is_empty()
        || f_menus.is_some()
        || f_dictado.is_some()
        || f_citar.is_some()
        || f_paleta.is_some()
        || f_clave.is_some()
        || f_volver.is_some()
        || !f_sv.is_empty()
        || f_filtro.is_some()
        || f_globos.is_some()
        || !f_devices.is_empty()
        || !f_uso.is_empty()
        || !f_reunion.is_empty()
        || !f_ajustes.is_empty()
        || !f_barra.is_empty()
        || !f_term.is_empty()
        || f_salir.is_some();
    crate::html_vista::actualizar_entorno(
        cx.env().scale * s.lupa.get(),
        t.oscuro,
        tapado,
        crate::navegador::fragmento_tema_html(if angosta {
            crate::tema::tema_movil(false)
        } else {
            tema(false)
        }),
        crate::navegador::fragmento_tema_html(if angosta {
            crate::tema::tema_movil(true)
        } else {
            tema(true)
        }),
    );

    let todo = el()
        .key("raiz")
        .w_full()
        .h_full()
        .fill(fondo)
        .pt(arriba)
        .pr(derecha)
        .pb(abajo)
        .pl(izquierda)
        .children(banda_arriba)
        .child(l)
        .children(f_panel)
        .children(f_soltar)
        .children(f_detalles)
        .children(f_menus)
        .children(f_dictado)
        .children(f_citar)
        .children(f_paleta)
        .children(f_clave)
        .children(f_volver)
        .children(f_sv)
        .children(f_filtro)
        .children(f_globos)
        .children(f_devices)
        .children(f_uso)
        .children(f_reunion)
        .children(f_ajustes)
        .children(f_barra)
        .children(f_term)
        .children(crate::avisos_ver::ver(s))
        .children(f_salir);
    crate::adjuntos_ver::recibir(todo)
}
