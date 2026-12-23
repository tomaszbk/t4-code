//! Las otras PC por Eco, adentro de Devices: qué puede cada una, los pedidos que esperan, y abrir
//! los hilos de otra sin que nadie toque nada allá.
//!
//! Lo que tarda corre afuera y vuelve por un buzón, como en [`crate::devices`]. Carpetas, límites y
//! lo demás se manejan en la app de Eco.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use rune::Waker;
use t3_actions::devices::DeviceKind;
use t3_state::sidebar::Connection;
use t3_wire::Session;
use t4_eco::{Answer, Ask, Asking, Computer, Eco as Programa, Look, Rights, There, Tunnel, Want};

use crate::almacen::{self, Servidor};
use crate::app::App;
use crate::devices::{Conexion, Equipo, Estado};

/// Cada cuánto se mira si alguien pide algo. Los pedidos duran cinco minutos.
const RONDA: Duration = Duration::from_secs(3);
/// Lo que se espera a que el túnel llegue al otro T3.
const LLEGAR: Duration = Duration::from_secs(20);

enum Llega {
    Pedidos(Vec<Ask>),
    Mirada(Result<Look, String>),
    Alla(String, Result<There, String>),
    /// Contestaron allá el pedido de acceso completo.
    Contestaron(String, Result<String, String>),
    Abierto(String, Result<Entrada, String>),
    Hecho(Result<(), String>),
}

enum Entrada {
    Nueva(Servidor, Tunnel),
    /// La app ya está conectada a ella por otro lado: ese servidor.
    YaEstaba(Arc<str>),
}

#[derive(Clone, Default)]
struct Buzon(Arc<Mutex<Vec<Llega>>>);

impl Buzon {
    fn todo(&self) -> Vec<Llega> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn poner(&self, l: Llega) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(l);
    }
}

/// Un servidor al que se llega por Eco. Sin túnel: Eco no está instalado.
struct Lejos {
    clave: String,
    tunel: Option<Tunnel>,
}

#[derive(Default)]
pub struct Eco {
    /// `None`: no está instalado, y nada de esto se ve.
    pub programa: Option<Programa>,
    pub mirada: Look,
    pub pedidos: Vec<Ask>,
    /// Cómo está cada una y qué deja hacer, por el nombre con que se la usa.
    pub alla: HashMap<String, Result<There, String>>,
    /// La fila abierta.
    pub abierta: Option<Arc<str>>,
    /// Se pidió darle acceso completo a la de la fila abierta, hasta que se confirme.
    pub permitiendo: bool,
    /// A las que se les pidió acceso completo. Soltar uno lo retira.
    pub pidiendo: HashMap<String, Arc<()>>,
    /// La que se está abriendo.
    pub abriendo: Option<String>,
    /// Por qué no se ven los hilos de una, por el nombre con que se la usa.
    pub sin_hilos: HashMap<String, String>,
    /// Las que ya se probó abrir.
    probadas: HashSet<String>,
    lejos: HashMap<Arc<str>, Lejos>,
    buzon: Buzon,
    ronda: Option<mpsc::Sender<()>>,
}

impl Eco {
    /// Este servidor está en otra PC, aunque su dirección sea de acá.
    pub fn es_de_otra(&self, id: &Arc<str>) -> bool {
        self.lejos.contains_key(id)
    }

    pub fn probar_de_nuevo(&mut self) {
        let fallo: Vec<_> = self.sin_hilos.drain().map(|(alias, _)| alias).collect();
        for alias in fallo {
            self.probadas.remove(&alias);
        }
    }

    pub fn olvidar(&mut self, id: &Arc<str>) {
        self.lejos.remove(id);
    }

