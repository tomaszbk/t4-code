//! Usage: cuánto queda de cada suscripción, y cuánto se gastó.
//!
//! Las cuentas las hacen [`t3_actions::usage`] y [`t3_actions::limits`]. Acá se le pide a cada
//! servidor, en un hilo aparte que contesta por un buzón, y se decide qué mostrar mientras tanto.
//! Sigue a `UsagePage.tsx`, `apps/web/src/state/usage.ts` y `usageShortcuts.ts` de T3 Code (MIT).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{Key, KeyEvent, Tx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_actions::limits::{Choice, Kind, Place};
use t3_actions::usage::{self, Agent, Ask, Merged, Progress, Reading, Summary, Window};
use t3_actions::{Config, Server};
use t3_state::sidebar::Connection;

use crate::app::App;
use crate::barra_acciones::motivo;

/// La primera vez el servidor lee todo el historial.
const PACIENCIA: Duration = Duration::from_secs(120);
/// Los límites no se piden solos más seguido que esto.
const DESCANSO: i64 = 5 * 60_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Metrica {
    Costo,
    Tokens,
    #[default]
    Limites,
}

impl Metrica {
    pub const TODAS: [Metrica; 3] = [Metrica::Costo, Metrica::Tokens, Metrica::Limites];

    pub fn id(self) -> &'static str {
        match self {
            Metrica::Costo => "cost",
            Metrica::Tokens => "tokens",
            Metrica::Limites => "limits",
        }
    }

    pub fn dice(self) -> &'static str {
        match self {
            Metrica::Costo => "Cost",
            Metrica::Tokens => "Tokens",
            Metrica::Limites => "Limits",
        }
    }
}

/// Los días de cada período, y cómo se llama.
pub const PERIODOS: [(i64, &str); 4] = [
    (1, "Past 24h"),
    (7, "7 days"),
    (30, "30 days"),
    (90, "90 days"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Equipos,
    Agentes,
    /// Con la ventana angosta, en lugar de las tiras.
    Periodo,
    Metrica,
}

/// Lo que se recuerda entre una vez y otra.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Guardado {
    metrica: String,
    dias: i64,
    ocultos: Vec<String>,
}

/// Lo de un servidor en el período elegido.
#[derive(Default)]
pub struct Lectura {
    pub lee: Option<bool>,
    pub maneja: bool,
    pub resumen: Option<Summary>,
    pub falla: Option<String>,
    pub esperando: bool,
    /// De qué pedido es.
    turno: u64,
}

/// De quiénes se espera un número más nuevo.
#[derive(Debug, Default, PartialEq)]
pub struct Cargando {
    pub todo: bool,
    pub de: BTreeSet<Agent>,
}

impl Cargando {
    pub fn algo(&self) -> bool {
        self.todo || !self.de.is_empty()
    }

    pub fn a(&self, agente: Agent) -> bool {
        self.todo || self.de.contains(&agente)
    }
}

/// Los números que están a la vista: pueden ser los del período anterior.
pub struct Mostrado {
    pub ventana: Window,
    pub suma: Merged,
    equipos: Option<BTreeSet<Arc<str>>>,
    ocultos: BTreeSet<Agent>,
}

/// La cuenta señalada en Limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Detalle {
    pub cuenta: String,
    pub tope: (Kind, String),
    /// Se abrió con un clic: queda aunque el puntero se vaya.
    pub fijo: bool,
    pub correo_a_la_vista: bool,
}

enum Vuelta {
    Derechos(bool, bool),
    Lectura(Box<Progress>),
    Falla(String),
}

enum Carta {
    /// De un servidor, y de qué pedido.
    Uso(Arc<str>, u64, Vuelta),
    Limites(Arc<str>),
    Canje(String, String),
    Permiso(Result<(), String>),
}

type Buzon = Arc<Mutex<Vec<Carta>>>;

