//! Escribirle a un hilo: el borrador, lo que se está mandando, el turno, la cola y los controles.
//!
//! Este archivo es el estado y las reglas; se dibuja en `compositor_ver.rs`, `selector.rs` y `cola.rs`.
//! Comportamiento de T3 Code (MIT): `apps/web/src/components/chat/{ChatComposer,ComposerPrimaryActions,
//! QueuedRunsControl,useApplyThreadModelPick}.tsx`.
//!
//! ```text
//!  escrito ─► enviando ─► aceptado ─► aparece en el hilo
//!                │  │
//!                │  └─(no salió, o el servidor dijo que no)─► vuelve al borrador, con el motivo
//!                └─(se cortó)─► en duda ─(vuelve la red)─► se pregunta, y se termina una sola vez
//! ```

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rune::{ImageCache, Key, KeyEvent, TextEdit, Tx, WakeKey, Waker};
use serde_json::{Value, json};
use t3_actions::config::{Choice, Model, ModelOption, OptionKind};
use t3_actions::requests::{ChildRequests, Decision};
use t3_actions::{
    Config, ConfigFeed, Delivery, Edit, Failure, InteractionMode, Machine, Message, NewThread,
    OptionValue, Pending, Provider, Queued, Receipt, RuntimeMode, Selection, SendNow, Server, Turn,
    Workspace,
};
use t3_actions::{ForkPoint, Reply, Rewind, fork, rewind};
use t3_state::sidebar::ThreadKey;
use t3_state::{Link, LinkState, Phase, Projection};

use crate::adjuntos::{self, Adjunto, Salida, con_sus_fotos};
use crate::almacen::Almacen;
use crate::app::App;
use crate::borradores::{BORRADORES, Bandeja, Escritor, Guardado, NuevoGuardado, guardados};
use crate::dictado;
use crate::fichas;
use crate::hilo::Abierto;
use crate::nombrar::Nombrar;
use crate::nombre_modelo;
use crate::nuevo::Nuevo;
use crate::obrero::{Buzon, Lanzar, Obrero, Que, Tarea, Vuelta};
use crate::pedidos::Clave;

/// El campo donde se escribe.
pub const ESCRIBIR: &str = "escribir";
pub const BUSCAR_MODELO: &str = "buscar-modelo";
const DESPERTAR: WakeKey = WakeKey::new(0x7434_0010);

/// Un envío que tarda menos no se anuncia: aparecería y se iría.
const ANUNCIAR: f64 = 0.4;
/// Cada cuánto se insiste con uno en duda mientras hay conexión.
const INSISTIR: f64 = 5.0;
/// Cuánto se muestra "parando" antes de dejar que se pida otra vez.
const PARANDO: f64 = 10.0;
/// Al terminar un turno, el botón de parar pasa a ser el de seguir: que otro clic no lo relance.
const GUARDIA: f64 = 0.5;

/// Algo que se eligió y el servidor todavía no confirmó.
type Pedido<T> = Option<T>;

#[derive(Clone, Debug, PartialEq)]
pub enum Paso {
    Enviando,
    /// El servidor lo tiene; falta verlo en el hilo.
    Aceptado(f64),
    /// Se cortó y no se sabe. `f64`: desde cuándo se puede insistir.
    Duda(f64),
}

#[derive(Debug)]
pub struct Envio {
    /// Su `commandId`.
    pub id: String,
    mensaje: String,
    pub texto: String,
    pub paso: Paso,
    pub desde: f64,
    pending: Option<Pending>,
    pub adjuntos: Vec<Adjunto>,
    /// Con cuántos archivos salió.
    pub con: usize,
    /// Todavía no salió: espera a que se suban sus archivos.
    pub salida: Option<Salida>,
    pub responde: Option<Reply>,
    pub de_cero: bool,
}

impl Envio {
    pub fn nuevo(
        id: String,
        texto: String,
        adjuntos: Vec<Adjunto>,
        salida: Salida,
        desde: f64,
    ) -> Envio {
        Envio {
            mensaje: id.clone(),
            id,
            texto,
            paso: Paso::Enviando,
            desde,
            pending: None,
            con: adjuntos.len(),
            adjuntos,
            salida: Some(salida),
            responde: None,
            de_cero: false,
        }
    }
}

/// Un mensaje de la cola que se está cambiando en el compositor.
#[derive(Clone, Debug)]
pub struct Edicion {
    pub run: String,
    /// Lo que había escrito antes, para devolverlo.
    pub apartado: String,
    pub guardando: bool,
}

/// Lo que se está haciendo en un hilo.
#[derive(Default)]
pub struct Estado {
    pub texto: TextEdit,
    pub adjuntos: Vec<Adjunto>,
    modelo: Pedido<Selection>,
    permisos: Pedido<RuntimeMode>,
    plan: Pedido<InteractionMode>,
    pub edicion: Option<Edicion>,
    /// La respuesta que contesta el próximo mensaje.
    pub responde: Option<Reply>,
    /// El próximo mensaje empieza una sesión nueva del agente. No se guarda, como en T3.
    pub de_cero: bool,
    pub bifurcando: bool,
    /// Está volviendo a un pedido anterior. Lo que se mande mientras tanto sale al terminar.
    pub volviendo: bool,
    /// Desde qué ítem se esconde el hilo. Queda puesto al terminar: el aviso del servidor puede venir
    /// después, y ese ítem no vuelve.
    pub tapado: Option<String>,
    pub envios: Vec<Envio>,
    /// Turnos de la cola con algo pedido.
    pub ocupados: HashSet<String>,
    parando: Option<f64>,
    siguiendo: bool,
    pub error: Option<String>,
    /// Acciones que se cortaron en el camino. Se terminan solas al volver la red.
    dudosas: Vec<(Que, Pending)>,
    /// El hilo todavía no existe: se crea con el primer mensaje.
    pub nuevo: Option<Nuevo>,
}

impl Estado {
    fn esta_vacio(&self) -> bool {
        self.texto.text.is_empty()
            && self.adjuntos.is_empty()
            && !self.envios.iter().any(|e| e.salida.is_some())
            && self.modelo.is_none()
            && self.edicion.is_none()
            && self.responde.is_none()
            && self.nuevo.is_none()
    }

    /// Hay algo escrito, o saliendo: no se lo puede reemplazar por otro borrador.
    pub fn con_algo(&self) -> bool {
        self.para_mandar() || !self.envios.is_empty()
    }

    /// Hay un mensaje: texto o archivos.
    pub fn para_mandar(&self) -> bool {
        !self.texto.text.trim().is_empty() || !self.adjuntos.is_empty()
    }

    /// Vuelve a los valores por defecto, para otro proyecto.
    pub fn sin_elegir(&mut self) {
        (self.modelo, self.permisos, self.plan) = Default::default();
    }

    /// Devuelve un texto que no salió, sin pisar lo que se haya escrito después.
    pub fn devolver(&mut self, texto: &str) {
        let junto = juntar(texto, fichas::entero(&self.texto).trim());
        fichas::poner(&mut self.texto, &junto);
    }
}

enum Fuente {
    Nada,
    Viva(ConfigFeed),
    #[cfg(test)]
    Fija(Arc<Config>),
}

/// Un servidor visto desde el compositor.
pub struct Equipo {
    enlace: Option<Link>,
    pub obrero: Obrero,
    fuente: Fuente,
    /// `None`: todavía no se sabe. Mientras, se deja intentar.
    puede: Option<bool>,
    preguntado: bool,
    vedados: HashMap<(String, String), Vec<(RuntimeMode, String)>>,
    /// Las estrellas que se tocaron y el servidor todavía no mostró: `(agente, modelo)`.
    estrellas: HashMap<(String, String), bool>,
}

impl Equipo {
    pub fn en_linea(&self) -> bool {
        self.enlace
            .as_ref()
            .is_none_or(|l| matches!(l.state(), LinkState::Connected))
    }

    pub fn config(&self) -> Option<Arc<Config>> {
        match &self.fuente {
            Fuente::Nada => None,
            Fuente::Viva(f) => f.get(),
            #[cfg(test)]
            Fuente::Fija(c) => Some(c.clone()),
        }
    }
}

/// Lo que se dibuja, calculado una vez por cada cambio y no por cuadro.
#[derive(Default)]
pub struct Datos {
    pub turno: Turn,
    pub eleccion: Option<Selection>,
    pub proveedor: Option<Arc<Provider>>,
    /// El agente corre en otra computadora: cuál es, y qué agente.
    pub lejos: Option<(String, &'static str)>,
    pub modelo: String,
    pub opciones: Vec<ModelOption>,
    pub permisos: Option<RuntimeMode>,
    /// Los permisos con los que empieza un hilo nuevo: si son otros, se muestran al pie.
    pub de_fabrica: Option<RuntimeMode>,
    pub plan: bool,
    pub vedados: Vec<(RuntimeMode, String)>,
    /// Los proveedores del selector y los modelos de cada uno.
    pub proveedores: Vec<(Arc<Provider>, Vec<Model>)>,
    /// `(agente, modelo)`.
    pub favoritos: HashSet<(String, String)>,
    /// Los pedidos que se pueden editar, por el id de su ítem.
    pub volver: HashMap<String, Rewind>,
    /// De dónde sale `/fork`.
    pub bifurca: Option<ForkPoint>,
}

impl Datos {
    /// Qué agente es, corra donde corra.
    pub fn agente(&self) -> Option<&str> {
        let propio = || Some(self.proveedor.as_ref()?.driver.as_str());
        self.lejos.as_ref().map(|(_, d)| *d).or_else(propio)
    }

