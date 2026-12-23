//! Devices, la pantalla única de equipos: qué se sabe de cada uno, y sumar o sacar uno sin reiniciar.
//!
//! La lista la arma [`t3_actions::devices`]. Acá se junta con los servidores que usa la app, y todo
//! lo que espera a la red corre en un hilo aparte y vuelve por un buzón.
//!
//! Los códigos viven solo en la memoria del diálogo, y ningún error los repite.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{Key, KeyEvent, Pixels, SecretInput, TextEdit, Tx, WakeKey, Waker};
use serde_json::{Value, json};
use t3_actions::devices::{
    self as remotos, Access, AccessFeed, AccessList, DeviceKind, DeviceStatus, Invite, Known,
    PeerLink, Session,
};
use t3_actions::{Failure, Server};
use t3_state::Link;
use t3_state::shells::{Server as DeLista, Shells};
use t3_state::sidebar::{Connection, Sidebar};
use t4_eco::Computer;

use crate::almacen::{self, Servidor};
use crate::app::App;
use crate::devices_juntos::{Aparato, Dichos};

const PACIENCIA: Duration = Duration::from_secs(15);
const DIA: i64 = 24 * 60 * 60 * 1000;
/// Desde cuándo se avisa que un permiso está por vencer. Duran 30 días sin uso.
const POR_VENCER: i64 = 7 * DIA;
/// Cuánto dura un código copiado en el portapapeles.
const COPIADO: Duration = Duration::from_secs(5 * 60);
const VENCE: WakeKey = WakeKey::new(0x7434_0011);
/// Cada cuánto se prueba de nuevo con una PC vinculada que no contestó: puede estar apagada.
pub const DE_NUEVO: i64 = 5 * 60 * 1000;
const TRAER: WakeKey = WakeKey::new(0x7434_0024);

pub const INVITACION: &str = "devices-invitacion";
pub const DIRECCION: &str = "devices-direccion";

/// Una fila de la lista.
#[derive(Clone, Debug, PartialEq)]
pub struct Equipo {
    pub id: Arc<str>,
    pub nombre: String,
    pub clase: DeviceKind,
    pub estado: Estado,
    /// Por dónde se usan, cada una con su permiso.
    pub conexiones: Vec<Conexion>,
    pub visto: Option<i64>,
    /// Vence pronto.
    pub vence: Option<i64>,
    /// La app se conecta a él: sus hilos están en la barra.
    pub de_la_app: bool,
    /// Es la app de T3 de esta misma computadora.
    pub app_local: bool,
    /// Esta PC tiene acceso completo a ella: sus hilos se ven siempre.
    pub enlazada: bool,
    /// Dónde se la conoce.
    pub direcciones: Vec<String>,
    /// Está vinculada por Eco.
    pub eco: Option<Computer>,
}

/// Una de las formas de usar un equipo, o de que él use a este.
#[derive(Clone, Debug, PartialEq)]
pub struct Conexion {
    pub via: &'static str,
    pub estado: Estado,
    pub nivel: Option<&'static str>,
    /// Quién usa a quién.
    pub sentido: &'static str,
}

/// Qué programa es, según cómo se presenta.
pub fn via(nombre: &str) -> &'static str {
    let empieza = |con: &str| {
        let resto = nombre.strip_prefix(con);
        resto.is_some_and(|r| !r.starts_with(char::is_alphanumeric))
    };
    match () {
        () if empieza("T3 Code") => "T3 Code",
        () if empieza("T4") => "T4",
        () => "App",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estado {
    Conectado,
    Conectando,
    ConProblemas,
    SinConexion,
    Vencido,
    /// Se la conoce, pero desde acá no se va: no se sabe si está prendida.
    Vinculado,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modo {
    Pegar,
    Crear,
}

/// Para quién es el código: una app que maneja la PC, o los agentes de otra PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Para {
    App,
    Agentes,
    /// Otra PC, con Eco. Solo al crear un código: al pegarlo se reconoce.
    Eco,
}

/// Vincular otra PC con Eco.
pub enum PorEco {
    /// El código que se creó acá.
    Codigo(Invitacion),
    /// Se usó el código de otra: falta que acepten allá. Los números, para comparar.
    Esperando(Option<String>, Arc<()>),
}

/// Un código de Eco sin usar. Soltarlo lo cancela.
pub struct Invitacion {
    pub codigo: String,
    pub vence: i64,
    eco: Option<t4_eco::Eco>,
}

impl Drop for Invitacion {
    fn drop(&mut self) {
        if let Some(eco) = self.eco.take() {
            let codigo = std::mem::take(&mut self.codigo);
            std::thread::spawn(move || eco.cancel_invite(&codigo));
        }
    }
}

pub struct Creado {
    pub invitacion: Invite,
    /// Desde dónde se llega a esta PC. Vacío: solo desde ella misma.
    pub direcciones: Vec<String>,
    pub elegida: usize,
    /// Los que ya tenían acceso: uno nuevo es el que usó el código. Nada: todavía no se sabe.
    antes: Option<HashSet<String>>,
    /// El QR de cada dirección.
    qr: OnceCell<Vec<Option<Pixels>>>,
}

impl Creado {
    pub fn qr(&self) -> Option<&Pixels> {
        let hacer = |base: &String| crate::devices_ver::dibujar_qr(&self.invitacion.url(base));
        let todos = self
            .qr
            .get_or_init(|| self.direcciones.iter().map(hacer).collect());
        todos.get(self.elegida)?.as_ref()
    }

    /// El enlace completo, con el código adentro.
    fn enlace(&self) -> Option<String> {
        let base = self.direcciones.get(self.elegida)?;
        Some(self.invitacion.url(base))
    }

    /// Quién usó el código, según los que tienen acceso ahora.
    fn usado_por<'a>(&mut self, ahora: &'a [Session]) -> Option<&'a Session> {
        // La lista puede llegar después que el código: la primera es la de los que ya estaban.
        let ids = || ahora.iter().map(|s| s.id.clone()).collect();
        let antes = self.antes.get_or_insert_with(ids);
        ahora.iter().find(|s| !antes.contains(&s.id))
    }
}