    /// Junta las PC de Eco con los equipos que ya se conocen.
    pub fn sumar_a(&self, equipos: &mut Vec<Equipo>) {
        for c in &self.mirada.computers {
            let suyo = |(id, l): (&Arc<str>, &Lejos)| {
                (Some(&l.clave) == c.key.as_ref()).then(|| id.clone())
            };
            let id = self.lejos.iter().find_map(suyo);
            if let Some(e) = equipos.iter_mut().find(|e| Some(&e.id) == id.as_ref()) {
                e.conexiones.extend(self.equipo(c).conexiones);
                e.eco = Some(c.clone());
                continue;
            }
            equipos.push(self.equipo(c));
        }
    }

    fn equipo(&self, c: &Computer) -> Equipo {
        let alla = c.alias.as_ref().map(|a| self.alla.get(a));
        let derechos = match alla {
            Some(alla) => alla.and_then(|a| Some(&a.as_ref().ok()?.rights)),
            None => c.here.as_ref(),
        };
        let clave = c.key.as_ref().or(c.alias.as_ref());
        let estado = match alla {
            None => Estado::Vinculado,
            Some(None) => Estado::Conectando,
            Some(Some(Ok(_))) => Estado::Conectado,
            Some(Some(Err(_))) => Estado::SinConexion,
        };
        Equipo {
            id: format!("eco:{}", clave.map_or("", |k| k)).into(),
            nombre: c.name.clone(),
            clase: DeviceKind::Computer,
            estado,
            conexiones: vec![Conexion {
                via: "Eco",
                estado,
                nivel: derechos.map(|r| match r {
                    r if r.full => "Full access",
                    r if r.is_empty() => "No access yet",
                    _ => "Some access",
                }),
                sentido: match (&c.alias, &c.here) {
                    (Some(_), Some(_)) => "Both ways",
                    (Some(_), None) => "Used from this computer",
                    _ => "Can use this computer",
                },
            }],
            visto: None,
            vence: None,
            de_la_app: false,
            app_local: false,
            enlazada: false,
            direcciones: c.address.iter().cloned().collect(),
            eco: Some(c.clone()),
        }
    }
}

/// Qué se le deja hacer a alguien, en una línea.
pub fn que_puede(r: &Rights) -> String {
    let mut v = Vec::new();
    if r.full {
        v.push("Everything".to_owned());
    } else if r.watch {
        v.push("See the screen".into());
    }
    if !r.full && !r.folders.is_empty() {
        let nombres: Vec<_> = r.folders.iter().map(|f| &*f.name).collect();
        v.push(format!("Folders: {}", nombres.join(", ")));
    }
    if !r.agents.is_empty() {
        v.push("Agents".into());
    }
    match v.is_empty() {
        true => "Nothing yet".into(),
        false if r.once => v.join(" · ") + ", until it disconnects",
        false => v.join(" · "),
    }
}

/// Lo que se le pregunta a la persona: qué quiere la otra PC, y qué significa.
pub fn pregunta(a: &Ask) -> (String, String) {
    let n = crate::formato::una_linea(&a.name);
    match &a.what {
        Want::Pair { digits, .. } => (
            format!("{n} wants to pair"),
            format!("Check that it shows {digits} too. Pairing alone gives it access to nothing."),
        ),
        Want::Full => (
            format!("{n} asks for full access"),
            "It could use every file, run commands and control this computer as you.".into(),
        ),
        Want::Watch => (
            format!("{n} asks to see the screen"),
            "It could see everything on this screen, but not touch it.".into(),
        ),
        Want::Folder(f) => (
            format!("{n} asks for the folder {}", f.name),
            match (f.write, f.run) {
                (_, true) => "It could change its files and run commands there.",
                (true, _) => "It could read and change its files.",
                _ => "It could read its files.",
            }
            .into(),
        ),
        Want::Agents { .. } => (
            format!("{n} asks to use your agents"),
            "Codex, Claude and Antigravity, with your accounts and your usage.".into(),
        ),
    }
}

/// Espera a que contesten del otro lado, mientras alguien siga interesado.
pub fn esperar(
    mut pedido: Asking,
    sigue: &Weak<()>,
    mut numeros: impl FnMut(String),
) -> Option<Result<String, String>> {
    let mut dichos = false;
    while sigue.strong_count() > 0 {
        if !dichos && let Some(n) = pedido.digits() {
            dichos = true;
            numeros(n);
        }
        if let Some(r) = pedido.done() {
            return Some(r);
        }
        thread::sleep(Duration::from_millis(150));
    }
    None
}