    pub fn es_favorito(&self, agente: &str, modelo: &str) -> bool {
        let mut todos = self.favoritos.iter();
        todos.any(|(a, m)| a == agente && m == modelo)
    }
}

/// Qué cambió desde la última vez que se calcularon los datos.
#[derive(PartialEq, Clone, Default)]
struct Firma {
    key: Option<ThreadKey>,
    hilo: usize,
    turnos: usize,
    items: (usize, usize),
    cuando: String,
    config: usize,
    hay_vieja: bool,
    propia: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Menu {
    Modelo,
    /// La clave del botón que lo abrió.
    Permisos(&'static str),
    /// Las otras respuestas de una aprobación: `Pedidos::menu` dice de cuál.
    Aprobacion,
    /// Dónde trabaja un hilo nuevo.
    Carpeta,
    /// En qué formato copiar una tabla: `Compositor::tabla`.
    Tabla,
}

/// "Edit from here", esperando que se confirme.
pub struct PorVolver {
    pub key: ThreadKey,
    pub a: Rewind,
    /// El ítem que se edita.
    pub id: String,
    pub pedido: crate::obrero::Pedido,
}

/// El selector de modelos mientras está abierto.
#[derive(Default)]
pub struct Selector {
    pub buscar: TextEdit,
    pub agente: String,
    pub viejos: bool,
    pub cursor: usize,
    pub falla: Option<String>,
}

/// La pestaña de los favoritos, en el lugar de un agente.
pub const FAVORITOS: &str = "favorites";

/// Por qué no se puede mandar ahora.
#[derive(Clone, Debug, PartialEq)]
pub enum Traba {
    /// La sesión solo mira: no hay compositor.
    SoloLectura,
    SinConexion,
    /// Se está creando el hilo.
    Empezando,
    Volviendo,
    Agente(String),
}

impl Traba {
    pub fn dice(&self) -> &str {
        match self {
            Traba::SoloLectura => "This session is read-only",
            Traba::SinConexion => "Environment disconnected",
            Traba::Empezando => "The thread is starting",
            Traba::Volviendo => "The thread is rewinding",
            Traba::Agente(por) => por,
        }
    }
}

/// Qué hace el botón redondo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boton {
    Enviar,
    ALaCola,
    Redirigir,
    GuardarEdicion,
    Guardando,
    Parar,
    Parando,
    Seguir,
}

pub struct Compositor {
    pub hilos: HashMap<ThreadKey, Estado>,
    pub equipos: HashMap<Arc<str>, Equipo>,
    /// Lo que tiene cada computadora: decide en cuál corre el agente de un hilo nuevo.
    pub maquinas: HashMap<Arc<str>, Machine>,
    /// Las copias propias de lo que se adjunta.
    pub carpeta: Option<PathBuf>,
    /// Las miniaturas.
    pub imagenes: Option<ImageCache>,
    /// Se están arrastrando archivos sobre la ventana.
    pub soltando: bool,
    /// Lo que se manda mientras el agente trabaja: a la cola, o redirige. Se elige en Settings.
    pub seguir: Delivery,
    buzon: Arc<Buzon>,
    bandeja: Option<Bandeja>,
    escritor: Option<Escritor<Vec<Guardado>>>,
    avisar: Option<Waker>,
    nada: Estado,
    pub datos: Datos,
    firma: Firma,
    /// Sube con cada cambio propio, para volver a calcular.
    pub version: u64,
    termino: f64,
    /// Lo próximo que cambia solo con el paso del tiempo.
    vence: Option<f64>,
    pub menu: Option<Menu>,
    /// En un celular, desde qué largo lo escrito no entra en el renglón de los botones.
    pub no_entra: Cell<Option<usize>>,
    pub en_un_renglon: Cell<bool>,
    /// La que se está por copiar.
    pub tabla: Option<crate::tabla::Tabla>,
    pub selector: Selector,
    /// La cola larga, desplegada.
    pub cola_entera: bool,
    /// Los permisos bajo el puntero, para leer qué hacen antes de elegir.
    pub mirando: Option<RuntimeMode>,
    /// Lo que contestó el servidor sobre los pedidos de los agentes, para `pedidos::poll`.
    pub pedidos: Vec<(Clave, Result<(), Failure>)>,
    pub hijos: Vec<(ThreadKey, Result<Vec<ChildRequests>, Failure>)>,
    /// Lo que contestó para elegir dónde empezar un hilo, para `nuevo::poll`.
    pub para_nuevo: Vec<Vuelta>,
    /// Los menús de `/`, `@` y `$`, y lo que contestó para ellos.
    pub nombra: Nombrar,
    pub para_nombrar: Vec<Vuelta>,
    /// Borradores que ya son hilos: hay que abrirlos de verdad.
    pub lanzados: Vec<ThreadKey>,
    /// Hilos recién bifurcados: de cuál salieron y cuáles son.
    pub bifurcados: Vec<(ThreadKey, ThreadKey)>,
    /// El pedido que se está por editar.
    pub por_volver: Option<PorVolver>,
}

impl Default for Compositor {
    fn default() -> Self {
        Self {
            hilos: HashMap::new(),
            equipos: HashMap::new(),
            maquinas: HashMap::new(),
            buzon: Arc::default(),
            bandeja: None,
            escritor: None,
            avisar: None,
            nada: Estado::default(),
            datos: Datos::default(),
            firma: Firma::default(),
            version: 1,
            termino: f64::MIN,
            vence: None,
            menu: None,
            no_entra: Cell::new(None),
            en_un_renglon: Cell::new(true),
            tabla: None,
            selector: Selector::default(),
            cola_entera: false,
            mirando: None,
            pedidos: Vec::new(),
            hijos: Vec::new(),
            carpeta: None,
            imagenes: None,
            soltando: false,
            seguir: Delivery::Steer,
            para_nuevo: Vec::new(),
            nombra: Nombrar::default(),
            para_nombrar: Vec::new(),
            lanzados: Vec::new(),
            bifurcados: Vec::new(),
            por_volver: None,
        }
    }
}

/// Las opciones que dicen cuánto piensa el modelo (`getReasoningDescriptor`).
pub fn es_esfuerzo(o: &ModelOption) -> bool {
    o.role.as_deref() == Some("reasoning")
        || matches!(
            o.id.as_str(),
            "effort" | "reasoningEffort" | "reasoning" | "thinking" | "thinkingLevel" | "variant"
        )
}

/// Los valores que se ofrecen: los que se escriben en el mensaje no son una opción.
pub fn ofrecidos(o: &ModelOption) -> Vec<&Choice> {
    match &o.kind {
        OptionKind::Select {
            choices, in_prompt, ..
        } => choices
            .iter()
            .filter(|c| !in_prompt.contains(&c.id))
            .collect(),
        OptionKind::Toggle { .. } => Vec::new(),
    }
}

impl Compositor {
    /// Lee lo que quedó escrito. No abre ninguna conexión: eso pasa al abrir un hilo.
    pub fn conectar(&mut self, a: &Almacen, avisar: Waker) {
        let bandeja = Bandeja::en(a);
        let mut saliendo: Vec<(ThreadKey, Envio)> = Vec::new();
        for (entorno, pending) in bandeja.pendientes() {
            let Some(p) = pending.outgoing() else {
                continue;
            };
            let key = ThreadKey {
                environment: entorno.into(),
                thread: p.thread.into(),
            };
            let envio = Envio {
                id: pending.id().to_owned(),
                mensaje: p.message.to_owned(),
                texto: p.text.to_owned(),
                paso: Paso::Duda(f64::MIN),
                desde: f64::MIN,
                con: p.attachments.len(),
                adjuntos: p
                    .attachments
                    .into_iter()
                    .map(Adjunto::del_servidor)
                    .collect(),
                salida: None,
                responde: p.reply,
                de_cero: false,
                pending: None,
            };
            let envio = Envio {
                pending: Some(pending),
                ..envio
            };
            saliendo.push((key, envio));
        }
        for g in guardados(a) {
            let key = ThreadKey {
                environment: g.entorno.into(),
                thread: g.hilo.into(),
            };
            // Se cerró justo al mandarlo: está en la bandeja, no hace falta escribirlo otra vez.
            let ya_sale = saliendo
                .iter()
                .any(|(k, e)| *k == key && e.texto == g.texto.trim());
            let mut e = Estado {
                responde: g
                    .responde
                    .as_ref()
                    .and_then(Reply::read)
                    .filter(|_| !ya_sale),
                modelo: g.modelo.as_ref().and_then(Selection::read),
                adjuntos: match ya_sale {
                    true => Vec::new(),
                    false => g.adjuntos.into_iter().map(Adjunto::leer).collect(),
                },
                ..Estado::default()
            };
            if !ya_sale {
                fichas::poner(&mut e.texto, &g.texto);
            }
            if let Some((run, texto)) = g.edicion {
                e.edicion = Some(Edicion {
                    run,
                    apartado: fichas::entero(&e.texto),
                    guardando: false,
                });
                fichas::poner(&mut e.texto, &texto);
            }
            if let Some(n) = g.nuevo {
                e.permisos = n.permisos.as_deref().and_then(RuntimeMode::parse);
                e.plan = n.planea.then_some(InteractionMode::Plan);
                // Se cerró antes de que lo que salía llegara a la bandeja: vuelve a lo escrito.
                if !saliendo.iter().any(|(k, _)| *k == key) {
                    if !n.saliendo.is_empty() {
                        e.devolver(&n.saliendo);
                    }
                    let suyos = n.saliendo_con.iter().cloned().map(Adjunto::leer);
                    e.adjuntos.splice(0..0, suyos);
                }
                e.nuevo = Some(Nuevo::leer(n));
            }
            self.hilos.insert(key, e);
        }
        for (key, envio) in saliendo {
            self.hilos.entry(key).or_default().envios.push(envio);
        }
        self.escritor = Escritor::nuevo(a, BORRADORES)
            .inspect_err(|e| eprintln!("t4: drafts will not be saved: {e}"))
            .ok();
        self.bandeja = Some(bandeja);
        let carpeta = adjuntos::carpeta(a);
        adjuntos::limpiar(&carpeta, self.hilos.values().flat_map(|e| &e.adjuntos));
        self.carpeta = Some(carpeta);
        self.imagenes = Some(ImageCache::new(avisar.clone()));
        self.miniaturas();
        self.avisar = Some(avisar);
    }