pub struct Dialogo {
    turno: u64,
    pub modo: Modo,
    pub para: Para,
    pub nivel: Access,
    pub invitacion: SecretInput,
    pub direccion: TextEdit,
    pub ocupado: bool,
    pub falla: Option<String>,
    /// Cómo se llama lo que se sumó.
    pub hecho: Option<String>,
    pub codigo: Option<Creado>,
    pub eco: Option<PorEco>,
    pub a_la_vista: bool,
    pub copiado: bool,
}

impl Dialogo {
    fn nuevo(turno: u64) -> Self {
        Self {
            turno,
            modo: Modo::Pegar,
            para: Para::App,
            nivel: Access::Auto,
            invitacion: SecretInput::empty().single_line(),
            direccion: TextEdit::new(""),
            ocupado: false,
            falla: None,
            hecho: None,
            codigo: None,
            eco: None,
            a_la_vista: false,
            copiado: false,
        }
    }

    /// A dónde va lo que se pegó, si es un enlace entero. Se muestra: el campo está tapado.
    pub fn destino(&self) -> Option<String> {
        self.invitacion
            .expose_secret(remotos::read_invitation)
            .map(|i| i.url)
    }

    /// Lo que se pegó es un código de Eco.
    pub fn es_de_eco(&self) -> bool {
        self.invitacion.expose_secret(t4_eco::is_code)
    }

    /// Se pegó un código suelto de T3: falta la dirección.
    pub fn pide_direccion(&self) -> bool {
        !self.invitacion.is_empty() && self.destino().is_none() && !self.es_de_eco()
    }

    fn leida(&self) -> Result<(String, String), &'static str> {
        self.invitacion.expose_secret(|texto| {
            if let Some(i) = remotos::read_invitation(texto) {
                return Ok((i.url, i.code));
            }
            let codigo = texto.trim();
            if codigo.is_empty() {
                return Err("Paste an invitation or a code.");
            }
            if codigo.contains(['/', ' ']) {
                return Err("That does not look like an invitation or a code.");
            }
            if self.direccion.text.trim().is_empty() {
                return Err("Enter the address of the other computer.");
            }
            let url =
                remotos::base_url(&self.direccion.text).ok_or("That address is not valid.")?;
            Ok((url, codigo.to_owned()))
        })
    }

    pub fn vencio(&self, ahora: i64) -> bool {
        let c = self.codigo.as_ref();
        c.is_some_and(|c| c.invitacion.expires_at <= ahora)
    }
}

/// Lo que vuelve de un hilo de trabajo.
enum Vuelta {
    Enlaces(Arc<str>, Vec<PeerLink>),
    /// Una PC vinculada que todavía no estaba en la barra.
    Traida(Arc<str>, Result<Servidor, String>),
    /// Se miraron todas. `false`: no se pudo preguntar cuáles son.
    Traidas(bool),
    Sumado(u64, Result<Servidor, String>),
    /// El T3 de esta computadora, desde la primera pantalla.
    Primero(Result<Servidor, String>),
    Unido(u64, Result<PeerLink, String>),
    Codigo(u64, Result<Creado, String>),
    CodigoDeEco(u64, Result<Invitacion, String>),
    Numeros(u64, String),
    Vinculado(u64, Result<(), String>),
}

type Buzon = Arc<Mutex<Vec<Vuelta>>>;

#[derive(Default)]
pub struct Devices {
    pub abierta: bool,
    /// Lo que se sabe, sin juntar.
    pub equipos: Vec<Equipo>,
    /// Lo mismo, una fila por aparato.
    pub aparatos: Vec<Aparato>,
    pub dichos: Dichos,
    pub abierto: Option<Arc<str>>,
    /// Se está eligiendo de cuál es el mismo.
    pub igualando: Option<Arc<str>>,
    pub dialogo: Option<Dialogo>,
    /// El que se pidió sacar, hasta que se confirme.
    pub sacando: Option<Arc<str>>,
    pub falla: Option<String>,
    /// Se está entrando al T3 de esta computadora.
    pub entrando: bool,
    buzon: Buzon,
    /// Quién puede entrar a cada servidor, al día mientras la pantalla está abierta.
    accesos: HashMap<Arc<str>, AccessFeed>,
    enlaces: HashMap<Arc<str>, Vec<PeerLink>>,
    /// Por qué no se ven los hilos de una PC vinculada.
    pub sin_hilos: HashMap<Arc<str>, String>,
    pub trayendo: bool,
    /// Cuándo volver a mirar qué PC vinculadas faltan. `None`: ya están todas.
    pub traer_en: Option<i64>,
    turno: u64,
    /// Para dibujar una lista inventada.
    #[cfg(test)]
    pub inventados: Option<Vec<Equipo>>,
}

impl Devices {
    /// El diálogo que hizo un pedido, si sigue abierto.
    fn del_turno(&mut self, turno: u64) -> Option<&mut Dialogo> {
        self.dialogo.as_mut().filter(|d| d.turno == turno)
    }

    /// Se comprobó que son la misma PC, salvo que la persona haya dicho que no.
    pub fn son_la_misma(&mut self, de_eco: &str, id: &Arc<str>) {
        if !self.dichos.aparte.iter().any(|x| x == de_eco) {
            self.dichos.juntos.push((de_eco.to_owned(), id.to_string()));
            self.rearmar();
        }
    }

    /// Alguien usó el código de Eco que se estaba mostrando: el pedido ocupa su lugar.
    pub fn usaron_el_codigo(&mut self) {
        let eco = self.dialogo.as_mut().and_then(|d| d.eco.as_mut());
        if let Some(PorEco::Codigo(i)) = eco {
            // Cancelarlo ahora rechazaría a quien lo usó.
            i.eco = None;
            self.dialogo = None;
        }
    }
}

#[cfg(test)]
impl Devices {
    pub fn codigo_de_eco_inventado(&mut self, vence: i64) {
        self.dialogo.as_mut().unwrap().eco = Some(PorEco::Codigo(Invitacion {
            codigo: "LK7M-Q2XD".into(),
            vence,
            eco: None,
        }));
    }