/// Mira cada tanto si alguien pide algo, y todo lo demás cuando se le avisa o cuando eso cambió.
fn ronda(eco: &Programa, avisos: &mpsc::Receiver<()>, buzon: &Buzon, avisar: &Waker) {
    let (mut antes, mut mirar) = (None, true);
    loop {
        let ahora = eco.now();
        if mirar || ahora != antes {
            buzon.poner(Llega::Mirada(eco.look()));
            buzon.poner(Llega::Pedidos(ahora.clone().unwrap_or_default().asks));
            avisar();
            antes = ahora;
        }
        mirar = match avisos.recv_timeout(RONDA) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
    }
}

/// Entra al T3 de otra PC: abre el camino, mira quién es, y si falta consigue un código y lo canjea.
fn abrir_t3(
    eco: &Programa,
    almacen: &almacen::Almacen,
    alias: &str,
    clave: &str,
    estan: &HashSet<Arc<str>>,
) -> Result<Entrada, String> {
    eco.t3_port(alias)?;
    let tunel = Tunnel::open(eco, clave)?;
    let desde = Instant::now();
    let no = |e: t3_wire::Error| crate::devices::por_que_no_entro(&e).to_owned();
    let quien = loop {
        match t3_wire::auth::discover(&tunel.url()) {
            Ok(quien) => break quien.environment_id,
            Err(t3_wire::Error::Transport(_) | t3_wire::Error::Disconnected)
                if desde.elapsed() < LLEGAR =>
            {
                thread::sleep(Duration::from_millis(150));
            }
            Err(e) => return Err(no(e)),
        }
    };
    if let Some(id) = estan.get(&*quien) {
        return Ok(Entrada::YaEstaba(id.clone()));
    }
    let codigo = eco.t3(alias)?.code;
    let s = almacen::emparejar_por(almacen, &tunel.url(), &codigo, Some(clave)).map_err(no)?;
    Ok(Entrada::Nueva(s, tunel))
}

impl App {
    /// Con Eco instalado: empieza a mirar los pedidos.
    pub fn encender_eco(&mut self) {
        let Some(eco) = self.eco.programa.clone() else {
            return;
        };
        let (avisa, avisos) = mpsc::channel();
        let (buzon, avisar) = (self.eco.buzon.clone(), self.avisador());
        thread::spawn(move || ronda(&eco, &avisos, &buzon, &avisar));
        self.eco.ronda = Some(avisa);
    }

    /// Cómo se entra a un servidor guardado: por Eco, o derecho.
    pub fn sesion_de(&mut self, s: &Servidor) -> Session {
        let Some(clave) = &s.eco else {
            return s.sesion();
        };
        let id: Arc<str> = s.id.as_str().into();
        let programa = self.eco.programa.as_ref();
        let lejos = self.eco.lejos.entry(id).or_insert_with(|| Lejos {
            clave: clave.clone(),
            tunel: programa.and_then(|p| Tunnel::open(p, clave).ok()),
        });
        match &lejos.tunel {
            Some(t) => s.sesion_en(&t.url()),
            None => s.sesion(),
        }
    }

    /// Pregunta todo de nuevo. Con Devices abierta, también cómo está cada PC.
    pub fn mirar_eco(&self) {
        if let Some(r) = &self.eco.ronda {
            let _ = r.send(());
        }
    }

    fn con_eco(&self, f: impl FnOnce(&Programa) -> Llega + Send + 'static) {
        let Some(eco) = self.eco.programa.clone() else {
            return;
        };
        let (buzon, avisar) = (self.eco.buzon.clone(), self.avisador());
        thread::spawn(move || {
            buzon.poner(f(&eco));
            avisar();
        });
    }