    /// Espera a que lo escrito esté en el disco. Después no guarda más.
    pub fn terminar_de_guardar(&mut self) {
        self.escritor = None;
    }

    /// Un hilo que se va a mostrar: necesita su borrador y la configuración de su servidor.
    pub fn abrir(&mut self, key: &ThreadKey, enlace: Option<&Link>) {
        self.hilos.entry(key.clone()).or_default();
        self.menu = None;
        self.cola_entera = false;
        self.version += 1;
        if let Some(l) = enlace {
            self.equipo(&key.environment, l);
        }
    }

    fn equipo(&mut self, entorno: &Arc<str>, enlace: &Link) {
        let (Some(bandeja), Some(avisar)) = (&self.bandeja, &self.avisar) else {
            return;
        };
        if self.equipos.contains_key(entorno) {
            return;
        }
        let server = Server::new(enlace.clone());
        let aviso = avisar.clone();
        let fuente = server
            .watch_config(move || aviso())
            .map_or(Fuente::Nada, Fuente::Viva);
        let obrero = Obrero::nuevo(server, bandeja.clone(), self.buzon.clone(), avisar.clone());
        let Ok(obrero) = obrero else { return };
        self.equipos.insert(
            entorno.clone(),
            Equipo {
                enlace: Some(enlace.clone()),
                obrero,
                fuente,
                puede: None,
                preguntado: false,
                vedados: HashMap::new(),
                estrellas: HashMap::new(),
            },
        );
    }

    /// Un servidor que se sacó, o que cambió de dirección. Lo que tenía sin mandar queda guardado.
    pub fn olvidar(&mut self, entorno: &Arc<str>) {
        self.equipos.remove(entorno);
        self.menu = None;
        self.version += 1;
    }

    /// Los servidores con algo sin terminar, aunque no se mire ninguno de sus hilos.
    pub fn con_pendientes(&self) -> Vec<Arc<str>> {
        let con = self.hilos.iter().filter(|(_, e)| !e.envios.is_empty());
        con.map(|(k, _)| k.environment.clone()).collect()
    }

    /// El borrador de un hilo que no existe: qué hilo sería, y su proyecto.
    pub fn nuevos(&self) -> impl Iterator<Item = (&ThreadKey, &Nuevo)> {
        let todos = self.hilos.iter();
        todos.filter_map(|(k, e)| Some((k, e.nuevo.as_ref()?)))
    }

    pub fn poner_borrador(&mut self, key: ThreadKey, e: Estado) {
        self.version += 1;
        self.hilos.insert(key, e);
    }

    pub fn sacar_borrador(&mut self, key: &ThreadKey) -> Option<Estado> {
        self.version += 1;
        self.hilos.remove(key)
    }

    /// Lo elegido en un borrador cambió: hay que volver a calcular lo que se ve.
    pub fn cambio(&mut self) {
        self.version += 1;
    }

    pub fn config(&self, entorno: &str) -> Option<Arc<Config>> {
        self.equipos.get(entorno)?.config()
    }

    /// Le pregunta algo a un servidor, sin que espere en la fila. Dice si había a quién.
    pub fn preguntar_a(&self, entorno: &str, t: Tarea) -> bool {
        let e = self.equipos.get(entorno);
        e.inspect(|e| e.obrero.ya(t)).is_some()
    }

    pub fn reconectar(&mut self, entorno: &Arc<str>, enlace: &Link) {
        self.equipo(entorno, enlace);
    }

    /// Los ajustes de un servidor, si ya llegaron.
    pub fn ajustes(&self, entorno: &Arc<str>) -> Option<Arc<serde_json::Value>> {
        Some(self.equipos.get(entorno)?.config()?.settings.clone())
    }

    /// La sesión con ese servidor no puede escribir. Mientras no se sepa, `false`.
    pub fn solo_mira(&self, entorno: &Arc<str>) -> bool {
        self.equipos
            .get(entorno)
            .is_some_and(|e| e.puede == Some(false))
    }

    pub fn estado(&self, key: Option<&ThreadKey>) -> &Estado {
        key.and_then(|k| self.hilos.get(k)).unwrap_or(&self.nada)
    }

    pub fn estado_mut(&mut self, key: Option<&ThreadKey>) -> &mut Estado {
        match key.and_then(|k| self.hilos.get_mut(k)) {
            Some(e) => e,
            None => &mut self.nada,
        }
    }

    pub fn guardar(&self) {
        let Some(escritor) = &self.escritor else {
            return;
        };
        let todos = self.hilos.iter().filter(|(_, e)| !e.esta_vacio());
        let mut todos: Vec<Guardado> = todos
            .map(|(k, e)| {
                let (texto, edicion) = match &e.edicion {
                    Some(ed) => (
                        ed.apartado.clone(),
                        Some((ed.run.clone(), fichas::entero(&e.texto))),
                    ),
                    None => (fichas::entero(&e.texto), None),
                };
                // Lo que espera a sus archivos todavía no está en la bandeja: se guarda como escrito.
                let esperan = e.envios.iter().filter(|x| x.salida.is_some());
                let esperan = esperan.filter(|_| e.nuevo.is_none());
                let (mut texto, mut con) = (texto, Vec::new());
                for x in esperan.rev() {
                    texto = juntar(&x.texto, &texto);
                    con.splice(0..0, x.adjuntos.iter().map(Adjunto::guardado));
                }
                con.extend(e.adjuntos.iter().map(Adjunto::guardado));
                Guardado {
                    adjuntos: con,
                    responde: e
                        .responde
                        .as_ref()
                        .or_else(|| {
                            e.envios
                                .iter()
                                .find(|x| x.salida.is_some())?
                                .responde
                                .as_ref()
                        })
                        .map(|r| r.json().clone()),
                    entorno: k.environment.to_string(),
                    hilo: k.thread.to_string(),
                    texto,
                    modelo: e.modelo.as_ref().map(Selection::json),
                    edicion,
                    nuevo: e.nuevo.as_ref().map(|n| NuevoGuardado {
                        permisos: e.permisos.map(|m| m.as_str().to_owned()),
                        planea: e.plan == Some(InteractionMode::Plan),
                        saliendo_con: e
                            .envios
                            .first()
                            .into_iter()
                            .flat_map(|x| x.adjuntos.iter().map(Adjunto::guardado))
                            .collect(),
                        saliendo: e.envios.first().map_or(String::new(), |x| x.texto.clone()),
                        ..n.guardado()
                    }),
                }
            })
            .collect();
        todos.sort_by(|a, b| (&a.entorno, &a.hilo).cmp(&(&b.entorno, &b.hilo)));
        escritor.guardar(todos);
    }

    /// Por qué no se puede mandar a este hilo. `None`: se puede.
    pub fn traba(&self, key: &ThreadKey) -> Option<Traba> {
        let Some(e) = self.equipos.get(&key.environment) else {
            return Some(Traba::SinConexion);
        };
        if e.puede == Some(false) {
            return Some(Traba::SoloLectura);
        }
        if !e.en_linea() {
            return Some(Traba::SinConexion);
        }
        let e = self.estado(Some(key));
        if e.nuevo.is_some() && !e.envios.is_empty() {
            return Some(Traba::Empezando);
        }
        if e.volviendo {
            return Some(Traba::Volviendo);
        }
        let p = self.datos.proveedor.as_ref()?;
        let por = if !p.enabled {
            format!("{} is turned off on this server", p.name)
        } else if !p.installed || !p.available {
            format!("{} is not available on this server", p.name)
        } else {
            return None;
        };
        Some(Traba::Agente(por))
    }