    /// Para las capturas: un código que no abre nada.
    pub fn codigo_inventado(&mut self, vence: i64) {
        self.dialogo.as_mut().unwrap().codigo = Some(Creado {
            invitacion: Invite {
                id: "inventado".into(),
                code: "INVENTADO".into(),
                expires_at: vence,
            },
            direcciones: vec![
                "http://192.168.1.20:3773".into(),
                "https://studio.example.ts.net".into(),
            ],
            elegida: 0,
            antes: None,
            qr: OnceCell::new(),
        });
    }
}

pub fn nombre_nivel(a: Access) -> &'static str {
    match a {
        Access::ReadOnly => "Read only",
        Access::ApprovalRequired => "Supervised",
        Access::AutoAcceptEdits => "Auto-accept edits",
        Access::Auto => "Auto",
        Access::FullAccess => "Full access",
    }
}

/// Se sabe que puede trabajar, pero no con cuánta libertad.
const TRABAJA: &str = "Can run agents";

/// El nivel de una app, que no tiene uno de los de los agentes sino permisos.
fn nivel_de_app(s: &Session) -> &'static str {
    if s.can("settings:write") {
        nombre_nivel(Access::FullAccess)
    } else if s.can("orchestration:operate") {
        TRABAJA
    } else {
        nombre_nivel(Access::ReadOnly)
    }
}

/// Con acceso completo, T3 deja que las apps de una PC entren también a la otra.
fn da_sus_hilos(l: &PeerLink) -> bool {
    l.access == Some(Access::FullAccess) && l.status != "expired"
}

pub fn es_local(base: &str) -> bool {
    let sin = base.split_once("://").map_or(base, |(_, r)| r);
    let host = sin.split('/').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    let ip = host.parse::<std::net::IpAddr>();
    host == "localhost" || ip.is_ok_and(|ip| ip.is_loopback())
}

/// Por qué no se pudo entrar con un código. Nunca repite lo que contestó el servidor.
pub fn por_que_no_entro(e: &t3_wire::Error) -> &'static str {
    use t3_wire::Error as E;
    match e {
        E::Transport(m) if m.starts_with("could not save") => "Could not save it on this computer.",
        E::Transport(_) | E::Disconnected => "Could not reach that address.",
        E::Http {
            status: 400 | 401 | 403,
            ..
        } => {
            "That code did not work. Codes work once, for 5 minutes, and only for what they were \
             made for."
        }
        E::ProtocolMismatch => "That computer runs a different version of T3 Code.",
        _ => "T3 Code did not answer at that address.",
    }
}

/// Entra a una PC vinculada a la que atiende `server`, que le pide el código.
fn entrar_por_enlace(
    server: &Server,
    almacen: &almacen::Almacen,
    l: &PeerLink,
) -> Result<Servidor, String> {
    // Antes de pedirlo: que se llegue desde acá, y que sea ella.
    let es = |url: &&String| {
        t3_wire::auth::discover(url).is_ok_and(|e| e.environment_id == l.environment)
    };
    let url = l.urls.iter().find(es);
    let url = url.ok_or("This app could not reach that computer.")?;
    let (_, codigo) = server.code_for_app(&l.environment).map_err(|f| match f {
        Failure::NotAllowed(por) => por,
        _ => "That computer did not let this app in.".into(),
    })?;
    almacen::emparejar(almacen, url, &codigo).map_err(|e| por_que_no_entro(&e).into())
}

fn por_que_no_se_unio(f: &Failure) -> &'static str {
    match f {
        Failure::Offline => "This computer is not connected.",
        Failure::Cut | Failure::Uncertain(_) => {
            "The connection dropped. Check the list before trying again."
        }
        Failure::Refused(r) => match r.reason.as_str() {
            "unreachable" => "This computer could not reach that address.",
            "not_a_t3_environment" => "T3 Code did not answer at that address.",
            "incompatible" => "That computer runs a different version of T3 Code.",
            "self" => "That code is from this same computer.",
            "pairing_rejected" | "expired" => {
                "That code did not work. It has to be made for agents, with the same access, and \
                 it lasts 5 minutes."
            }
            _ => "That computer refused.",
        },
        _ => "Could not add it.",
    }
}

fn por_que_no_hay_codigo(f: &Failure) -> &'static str {
    match f {
        Failure::Offline => "This computer is not connected.",
        Failure::Refused(r) if r.status == Some(403) => "This app cannot create codes here.",
        _ => "Could not create a code.",
    }
}

/// Desde dónde se llega a un servidor: lo que él anuncia, y por dónde llega la app.
fn direcciones(link: &Link) -> Vec<String> {
    let mut todas = Vec::new();
    let base = link.session().base().to_owned();
    if !es_local(&base) {
        todas.push(base);
    }
    let config = link
        .client_within(PACIENCIA)
        .and_then(|c| c.call("server.getConfig", &json!({})).ok())
        .and_then(|c| t3_wire::json::parse::<Value>(c.get()).ok());
    let anunciadas = config
        .as_ref()
        .and_then(|c| c["directEndpoints"].as_array());
    for una in anunciadas.into_iter().flatten() {
        if let Some(url) = una["httpBaseUrl"].as_str().and_then(remotos::base_url)
            && !es_local(&url)
            && !todas.contains(&url)
        {
            todas.push(url);
        }
    }
    todas
}