pub struct Uso {
    pub abierto: bool,
    pub metrica: Metrica,
    pub dias: i64,
    pub ocultos: BTreeSet<Agent>,
    /// Los servidores elegidos. Nada: todos.
    pub equipos: Option<BTreeSet<Arc<str>>>,
    pub ventana: Window,
    pub lecturas: HashMap<Arc<str>, Lectura>,
    pub mostrado: Option<Mostrado>,
    pub menu: Option<Menu>,
    /// En la tabla de abajo, por día en lugar de por modelo.
    pub por_tiempo: bool,
    /// Dónde está el puntero sobre el gráfico, y su tamaño.
    pub puntero: Option<[f32; 4]>,
    pub detalle: Option<Detalle>,
    sobre_globo: bool,
    /// El canje que se está por confirmar, y de qué cuenta.
    pub canje: Option<(String, Choice)>,
    pub canjeando: HashSet<String>,
    pub canjes: HashMap<String, String>,
    /// La hora contra la que se miden los límites: la de la última vez que se pidieron.
    pub ahora: i64,
    /// Los agentes a los que se les dice que no, como `servidor/agente`.
    pub negados: HashSet<String>,
    /// Respuestas que falta guardar.
    pub guardando: usize,
    pub falla: Option<String>,
    /// Lo que falta de un pedido hecho a mano.
    faltan: HashSet<Arc<str>>,
    turno: u64,
    /// Los que estaban conectados la última vez que se miró.
    en_linea: BTreeSet<Arc<str>>,
    /// Los servidores a los que ya se les pidieron los límites desde que se miran.
    limites_vistos: BTreeSet<Arc<str>>,
    limites_desde: HashMap<Arc<str>, i64>,
    buzon: Buzon,
}

impl Default for Uso {
    fn default() -> Self {
        Self {
            abierto: false,
            metrica: Metrica::default(),
            dias: 30,
            ocultos: BTreeSet::new(),
            equipos: None,
            ventana: Window::last(30, 0),
            lecturas: HashMap::new(),
            mostrado: None,
            menu: None,
            por_tiempo: false,
            puntero: None,
            detalle: None,
            sobre_globo: false,
            canje: None,
            canjeando: HashSet::new(),
            canjes: HashMap::new(),
            ahora: 0,
            negados: HashSet::new(),
            guardando: 0,
            falla: None,
            faltan: HashSet::new(),
            turno: 0,
            en_linea: BTreeSet::new(),
            limites_vistos: BTreeSet::new(),
            limites_desde: HashMap::new(),
            buzon: Arc::default(),
        }
    }
}

impl Uso {
    /// Como si el servidor no hubiera contestado el último pedido.
    #[cfg(test)]
    pub fn que_falle(&self, id: &str, por: &str) {
        let carta = Carta::Uso(id.into(), self.turno, Vuelta::Falla(por.into()));
        self.buzon.lock().unwrap().push(carta);
    }

    pub fn recordar(&mut self, de: &Guardado) {
        let metrica = Metrica::TODAS.into_iter().find(|m| m.id() == de.metrica);
        self.metrica = metrica.unwrap_or_default();
        if PERIODOS.iter().any(|p| p.0 == de.dias) {
            self.dias = de.dias;
        }
        self.ocultos = de.ocultos.iter().filter_map(|a| Agent::parse(a)).collect();
    }

    pub fn guardado(&self) -> Guardado {
        Guardado {
            metrica: self.metrica.id().into(),
            dias: self.dias,
            ocultos: self.ocultos.iter().map(|a| a.id().into()).collect(),
        }
    }

    pub fn elegido(&self, equipo: &str) -> bool {
        self.equipos.as_ref().is_none_or(|e| e.contains(equipo))
    }

    pub fn ve(&self, a: Agent) -> bool {
        !self.ocultos.contains(&a)
    }

    /// Se pidió actualizar a mano y falta algo.
    pub fn actualizando(&self) -> bool {
        !self.faltan.is_empty()
    }

    /// Los números que se ven son de otro período.
    pub fn de_antes(&self) -> bool {
        let otro = |m: &Mostrado| m.ventana != self.ventana;
        self.mostrado.as_ref().is_some_and(otro)
    }
}

impl App {
    pub fn abrir_uso(&mut self, abrir: bool, tx: &mut Tx) {
        if self.uso.abierto == abrir {
            return;
        }
        // De una, como en T3: el fundido de Rune hace que abrir se sienta lento.
        tx.instant();
        self.uso.abierto = abrir;
        self.uso.menu = None;
        self.uso.canje = None;
        self.uso.puntero = None;
        self.soltar_detalle();
        self.uso.limites_vistos.clear();
        if !abrir {
            return;
        }
        tx.blur();
        for (id, enlace) in &self.enlaces {
            self.comp.reconectar(id, enlace);
        }
        self.uso.canjes.clear();
        self.uso.falla = None;
        self.uso.ahora = self.ahora_ms();
        self.poner_ventana();
        tx.request_poll();
    }