    pub fn boton(&self, key: &ThreadKey, ahora: f64, alterno: bool) -> Boton {
        let (e, t) = (self.estado(Some(key)), &self.datos.turno);
        let escrito = e.para_mandar();
        if let Some(ed) = &e.edicion {
            return match ed.guardando {
                true => Boton::Guardando,
                false => Boton::GuardarEdicion,
            };
        }
        if escrito {
            return match t.delivery(self.seguir, alterno) {
                // Empezar de cero no entra en el medio de un turno.
                Delivery::Steer | Delivery::Restart if e.de_cero => Boton::ALaCola,
                Delivery::Queue => Boton::ALaCola,
                Delivery::Steer | Delivery::Restart => Boton::Redirigir,
                Delivery::Auto => Boton::Enviar,
            };
        }
        let parando = t.stopping || e.parando.is_some_and(|desde| ahora < desde + PARANDO);
        if t.active.is_some() && parando {
            return Boton::Parando;
        }
        if t.can_interrupt {
            return Boton::Parar;
        }
        if t.can_resume || e.siguiendo {
            return Boton::Seguir;
        }
        Boton::Enviar
    }

    pub fn siguiendo(&self, key: &ThreadKey) -> bool {
        self.estado(Some(key)).siguiendo
    }

    /// Los envíos que hay que mostrar: los que tardan y los que quedaron en duda.
    pub fn a_la_vista(&self, key: &ThreadKey, ahora: f64) -> impl Iterator<Item = &Envio> {
        let e = self.estado(Some(key));
        // Un hilo que empieza no tiene otra cosa que mostrar.
        let ya = e.nuevo.is_some();
        let todos = e.envios.iter();
        todos.filter(move |e| ya || matches!(e.paso, Paso::Duda(_)) || ahora >= e.desde + ANUNCIAR)
    }

    /// Pregunta algo sin que espere en la fila. Dice si había a quién.
    pub fn averiguar(&self, key: &ThreadKey, t: Tarea) -> bool {
        let e = self.equipos.get(&key.environment);
        e.inspect(|e| e.obrero.ya(t)).is_some()
    }

    pub fn pedir(
        &self,
        key: &ThreadKey,
        que: Que,
        hacer: impl FnOnce(&Server) -> Result<Receipt, Failure> + Send + 'static,
    ) {
        let Some(e) = self.equipos.get(&key.environment) else {
            return;
        };
        // El agente está detenido esperando la respuesta: no va detrás de lo demás.
        let urgente = matches!(que, Que::Parar | Que::Pedido(_));
        let t = Tarea::Accion {
            key: key.clone(),
            que,
            hacer: Box::new(hacer),
        };
        match urgente {
            true => e.obrero.ya(t),
            false => e.obrero.encolar(t),
        }
    }

    /// Recoge lo que terminó y recalcula lo que se ve. Dice si cambió algo.
    fn poner_al_dia(&mut self, abierto: Option<&Abierto>, ahora: f64) -> bool {
        let mut cambio = false;
        for v in self.buzon.recoger() {
            self.recibir(v, ahora);
            cambio = true;
        }
        self.preguntar();
        self.insistir(ahora);
        let equipo = abierto.and_then(|a| self.equipos.get_mut(&a.key.environment));
        let config = equipo.and_then(|e| {
            let config = e.config()?;
            if !e.estrellas.is_empty() {
                let ya: HashSet<_> = config.favorites().into_iter().collect();
                e.estrellas.retain(|cual, si| ya.contains(cual) != *si);
            }
            Some(config)
        });
        let p = abierto.and_then(|a| a.proyeccion.as_ref());
        let firma = Firma {
            key: abierto.map(|a| a.key.clone()),
            hilo: p.map_or(0, |p| Arc::as_ptr(&p.thread) as usize),
            turnos: p.map_or(0, |p| {
                p.runs.iter().fold(p.runs.len(), |n, r| {
                    n.rotate_left(5) ^ Arc::as_ptr(r) as usize
                })
            }),
            items: p.map_or((0, 0), |p| {
                let ultimo = p.turn_items.last();
                (
                    p.turn_items.len() + p.messages.len(),
                    ultimo.map_or(0, |i| Arc::as_ptr(i) as usize),
                )
            }),
            cuando: p.map_or_else(String::new, |p| p.updated_at.clone()),
            config: config.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize),
            hay_vieja: abierto.is_some_and(|a| a.hay_vieja),
            propia: self.version,
        };
        if firma == self.firma {
            return cambio;
        }
        let mismo_hilo = firma.key == self.firma.key;
        self.firma = firma;
        self.calcular(abierto, p, config.as_deref(), mismo_hilo, ahora);
        true
    }

    fn calcular(
        &mut self,
        abierto: Option<&Abierto>,
        p: Option<&Projection>,
        config: Option<&Config>,
        mismo_hilo: bool,
        ahora: f64,
    ) {
        let trabajaba = mismo_hilo && self.datos.turno.active.is_some();
        // Mientras trabaja no se puede volver: alcanza con lo último que se supo.
        let volver = std::mem::take(&mut self.datos.volver);
        if let Some(a) = abierto
            && let Some(n) = &self.estado(Some(&a.key)).nuevo
        {
            self.datos = self.datos_de_nuevo(a, config, n);
            return;
        }
        let (Some(a), Some(p)) = (abierto, p) else {
            self.datos = Datos::default();
            return;
        };
        let turno = Turn::read(p);
        if trabajaba && turno.active.is_none() {
            self.termino = ahora;
        }
        let del_hilo = Selection::read(&p.thread["modelSelection"]);
        let e = self.hilos.entry(a.key.clone()).or_default();

        // Lo que ya llegó al hilo deja de ser un pedido.
        e.envios.retain(|envio| {
            !p.messages
                .iter()
                .any(|m| m["id"].as_str() == Some(&envio.mensaje))
        });
        if let (Some(quiero), Some(tiene)) = (&e.modelo, &del_hilo)
            && quiero.same(tiene)
        {
            e.modelo = None;
        }
        let tiene = p.thread["runtimeMode"]
            .as_str()
            .and_then(RuntimeMode::parse);
        if e.permisos == tiene {
            e.permisos = None;
        }
        let planea = p.thread["interactionMode"] == InteractionMode::Plan.as_str();
        if e.plan.map(|m| m == InteractionMode::Plan) == Some(planea) {
            e.plan = None;
        }
        if turno.active.is_none() || turno.stopping {
            e.parando = None;
        }
        if turno.active.is_some() || !turno.can_resume {
            e.siguiendo = false;
        }
        let mut perdida = false;
        if let Some(ed) = &e.edicion
            && !ed.guardando
            && !turno.queue.iter().any(|q| q.run == ed.run)
        {
            // Salió, o lo sacaron desde otro lado, mientras se lo cambiaba.
            let ed = e.edicion.take().unwrap_or_else(|| unreachable!());
            let nuevo = fichas::entero(&e.texto);
            fichas::poner(&mut e.texto, &ed.apartado);
            e.devolver(&nuevo);
            e.error =
                Some("That message is no longer in the queue. Your changes are still here.".into());
            perdida = true;
        }

        let elegido = e.modelo.clone().or(del_hilo);
        let proyecto = p.thread["projectId"].as_str().map(|id| json!({ "id": id }));
        let proyecto = proyecto.as_ref();
        let mut d = Datos {
            plan: e.plan.map_or(planea, |m| m == InteractionMode::Plan),
            permisos: e.permisos.or(tiene),
            turno,
            ..Datos::default()
        };
        self.completar(&mut d, config, elegido, proyecto, &a.key, &a.carpeta);
        d.volver = match trabajaba && d.turno.active.is_some() {
            true => volver,
            false if d.proveedor.as_ref().is_some_and(|p| !p.rewinds) => HashMap::new(),
            false => rewind::points(p, a.hay_vieja),
        };
        d.bifurca = fork::latest_fork_point(p);
        self.datos = d;
        if perdida {
            self.guardar();
        }
    }

    /// Lo que se ve de un hilo que todavía no existe: los valores por defecto y lo que se haya cambiado.
    fn datos_de_nuevo(&self, a: &Abierto, config: Option<&Config>, n: &Nuevo) -> Datos {
        let e = self.estado(Some(&a.key));
        let proyecto = Some(&*n.proyecto);
        let ahora = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let elegido = e.modelo.clone().or_else(|| {
            let c = config?;
            let s = c.default_selection(proyecto, n.previo.as_ref(), ahora)?;
            // El que alguien fijó en los ajustes corre donde dice.
            if c.configured(proyecto).is_some() {
                return Some(s);
            }
            let (esta, otras) = self.maquinas_desde(&a.key.environment);
            Some(c.place(proyecto, s, esta, &otras))
        });
        let mut d = Datos {
            plan: e.plan == Some(InteractionMode::Plan),
            permisos: e
                .permisos
                .or_else(|| Some(config?.default_runtime_mode(proyecto))),
            ..Datos::default()
        };
        self.completar(&mut d, config, elegido, proyecto, &a.key, &a.carpeta);
        d
    }