/// Junta lo que dice `t3-actions` con lo que sabe la app. `aca` es el primero de `todos`.
fn armar(todos: &[Known], conexion: &HashMap<&str, &Connection>, ahora: i64) -> Vec<Equipo> {
    let Some((aca, otros)) = todos.split_first() else {
        return Vec::new();
    };
    let filas = remotos::devices(aca, otros).into_iter().map(|d| {
        let propio = todos.iter().find(|k| k.environment == d.id);
        // La sesión de esta app allá.
        let app = propio.and_then(|k| k.access.sessions.iter().find(|s| s.current));
        let es_app = matches!(
            d.kind,
            DeviceKind::App | DeviceKind::Phone | DeviceKind::Tablet
        );
        let estado = match (d.status, conexion.get(d.id.as_str())) {
            (DeviceStatus::Expired, _) => Estado::Vencido,
            (DeviceStatus::Failing, _) => Estado::ConProblemas,
            (DeviceStatus::Online, _) => Estado::Conectado,
            (_, Some(Connection::Connecting | Connection::Reconnecting | Connection::Cached)) => {
                Estado::Conectando
            }
            _ => Estado::SinConexion,
        };
        let mut conexiones = Vec::new();
        // La app puede llegar aunque el enlace entre las dos PCs no ande, y al revés.
        let de_la_app = match conexion.get(d.id.as_str()) {
            Some(Connection::Online) => Estado::Conectado,
            _ if estado == Estado::Vencido => Estado::SinConexion,
            _ => estado,
        };
        let mut sumar = |via, estado, nivel, sentido| {
            conexiones.push(Conexion {
                via,
                estado,
                nivel,
                sentido,
            });
        };
        if propio.is_some() {
            sumar("T4", de_la_app, app.map(nivel_de_app), "Used from this app");
        }
        if let Some(l) = &d.outgoing {
            let nivel = l.access.map(nombre_nivel);
            sumar("T3 Code", estado, nivel, "Agents here can use it");
        }
        if let Some(i) = &d.incoming {
            let nivel = match i.exact && !(es_app && i.access == Access::Auto) {
                true => nombre_nivel(i.access),
                false => TRABAJA,
            };
            let (via, sentido) = match d.kind {
                DeviceKind::Agent => ("Agent", "Can use this computer"),
                _ if es_app => (via(&d.name), "Can use this computer"),
                _ => ("T3 Code", "Its agents can use this computer"),
            };
            sumar(via, estado, Some(nivel), sentido);
        }
        let vence = [d.expires_at, app.map(|s| s.expires_at)];
        Equipo {
            nombre: match d.name.trim() {
                "" => "Unnamed device".into(),
                n => n.into(),
            },
            clase: d.kind,
            estado,
            conexiones,
            visto: d.last_seen,
            vence: (vence.into_iter().flatten().min())
                .filter(|v| *v > ahora && v - ahora < POR_VENCER),
            de_la_app: propio.is_some(),
            app_local: d.is_local_app,
            enlazada: d.outgoing.as_ref().is_some_and(da_sus_hilos),
            direcciones: d.addresses,
            eco: None,
            id: d.id.as_str().into(),
        }
    });
    filas.collect()
}

impl App {
    /// Se conecta a un servidor guardado.
    pub fn enlazar(&mut self, s: &Servidor) -> io::Result<()> {
        let link = Link::open(self.sesion_de(s))?;
        let id: Arc<str> = s.id.as_str().into();
        self.enlaces.insert(id.clone(), link.clone());
        self.nav.vigilar(id.clone(), link);
        self.servidores.push((id, s.nombre.clone()));
        self.refrescar_medios();
        Ok(())
    }

    /// Arma la barra con los servidores que haya. La lista anterior guarda su copia al soltarse, y
    /// la nueva arranca de ahí: lo que ya se veía no desaparece.
    pub fn abrir_lista(&mut self) -> io::Result<()> {
        self.leer_lista()?;
        self.aplicar_ajustes();
        Ok(())
    }

    fn leer_lista(&mut self) -> io::Result<()> {
        self.lista = None;
        let servidores: Vec<DeLista> = self
            .servidores
            .iter()
            .filter_map(|(id, nombre)| {
                Some(DeLista {
                    id: id.clone(),
                    name: nombre.clone(),
                    link: self.enlaces.get(id)?.clone(),
                })
            })
            .collect();
        if servidores.is_empty() {
            self.barra.poner(Arc::new(Sidebar {
                environments: Vec::new(),
                shelves: Vec::new(),
                refresh_at: None,
            }));
            return Ok(());
        }
        let hay = self.hay_lista.clone();
        hay.store(true, Ordering::Relaxed);
        let avisar = self.avisador();
        self.lista = Some(Shells::open(
            servidores,
            self.almacen.as_ref().map(|a| a.copias()),
            move || {
                hay.store(true, Ordering::Relaxed);
                avisar();
            },
        )?);
        Ok(())
    }