    /// El período elegido, contado desde ahora. Lo leído de otro ya no sirve.
    fn poner_ventana(&mut self) {
        let ventana = Window::last(self.uso.dias, self.ahora_ms());
        self.uso.turno += 1;
        if ventana != self.uso.ventana {
            self.uso.ventana = ventana;
            for l in self.uso.lecturas.values_mut() {
                l.resumen = None;
                l.falla = None;
            }
        }
        for l in self.uso.lecturas.values_mut() {
            l.esperando = false;
        }
        self.sumar_uso();
    }

    pub fn elegir_periodo(&mut self, dias: i64, tx: &mut Tx) {
        self.uso.menu = None;
        if self.uso.dias != dias {
            self.uso.dias = dias;
            self.poner_ventana();
            self.anotar(tx);
        }
    }

    pub fn elegir_metrica(&mut self, m: Metrica, tx: &mut Tx) {
        self.uso.menu = None;
        self.soltar_detalle();
        self.uso.puntero = None;
        if m == Metrica::Limites {
            self.uso.ahora = self.ahora_ms();
        }
        if self.uso.metrica != m {
            self.uso.metrica = m;
            self.uso.limites_vistos.clear();
            self.anotar(tx);
        }
    }

    /// Pone o saca uno de la lista de servidores. Nada: todos, o ninguno si ya estaban todos.
    pub fn alternar_equipo(&mut self, equipo: Option<&Arc<str>>, tx: &mut Tx) {
        let todos: BTreeSet<_> = self.servidores.iter().map(|s| s.0.clone()).collect();
        self.uso.equipos = match equipo {
            None if self.uso.equipos.is_none() => Some(BTreeSet::new()),
            None => None,
            Some(id) => {
                let mut quedan = self.uso.equipos.take().unwrap_or_else(|| todos.clone());
                if !quedan.remove(id) {
                    quedan.insert(id.clone());
                }
                (quedan != todos).then_some(quedan)
            }
        };
        self.sumar_uso();
        tx.request_poll();
    }

    pub fn alternar_agente(&mut self, agente: Option<Agent>, tx: &mut Tx) {
        let ocultos = &mut self.uso.ocultos;
        match agente {
            None if ocultos.is_empty() => ocultos.extend(Agent::ALL),
            None => ocultos.clear(),
            Some(a) => {
                if !ocultos.remove(&a) {
                    ocultos.insert(a);
                }
            }
        }
        self.sumar_uso();
        self.anotar(tx);
    }

    /// Los servidores elegidos, en orden: id y nombre.
    pub fn equipos_de_uso(&self) -> impl Iterator<Item = &(Arc<str>, String)> {
        self.servidores.iter().filter(|s| self.uso.elegido(&s.0))
    }

    /// Todo junto, o lo de antes mientras nadie contestó.
    pub fn sumar_uso(&mut self) {
        let mut partes = Vec::new();
        let mut falta = false;
        for (id, nombre) in self.equipos_de_uso() {
            match self.uso.lecturas.get(id).and_then(|l| l.resumen.as_ref()) {
                Some(summary) => partes.push(Reading {
                    environment: id,
                    label: nombre,
                    summary,
                }),
                None => falta |= self.falla_de_uso(id).is_none(),
            }
        }
        if partes.is_empty() && falta {
            let u = &self.uso;
            let sirve = |m: &Mostrado| m.equipos == u.equipos && m.ocultos == u.ocultos;
            if !u.mostrado.as_ref().is_some_and(sirve) {
                self.uso.mostrado = None;
            }
            return;
        }
        self.uso.mostrado = Some(Mostrado {
            ventana: self.uso.ventana.clone(),
            suma: usage::merge(&partes, &self.uso.ocultos),
            equipos: self.uso.equipos.clone(),
            ocultos: self.uso.ocultos.clone(),
        });
    }