    fn maquinas_desde(&self, entorno: &str) -> (Option<&Machine>, Vec<Machine>) {
        let otras = self.maquinas.iter().filter(|(id, _)| ***id != *entorno);
        let otras = otras.map(|(_, m)| m.clone()).collect();
        (self.maquinas.get(entorno), otras)
    }

    /// Lo que pasa al próximo hilo: si la computadora la puso la regla, sin ella.
    pub fn sin_lugar(&self, entorno: &str, s: Selection) -> Selection {
        let (esta, otras) = self.maquinas_desde(entorno);
        match self.config(entorno) {
            Some(c) => c.without_place(None, &s, esta, &otras),
            None => s,
        }
    }

    pub fn poner_maquinas(&mut self, todas: HashMap<Arc<str>, Machine>) {
        if self.maquinas != todas {
            self.maquinas = todas;
            self.version += 1;
        }
    }

    /// Los proveedores, el modelo y sus opciones, según la configuración del servidor.
    fn completar(
        &self,
        d: &mut Datos,
        config: Option<&Config>,
        elegido: Option<Selection>,
        proyecto: Option<&Value>,
        key: &ThreadKey,
        carpeta: &str,
    ) {
        if let Some(s) = &elegido {
            d.modelo = s.model.clone();
        }
        if let Some(c) = config {
            let elegido = elegido.map(|s| c.resolve(&s));
            d.proveedores = c
                .picker(proyecto)
                .into_iter()
                .filter(|p| p.enabled)
                .map(|p| {
                    let suyo = elegido.as_ref().filter(|s| s.instance == p.instance);
                    let modelos = c.models(&p.instance, suyo.map(|s| s.model.as_str()));
                    (p, modelos)
                })
                .collect();
            d.favoritos = c.favorites().into_iter().collect();
            let tocadas = self.equipos.get(&key.environment).map(|e| &e.estrellas);
            for (cual, si) in tocadas.into_iter().flatten() {
                match si {
                    true => _ = d.favoritos.insert(cual.clone()),
                    false => _ = d.favoritos.remove(cual),
                }
            }
            d.de_fabrica = Some(c.default_runtime_mode(proyecto));
            if let Some(s) = &elegido {
                // El del selector trae lo que el proyecto prende o apaga.
                let visto = d.proveedores.iter().find(|(p, _)| p.instance == s.instance);
                d.proveedor = visto
                    .map(|(p, _)| p.clone())
                    .or_else(|| c.provider(&s.instance).cloned());
                let modelo = visto.and_then(|(_, m)| m.iter().find(|m| m.slug == s.model));
                d.lejos = c.far(&s.instance).map(|f| (f.host.to_owned(), f.driver));
                let agente = d.agente().unwrap_or_default();
                d.modelo = modelo.map_or(s.model.clone(), |m| nombre_modelo::corto(m, agente));
                d.opciones = c.options(s);
                d.permisos = d.permisos.map(|m| {
                    d.proveedor
                        .as_ref()
                        .map_or(m, |proveedor| proveedor.runtime_mode(m))
                });
            }
            d.eleccion = elegido;
        } else {
            d.eleccion = elegido;
        }
        if let (Some(p), Some(eq)) = (&d.proveedor, self.equipos.get(&key.environment)) {
            let clave = (p.instance.clone(), carpeta.to_owned());
            d.vedados = eq.vedados.get(&clave).cloned().unwrap_or_default();
        }
    }

    /// Averigua una vez por servidor si la sesión puede escribir.
    fn preguntar(&mut self) {
        for (entorno, e) in &mut self.equipos {
            if e.puede.is_none() && !e.preguntado && e.en_linea() {
                e.preguntado = true;
                e.obrero.ya(Tarea::Permiso(entorno.clone()));
            }
        }
        for (key, e) in &mut self.hilos {
            let Some(n) = e.nuevo.as_mut().filter(|n| !n.preguntado) else {
                continue;
            };
            if let Some(eq) = self.equipos.get(&key.environment).filter(|e| e.en_linea())
                && let Some(config) = eq.config()
            {
                n.preguntado = true;
                eq.obrero.ya(Tarea::Lugar {
                    key: key.clone(),
                    config,
                    proyecto: n.proyecto.clone(),
                });
            }
        }
    }

    /// Termina lo que quedó en duda en cuanto hay conexión.
    fn insistir(&mut self, ahora: f64) {
        for (key, e) in &mut self.hilos {
            let Some(eq) = self.equipos.get(&key.environment) else {
                continue;
            };
            if e.envios.is_empty() && e.dudosas.is_empty() || !eq.en_linea() {
                continue;
            }
            for envio in &mut e.envios {
                if let Paso::Duda(desde) = envio.paso
                    && ahora >= desde
                    && let Some(pending) = envio.pending.take()
                {
                    // Sigue en duda para quien mira, hasta saber.
                    eq.obrero.encolar(Tarea::Mensaje {
                        key: key.clone(),
                        pending,
                        dudoso: true,
                    });
                }
            }
            for (que, pending) in e.dudosas.drain(..) {
                eq.obrero.encolar(Tarea::Accion {
                    key: key.clone(),
                    que,
                    hacer: Box::new(move |s| s.finish(pending)),
                });
            }
            // Los aceptados que nunca se vieron en el hilo: alguien los borró, o el hilo no se sigue.
            e.envios
                .retain(|x| !matches!(x.paso, Paso::Aceptado(t) if ahora > t + PARANDO));
        }
    }

    fn recibir(&mut self, v: Vuelta, ahora: f64) {
        self.version += 1;
        match v {
            Vuelta::Permiso(entorno, como) => {
                if let Some(e) = self.equipos.get_mut(&entorno) {
                    e.puede = como.ok();
                    e.preguntado = e.puede.is_some();
                }
            }
            Vuelta::Favorito {
                entorno,
                cual,
                como,
            } => {
                if let (Some(e), Err(por)) = (self.equipos.get_mut(&entorno), como) {
                    e.estrellas.remove(&cual);
                    self.selector.falla = Some(format!("Favorites not saved: {por}"));
                }
            }
            Vuelta::Vedados {
                entorno,
                agente,
                carpeta,
                modos,
            } => {
                if let Some(e) = self.equipos.get_mut(&entorno) {
                    e.vedados.insert((agente, carpeta), modos);
                }
            }
            Vuelta::Mensaje { key, id, como } => {
                let Some(e) = self.hilos.get_mut(&key) else {
                    return;
                };
                let i = e.envios.iter().position(|x| x.id == id);
                match (como, i) {
                    (Ok(_), i) if e.nuevo.is_some() => {
                        if let Some(i) = i {
                            e.envios[i].paso = Paso::Aceptado(ahora);
                            Self::se_mandaron(&mut e.envios[i]);
                        }
                        self.ya_existe(&key);
                    }
                    (Ok(_), Some(i)) => {
                        e.envios[i].paso = Paso::Aceptado(ahora);
                        Self::se_mandaron(&mut e.envios[i]);
                    }
                    (Err(Failure::Uncertain(p)), Some(i)) => {
                        e.envios[i].id = p.id().to_owned();
                        e.envios[i].paso = Paso::Duda(ahora + INSISTIR);
                        e.envios[i].pending = Some(p);
                    }
                    (Err(por), Some(i)) => {
                        let envio = e.envios.remove(i);
                        match &mut e.edicion {
                            // El compositor está ocupado con uno de la cola: va al que se apartó.
                            Some(ed) => {
                                ed.apartado = juntar(&envio.texto, &ed.apartado);
                                let texto = String::new();
                                e.devolver_envio(Envio { texto, ..envio });
                            }
                            None => e.devolver_envio(envio),
                        }
                        e.error = Some(por.to_string());
                        self.guardar();
                    }
                    // Ya se lo vio en el hilo.
                    (_, None) => {}
                }
            }
            Vuelta::Lugar {
                key,
                proyecto,
                como,
            } => {
                let e = self.hilos.get_mut(&key).and_then(|e| e.nuevo.as_mut());
                if let Some(n) = e.filter(|n| Arc::ptr_eq(&n.proyecto, &proyecto)) {
                    n.averiguado(como);
                }
            }
            Vuelta::Copiados(key, copias) => self.sumar(&key, copias),
            v @ (Vuelta::Subido { .. } | Vuelta::Avance(..) | Vuelta::Convertido { .. }) => {
                self.llego_adjunto(v, ahora);
            }
            v @ (Vuelta::Proyectos(..)
            | Vuelta::Carpeta { .. }
            | Vuelta::Sumado(..)
            | Vuelta::Ramas { .. }) => self.para_nuevo.push(v),
            v
            @ (Vuelta::Archivos { .. } | Vuelta::Skills { .. } | Vuelta::ClaveGuardada { .. }) => {
                self.para_nombrar.push(v)
            }
            Vuelta::Recuperados(key, adjuntos) => self.recuperados(&key, adjuntos),
            Vuelta::Volvio { key, como } => self.volvio(&key, como, ahora),
            Vuelta::Hijos { padre, como } => self.hijos.push((padre, como)),
            Vuelta::Accion {
                key,
                que: Que::Pedido(id),
                como,
            } => match como {
                // Puede ser de un subagente que nunca se abrió.
                Err(Failure::Uncertain(p)) => {
                    let e = self.hilos.entry(key).or_default();
                    e.dudosas.push((Que::Pedido(id), p));
                }
                como => self.pedidos.push(((key, id), como.map(drop))),
            },
            Vuelta::Accion { key, que, como } => {
                if let (Que::Bifurcar(nuevo), Ok(_)) = (&que, &como) {
                    self.bifurcados.push((key.clone(), nuevo.clone()));
                }
                let Some(e) = self.hilos.get_mut(&key) else {
                    return;
                };
                if let Err(Failure::Uncertain(p)) = como {
                    e.dudosas.push((que, p));
                    return;
                }
                let fallo = como.err().map(|f| f.to_string());
                e.termino(&que, fallo);
                self.guardar();
            }
        }
    }
}

impl Compositor {
    /// El hilo de un borrador ya está en el servidor: deja de ser un borrador.
    pub fn ya_existe(&mut self, key: &ThreadKey) {
        let Some(e) = self.hilos.get_mut(key) else {
            return;
        };
        if e.nuevo.take().is_some() {
            // Lo elegido ya va en el hilo.
            e.sin_elegir();
            self.lanzados.push(key.clone());
            self.version += 1;
            self.guardar();
        }
    }
}

pub fn juntar(antes: &str, despues: &str) -> String {
    match (antes.trim().is_empty(), despues.trim().is_empty()) {
        (_, true) => antes.to_owned(),
        (true, _) => despues.to_owned(),
        _ => format!("{antes}\n\n{despues}"),
    }
}

impl Estado {
    /// Lo que se pidió terminó, bien o mal.
    fn termino(&mut self, que: &Que, fallo: Option<String>) {
        let bien = fallo.is_none();
        match que {
            Que::Parar if !bien => self.parando = None,
            Que::Seguir if !bien => self.siguiendo = false,
            Que::Permisos(m) if !bien && self.permisos == Some(*m) => self.permisos = None,
            Que::Plan(m) if !bien && self.plan == Some(*m) => self.plan = None,
            Que::Bifurcar(_) => self.bifurcando = false,
            Que::Cola(run) => _ = self.ocupados.remove(run),
            Que::Edicion(run) => {
                if let Some(ed) = self.edicion.take_if(|ed| ed.run == *run) {
                    if bien {
                        fichas::poner(&mut self.texto, &ed.apartado);
                    } else {
                        self.edicion = Some(Edicion {
                            guardando: false,
                            ..ed
                        });
                    }
                }
            }
            // Un modelo que no se pudo guardar igual va con el próximo mensaje.
            _ => {}
        }
        if bien {
            return;
        }
        self.error = fallo.map(|f| match que {
            Que::Modelo(_) => {
                format!("Could not save the model yet. It goes with your next message. {f}")
            }
            Que::Bifurcar(_) => format!("Failed to fork this response. {f}"),
            _ => f,
        });
    }
}

/// Lo que hace el usuario.
impl App {
    pub fn clave_activa(&self) -> Option<ThreadKey> {
        self.activo.clone()
    }