    /// Con Devices cerrada, solo las que pueden faltar en la barra.
    fn mirar_alla(&self) {
        let todas = self.eco.mirada.computers.iter();
        let miradas = todas.filter(|c| self.devices.abierta || !self.se_ve(c));
        for alias in miradas.filter_map(|c| c.alias.clone()) {
            self.con_eco(move |e| {
                let r = e.reach(&alias);
                Llega::Alla(alias, r)
            });
        }
    }

    pub fn contestar_eco(&mut self, pedido: &Ask, como: Answer) {
        self.eco.pedidos.retain(|p| p != pedido);
        let pedido = pedido.clone();
        self.con_eco(move |e| Llega::Hecho(e.answer(&pedido, como)));
    }

    /// Le pide a otra PC el acceso completo. Alguien lo tiene que aceptar allá.
    pub fn pedir_todo(&mut self, alias: &str) {
        let Some(eco) = &self.eco.programa else {
            return;
        };
        let vivo = Arc::new(());
        let sigue = Arc::downgrade(&vivo);
        let pedido = match eco.ask_full(alias) {
            Ok(p) => p,
            Err(e) => return self.fallo_eco(e),
        };
        self.eco.pidiendo.insert(alias.to_owned(), vivo);
        let (alias, buzon, avisar) = (alias.to_owned(), self.eco.buzon.clone(), self.avisador());
        thread::spawn(move || {
            if let Some(r) = esperar(pedido, &sigue, |_| {}) {
                buzon.poner(Llega::Contestaron(alias, r));
                avisar();
            }
        });
    }

    pub fn permitir_en_eco(&mut self, c: &Computer, todo: bool) {
        self.eco.permitiendo = false;
        let c = c.clone();
        self.con_eco(move |e| Llega::Hecho(e.allow(&c, todo)));
    }

    pub fn olvidar_en_eco(&mut self, c: &Computer) {
        self.eco.abierta = None;
        if let Some(a) = &c.alias {
            self.eco.pidiendo.remove(a);
        }
        let c = c.clone();
        self.con_eco(move |e| Llega::Hecho(e.forget(&c)));
    }

    /// Los hilos de esa ya están en la barra, por Eco o por otro lado.
    fn se_ve(&self, c: &Computer) -> bool {
        let Some(clave) = &c.key else { return false };
        let suya = format!("eco:{clave}");
        let conectado = |id: &String| self.enlaces.contains_key(&**id);
        let mut juntos = self.devices.dichos.juntos.iter();
        self.eco.lejos.values().any(|l| l.clave == *clave)
            || juntos.any(|(a, b)| *a == suya && conectado(b) || *b == suya && conectado(a))
    }

    /// Los hilos de las PC vinculadas se ven siempre: se entra a las que falten, de a una.
    pub fn abrir_hilos_de_eco(&mut self) {
        // Por T3 se llega derecho, sin un túnel: primero esas.
        if self.devices.trayendo || self.eco.abriendo.is_some() {
            return;
        }
        let Some(almacen) = self.almacen.clone() else {
            return;
        };
        let falta = |c: &&Computer| {
            let Some(alias) = &c.alias else { return false };
            let puede = matches!(self.eco.alla.get(alias), Some(Ok(a)) if a.rights.full);
            puede && !self.eco.probadas.contains(alias) && !self.se_ve(c)
        };
        let una = self.eco.mirada.computers.iter().find(falta);
        let Some((alias, clave)) = una.and_then(|c| Some((c.alias.clone()?, c.key.clone()?)))
        else {
            return;
        };
        self.eco.probadas.insert(alias.clone());
        self.eco.sin_hilos.remove(&alias);
        self.eco.abriendo = Some(alias.clone());
        let estan = self.enlaces.keys().cloned().collect();
        self.con_eco(move |e| {
            let r = abrir_t3(e, &almacen, &alias, &clave, &estan);
            Llega::Abierto(alias, r)
        });
    }