    pub fn avisador(&self) -> Waker {
        self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}))
    }

    pub fn soltar(&mut self, id: &Arc<str>) {
        // Antes que el enlace: así la lista alcanza a guardar lo que tenía.
        self.lista = None;
        if let Some(l) = self.enlaces.remove(id) {
            l.close();
        }
        self.servidores.retain(|(s, _)| s != id);
        self.nav.olvidar(id);
        self.comp.olvidar(id);
        self.acciones.olvidar(id);
        self.detalles.olvidar(id);
        self.eco.olvidar(id);
        self.hilos.retain(|a| a.key.environment != *id);
        self.devices.accesos.remove(id);
        self.devices.enlaces.remove(id);
    }

    /// Un equipo recién emparejado, o uno que ya estaba y cambió de dirección.
    pub fn sumar(&mut self, s: &Servidor) -> io::Result<()> {
        let id: Arc<str> = s.id.as_str().into();
        let volver = self.activo.clone().filter(|k| k.environment == id);
        if self.enlaces.contains_key(&id) {
            self.soltar(&id);
        }
        self.enlazar(s)?;
        self.abrir_lista()?;
        if let Some(k) = volver {
            self.poner_activo(k);
        }
        self.leer_equipo(&id);
        Ok(())
    }

    /// Lo olvida en esta app. En la otra PC no cambia nada.
    pub fn sacar(&mut self, id: &Arc<str>, tx: &mut Tx) {
        self.devices.sacando = None;
        let equipo = self.devices.equipos.iter().find(|e| e.id == *id);
        if let Some(c) = equipo.and_then(|e| e.eco.clone()) {
            self.olvidar_en_eco(&c);
        }
        if !self.enlaces.contains_key(id) {
            return;
        }
        let Some(a) = &self.almacen else { return };
        if a.quitar_servidor(id).is_err() {
            self.devices.falla = Some("Could not save the list of devices.".into());
            return;
        }
        self.soltar(id);
        if self.activo.as_ref().is_some_and(|k| k.environment == *id) {
            self.activo = None;
        }
        if self.abrir_lista().is_err() {
            self.devices.falla = Some("Could not refresh the sidebar.".into());
        }
        self.anotar(tx);
    }

    /// La PC desde la que se mira a las demás: esta, si la app la usa.
    pub fn aca(&self) -> Option<Arc<str>> {
        let ids = || self.servidores.iter().map(|(id, _)| id);
        let esta = ids().find(|id| self.es_esta_pc(id));
        esta.or_else(|| ids().next()).cloned()
    }

    /// Un servidor que corre en esta PC: sus carpetas se pueden abrir acá.
    pub fn es_esta_pc(&self, entorno: &Arc<str>) -> bool {
        // Sin enlaces es una prueba: no hay otra PC.
        if cfg!(test) && self.enlaces.is_empty() {
            return true;
        }
        let l = self.enlaces.get(entorno);
        // T3 no corre en un celular.
        let puede = !cfg!(target_os = "android") && !self.eco.es_de_otra(entorno);
        puede && l.is_some_and(|l| es_local(l.session().base()))
    }

    pub fn nombre_de_aca(&self) -> String {
        let id = self.aca();
        let s = self.servidores.iter().find(|(s, _)| Some(s) == id.as_ref());
        s.map_or("this computer".into(), |(_, n)| n.clone())
    }

    pub fn abrir_devices(&mut self, si: bool, tx: &mut Tx) {
        self.devices.abierta = si;
        if si {
            self.dejar_la_barra();
        }
        self.devices.dialogo = None;
        self.devices.sacando = None;
        self.devices.abierto = None;
        self.devices.igualando = None;
        self.devices.falla = None;
        self.eco.abierta = None;
        self.eco.permitiendo = false;
        self.devices.accesos.clear();
        if si {
            for (id, _) in self.servidores.clone() {
                self.leer_equipo(&id);
            }
            self.eco.probar_de_nuevo();
            self.traer_vinculadas();
            self.mirar_eco();
        }
        tx.request_poll();
    }

    /// Pregunta quién entra a un servidor y a cuáles usa.
    fn leer_equipo(&mut self, id: &Arc<str>) {
        if !self.devices.abierta {
            return;
        }
        let Some(link) = self.enlaces.get(id) else {
            return;
        };
        let server = Server::new(link.clone()).with_patience(PACIENCIA);
        let avisar = self.avisador();
        if let Ok(f) = server.watch_access(move || avisar()) {
            self.devices.accesos.insert(id.clone(), f);
        }
        let id = id.clone();
        self.pedir(move || Some(Vuelta::Enlaces(id, server.peer_links().ok()?)));
    }

    /// Hace algo que espera a la red, afuera del hilo de la interfaz.
    fn pedir(&self, f: impl FnOnce() -> Option<Vuelta> + Send + 'static) {
        let (buzon, avisar) = (self.devices.buzon.clone(), self.avisador());
        std::thread::spawn(move || {
            if let Some(v) = f() {
                let mut b = buzon.lock().unwrap_or_else(PoisonError::into_inner);
                b.push(v);
                drop(b);
                avisar();
            }
        });
    }

    fn conocidos(&self) -> Vec<Known> {
        let aca = self.aca();
        let mut ids: Vec<_> = self.servidores.iter().collect();
        // Estable: los demás quedan en su orden.
        ids.sort_by_key(|(id, _)| Some(id) != aca.as_ref());
        let known = |(id, nombre): &(Arc<str>, String)| {
            let e = self.barra.lado.environments.iter().find(|e| e.id == *id);
            let acceso = self.devices.accesos.get(id).and_then(AccessFeed::get);
            Known {
                environment: id.to_string(),
                name: nombre.clone(),
                online: e.is_some_and(|e| e.link == Connection::Online),
                links: self.devices.enlaces.get(id).cloned().unwrap_or_default(),
                access: acceso.map_or_else(AccessList::default, |a| (*a).clone()),
            }
        };
        ids.into_iter().map(known).collect()
    }

    /// Los hilos de las PC vinculadas a esta se ven siempre: se entra a las que falten.
    pub fn traer_vinculadas(&mut self) {
        let Some(almacen) = self.almacen.clone().filter(|_| !self.devices.trayendo) else {
            return;
        };
        self.devices.traer_en = None;
        let Some(link) = self.aca().and_then(|id| self.enlaces.get(&id)).cloned() else {
            return;
        };
        self.devices.trayendo = true;
        let estan: HashSet<Arc<str>> = self.enlaces.keys().cloned().collect();
        let (buzon, avisar) = (self.devices.buzon.clone(), self.avisador());
        self.pedir(move || {
            let server = Server::new(link).with_patience(PACIENCIA);
            let Ok(todas) = server.peer_links() else {
                return Some(Vuelta::Traidas(false));
            };
            let faltan = |l: &&PeerLink| da_sus_hilos(l) && !estan.contains(&*l.environment);
            for l in todas.iter().filter(faltan) {
                let r = entrar_por_enlace(&server, &almacen, l);
                let mut b = buzon.lock().unwrap_or_else(PoisonError::into_inner);
                b.push(Vuelta::Traida(l.environment.as_str().into(), r));
                drop(b);
                avisar();
            }
            Some(Vuelta::Traidas(true))
        });
    }

    /// Vuelve a probar con las que no contestaron.
    fn insistir(&mut self, tx: &mut Tx) {
        let Some(en) = self.devices.traer_en else {
            return;
        };
        let falta = en - self.ahora_ms();
        if falta > 0 {
            tx.wake_after_key(TRAER, Duration::from_millis(falta as u64 + 50));
        } else {
            self.eco.probar_de_nuevo();
            self.traer_vinculadas();
        }
    }

    pub fn poll_devices(&mut self, tx: &mut Tx) -> bool {
        let llego = std::mem::take(
            &mut *self
                .devices
                .buzon
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let mut cambio = !llego.is_empty();
        for v in llego {
            self.recibir_de_devices(v);
        }
        self.insistir(tx);
        if !self.devices.abierta {
            return cambio;
        }
        let conexion: HashMap<&str, &Connection> = self
            .barra
            .lado
            .environments
            .iter()
            .map(|e| (&*e.id, &e.link))
            .collect();
        let conocidos = self.conocidos();
        let mut equipos = armar(&conocidos, &conexion, self.ahora_ms());
        // Sin una PC local, la primera es una como las demás.
        if !self.aca().is_some_and(|id| self.es_esta_pc(&id))
            && let Some(e) = equipos.first_mut()
        {
            e.clase = DeviceKind::Computer;
        }
        self.eco.sumar_a(&mut equipos);
        #[cfg(test)]
        if let Some(i) = &self.devices.inventados {
            equipos = i.clone();
        }
        if equipos != self.devices.equipos {
            self.devices.equipos = equipos;
            self.rearmar_aparatos();
            cambio = true;
        }
        cambio | self.mirar_codigo(tx)
    }

    /// Un código creado se terminó: alguien lo usó, o venció.
    fn mirar_codigo(&mut self, tx: &mut Tx) -> bool {
        let ahora = self.ahora_ms();
        let aca = self.aca();
        let acceso = aca.and_then(|id| self.devices.accesos.get(&id)?.get());
        let Some(d) = &mut self.devices.dialogo else {
            return false;
        };
        if let Some(PorEco::Codigo(i)) = &d.eco {
            if i.vence > ahora {
                let falta = (i.vence - ahora) as u64 + 50;
                tx.wake_after_key(VENCE, Duration::from_millis(falta));
                return false;
            }
            d.eco = None;
            d.falla = Some("That code expired. Create another one.".into());
            return true;
        }
        let Some(c) = &mut d.codigo else {
            return false;
        };
        if let Some(s) = acceso.as_ref().and_then(|a| c.usado_por(&a.sessions)) {
            d.hecho = Some(match s.name.rsplit("· ").next() {
                Some(n) if !n.trim().is_empty() => n.trim().to_owned(),
                _ => "The new device".into(),
            });
            d.codigo = None;
            return true;
        }
        let falta = c.invitacion.expires_at - ahora;
        if falta > 0 {
            tx.wake_after_key(VENCE, Duration::from_millis(falta as u64 + 50));
        }
        false
    }

    fn recibir_de_devices(&mut self, v: Vuelta) {
        match v {
            Vuelta::Enlaces(id, l) => _ = self.devices.enlaces.insert(id, l),
            Vuelta::Traida(id, r) => {
                let r = match self.enlaces.contains_key(&id) {
                    true => Ok(()),
                    false => r.and_then(|s| {
                        let no = |_| "Could not connect to it.".to_owned();
                        self.sumar(&s).map_err(no)
                    }),
                };
                match r {
                    Ok(()) => _ = self.devices.sin_hilos.remove(&id),
                    Err(e) => _ = self.devices.sin_hilos.insert(id, e),
                }
            }
            Vuelta::Traidas(se_pudo) => {
                self.devices.trayendo = false;
                let falta = !se_pudo || !self.devices.sin_hilos.is_empty();
                self.devices.traer_en = falta.then(|| self.ahora_ms() + DE_NUEVO);
                self.abrir_hilos_de_eco();
            }
            Vuelta::Primero(r) => {
                self.devices.entrando = false;
                let r = r.and_then(|s| {
                    let no = |_| "Could not connect to it.".to_owned();
                    self.sumar(&s).map_err(no)
                });
                self.traer_vinculadas();
                self.devices.falla = r.err();
            }
            Vuelta::Sumado(turno, r) => {
                // Aunque se haya cerrado el diálogo: el código ya se gastó.
                let r = r.and_then(|s| match self.sumar(&s) {
                    Ok(()) => Ok(s.nombre),
                    Err(_) => Err("Could not connect to it.".to_owned()),
                });
                self.termino(turno, r);
            }
            Vuelta::Unido(turno, r) => {
                if r.is_ok()
                    && let Some(id) = self.aca()
                {
                    self.leer_equipo(&id);
                    self.traer_vinculadas();
                }
                self.termino(turno, r.map(|l| l.name));
            }
            Vuelta::CodigoDeEco(turno, _)
            | Vuelta::Numeros(turno, _)
            | Vuelta::Vinculado(turno, _) => {
                self.seguir_con_eco(turno, v);
            }
            Vuelta::Codigo(turno, r) => {
                if let Some(d) = self.devices.del_turno(turno) {
                    d.ocupado = false;
                    match r {
                        Ok(c) => d.codigo = Some(c),
                        Err(e) => d.falla = Some(e),
                    }
                }
            }
        }
    }

    fn seguir_con_eco(&mut self, turno: u64, r: Vuelta) {
        let Some(d) = self.devices.del_turno(turno) else {
            return;
        };
        match r {
            Vuelta::Numeros(_, n) => {
                if let Some(PorEco::Esperando(numeros, _)) = &mut d.eco {
                    *numeros = Some(n);
                }
            }
            Vuelta::CodigoDeEco(_, r) => {
                d.ocupado = false;
                match r {
                    Ok(i) => d.eco = Some(PorEco::Codigo(i)),
                    Err(e) => d.falla = Some(e),
                }
            }
            Vuelta::Vinculado(_, r) => {
                d.eco = None;
                self.termino(turno, r.map(|()| "The other computer".into()));
                self.mirar_eco();
            }
            _ => {}
        }
    }

    fn termino(&mut self, turno: u64, r: Result<String, String>) {
        if let Some(d) = self.devices.del_turno(turno) {
            d.ocupado = false;
            d.invitacion.clear();
            match r {
                Ok(nombre) => d.hecho = Some(nombre),
                Err(e) => d.falla = Some(e),
            }
        }
    }

    /// Entra al T3 que corre acá, sin que haga falta copiar un código.
    pub fn conectar_esta(&mut self) {
        let Some(almacen) = self.almacen.clone().filter(|_| !self.devices.entrando) else {
            return;
        };
        self.devices.entrando = true;
        self.devices.falla = None;
        self.pedir(move || {
            let r = t4_eco::t3_here(None).and_then(|t3| {
                let url = format!("http://127.0.0.1:{}", t3.port);
                let r = almacen::emparejar(&almacen, &url, &t3.code);
                r.map_err(|e| por_que_no_entro(&e).to_owned())
            });
            Some(Vuelta::Primero(r))
        });
    }

    pub fn abrir_dialogo(&mut self, tx: &mut Tx) {
        self.devices.turno += 1;
        self.devices.falla = None;
        self.devices.sacando = None;
        self.devices.dialogo = Some(Dialogo::nuevo(self.devices.turno));
        tx.focus(INVITACION, false);
    }

    /// Una invitación que llegó de afuera: la del QR. Se muestra a dónde va y se espera el sí.
    pub fn abrir_invitacion(&mut self, enlace: &str, tx: &mut Tx) {
        if remotos::read_invitation(enlace).is_none() {
            return;
        }
        self.abrir_devices(true, tx);
        self.abrir_dialogo(tx);
        if let Some(d) = &mut self.devices.dialogo {
            d.invitacion = SecretInput::new(enlace).single_line();
        }
        tx.blur();
    }

    pub fn cambiar_modo(&mut self, modo: Modo, tx: &mut Tx) {
        self.devices.turno += 1;
        let turno = self.devices.turno;
        let Some(d) = &mut self.devices.dialogo else {
            return;
        };
        let nivel = d.nivel;
        let para = match (modo, d.para) {
            (Modo::Pegar, Para::Eco) => Para::App,
            (_, p) => p,
        };
        *d = Dialogo {
            modo,
            para,
            nivel,
            ..Dialogo::nuevo(turno)
        };
        if modo == Modo::Pegar {
            tx.focus(INVITACION, false);
        }
    }

    /// El botón principal del diálogo.
    pub fn seguir_dialogo(&mut self) {
        let aca = self.aca();
        let link = aca.as_ref().and_then(|id| self.enlaces.get(id)).cloned();
        let acceso = aca.and_then(|id| self.devices.accesos.get(&id)?.get());
        let almacen = self.almacen.clone();
        let ahora = self.ahora_ms();
        let (eco, buzon, avisar) = (
            self.eco.programa.clone(),
            self.devices.buzon.clone(),
            self.avisador(),
        );
        let Some(d) = self.devices.dialogo.as_mut().filter(|d| !d.ocupado) else {
            return;
        };
        d.falla = None;
        let (turno, para, nivel) = (d.turno, d.para, d.nivel);
        let server = || {
            link.clone()
                .map(|l| Server::new(l).with_patience(PACIENCIA))
        };
        if let Some(eco) = eco {
            if d.modo == Modo::Crear && para == Para::Eco {
                d.eco = None;
                d.ocupado = true;
                self.pedir(move || {
                    let r = eco.invite().map(|codigo| Invitacion {
                        codigo,
                        vence: ahora + 5 * 60_000,
                        eco: Some(eco),
                    });
                    Some(Vuelta::CodigoDeEco(turno, r))
                });
                return;
            }
            if d.modo == Modo::Pegar && d.es_de_eco() {
                let codigo = d.invitacion.expose_secret(|c| c.trim().to_owned());
                let pedido = match eco.join(&codigo, "") {
                    Ok(p) => p,
                    Err(e) => {
                        d.falla = Some(e);
                        return;
                    }
                };
                let vivo = Arc::new(());
                let sigue = Arc::downgrade(&vivo);
                d.eco = Some(PorEco::Esperando(None, vivo));
                d.ocupado = true;
                self.pedir(move || {
                    let numeros = |n| {
                        let mut b = buzon.lock().unwrap_or_else(PoisonError::into_inner);
                        b.push(Vuelta::Numeros(turno, n));
                        drop(b);
                        avisar();
                    };
                    let r = crate::eco::esperar(pedido, &sigue, numeros)?;
                    Some(Vuelta::Vinculado(turno, r.map(drop)))
                });
                return;
            }
        }
        if d.modo == Modo::Crear {
            let Some(server) = server() else {
                d.falla = Some("Add a computer first.".into());
                return;
            };
            d.codigo = None;
            d.copiado = false;
            d.a_la_vista = false;
            d.ocupado = true;
            let antes = acceso.map(|a| a.sessions.iter().map(|s| s.id.clone()).collect());
            self.pedir(move || {
                let hecho = match para {
                    Para::Agentes => server.invite_computer(nivel),
                    _ => server.invite_app("T4 invitation", None),
                };
                let hecho = hecho
                    .map(|invitacion| Creado {
                        invitacion,
                        direcciones: direcciones(server.link()),
                        elegida: 0,
                        antes,
                        qr: OnceCell::new(),
                    })
                    .map_err(|f| por_que_no_hay_codigo(&f).to_owned());
                Some(Vuelta::Codigo(turno, hecho))
            });
            return;
        }
        let (url, codigo) = match d.leida() {
            Ok(leida) => leida,
            Err(e) => {
                d.falla = Some(e.into());
                return;
            }
        };
        match para {
            Para::App | Para::Eco => {
                let Some(almacen) = almacen else { return };
                d.ocupado = true;
                self.pedir(move || {
                    let r = almacen::emparejar(&almacen, &url, &codigo);
                    let r = r.map_err(|e| por_que_no_entro(&e).to_owned());
                    Some(Vuelta::Sumado(turno, r))
                });
            }
            Para::Agentes => {
                let Some(server) = server() else {
                    d.falla = Some("Add a computer first.".into());
                    return;
                };
                d.ocupado = true;
                self.pedir(move || {
                    let r = server.link_to(&[url], &codigo, nivel);
                    let r = r.map_err(|f| por_que_no_se_unio(&f).to_owned());
                    Some(Vuelta::Unido(turno, r))
                });
            }
        }
    }

    /// Lo copia sin dejarlo en los historiales del portapapeles, y lo borra cuando ya no sirve.
    pub fn copiar_codigo(&mut self, tx: &mut Tx) {
        if let Some(d) = &mut self.devices.dialogo
            && let Some(c) = &d.codigo
        {
            let texto = c.enlace().unwrap_or_else(|| c.invitacion.code.clone());
            tx.copy_secret(texto, COPIADO);
            d.copiado = true;
        }
    }
}