    /// El borrador del hilo que se ve.
    pub fn escrito(&self) -> &Estado {
        self.comp.estado(self.activo.as_ref())
    }

    pub fn escrito_mut(&mut self) -> &mut Estado {
        self.comp.estado_mut(self.activo.as_ref())
    }

    /// El hilo activo, si se le puede pedir algo. Si no, deja dicho por qué.
    pub fn se_puede(&mut self) -> Option<ThreadKey> {
        let key = self.clave_activa()?;
        match self.comp.traba(&key) {
            // Un agente apagado no impide elegir otro, ni ordenar la cola.
            None | Some(Traba::Agente(_)) => Some(key),
            Some(por) => {
                self.escrito_mut().error = Some(por.dice().to_owned());
                None
            }
        }
    }

    pub fn escribio(&mut self) {
        self.escrito_mut().error = None;
        self.ped.tecleo(self.reloj);
        self.comp.guardar();
    }

    /// El botón redondo, la tecla de enviar, y ⌘ con cualquiera de los dos (`alterno`).
    /// Con lo elegido y lo escrito, Enter solo baja de renglón.
    pub fn enter_baja(&self) -> bool {
        let envio = self.ajustes.pref.send_shortcut;
        envio.pide_cmd(&self.escrito().texto.text)
    }

    pub fn accion_principal(&mut self, alterno: bool, tecla: bool, tx: &mut Tx) {
        let Some(key) = self.clave_activa() else {
            return;
        };
        let boton = self.comp.boton(&key, self.reloj, alterno);
        // Mandar mientras se dicta manda también lo que se está diciendo.
        if (tecla || boton != Boton::Parar) && self.mandar_dictado(alterno) {
            return;
        }
        match boton {
            Boton::Enviar | Boton::ALaCola | Boton::Redirigir => self.enviar(alterno, tx),
            Boton::GuardarEdicion => self.guardar_edicion(),
            Boton::Seguir => self.seguir(),
            // Intro sin nada escrito no para al agente.
            Boton::Parar if !tecla => self.parar(),
            _ => {}
        }
    }

    fn enviar(&mut self, alterno: bool, tx: &mut Tx) {
        let Some(key) = self.clave_activa() else {
            return;
        };
        let e = self.escrito();
        let texto = con_sus_fotos(&fichas::entero(&e.texto), &e.adjuntos);
        let texto = texto.trim().to_owned();
        if !e.para_mandar() {
            return;
        }
        let traba = self.comp.traba(&key);
        if let Some(por) = traba.filter(|t| *t != Traba::Volviendo) {
            self.escrito_mut().error = Some(format!("{}. Your message is saved.", por.dice()));
            return;
        }
        if self.escrito().nuevo.is_some() {
            self.lanzar(&key, texto, tx);
            return;
        }
        if self.comando_propio(&key, &texto, tx) {
            return;
        }
        // Con una aprobación que admite un motivo, el mensaje es el motivo para rechazarla.
        let rechaza = self
            .aprobacion_abierta()
            .filter(|a| a.takes_feedback && a.answerable && self.escrito().adjuntos.is_empty())
            .map(|a| (key.clone(), a.id.clone()));
        if let Some(clave) = rechaza {
            let e = self.escrito_mut();
            e.error = None;
            e.texto.clear();
            self.decidir(&clave, Decision::Decline, Some(texto));
            self.comp.guardar();
            return;
        }
        let mensaje = Message {
            selection: self.escrito().modelo.clone(),
            delivery: self.comp.datos.turno.delivery(self.comp.seguir, alterno),
            environment: key.environment.to_string(),
            fresh: self.escrito().de_cero,
            ..Message::new(texto.clone())
        }
        .replying(self.escrito().responde.clone());
        if let Some(por) = mensaje.problem().filter(|_| !texto.is_empty()) {
            self.escrito_mut().error = Some(por);
            return;
        }
        self.sale(
            mensaje.id.clone(),
            texto,
            Salida::Mensaje(Box::new(mensaje)),
        );
        self.comp.version += 1;
        // Como T3: al mandar se vuelve al final.
        self.vista.ends.set_at_end(&key.thread, true);
        tx.scroll_to_y(format!("scroll-{}", key.thread), f32::MAX);
        tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(ANUNCIAR + 0.02));
        tx.request_poll();
    }

    /// El primer mensaje de un hilo nuevo: recién ahora se crea, con todo lo elegido.
    fn lanzar(&mut self, key: &ThreadKey, texto: String, tx: &mut Tx) {
        let d = &self.comp.datos;
        let (Some(config), Some(seleccion), Some(permisos)) = (
            self.comp.config(&key.environment),
            d.eleccion.clone(),
            d.permisos,
        ) else {
            let por = match self.comp.config(&key.environment) {
                Some(_) => "No agent is available on this server.",
                None => "Still loading this server's settings. Try again in a moment.",
            };
            self.escrito_mut().error = Some(por.into());
            return;
        };
        let modo = match d.plan {
            true => InteractionMode::Plan,
            false => InteractionMode::Default,
        };
        let mensaje = Message {
            environment: key.environment.to_string(),
            ..Message::new(texto.clone())
        };
        if let Some(por) = mensaje.problem().filter(|_| !texto.is_empty()) {
            self.escrito_mut().error = Some(por);
            return;
        }
        let e = self.escrito_mut();
        let Some(n) = &e.nuevo else { return };
        let nuevo = NewThread {
            id: key.thread.to_string(),
            project: n.id().to_owned(),
            selection: seleccion.clone(),
            runtime_mode: permisos,
            interaction_mode: modo,
            workspace: n.carpeta.clone().unwrap_or(Workspace::Project),
        };
        let averiguar = n.carpeta.is_none().then(|| (config, n.proyecto.clone()));
        let id = mensaje.id.clone();
        let salida = Salida::Hilo(Box::new(Lanzar {
            key: key.clone(),
            id: id.clone(),
            nuevo,
            averiguar,
            mensaje,
        }));
        self.sale(id, texto, salida);
        self.comp.version += 1;
        let recordar = self.comp.sin_lugar(&key.environment, seleccion);
        self.recordar_modelo(&recordar);
        tx.request_poll();
    }