    pub fn actualizar_uso(&mut self) {
        if self.uso.actualizando() {
            return;
        }
        let todos: Vec<_> = self.equipos_de_uso().map(|s| s.0.clone()).collect();
        if self.uso.metrica == Metrica::Limites {
            let con = |id: &Arc<str>| self.conectado(id) && self.comp.config(id).is_some();
            for id in todos.into_iter().filter(con).collect::<Vec<_>>() {
                self.uso.faltan.insert(id.clone());
                self.pedir_limites(id, true);
            }
            return;
        }
        self.poner_ventana();
        for id in todos {
            let lee = self.uso.lecturas.get(&id).and_then(|l| l.lee);
            if lee == Some(true) && self.conectado(&id) {
                self.uso.faltan.insert(id.clone());
                self.pedir_uso(id, true);
            }
        }
    }

    fn mandar_uso(
        &self,
        id: &Arc<str>,
        f: impl FnOnce(Server, &dyn Fn(Carta)) + Send + 'static,
    ) -> bool {
        let Some(enlace) = self.enlaces.get(id).cloned() else {
            return false;
        };
        let (buzon, avisar) = (self.uso.buzon.clone(), self.avisar.clone());
        std::thread::spawn(move || {
            let server = Server::new(enlace).with_patience(PACIENCIA);
            f(server, &|carta| {
                let mut b = buzon.lock().unwrap_or_else(PoisonError::into_inner);
                b.push(carta);
                drop(b);
                if let Some(avisar) = &avisar {
                    avisar();
                }
            });
        });
        true
    }

    fn pedir_uso(&mut self, id: Arc<str>, de_nuevo: bool) {
        let turno = self.uso.turno;
        let ventana = self.uso.ventana.clone();
        let config = self.comp.config(&id);
        let filtro = config.map_or(Value::Null, |c| c.settings["usageModelFilter"].clone());
        let lectura = self.uso.lecturas.entry(id.clone()).or_default();
        lectura.esperando = true;
        lectura.turno = turno;
        let puede = lectura.lee;
        let de = id.clone();
        self.mandar_uso(&id, move |server, contar| {
            let contar = |v| contar(Carta::Uso(de.clone(), turno, v));
            if puede != Some(true) {
                match server.usage_rights() {
                    Ok((lee, maneja)) => {
                        contar(Vuelta::Derechos(lee, maneja));
                        if !lee {
                            return;
                        }
                    }
                    Err(_) => return contar(Vuelta::Falla(NO_CONTO.into())),
                }
            }
            let leido = server.usage(&ventana, &filtro, de_nuevo, |p| {
                contar(Vuelta::Lectura(Box::new(p)));
            });
            if leido.is_err() {
                contar(Vuelta::Falla(NO_CONTO.into()));
            }
        });
    }

    fn pedir_limites(&mut self, id: Arc<str>, a_mano: bool) {
        self.uso
            .limites_desde
            .insert(id.clone(), self.ahora_ms() + DESCANSO);
        let de = id.clone();
        self.mandar_uso(&id, move |server, contar| {
            // Si no se pudo, quedan los de antes y su aviso llega con la configuración.
            let _ = server.refresh_limits(a_mano);
            contar(Carta::Limites(de));
        });
    }