/// Con la pantalla abierta. `true` si la tecla ya se usó.
pub fn tecla(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.devices.abierta || ev.key != Key::Escape {
        return false;
    }
    if s.devices.dialogo.take().is_none()
        && s.devices.sacando.take().is_none()
        && s.eco.abierta.take().is_none()
    {
        match s.angosta() {
            true => s.atras(tx),
            false => s.abrir_devices(false, tx),
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialogo(pegado: &str, direccion: &str) -> Dialogo {
        let mut d = Dialogo::nuevo(1);
        d.invitacion.replace_str(pegado);
        d.direccion = TextEdit::new(direccion);
        d
    }

    #[test]
    fn se_pega_un_enlace_o_un_codigo() {
        let ok = |a: &str, b: &str| Ok((a.to_owned(), b.to_owned()));
        let d = dialogo("http://pc:3773/pair#token=ABC", "");
        assert_eq!(d.leida(), ok("http://pc:3773", "ABC"));
        assert_eq!(d.destino().as_deref(), Some("http://pc:3773"));
        assert!(!d.pide_direccion());
        let d = dialogo(" ABC ", "pc.local:3773");
        assert!(d.pide_direccion());
        assert_eq!(d.leida(), ok("https://pc.local:3773", "ABC"));
        for (pegado, direccion) in [("", ""), ("ABC", ""), ("http://pc/", ""), ("ABC", "a@b")] {
            assert!(dialogo(pegado, direccion).leida().is_err(), "{pegado}");
        }
    }

    #[test]
    fn que_es_esta_pc() {
        for si in [
            "http://127.0.0.1:3910",
            "http://localhost:1/",
            "http://[::1]:3910",
        ] {
            assert!(es_local(si), "{si}");
        }
        for no in [
            "https://pc.example.com",
            "http://10.0.0.1:3773",
            "https://127x.example.com",
        ] {
            assert!(!es_local(no), "{no}");
        }
    }

    #[test]
    fn los_errores_no_repiten_el_codigo_ni_usan_palabras_prohibidas() {
        let http = |status| t3_wire::Error::Http {
            status,
            body: "SECRETO".into(),
        };
        let malas = ["environment", "linked", "peer", "route", "SECRETO"];
        let textos = [
            por_que_no_entro(&http(401)),
            por_que_no_entro(&http(404)),
            por_que_no_entro(&t3_wire::Error::Transport("SECRETO".into())),
            por_que_no_entro(&t3_wire::Error::Decode("SECRETO".into())),
            por_que_no_se_unio(&Failure::Cut),
            por_que_no_hay_codigo(&Failure::NotAllowed("SECRETO".into())),
        ];
        for t in textos {
            assert!(!malas.iter().any(|m| t.contains(m)), "{t}");
        }
    }

    fn session(id: &str, name: &str, device: &str, permisos: &[&str]) -> Session {
        Session {
            id: id.into(),
            name: name.into(),
            device: device.into(),
            os: None,
            browser: None,
            address: None,
            is_agent: device == "bot",
            is_local_app: false,
            permissions: permisos.iter().map(|p| (*p).to_owned()).collect(),
            connected: false,
            current: id == "yo",
            last_seen: Some(1),
            expires_at: 40 * DIA,
        }
    }

    #[test]
    fn los_que_ya_estaban_no_usaron_el_codigo() {
        let mut c = Creado {
            invitacion: Invite {
                id: "i".into(),
                code: "C".into(),
                expires_at: 1,
            },
            direcciones: vec![],
            elegida: 0,
            // El código llegó antes que la lista.
            antes: None,
            qr: OnceCell::new(),
        };
        let mut hay = vec![session("yo", "T4", "desktop", &[])];
        assert!(c.usado_por(&hay).is_none());
        hay.push(session("tel", "Phone", "mobile", &[]));
        assert_eq!(c.usado_por(&hay).unwrap().id, "tel");
    }

    #[test]
    fn la_lista_dice_estado_nivel_y_vencimiento() {
        let mut aca = Known {
            environment: "a".into(),
            name: "Mac".into(),
            online: true,
            links: vec![PeerLink {
                environment: "b".into(),
                name: "Linux".into(),
                urls: vec![],
                access: Some(Access::Auto),
                status: "unreachable".into(),
                error: None,
                expires_at: 3 * DIA,
                last_seen: None,
            }],
            access: AccessList::default(),
        };
        let trabaja = ["orchestration:read", "orchestration:operate"];
        aca.access.sessions = vec![
            session("yo", "T4", "desktop", &["settings:write"]),
            session("tel", "Phone", "mobile", &trabaja),
            session("otra", "T3 Code · Vieja", "bot", &["orchestration:read"]),
        ];
        let otro = Known {
            environment: "c".into(),
            name: "Nueva".into(),
            ..Known::default()
        };
        let conectando = Connection::Reconnecting;
        let conexion = HashMap::from([("c", &conectando)]);
        let filas = armar(&[aca, otro], &conexion, 0);
        let ver = |id: &str| filas.iter().find(|e| &*e.id == id).unwrap().clone();
        let nivel = |id: &str| ver(id).conexiones[0].nivel;
        assert_eq!(nivel("a"), Some("Full access"));
        assert_eq!((ver("a").estado, ver("a").vence), (Estado::Conectado, None));
        assert_eq!(nivel("b"), Some("Auto"));
        assert_eq!(ver("b").estado, Estado::SinConexion);
        assert_eq!(ver("b").vence, Some(3 * DIA));
        assert!(!ver("b").de_la_app && ver("c").de_la_app);
        assert_eq!(ver("c").estado, Estado::Conectando);
        assert_eq!(nivel("tel"), Some(TRABAJA));
        assert_eq!(nivel("otra"), Some("Read only"));
        assert_eq!(ver("otra").nombre, "Vieja");
    }
}