    pub fn parar(&mut self) {
        let Some(key) = self.se_puede() else { return };
        let Some(run) = self.comp.datos.turno.active.clone() else {
            return;
        };
        self.escrito_mut().parando = Some(self.reloj);
        let hilo = key.thread.clone();
        self.comp
            .pedir(&key, Que::Parar, move |s| s.interrupt(&hilo, &run));
    }

    /// Continúa un turno cortado, o suelta la cola que quedó detenida al parar.
    pub fn seguir(&mut self) {
        if self.reloj < self.comp.termino + GUARDIA || self.escrito().siguiendo {
            return;
        }
        let Some(key) = self.se_puede() else { return };
        self.escrito_mut().siguiendo = true;
        let (hilo, turno) = (key.thread.clone(), self.comp.datos.turno.resumable.clone());
        self.comp.pedir(&key, Que::Seguir, move |s| match turno {
            Some(run) => s.continue_run(&hilo, &run),
            None => s.resume_queue(&hilo),
        });
    }

    // ---- modelo, permisos y plan ----

    pub fn elegir_modelo(&mut self, agente: &str, modelo: &str) {
        let ahora = self.comp.datos.eleccion.clone();
        self.aplicar_modelo(Selection::pick(ahora.as_ref(), agente, modelo));
    }

    /// Pone o saca un modelo de los favoritos del servidor.
    pub fn alternar_favorito(&mut self, agente: &str, modelo: &str) {
        let Some(key) = self.clave_activa() else {
            return;
        };
        let quiere = !self.comp.datos.es_favorito(agente, modelo);
        self.comp.selector.falla = self.comp.traba(&key).and_then(|por| match por {
            Traba::Agente(_) => None,
            por => Some(por.dice().to_owned()),
        });
        let Some(e) = self.comp.equipos.get_mut(&key.environment) else {
            return;
        };
        let Some(config) = e.config().filter(|_| self.comp.selector.falla.is_none()) else {
            return;
        };
        let cual = (agente.to_owned(), modelo.to_owned());
        e.estrellas.insert(cual.clone(), quiere);
        e.obrero.encolar(Tarea::Favorito {
            entorno: key.environment.clone(),
            cual,
            cambios: config.favorite_changes(agente, modelo, quiere),
        });
        self.comp.version += 1;
    }

    pub fn elegir_opcion(&mut self, id: &str, valor: OptionValue) {
        if let Some(s) = self.comp.datos.eleccion.clone() {
            self.aplicar_modelo(s.with(id, valor));
        }
    }

    /// Dentro del mismo proveedor se guarda en el hilo enseguida. Otro proveedor cambia la sesión, que
    /// puede tener algo pendiente: espera al próximo mensaje (`useApplyThreadModelPick.ts`).
    fn aplicar_modelo(&mut self, s: Selection) {
        let Some(key) = self.clave_activa() else {
            return;
        };
        let del_hilo = self
            .abierto()
            .and_then(|a| Selection::read(&a.proyeccion.as_ref()?.thread["modelSelection"]));
        let mismo = del_hilo.is_some_and(|h| h.instance == s.instance);
        let e = self.escrito_mut();
        e.modelo = Some(s.clone());
        e.error = None;
        self.comp.version += 1;
        self.comp.guardar();
        if mismo && self.comp.traba(&key).is_none() {
            let hilo = key.thread.clone();
            self.comp.pedir(&key, Que::Modelo(s.clone()), move |sv| {
                sv.set_model(&hilo, &s)
            });
        }
    }

    pub fn elegir_permisos(&mut self, m: RuntimeMode) {
        self.comp.menu = None;
        let Some(key) = self.se_puede() else { return };
        self.escrito_mut().permisos = Some(m);
        self.comp.version += 1;
        if self.escrito().nuevo.is_some() {
            return self.comp.guardar();
        }
        let hilo = key.thread.clone();
        self.comp.pedir(&key, Que::Permisos(m), move |s| {
            s.set_runtime_mode(&hilo, m)
        });
    }

    pub fn alternar_plan(&mut self) {
        let Some(key) = self.se_puede() else { return };
        let m = match self.comp.datos.plan {
            true => InteractionMode::Default,
            false => InteractionMode::Plan,
        };
        self.escrito_mut().plan = Some(m);
        self.comp.version += 1;
        if self.escrito().nuevo.is_some() {
            return self.comp.guardar();
        }
        let hilo = key.thread.clone();
        self.comp.pedir(&key, Que::Plan(m), move |s| {
            s.set_interaction_mode(&hilo, m)
        });
    }

    pub fn abrir_menu(&mut self, m: Menu, tx: &mut Tx) {
        if self.comp.menu == Some(m) {
            self.comp.menu = None;
            return;
        }
        if matches!(m, Menu::Modelo) {
            let d = &self.comp.datos;
            // Con favoritos se empieza por ellos, salvo que el agente en uso no ande.
            let anda = d.proveedor.as_ref().is_none_or(|p| p.is_healthy());
            let con = |(p, m): &(Arc<Provider>, Vec<Model>)| {
                m.iter().any(|m| d.es_favorito(&p.instance, &m.slug))
            };
            let agente = match anda && d.proveedores.iter().any(con) {
                true => FAVORITOS.to_owned(),
                false => {
                    // Un hilo viejo puede usar uno que ya no se ofrece: se empieza por el primero.
                    let usa = d.eleccion.as_ref().map(|s| &s.instance);
                    let mut todos = d.proveedores.iter().map(|(p, _)| &p.instance);
                    let suyo = todos.clone().find(|i| Some(*i) == usa);
                    suyo.or(todos.next()).cloned().unwrap_or_default()
                }
            };
            self.comp.selector = Selector {
                agente,
                ..Selector::default()
            };
            self.a_buscar(BUSCAR_MODELO, tx);
        }
        self.comp.menu = Some(m);
        self.comp.mirando = None;
        self.pedir_vedados();
    }

    /// La configuración del agente en esa carpeta puede vedar permisos. Se pregunta al abrir el menú.
    fn pedir_vedados(&self) {
        let (Some(a), Some(p)) = (self.abierto(), &self.comp.datos.proveedor) else {
            return;
        };
        let Some(e) = self.comp.equipos.get(&a.key.environment) else {
            return;
        };
        let clave = (p.instance.clone(), a.carpeta.clone());
        if a.carpeta.is_empty() || e.vedados.contains_key(&clave) || !e.en_linea() {
            return;
        }
        e.obrero.ya(Tarea::Vedados {
            entorno: a.key.environment.clone(),
            agente: clave.0,
            carpeta: clave.1,
        });
    }

    pub fn cerrar_menu(&mut self, tx: &mut Tx) {
        self.ped.menu = None;
        if self.comp.menu.take().is_some() {
            self.enfocar(tx);
        }
    }

    // ---- la cola ----

    fn en_cola(&self, run: &str) -> Option<(usize, &Queued)> {
        let mut todos = self.comp.datos.turno.queue.iter().enumerate();
        todos.find(|(_, q)| q.run == run)
    }

    fn pedir_a_la_cola(
        &mut self,
        run: &str,
        hacer: impl FnOnce(&Server, &str) -> Result<Receipt, Failure> + Send + 'static,
    ) {
        let Some(key) = self.se_puede() else { return };
        if !self.escrito_mut().ocupados.insert(run.to_owned()) {
            return;
        }
        let hilo = key.thread.clone();
        self.comp
            .pedir(&key, Que::Cola(run.to_owned()), move |s| hacer(s, &hilo));
    }

    pub fn mover_en_cola(&mut self, run: &str, arriba: bool) {
        let t = &self.comp.datos.turno;
        let Some((i, _)) = self.en_cola(run) else {
            return;
        };
        let Some(antes) = (if arriba { t.move_up(i) } else { t.move_down(i) }) else {
            return;
        };
        let (run, antes) = (run.to_owned(), antes.map(str::to_owned));
        self.pedir_a_la_cola(&run.clone(), move |s, hilo| {
            s.move_queued(hilo, &run, antes.as_deref())
        });
    }

    pub fn enviar_ya(&mut self, run: &str) {
        let Some(como) = self.en_cola(run).and_then(|(_, q)| q.send_now) else {
            return;
        };
        let (run, activo) = (run.to_owned(), self.comp.datos.turno.active.clone());
        self.pedir_a_la_cola(&run.clone(), move |s, hilo| match (como, activo) {
            (SendNow::Steer | SendNow::SkipCompaction, Some(activo)) => {
                s.promote_queued(hilo, &run, &activo)
            }
            _ => s.start_queued(hilo, &run),
        });
    }

    pub fn sacar_de_cola(&mut self, run: &str) {
        let quien = run.to_owned();
        self.pedir_a_la_cola(run, move |s, hilo| s.cancel_queued(hilo, &quien));
    }