    /// Terminó de entrar a una, o no pudo.
    fn abierta_por_eco(&mut self, alias: String, r: Result<Entrada, String>) {
        self.eco.abriendo.take_if(|a| *a == alias);
        let r = r.and_then(|e| match e {
            Entrada::Nueva(s, t) => self.sumar_por_eco(&s, t),
            Entrada::YaEstaba(id) => {
                let mut todas = self.eco.mirada.computers.iter();
                let suya = todas.find(|c| c.alias.as_ref() == Some(&alias));
                if let Some(clave) = suya.and_then(|c| c.key.as_ref()) {
                    self.devices.son_la_misma(&format!("eco:{clave}"), &id);
                    self.guardar_luego();
                }
                Ok(())
            }
        });
        if let Err(e) = r {
            self.eco.sin_hilos.insert(alias, e);
            let luego = self.ahora_ms() + crate::devices::DE_NUEVO;
            self.devices.traer_en.get_or_insert(luego);
        }
    }

    pub fn abrir_app_de_eco(&mut self) {
        self.con_eco(|e| {
            let abierta = e.app().is_some_and(|a| {
                let mut c = std::process::Command::new("/usr/bin/open");
                c.arg(a).status().is_ok_and(|s| s.success())
            });
            Llega::Hecho(match abierta {
                true => Ok(()),
                false => Err("Could not open Eco.".into()),
            })
        });
    }

    fn fallo_eco(&mut self, por: String) {
        self.acciones.cartel("Eco could not do it", por, self.reloj);
    }

    pub fn poll_eco(&mut self) -> bool {
        // Un túnel puede seguir abierto hacia un puerto que T3 ya no usa.
        for (id, l) in &self.eco.lejos {
            let e = self.barra.lado.environments.iter().find(|e| e.id == *id);
            if let (Some(t), Some(e)) = (&l.tunel, e) {
                t.answers(e.link == Connection::Online);
            }
        }
        let llego = self.eco.buzon.todo();
        let hay = !llego.is_empty();
        for l in llego {
            match l {
                Llega::Pedidos(p) => self.llegaron_pedidos(p),
                Llega::Mirada(Ok(m)) => {
                    self.eco.mirada = m;
                    self.mirar_alla();
                }
                Llega::Mirada(Err(_)) => {}
                Llega::Alla(alias, r) => _ = self.eco.alla.insert(alias, r),
                Llega::Contestaron(alias, r) => {
                    self.eco.pidiendo.remove(&alias);
                    match r {
                        Ok(_) => self.mirar_eco(),
                        Err(e) => self.fallo_eco(e),
                    }
                }
                Llega::Abierto(alias, r) => self.abierta_por_eco(alias, r),
                Llega::Hecho(r) => {
                    if let Err(e) = r {
                        self.fallo_eco(e);
                    }
                    self.mirar_eco();
                }
            }
        }
        if hay {
            self.abrir_hilos_de_eco();
        }
        hay
    }

    fn sumar_por_eco(&mut self, s: &Servidor, tunel: Tunnel) -> Result<(), String> {
        let id: Arc<str> = s.id.as_str().into();
        if self.enlaces.contains_key(&id) {
            self.soltar(&id);
        }
        self.devices.sin_hilos.remove(&id);
        let clave = s.eco.clone().unwrap_or_default();
        let tunel = Some(tunel);
        self.eco.lejos.insert(id, Lejos { clave, tunel });
        let r = self.sumar(s);
        r.map_err(|_| "Could not connect to it.".into())
    }

    fn llegaron_pedidos(&mut self, pedidos: Vec<Ask>) {
        let nuevo = pedidos.iter().find(|p| !self.eco.pedidos.contains(p));
        if let Some(p) = nuevo {
            // Usaron el código que está a la vista: ahora hay que comparar los números.
            if matches!(p.what, Want::Pair { .. }) {
                self.devices.usaron_el_codigo();
            }
            let (titulo, detalle) = pregunta(p);
            self.avisos.de_eco(titulo, detalle, &self.ajustes.pref);
        }
        if pedidos.is_empty() {
            self.avisos.sin_pedidos_de_eco();
        }
        self.eco.pedidos = pedidos;
    }
}