    pub fn poll_uso(&mut self, tx: &mut Tx) -> bool {
        let llego = std::mem::take(
            &mut *self
                .uso
                .buzon
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let cambio = !llego.is_empty();
        for carta in llego {
            self.recibir_uso(carta);
        }
        if !self.uso.abierto {
            return cambio;
        }
        let ids = self.servidores.iter().map(|s| s.0.clone());
        let en_linea: BTreeSet<_> = ids.filter(|id| self.conectado(id)).collect();
        let cambiaron = en_linea != self.uso.en_linea;
        for id in &en_linea {
            let volvio = !self.uso.en_linea.contains(id);
            let turno = self.uso.turno;
            let falta = |l: &Lectura| l.turno != turno || (volvio && l.falla.is_some());
            if self.uso.lecturas.get(id).is_none_or(falta) {
                self.pedir_uso(id.clone(), false);
            }
        }
        self.uso.en_linea = en_linea.clone();
        if cambiaron {
            self.sumar_uso();
        }
        if self.uso.metrica == Metrica::Limites {
            let ahora = self.ahora_ms();
            for id in en_linea {
                let listo = self.uso.elegido(&id) && self.comp.config(&id).is_some();
                if !listo || !self.uso.limites_vistos.insert(id.clone()) {
                    continue;
                }
                if self.uso.limites_desde.get(&id).is_none_or(|d| *d <= ahora) {
                    self.pedir_limites(id, false);
                }
            }
        }
        if cambio {
            tx.request_poll();
        }
        if cambio | cambiaron {
            tx.instant();
        }
        cambio | cambiaron
    }

    /// Por qué un servidor no contó lo suyo.
    pub fn falla_de_uso(&self, id: &str) -> Option<&str> {
        let lectura = self.uso.lecturas.get(id);
        // Con algo leído se ve eso, aunque la última vez no haya contestado: se avisa y nada más.
        if let Some(l) = lectura.filter(|l| l.resumen.is_some()) {
            return l.falla.as_deref();
        }
        let mut e = self.barra.lado.environments.iter();
        match e.find(|e| *e.id == *id).map(|e| &e.link) {
            Some(Connection::Online) | None => lectura?.falla.as_deref(),
            Some(Connection::Connecting) => None,
            _ => Some("This environment is not connected."),
        }
    }

    /// `usageEnvironmentProgress`, para uno.
    fn cargando_de(&self, id: &str) -> Cargando {
        let nada = Cargando::default();
        let Some(l) = self.uso.lecturas.get(id).filter(|_| self.conectado(id)) else {
            return nada;
        };
        let todo = Cargando {
            todo: true,
            ..Cargando::default()
        };
        match &l.resumen {
            _ if l.falla.is_some() => nada,
            None => todo,
            Some(_) if self.uso.actualizando() && self.uso.metrica != Metrica::Limites => todo,
            Some(_) if !l.esperando => nada,
            Some(r) => match r.refreshing() {
                de if de.is_empty() => todo,
                de => Cargando {
                    todo: false,
                    de: de.into_iter().collect(),
                },
            },
        }
    }

    pub fn cargando_uso(&self) -> Cargando {
        let mut junto = Cargando {
            todo: self.uso.de_antes(),
            ..Cargando::default()
        };
        for (id, _) in self.equipos_de_uso() {
            let uno = self.cargando_de(id);
            junto.todo |= uno.todo;
            junto.de.extend(uno.de);
        }
        junto.de.retain(|a| self.uso.ve(*a));
        junto
    }

    /// Lo que se dice de un servidor en el menú, y si es un problema.
    pub fn estado_de_uso(&self, id: &str) -> (String, bool) {
        if self.falla_de_uso(id).is_some() {
            return ("Unavailable".into(), true);
        }
        if !self.conectado(id) {
            return ("Connecting…".into(), false);
        }
        let leido = self.uso.lecturas.get(id).and_then(|l| l.resumen.as_ref());
        let dice = match (leido, self.cargando_de(id)) {
            (None, _) => "Scanning…".into(),
            (Some(r), _) if !r.is_compatible() => "Update required".into(),
            (_, c) if c.todo => "Refreshing…".into(),
            (_, c) => match c.de.len() {
                0 => "Ready".into(),
                1 => format!("Updating {}…", c.de.iter().next().map_or("", |a| a.label())),
                n => format!("Updating {n} providers…"),
            },
        };
        (dice, false)
    }

    fn recibir_uso(&mut self, carta: Carta) {
        match carta {
            Carta::Limites(id) => {
                self.uso.faltan.remove(&id);
                self.uso.ahora = self.ahora_ms();
            }
            Carta::Canje(cuenta, dice) => {
                self.uso.canjeando.remove(&cuenta);
                self.uso.canjes.insert(cuenta, dice);
                self.uso.ahora = self.ahora_ms();
            }
            Carta::Permiso(r) => {
                self.uso.guardando = self.uso.guardando.saturating_sub(1);
                match r {
                    Err(por) => self.uso.falla = Some(por),
                    // Con el permiso puesto hay más para leer.
                    Ok(()) if self.uso.guardando == 0 => {
                        for l in self.uso.lecturas.values_mut() {
                            *l = Lectura {
                                lee: l.lee,
                                maneja: l.maneja,
                                ..Lectura::default()
                            };
                        }
                        self.uso.turno += 1;
                        self.uso.limites_vistos.clear();
                        self.uso.limites_desde.clear();
                        self.sumar_uso();
                    }
                    Ok(()) => {}
                }
            }
            Carta::Uso(id, turno, v) => {
                let al_dia = turno == self.uso.turno;
                let lectura = self.uso.lecturas.entry(id.clone()).or_default();
                let termino = match v {
                    Vuelta::Derechos(lee, maneja) => {
                        lectura.lee = Some(lee);
                        lectura.maneja = maneja;
                        if !lee && al_dia {
                            lectura.falla = Some(SIN_PERMISO.into());
                            lectura.esperando = false;
                        }
                        !lee
                    }
                    // De un período que ya no se mira.
                    _ if !al_dia => return,
                    Vuelta::Falla(por) => {
                        // Lo que se había leído sigue sirviendo.
                        lectura.falla = Some(por);
                        lectura.esperando = false;
                        true
                    }
                    Vuelta::Lectura(p) => {
                        lectura.falla = None;
                        match *p {
                            Progress::Partial(resumen) => {
                                lectura.resumen = Some(resumen);
                                false
                            }
                            Progress::Done(resumen) => {
                                lectura.resumen = Some(resumen);
                                lectura.esperando = false;
                                true
                            }
                        }
                    }
                };
                if termino {
                    self.uso.faltan.remove(&id);
                }
                self.sumar_uso();
            }
        }
    }

    /// Los agentes por los que hay que preguntar antes de leerlos, con su servidor.
    pub fn permisos_de_uso(&self) -> Vec<(Arc<str>, Ask)> {
        let mut todos = Vec::new();
        for (id, _) in self.equipos_de_uso() {
            let (Some(l), Some(c)) = (self.uso.lecturas.get(id), self.comp.config(id)) else {
                continue;
            };
            if let (true, Some(resumen)) = (l.maneja, &l.resumen) {
                todos.extend(resumen.unanswered(&c).into_iter().map(|a| (id.clone(), a)));
            }
        }
        todos
    }

    pub fn responder_permisos(&mut self, permitir: bool) {
        if self.uso.guardando > 0 {
            return;
        }
        self.uso.falla = None;
        for (id, ask) in self.permisos_de_uso() {
            let Some(config) = self.comp.config(&id) else {
                continue;
            };
            let si = permitir && !self.uso.negados.contains(&clave_de_permiso(&id, &ask));
            let como = config.settings["providerInstances"][&ask.instance].clone();
            let mandado = self.mandar_uso(&id, move |server, contar| {
                let r = server.allow_usage(&ask, &como, si);
                contar(Carta::Permiso(r.map_err(|f| motivo(&f))));
            });
            self.uso.guardando += usize::from(mandado);
        }
    }

    /// Las computadoras elegidas, con su configuración, para juntar los límites.
    pub fn con_lugares<R>(&self, f: impl FnOnce(&[Place]) -> R) -> R {
        let configs: Vec<(&str, &str, Arc<Config>)> = self
            .equipos_de_uso()
            .filter_map(|(id, nombre)| Some((&**id, &**nombre, self.comp.config(id)?)))
            .collect();
        let lugares: Vec<Place> = configs
            .iter()
            .map(|(environment, label, config)| Place {
                environment,
                label,
                config,
            })
            .collect();
        f(&lugares)
    }

    pub fn soltar_detalle(&mut self) {
        self.uso.detalle = None;
        self.uso.sobre_globo = false;
    }

    /// El puntero entra o sale de la barra de una cuenta.
    pub fn sobre_cuenta(&mut self, cuenta: &str, tope: &(Kind, String), entra: bool) {
        let es = |d: &Detalle| d.cuenta == cuenta && d.tope == *tope;
        let mismo = self.uso.detalle.as_ref().is_some_and(es);
        if entra {
            if !mismo {
                self.mirar_cuenta(cuenta, tope, false);
            }
        } else if mismo && !self.uso.sobre_globo {
            self.soltar_si_no_es_fijo();
        }
    }

    pub fn sobre_globo(&mut self, entra: bool) {
        self.uso.sobre_globo = entra;
        if !entra {
            self.soltar_si_no_es_fijo();
        }
    }

    fn soltar_si_no_es_fijo(&mut self) {
        if self.uso.detalle.as_ref().is_some_and(|d| !d.fijo) {
            self.soltar_detalle();
        }
    }

    /// Con un clic queda abierto, y con otro se cierra.
    pub fn tocar_cuenta(&mut self, cuenta: &str, tope: &(Kind, String)) {
        let es = |d: &Detalle| d.cuenta == cuenta && d.tope == *tope && d.fijo;
        match self.uso.detalle.as_ref().is_some_and(es) {
            true => self.soltar_detalle(),
            false => self.mirar_cuenta(cuenta, tope, true),
        }
    }

    fn mirar_cuenta(&mut self, cuenta: &str, tope: &(Kind, String), fijo: bool) {
        self.uso.sobre_globo = false;
        self.uso.detalle = Some(Detalle {
            cuenta: cuenta.into(),
            tope: tope.clone(),
            fijo,
            correo_a_la_vista: false,
        });
    }

    pub fn puede_canjear(&self, entorno: &str) -> bool {
        self.uso.lecturas.get(entorno).is_some_and(|l| l.maneja)
    }

    pub fn responder_canje(&mut self, si: bool) {
        let Some((cuenta, canje)) = self.uso.canje.take().filter(|_| si) else {
            return;
        };
        if self.uso.canjeando.contains(&cuenta) {
            return;
        }
        self.uso.canjes.remove(&cuenta);
        let id: Arc<str> = canje.redeem.environment.as_str().into();
        let de = cuenta.clone();
        let mandado = self.mandar_uso(&id, move |server, contar| {
            let dice = match server.redeem(&canje.redeem) {
                Ok(dice) => dice,
                // Pudo haberse gastado: no se dice que no pasó nada.
                Err(t3_actions::Failure::Cut | t3_actions::Failure::Uncertain(_)) => {
                    "The connection dropped. Refresh before trying again.".into()
                }
                Err(f) => motivo(&f),
            };
            contar(Carta::Canje(de, dice));
        });
        if mandado {
            self.uso.canjeando.insert(cuenta);
        }
    }

    /// Lo de adentro primero.
    pub fn escape_en_uso(&mut self, tx: &mut Tx) {
        if self.uso.menu.take().is_some() {
            return;
        }
        if self.uso.detalle.is_some() {
            return self.soltar_detalle();
        }
        if !tx.key_repeat() {
            self.abrir_uso(false, tx);
        }
    }
}

const NO_CONTO: &str = "This environment could not report usage.";
const SIN_PERMISO: &str = "This connection does not have access to diagnostics and usage.";

pub fn clave_de_permiso(equipo: &str, ask: &Ask) -> String {
    format!("{equipo}/{}", ask.instance)
}

/// Con la ventana abierta, ninguna tecla llega a la app. `None`: no es para acá.
pub fn tecla(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    let m = ev.mods;
    if ev.key == Key::Command('u') && !m.shift && !m.alt && !m.ctrl {
        if !tx.key_repeat() {
            s.abrir_uso(!s.uso.abierto, tx);
        }
        return Some(true);
    }
    if !s.uso.abierto {
        return None;
    }
    if s.uso.canje.is_some() || tx.key_repeat() {
        return Some(false);
    }
    let metrica = match ev.key {
        Key::Text(ref k) if k == "c" => Some(Metrica::Costo),
        Key::Text(ref k) if k == "t" => Some(Metrica::Tokens),
        Key::Text(ref k) if k == "l" => Some(Metrica::Limites),
        _ => None,
    };
    if let Some(metrica) = metrica.filter(|_| !m.shift && !m.alt && !m.ctrl) {
        s.elegir_metrica(metrica, tx);
        return Some(true);
    }
    // Los dos primeros con Shift y los otros con Option: ⌘⇧3 y ⌘⇧4 son las capturas de macOS.
    let dias = match (ev.key.clone(), m.shift, m.alt) {
        (Key::Command('1' | '!'), true, false) => Some(1),
        (Key::Command('2' | '@' | '"'), true, false) => Some(7),
        (Key::Command('3'), false, true) => Some(30),
        (Key::Command('4'), false, true) => Some(90),
        _ => None,
    };
    if let Some(dias) = dias {
        if s.uso.metrica != Metrica::Limites {
            s.elegir_periodo(dias, tx);
        }
        return Some(true);
    }
    Some(false)
}