    pub fn editar_en_cola(&mut self, run: &str, tx: &mut Tx) {
        let Some((_, q)) = self.en_cola(run).filter(|(_, q)| !q.from_guest) else {
            return;
        };
        let texto = q.text.clone();
        self.dejar_edicion();
        let e = self.escrito_mut();
        let apartado = fichas::entero(&e.texto);
        fichas::poner(&mut e.texto, &texto);
        e.edicion = Some(Edicion {
            run: run.to_owned(),
            apartado,
            guardando: false,
        });
        self.comp.guardar();
        tx.focus(ESCRIBIR, false);
    }

    /// Descarta el cambio y vuelve a lo que se estaba escribiendo.
    pub fn dejar_edicion(&mut self) {
        let e = self.escrito_mut();
        if let Some(ed) = e.edicion.take() {
            fichas::poner(&mut e.texto, &ed.apartado);
            self.comp.guardar();
        }
    }

    fn guardar_edicion(&mut self) {
        let Some(key) = self.se_puede() else { return };
        let e = self.escrito_mut();
        let texto = fichas::entero(&e.texto).trim().to_owned();
        let Some(ed) = e.edicion.as_mut() else { return };
        if texto.is_empty() {
            e.error = Some("A queued message cannot be empty. Remove it instead.".into());
            return;
        }
        ed.guardando = true;
        let (run, hilo) = (ed.run.clone(), key.thread.clone());
        let records = self.en_cola(&run).map(|(_, q)| q.records.clone());
        let cambio = Edit {
            text: texto,
            environment: key.environment.to_string(),
            records: records.unwrap_or_default(),
            ..Edit::default()
        };
        self.comp.pedir(&key, Que::Edicion(run.clone()), move |s| {
            s.edit_queued(&hilo, &run, &cambio)
        });
    }

    // ---- teclado ----

    /// Teclas dentro del campo de escribir, antes que el editor.
    pub fn tecla_al_escribir(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if let Some(tomada) = self.tecla_de_menciones(ev, tx) {
            return tomada;
        }
        // El campo se queda con Escape: no llega a los atajos de la ventana.
        if ev.key == Key::Escape && self.atajo_de_busqueda(ev, tx) {
            return true;
        }
        // Con ⌘↵ para mandar, ⇧⌘↵ manda lo escrito de la otra forma; sin nada escrito, el de la cola.
        let lo_otro = ev.key == Key::Enter
            && ev.mods.cmd
            && ev.mods.shift
            && !ev.mods.ctrl
            && self.enter_baja()
            && (self.escrito().para_mandar() || self.escrito().edicion.is_some());
        if !lo_otro && self.atajo_de_turno(ev, tx) {
            return true;
        }
        match ev.key {
            Key::Enter if ev.mods.cmd => {
                if !tx.key_repeat() {
                    // Si Enter solo no manda, ⌘↵ es mandar y ⇧⌘↵ lo otro.
                    self.accion_principal(!self.enter_baja() || ev.mods.shift, true, tx);
                }
                true
            }
            Key::Up
                if ev.mods.alt
                    && self.escrito().edicion.is_none()
                    && self.escrito().texto.focus == 0 =>
            {
                let ultimo = self.comp.datos.turno.queue.last();
                let Some(run) = ultimo.filter(|q| !q.from_guest).map(|q| q.run.clone()) else {
                    return false;
                };
                self.comp.cola_entera = true;
                self.editar_en_cola(&run, tx);
                true
            }
            Key::Escape if self.escrito().edicion.is_some() => {
                self.dejar_edicion();
                true
            }
            Key::Escape if self.comp.menu.is_none() => self.atras_desde_un_campo(tx),
            _ => false,
        }
    }

    /// Sirven con el foco en el compositor o fuera de cualquier campo. T3:
    /// `thread.steerQueuedMessage` y `thread.stop`.
    fn atajo_de_turno(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if ev.key == Key::Escape && self.comp.menu.is_none() && self.dejar_dictado() {
            return true;
        }
        match ev.key {
            Key::Enter if ev.mods.ctrl || ev.mods.cmd && ev.mods.shift => {
                let Some(q) = self.comp.datos.turno.queue.first() else {
                    return false;
                };
                // Aunque el primero no se pueda mandar, la tecla no hace otra cosa.
                let run = q.run.clone();
                if !tx.key_repeat() {
                    self.enviar_ya(&run);
                }
                true
            }
            Key::Escape if self.comp.menu.is_none() && self.escape_frena() => {
                let Some(key) = self.clave_activa() else {
                    return false;
                };
                let para = self.comp.boton(&key, self.reloj, false) == Boton::Parar;
                if para {
                    self.parar();
                }
                para
            }
            _ => false,
        }
    }

    /// Atajos de toda la ventana. T3: `modelPicker.toggle`, `composer.runtimeMode`.
    pub fn atajo_de_compositor(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(key) = self.clave_activa() else {
            return false;
        };
        if self.sin_destino() || self.comp.traba(&key) == Some(Traba::SoloLectura) {
            return false;
        }
        if let Some(tomada) = self.atajo_de_pregunta(ev, tx) {
            return tomada;
        }
        if self.atajo_de_turno(ev, tx) {
            return true;
        }
        match &ev.key {
            Key::Command('m') if ev.mods.shift => self.abrir_menu(Menu::Modelo, tx),
            Key::Command('d') if ev.mods.shift && dictado::SE_PUEDE => {
                if !tx.key_repeat() {
                    self.dictar(tx);
                }
            }
            Key::Command('a') if ev.mods.shift => {
                self.abrir_menu(Menu::Permisos("elegir-modelo"), tx)
            }
            // Pegar sin tener el cursor en el cuadro: va al mensaje, como en T3.
            Key::Command('v')
                if !ev.mods.shift
                    && !ev.mods.alt
                    && self.comp.menu.is_none()
                    && self.citar.comentario.is_none()
                    && !self.espera_un_secreto() =>
            {
                tx.read_clipboard(|s: &mut App, que, tx| s.pegar_suelto(que, tx));
            }
            // Escribir sin haber elegido dónde: va al compositor, como en T3.
            Key::Text(que)
                if !ev.mods.cmd
                    && !ev.mods.ctrl
                    && !que.trim().is_empty()
                    && self.comp.menu.is_none()
                    && self.citar.comentario.is_none()
                    && !self.espera_un_secreto() =>
            {
                let e = self.escrito_mut();
                let fin = e.texto.text.len();
                e.texto.set_caret(fin);
                e.texto.insert(que);
                self.escribio();
                self.poner_menciones(true, tx);
                tx.focus(ESCRIBIR, false);
            }
            _ => return false,
        }
        true
    }

    /// Un hilo que ya no está: no hay a quién escribirle.
    pub fn sin_destino(&self) -> bool {
        self.abierto()
            .is_none_or(|a| matches!(a.fase, Phase::Missing | Phase::Deleted))
    }
}

/// Lo que le toca al compositor en cada vuelta.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let activo = s.activo.clone();
    let abierto = s.hilos.iter().find(|a| Some(&a.key) == activo.as_ref());
    let cambio = s.comp.poner_al_dia(abierto, s.reloj);
    s.comp.subir_pendientes();
    // Volver cuando haya que insistir, mostrar un envío lento o soltar "parando".
    let vence = |e: &Estado| {
        let envios = e.envios.iter().map(|x| match x.paso {
            Paso::Duda(t) => t,
            Paso::Enviando => x.desde + ANUNCIAR,
            Paso::Aceptado(t) => t + PARANDO,
        });
        envios
            .chain(e.parando.map(|t| t + PARANDO))
            .filter(|t| *t > s.reloj)
            .min_by(f64::total_cmp)
    };
    let proximo = s
        .comp
        .hilos
        .values()
        .filter_map(vence)
        .min_by(f64::total_cmp);
    // Lo que vencía cambia lo que se ve, aunque no haya llegado nada.
    let vencio = std::mem::replace(&mut s.comp.vence, proximo).is_some_and(|t| t <= s.reloj);
    if let Some(t) = proximo {
        tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(t - s.reloj + 0.02));
    }
    cambio | vencio
}

#[cfg(test)]
impl Compositor {
    /// Un servidor sin red que anota lo que se le pide.
    pub fn de_prueba(&mut self, entorno: &str, config: Option<Config>) {
        self.equipos.insert(
            entorno.into(),
            Equipo {
                enlace: None,
                obrero: Obrero::Anota(Default::default()),
                fuente: config.map_or(Fuente::Nada, |c| Fuente::Fija(Arc::new(c))),
                puede: None,
                preguntado: true,
                vedados: HashMap::new(),
                estrellas: HashMap::new(),
            },
        );
    }

    pub fn permitir(&mut self, entorno: &str, puede: bool) {
        self.version += 1;
        if let Some(e) = self.equipos.get_mut(entorno) {
            e.puede = Some(puede);
        }
    }

    pub fn anotado(&self, entorno: &str) -> Vec<Tarea> {
        match &self.equipos[entorno].obrero {
            Obrero::Anota(todo) => todo.take(),
            Obrero::Puesto { .. } => Vec::new(),
        }
    }

    pub fn contestar(&mut self, v: Vuelta, ahora: f64) {
        self.recibir(v, ahora);
    }
}
