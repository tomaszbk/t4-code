//! Lo que se le puede hacer a un hilo desde la barra: fijar, posponer, cerrar, marcar como no leído,
//! renombrar y archivar.
//!
//! Este archivo es el estado y las reglas; se dibuja en `barra_acciones_ver.rs`, y cuándo se da por
//! visto el hilo abierto está en `barra_acciones_visita.rs`. Comportamiento de T3 Code (MIT):
//! `apps/web/src/components/{threadActionMenu.logic.ts,Sidebar.tsx,CustomSnoozeDialog.tsx}` y
//! `sidebar/SidebarThreadRow.tsx`.
//!
//! Como en T3, la fila cambia cuando el servidor lo confirma: si dice que no, no hay nada que
//! deshacer. La excepción es el nombre, que se muestra apenas se escribe y vuelve si falla.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::{Key, KeyEvent, TextEdit, Tx, WakeKey, Waker};
use t3_actions::snooze::{self, Preset, Unit};
use t3_actions::{Failure, Server};
use t3_state::LinkState;
use t3_state::sidebar::{Row, Section, ThreadKey};

use crate::app::App;
use crate::barra::{self, Fila};
use crate::barra_acciones_visita::{Envio, Toca, Visita};

/// El campo del nombre, en la fila.
pub const RENOMBRAR: &str = "renombrar-hilo";
pub const CANTIDAD: &str = "pausa-cantidad";
pub const HORA: &str = "pausa-hora";
const DESPERTAR: WakeKey = WakeKey::new(0x7434_0020);
/// Cuánto espera cada acción a que vuelva la red.
const PACIENCIA: Duration = Duration::from_secs(10);
/// Segundos que queda a la vista una falla, y la oferta de deshacer (`scheduleExpiry` de T3).
const CARTEL: f64 = 8.0;
const DESHACER: f64 = 5.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accion {
    Fijar,
    Desfijar,
    /// Hasta cuándo, en milisegundos desde 1970.
    Posponer(i64),
    Despertar,
    Cerrar,
    Reabrir,
    NoLeido,
    Renombrar(String),
    Archivar,
    Desarchivar,
    Visitar(Envio),
    /// Descarta el aviso de que volvió de una pausa.
    Enterado(i64),
    /// En la PC del servidor. No es del hilo, pero se pide y falla igual que lo demás.
    AbrirCarpeta {
        carpeta: String,
        programa: &'static str,
    },
}

impl Accion {
    fn hacer(&self, s: &Server, hilo: &str) -> Result<(), Failure> {
        match self {
            Accion::Fijar => s.pin(hilo),
            Accion::Desfijar => s.unpin(hilo),
            Accion::Posponer(hasta) => s.snooze(hilo, *hasta),
            Accion::Despertar => s.wake(hilo),
            Accion::Cerrar => s.settle(hilo),
            Accion::Reabrir => s.unsettle(hilo),
            Accion::NoLeido => s.mark_unread(hilo),
            Accion::Renombrar(nombre) => s.rename(hilo, nombre),
            Accion::Archivar => s.archive(hilo),
            Accion::Desarchivar => s.unarchive(hilo),
            Accion::Visitar(e) => s.visit(hilo, e.at, e.abierto),
            Accion::Enterado(at) => s.visit(hilo, *at, false),
            Accion::AbrirCarpeta { carpeta, programa } => return s.open_in(carpeta, programa),
        }
        .map(drop)
    }

    /// Los títulos de los avisos de T3. `None`: no hace falta molestar.
    fn fallo(&self) -> Option<&'static str> {
        Some(match self {
            Accion::Fijar => "Failed to pin thread",
            Accion::Desfijar => "Failed to unpin thread",
            Accion::Posponer(_) => "Failed to snooze thread",
            Accion::Despertar => "Failed to wake thread",
            Accion::Cerrar => "Failed to settle thread",
            Accion::Reabrir => "Failed to un-settle thread",
            Accion::NoLeido => "Could not mark thread unread",
            Accion::Renombrar(_) => "Failed to rename thread",
            Accion::Archivar => "Failed to archive thread",
            Accion::Desarchivar => "Failed to restore thread",
            Accion::AbrirCarpeta { .. } => "Could not open the folder",
            Accion::Visitar(_) | Accion::Enterado(_) => return None,
        })
    }
}

/// Por qué no, en pocas palabras. El texto del servidor se usa si se entiende.
fn motivo(f: &Failure) -> String {
    let raro = [
        "environment",
        "linked",
        "peer",
        "route",
        "invariant",
        "orchestration",
        "projection",
        "{",
    ];
    match f {
        Failure::Offline => "Not connected. Nothing changed.".into(),
        Failure::Refused(r) => {
            let dice = r.message.lines().next().unwrap_or("").trim();
            let corto = dice.len() <= 140 && dice.contains(' ');
            match corto && !raro.iter().any(|p| dice.to_lowercase().contains(p)) {
                true => dice.to_owned(),
                false => "The server did not accept the change.".into(),
            }
        }
        Failure::Uncertain(_) | Failure::Cut => {
            "The connection dropped. Check the thread before trying again.".into()
        }
        Failure::NotAllowed(por) => por.clone(),
        Failure::Wire(_) => "The server did not answer.".into(),
    }
}

/// Lo que hace un renglón del menú.
#[derive(Debug, Clone, PartialEq)]
pub enum Hace {
    Pedir(Accion),
    /// Abre las opciones de tiempo al costado.
    Pausas,
    Preajuste(Preset),
    AMedida,
    Renombrar,
    /// Se da por enterado de que volvió de una pausa.
    Enterado,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Renglon {
    pub dice: String,
    /// A la derecha, en gris.
    pub detalle: String,
    pub apagado: bool,
    /// Lleva una raya arriba.
    pub raya: bool,
    pub hace: Hace,
}

fn renglon(dice: &str, hace: Hace) -> Renglon {
    Renglon {
        dice: dice.into(),
        detalle: String::new(),
        apagado: false,
        raya: false,
        hace,
    }
}

/// El menú de una fila (`buildSidebarThreadMenuItems`), sin lo que T4 no hace todavía.
/// `solo_mira`: la sesión no puede escribir. `hallada`: es un resultado de búsqueda.
pub fn menu_de_fila(r: &Row, solo_mira: bool, hallada: bool) -> Vec<Renglon> {
    use Hace::Pedir;
    let mut m = vec![
        match r.pinned {
            true => renglon("Unpin", Pedir(Accion::Desfijar)),
            false => renglon("Pin", Pedir(Accion::Fijar)),
        },
        match r.section {
            Section::Snoozed => renglon("Wake", Pedir(Accion::Despertar)),
            _ => Renglon {
                apagado: !r.can.snooze,
                ..renglon("Snooze", Hace::Pausas)
            },
        },
        match r.section {
            Section::Settled => renglon("Un-settle", Pedir(Accion::Reabrir)),
            _ => renglon("Settle", Pedir(Accion::Cerrar)),
        },
    ];
    if r.can.unread {
        m.push(renglon("Mark unread", Pedir(Accion::NoLeido)));
    }
    m.push(Renglon {
        raya: true,
        apagado: hallada,
        ..renglon("Rename…", Hace::Renombrar)
    });
    m.push(Renglon {
        raya: true,
        apagado: !r.can.archive,
        ..renglon("Archive", Pedir(Accion::Archivar))
    });
    for r in &mut m {
        r.apagado |= solo_mira;
    }
    m
}

/// Las opciones de tiempo. `volvio`: el hilo muestra Woke, y se puede descartar.
pub fn menu_de_pausa(tiempos: &[Preset], volvio: bool) -> Vec<Renglon> {
    let mut m = Vec::new();
    if volvio {
        m.push(renglon("Dismiss Woke notification", Hace::Enterado));
    }
    m.extend(tiempos.iter().enumerate().map(|(i, p)| Renglon {
        detalle: p.when.clone(),
        raya: volvio && i == 0,
        ..renglon(&p.label, Hace::Preajuste(p.clone()))
    }));
    m.push(Renglon {
        raya: !m.is_empty(),
        ..renglon("Custom…", Hace::AMedida)
    });
    m
}

/// De dónde cuelga el menú.
#[derive(Debug, Clone, PartialEq)]
pub enum Donde {
    /// Donde se hizo clic.
    Punto([f32; 2]),
    /// De la fila, si se abrió con el teclado.
    Fila,
    /// Del botón de posponer.
    Boton,
}

#[derive(Debug, Clone)]
pub struct Menu {
    pub key: ThreadKey,
    pub donde: Donde,
    pub renglones: Vec<Renglon>,
    pub mirado: Option<usize>,
    /// Las opciones de tiempo abiertas al costado, y la mirada.
    pub costado: Option<(Vec<Renglon>, Option<usize>)>,
    hallada: bool,
    /// Se armó sin los ajustes del servidor, que todavía no habían llegado.
    a_ciegas: bool,
}

fn util(m: &[Renglon], desde: Option<usize>, paso: isize) -> Option<usize> {
    let n = m.len() as isize;
    let desde = match desde {
        Some(d) => d as isize,
        None if paso > 0 => -1,
        None => n,
    };
    (1..=n)
        .map(|i| (desde + i * paso).rem_euclid(n) as usize)
        .find(|i| !m[*i].apagado)
}

/// Mueve lo mirado. `true` si la tecla era para eso.
fn mover(m: &[Renglon], mirado: &mut Option<usize>, k: &Key) -> bool {
    *mirado = match k {
        Key::Down => util(m, *mirado, 1),
        Key::Up => util(m, *mirado, -1),
        Key::Home => util(m, None, 1),
        Key::End => util(m, None, -1),
        _ => return false,
    };
    true
}

/// El nombre que se está escribiendo.
pub struct Nombre {
    pub key: ThreadKey,
    pub texto: TextEdit,
    viejo: String,
}

/// Un nombre ya mandado, que se muestra hasta que lo confirme el servidor.
struct Puesto {
    viejo: String,
    nuevo: String,
    /// Aceptado: si no llega nunca, se deja de mostrar.
    hasta: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    Fecha,
    Duracion,
}

/// "Custom snooze".
pub struct AMedida {
    pub key: ThreadKey,
    pub modo: Modo,
    pub fecha: jiff::civil::Date,
    /// El mes que muestra el calendario, si está abierto.
    pub mes: Option<jiff::civil::Date>,
    pub hora: TextEdit,
    pub cantidad: TextEdit,
    pub unidad: Unit,
    pub falla: Option<&'static str>,
}

fn local(ms: i64) -> jiff::Zoned {
    jiff::Timestamp::from_millisecond(ms)
        .unwrap_or_default()
        .to_zoned(jiff::tz::TimeZone::system())
}

pub fn hoy(ms: i64) -> jiff::civil::Date {
    local(ms).date()
}

impl AMedida {
    fn nuevo(key: ThreadKey, ahora: i64) -> Self {
        let en_una_hora = local(ahora + 3_600_000);
        Self {
            key,
            modo: Modo::Fecha,
            fecha: en_una_hora.date(),
            mes: None,
            hora: TextEdit::new(en_una_hora.strftime("%H:%M").to_string()),
            cantidad: TextEdit::new("2"),
            unidad: Unit::Hours,
            falla: None,
        }
    }

    fn hasta(&self, ahora: i64) -> Result<i64, &'static str> {
        match self.modo {
            Modo::Fecha => {
                let hora = self.hora.text.trim();
                // `9:30` también vale.
                let hora = match hora.find(':') {
                    Some(1) => format!("0{hora}"),
                    _ => hora.to_owned(),
                };
                snooze::at_date(&self.fecha.to_string(), &hora, ahora)
                    .ok_or("Choose a valid date and time in the future.")
            }
            Modo::Duracion => snooze::after(&self.cantidad.text, self.unidad, ahora)
                .ok_or("Enter a positive duration."),
        }
    }
}

/// Algo que no se pudo hacer.
pub struct Cartel {
    pub id: u64,
    pub titulo: &'static str,
    pub detalle: String,
    hasta: f64,
}

struct Tarea {
    id: u64,
    hilo: Arc<str>,
    accion: Accion,
}

/// Algo pedido que todavía no volvió.
struct Curso {
    id: u64,
    key: ThreadKey,
    accion: Accion,
    /// A dónde ir si el hilo abierto deja la lista.
    siguiente: Option<ThreadKey>,
}

/// El hilo recién archivado, para deshacerlo, y si era el que estaba abierto.
struct Archivado {
    key: ThreadKey,
    abierto: bool,
    hasta: f64,
}

type Vueltas = Arc<Mutex<Vec<(u64, Result<(), String>)>>>;

#[derive(Default)]
pub struct Acciones {
    pub menu: Option<Menu>,
    pub medida: Option<AMedida>,
    pub nombre: Option<Nombre>,
    /// La fila bajo el puntero.
    pub encima: Option<ThreadKey>,
    pub carteles: Vec<Cartel>,
    archivado: Option<Archivado>,
    puestos: HashMap<ThreadKey, Puesto>,
    /// Uno por servidor: las acciones van de a una y en orden.
    obreros: HashMap<Arc<str>, Sender<Tarea>>,
    vueltas: Vueltas,
    en_curso: Vec<Curso>,
    visita: Option<Visita>,
    numero: u64,
    dibujos: Cell<u64>,
    /// En las pruebas las acciones quedan en curso y la respuesta la da la prueba.
    #[cfg(test)]
    pub a_mano: bool,
}

/// Con qué decidir si una fila cambió: lo que este archivo le agrega.
#[derive(Hash)]
pub struct Version(bool, bool, u64, Option<String>);

impl Acciones {
    pub fn renombrando(&self, key: &ThreadKey) -> Option<&TextEdit> {
        let n = self.nombre.as_ref().filter(|n| n.key == *key)?;
        Some(&n.texto)
    }

    /// Los botones se ven con el puntero encima, o con su menú abierto.
    pub fn con_botones(&self, key: &ThreadKey) -> bool {
        self.encima.as_ref() == Some(key) || self.con_menu_de_boton(key)
    }

    fn con_menu_de_boton(&self, key: &ThreadKey) -> bool {
        let m = self.menu.as_ref();
        m.is_some_and(|m| m.key == *key && m.donde == Donde::Boton)
    }

    pub fn titulo_puesto(&self, key: &ThreadKey) -> Option<&str> {
        self.puestos.get(key).map(|p| p.nuevo.as_str())
    }

    pub fn version(&self, key: &ThreadKey) -> Version {
        // Mientras se escribe la fila se rehace siempre: el cursor también se mueve.
        let escribe = self.renombrando(key).map_or(0, |_| {
            self.dibujos.set(self.dibujos.get() + 1);
            self.dibujos.get()
        });
        Version(
            self.encima.as_ref() == Some(key),
            self.con_menu_de_boton(key),
            escribe,
            self.titulo_puesto(key).map(str::to_owned),
        )
    }

    pub fn se_puede_deshacer(&self) -> bool {
        self.archivado.is_some()
    }

    fn cartel(&mut self, titulo: &'static str, detalle: String, reloj: f64) {
        self.carteles.retain(|c| c.titulo != titulo);
        self.numero += 1;
        self.carteles.push(Cartel {
            id: self.numero,
            titulo,
            detalle,
            hasta: reloj + CARTEL,
        });
    }

    /// Un servidor que se sacó.
    pub fn olvidar(&mut self, entorno: &Arc<str>) {
        let otro = |k: &ThreadKey| k.environment != *entorno;
        self.obreros.remove(entorno);
        self.en_curso.retain(|c| otro(&c.key));
        self.puestos.retain(|k, _| otro(k));
        self.menu = self.menu.take().filter(|m| otro(&m.key));
        self.medida = self.medida.take().filter(|m| otro(&m.key));
        self.nombre = self.nombre.take().filter(|n| otro(&n.key));
        self.archivado = self.archivado.take().filter(|a| otro(&a.key));
        self.visita = self.visita.take().filter(|v| otro(&v.key));
    }

    /// Contesta lo más viejo que esté en curso.
    #[cfg(test)]
    pub fn contestar(&mut self, como: Result<(), &str>) -> (ThreadKey, Accion) {
        let c = &self.en_curso[0];
        let como = como.map_err(str::to_owned);
        self.vueltas.lock().unwrap().push((c.id, como));
        (c.key.clone(), c.accion.clone())
    }

    #[cfg(test)]
    pub fn pedidas(&self) -> Vec<Accion> {
        self.en_curso.iter().map(|c| c.accion.clone()).collect()
    }
}

/// El hilo que sigue en la barra, salteando los pausados y los cerrados y dando la vuelta.
fn siguiente(filas: &[Fila], key: &ThreadKey) -> Option<ThreadKey> {
    let hilos: Vec<_> = filas.iter().filter_map(Fila::hilo).collect();
    let desde = hilos.iter().position(|r| r.key == *key)?;
    let (antes, despues) = hilos.split_at(desde);
    despues
        .iter()
        .skip(1)
        .chain(antes)
        .find(|r| !matches!(r.section, Section::Snoozed | Section::Settled))
        .map(|r| r.key.clone())
}

fn trabajar(server: Server, vueltas: Vueltas, avisar: Waker) -> std::io::Result<Sender<Tarea>> {
    let (poner, tareas) = channel::<Tarea>();
    std::thread::Builder::new()
        .name("t4-acciones".into())
        .spawn(move || {
            for t in tareas {
                let como = t.accion.hacer(&server, &t.hilo).map_err(|f| motivo(&f));
                let mut v = vueltas.lock().unwrap_or_else(PoisonError::into_inner);
                v.push((t.id, como));
                drop(v);
                avisar();
            }
        })?;
    Ok(poner)
}

impl App {
    fn tiempos(&self, entorno: &Arc<str>) -> (Vec<Preset>, bool) {
        let ajustes = self.comp.ajustes(entorno);
        let hay = ajustes.is_some();
        let ajustes = ajustes.unwrap_or_default();
        (snooze::presets(&ajustes, self.ahora_ms(), false), !hay)
    }

    /// Abre el menú de una fila. `desde` es dónde se hizo clic; sin eso, lo abrió el teclado.
    pub fn abrir_menu_de_hilo(&mut self, key: &ThreadKey, desde: Option<[f32; 2]>, tx: &mut Tx) {
        let Some(r) = self.barra.fila_de(key).cloned() else {
            return;
        };
        // Los ajustes del servidor traen las opciones de tiempo.
        if let Some(l) = self.enlaces.get(&key.environment) {
            self.comp.reconectar(&key.environment, l);
        }
        let hallada = !self.barra.buscar.text.trim().is_empty();
        let renglones = menu_de_fila(&r, self.comp.solo_mira(&key.environment), hallada);
        let mirado = desde.is_none().then(|| util(&renglones, None, 1)).flatten();
        self.barra.cursor = Some(barra::clave(key));
        self.acciones.nombre = None;
        self.acciones.menu = Some(Menu {
            key: key.clone(),
            donde: desde.map_or(Donde::Fila, Donde::Punto),
            renglones,
            mirado,
            costado: None,
            hallada,
            a_ciegas: false,
        });
        tx.request_poll();
    }

    /// El menú del botón de posponer.
    pub fn abrir_menu_de_pausa(&mut self, key: &ThreadKey, tx: &mut Tx) {
        let Some(r) = self.barra.fila_de(key).cloned() else {
            return;
        };
        if let Some(l) = self.enlaces.get(&key.environment) {
            self.comp.reconectar(&key.environment, l);
        }
        let (tiempos, a_ciegas) = self.tiempos(&key.environment);
        self.acciones.menu = Some(Menu {
            key: key.clone(),
            donde: Donde::Boton,
            renglones: menu_de_pausa(&tiempos, volvio(&r)),
            mirado: None,
            costado: None,
            hallada: false,
            a_ciegas,
        });
        tx.request_poll();
    }

    pub fn cerrar_menu_de_hilo(&mut self, tx: &mut Tx) {
        self.acciones.menu = None;
        tx.focus(barra::LISTA, false);
    }

    /// El puntero pasó por un renglón. `costado`: del menú de tiempos.
    pub fn mirar_renglon(&mut self, n: usize, costado: bool, tx: &mut Tx) {
        let Some(m) = &mut self.acciones.menu else {
            return;
        };
        if costado {
            if let Some((_, mirado)) = &mut m.costado {
                *mirado = Some(n);
            }
            return;
        }
        m.mirado = Some(n);
        let r = &m.renglones[n];
        if r.hace == Hace::Pausas && !r.apagado {
            self.abrir_costado(false, tx);
        } else {
            m.costado = None;
        }
    }

    fn abrir_costado(&mut self, con_teclado: bool, tx: &mut Tx) {
        let Some(key) = self.acciones.menu.as_ref().map(|m| m.key.clone()) else {
            return;
        };
        let (tiempos, a_ciegas) = self.tiempos(&key.environment);
        let Some(m) = &mut self.acciones.menu else {
            return;
        };
        if m.costado.is_none() {
            let renglones = menu_de_pausa(&tiempos, false);
            m.costado = Some((renglones, None));
            m.a_ciegas = a_ciegas;
        }
        if let (true, Some((r, mirado))) = (con_teclado, &mut m.costado) {
            *mirado = util(r, None, 1);
        }
        tx.request_poll();
    }

    pub fn elegir_accion(&mut self, n: usize, costado: bool, tx: &mut Tx) {
        let Some(m) = &self.acciones.menu else { return };
        let de = match (costado, &m.costado) {
            (false, _) => &m.renglones,
            (true, Some((r, _))) => r,
            (true, None) => return,
        };
        let Some(r) = de.get(n).filter(|r| !r.apagado) else {
            return;
        };
        let (key, hace) = (m.key.clone(), r.hace.clone());
        if hace == Hace::Pausas {
            self.abrir_costado(true, tx);
            return;
        }
        self.cerrar_menu_de_hilo(tx);
        match hace {
            Hace::Pausas => {}
            Hace::Pedir(a) => self.hacer_con(&key, a),
            Hace::Renombrar => self.renombrar(&key, tx),
            Hace::Enterado => self.darse_por_enterado(&key),
            Hace::Preajuste(p) => match snooze::pick(&p, self.ahora_ms()) {
                Some(hasta) => self.hacer_con(&key, Accion::Posponer(hasta)),
                None => self.acciones.cartel(
                    "Could not snooze thread",
                    "That snooze time has passed. Choose another time.".into(),
                    self.reloj,
                ),
            },
            Hace::AMedida => {
                self.acciones.medida = Some(AMedida::nuevo(key, self.ahora_ms()));
                tx.focus_when_shown(HORA, false);
            }
        }
    }

    fn darse_por_enterado(&mut self, key: &ThreadKey) {
        let ahora = self.ahora_ms();
        let visto = self.lista.as_ref().and_then(|l| l.seen(key, ahora));
        let at = visto.and_then(|v| v.woke).unwrap_or(ahora);
        self.hacer_con(key, Accion::Enterado(at));
    }

    /// Un clic abre el hilo; dos, sobre su fila, le cambian el nombre.
    pub fn tocar_fila(&mut self, key: &ThreadKey, tx: &mut Tx) {
        let hallada = !self.barra.buscar.text.trim().is_empty();
        if tx.press_clicks() == 2 && self.activo.as_ref() == Some(key) && !hallada {
            self.renombrar(key, tx);
        } else {
            self.abrir(key, tx);
        }
    }

    // ---- posponer hasta otro momento ----

    pub fn cerrar_medida(&mut self, tx: &mut Tx) {
        self.acciones.medida = None;
        tx.focus(barra::LISTA, false);
    }

    pub fn aceptar_medida(&mut self, tx: &mut Tx) {
        let ahora = self.ahora_ms();
        let Some(m) = &mut self.acciones.medida else {
            return;
        };
        match m.hasta(ahora) {
            Err(por) => m.falla = Some(por),
            Ok(hasta) => {
                let key = m.key.clone();
                self.cerrar_medida(tx);
                self.hacer_con(&key, Accion::Posponer(hasta));
            }
        }
    }

    // ---- renombrar ----

    pub fn renombrar(&mut self, key: &ThreadKey, tx: &mut Tx) {
        let Some(r) = self.barra.fila_de(key) else {
            return;
        };
        if self.comp.solo_mira(&key.environment) {
            return;
        }
        let viejo = r.title.clone();
        let puesto = self.acciones.titulo_puesto(key).unwrap_or(&viejo);
        let mut texto = TextEdit::new(puesto);
        texto.set_selection(0, texto.text.len());
        self.acciones.nombre = Some(Nombre {
            key: key.clone(),
            texto,
            viejo,
        });
        tx.focus_when_shown(RENOMBRAR, false);
    }

    /// Intro, o salir del campo.
    pub fn confirmar_nombre(&mut self) {
        let Some(n) = self.acciones.nombre.take() else {
            return;
        };
        let nuevo = n.texto.text.trim().to_owned();
        if nuevo.is_empty() {
            let dice = "Thread title cannot be empty";
            self.acciones.cartel(dice, String::new(), self.reloj);
            return;
        }
        if nuevo == n.viejo.trim() {
            return;
        }
        self.acciones.puestos.insert(
            n.key.clone(),
            Puesto {
                viejo: n.viejo,
                nuevo: nuevo.clone(),
                hasta: None,
            },
        );
        self.hacer_con(&n.key, Accion::Renombrar(nuevo));
    }

    // ---- pedir y contestar ----

    /// Le pide algo al servidor del hilo. Sin conexión no espera: lo dice.
    pub fn hacer_con(&mut self, key: &ThreadKey, accion: Accion) {
        let repetida = |c: &Curso| c.key == *key && c.accion == accion;
        if self.acciones.en_curso.iter().any(repetida) {
            return;
        }
        let abierto = self.activo.as_ref() == Some(key);
        let siguiente = matches!(accion, Accion::Cerrar | Accion::Posponer(_))
            .then(|| siguiente(&self.barra.filas, key))
            .flatten()
            .filter(|_| abierto);
        self.acciones.numero += 1;
        let id = self.acciones.numero;
        self.acciones.en_curso.push(Curso {
            id,
            key: key.clone(),
            accion: accion.clone(),
            siguiente,
        });
        #[cfg(test)]
        if self.acciones.a_mano {
            return;
        }
        if !self.mandar(id, key, accion) {
            let vueltas = &self.acciones.vueltas;
            let mut v = vueltas.lock().unwrap_or_else(PoisonError::into_inner);
            v.push((id, Err(motivo(&Failure::Offline))));
        }
    }

    fn mandar(&mut self, id: u64, key: &ThreadKey, accion: Accion) -> bool {
        let Some(l) = self.enlaces.get(&key.environment) else {
            return false;
        };
        if !matches!(l.state(), LinkState::Connected) {
            return false;
        }
        let a = &mut self.acciones;
        if !a.obreros.contains_key(&key.environment) {
            let server = Server::new(l.clone()).with_patience(PACIENCIA);
            let avisar = self.avisar.clone().unwrap_or_else(|| Arc::new(|| {}));
            let Ok(o) = trabajar(server, a.vueltas.clone(), avisar) else {
                return false;
            };
            a.obreros.insert(key.environment.clone(), o);
        }
        let hilo = key.thread.clone();
        let tarea = Tarea { id, hilo, accion };
        a.obreros[&key.environment].send(tarea).is_ok()
    }

    fn contestaron(&mut self, c: Curso, como: Result<(), String>, tx: &mut Tx) {
        let salio = como.is_ok();
        if let Accion::Visitar(e) = &c.accion {
            if let Some(v) = self.acciones.visita.as_mut().filter(|v| v.key == c.key) {
                v.contesto(e, salio);
            }
            return;
        }
        if let (Err(por), Some(titulo)) = (como, c.accion.fallo()) {
            self.acciones.cartel(titulo, por, self.reloj);
        }
        let abierto = self.activo.as_ref() == Some(&c.key);
        match c.accion {
            Accion::Renombrar(nuevo) => {
                let puestos = &mut self.acciones.puestos;
                if let Some(p) = puestos.get_mut(&c.key).filter(|p| p.nuevo == nuevo) {
                    if salio {
                        p.hasta = Some(self.reloj + DESHACER);
                    } else {
                        puestos.remove(&c.key);
                    }
                }
            }
            // T3 pasa al que sigue, si mientras tanto no se abrió otro.
            Accion::Cerrar | Accion::Posponer(_) if salio && abierto => {
                self.pasar_a(c.siguiente, tx)
            }
            Accion::Archivar if salio => {
                self.acciones.archivado = Some(Archivado {
                    key: c.key,
                    abierto,
                    hasta: self.reloj + DESHACER,
                });
                if abierto {
                    self.pasar_a(None, tx);
                }
            }
            _ => {}
        }
    }

    fn pasar_a(&mut self, key: Option<ThreadKey>, tx: &mut Tx) {
        match key {
            Some(k) if self.devices.abierta => self.poner_activo(k),
            Some(k) => self.abrir(&k, tx),
            None => self.activo = None,
        }
        self.anotar(tx);
    }

    /// Trae de vuelta lo recién archivado.
    pub fn deshacer_archivado(&mut self, tx: &mut Tx) {
        let Some(a) = self.acciones.archivado.take() else {
            return;
        };
        self.hacer_con(&a.key, Accion::Desarchivar);
        if a.abierto && self.activo.is_none() {
            self.poner_activo(a.key);
        }
        self.anotar(tx);
    }

    /// Si la persona mira el hilo abierto, que el servidor lo sepa.
    fn mirar_visita(&mut self, tx: &mut Tx) -> Option<f64> {
        let Some(key) = self.activo.clone() else {
            self.acciones.visita = None;
            return None;
        };
        if self.acciones.visita.as_ref().is_none_or(|v| v.key != key) {
            self.acciones.visita = Some(Visita::nueva(key.clone()));
        }
        if !self.viendo(&key) {
            return None;
        }
        let l = self.enlaces.get(&key.environment)?;
        if !matches!(l.state(), LinkState::Connected) {
            return None;
        }
        let (conexion, ahora) = (u64::from(l.connections()), self.ahora_ms());
        let visto = self.lista.as_ref()?.seen(&key, ahora)?;
        match self.acciones.visita.as_mut()?.mirar(visto, conexion, ahora) {
            Toca::Nada => None,
            Toca::Esperar(ms) => Some(ms as f64 / 1000.0),
            Toca::Mandar(e) => {
                self.hacer_con(&key, Accion::Visitar(e));
                tx.request_poll();
                None
            }
        }
    }

    /// `true` si cambió algo de lo que se ve.
    pub fn poll_acciones(&mut self, tx: &mut Tx) -> bool {
        let vueltas = {
            let v = &self.acciones.vueltas;
            std::mem::take(&mut *v.lock().unwrap_or_else(PoisonError::into_inner))
        };
        let mut cambio = false;
        for (id, como) in vueltas {
            let en = self.acciones.en_curso.iter().position(|c| c.id == id);
            if let Some(n) = en {
                let c = self.acciones.en_curso.remove(n);
                self.contestaron(c, como, tx);
                cambio = true;
            }
        }
        cambio |= self.completar_menu();
        let espera = self.mirar_visita(tx);
        let reloj = self.reloj;
        let barra = &self.barra;
        let a = &mut self.acciones;
        let antes = (a.carteles.len(), a.puestos.len(), a.archivado.is_some());
        a.carteles.retain(|c| c.hasta > reloj);
        a.archivado = a.archivado.take().filter(|x| x.hasta > reloj);
        a.puestos.retain(|k, p| {
            let igual = barra.fila_de(k).is_none_or(|r| r.title == p.viejo);
            igual && p.hasta.is_none_or(|h| h > reloj)
        });
        cambio |= antes != (a.carteles.len(), a.puestos.len(), a.archivado.is_some());
        let vencen = a.carteles.iter().map(|c| c.hasta);
        let vencen = vencen
            .chain(a.archivado.iter().map(|x| x.hasta))
            .chain(a.puestos.values().filter_map(|p| p.hasta))
            .map(|h| h - reloj)
            .chain(espera);
        if let Some(falta) = vencen.reduce(f64::min) {
            tx.wake_after_key(DESPERTAR, Duration::from_secs_f64(falta.max(0.0) + 0.01));
        }
        cambio
    }

    /// Un menú abierto antes que llegaran los ajustes se rehace con ellos. Si el hilo se fue, se cierra.
    fn completar_menu(&mut self) -> bool {
        let Some(m) = &self.acciones.menu else {
            return false;
        };
        let Some(r) = self.barra.fila_de(&m.key).cloned() else {
            self.acciones.menu = None;
            return true;
        };
        if !m.a_ciegas {
            return false;
        }
        let (tiempos, a_ciegas) = self.tiempos(&m.key.environment);
        if a_ciegas {
            return false;
        }
        let solo_mira = self.comp.solo_mira(&m.key.environment);
        let Some(m) = &mut self.acciones.menu else {
            return false;
        };
        m.a_ciegas = false;
        if m.donde == Donde::Boton {
            m.renglones = menu_de_pausa(&tiempos, volvio(&r));
        } else {
            m.renglones = menu_de_fila(&r, solo_mira, m.hallada);
            if let Some((renglones, _)) = &mut m.costado {
                *renglones = menu_de_pausa(&tiempos, false);
            }
        }
        true
    }

    /// Escape va de a un paso: primero las opciones de tiempo.
    pub fn escape_del_menu(&mut self, tx: &mut Tx) {
        let costado = self.acciones.menu.as_mut().and_then(|m| m.costado.take());
        if costado.is_none() {
            self.cerrar_menu_de_hilo(tx);
        }
    }

    /// Escape cierra primero el calendario.
    pub fn escape_de_medida(&mut self, tx: &mut Tx) {
        let mes = self.acciones.medida.as_mut().and_then(|m| m.mes.take());
        if mes.is_none() {
            self.cerrar_medida(tx);
        }
    }

    fn tecla_de_menu(&mut self, ev: &KeyEvent, tx: &mut Tx) {
        let Some(m) = &mut self.acciones.menu else {
            return;
        };
        if let Some((renglones, mirado)) = &mut m.costado
            && mirado.is_some()
        {
            match &ev.key {
                Key::Left => m.costado = None,
                Key::Enter => self.elegir_mirado(true, tx),
                Key::Text(t) if t == " " => self.elegir_mirado(true, tx),
                k => {
                    mover(renglones, mirado, k);
                }
            }
            return;
        }
        let en_pausas = m
            .mirado
            .is_some_and(|n| m.renglones[n].hace == Hace::Pausas && !m.renglones[n].apagado);
        match &ev.key {
            Key::Tab => self.cerrar_menu_de_hilo(tx),
            Key::Enter => self.elegir_mirado(false, tx),
            Key::Text(t) if t == " " => self.elegir_mirado(false, tx),
            Key::Right if en_pausas => self.abrir_costado(true, tx),
            k => {
                if mover(&m.renglones, &mut m.mirado, k) {
                    m.costado = None;
                }
            }
        }
    }

    fn elegir_mirado(&mut self, costado: bool, tx: &mut Tx) {
        let Some(m) = &self.acciones.menu else { return };
        let mirado = match (costado, &m.costado) {
            (true, Some((_, mirado))) => *mirado,
            _ => m.mirado,
        };
        if let Some(n) = mirado {
            self.elegir_accion(n, costado, tx);
        }
    }
}

/// El hilo muestra Woke.
pub fn volvio(r: &Row) -> bool {
    r.woke && r.status == t3_state::sidebar::Status::Ready
}

/// Las teclas de los menús, del diálogo, del nombre y de la fila elegida. `None`: no son para acá.
pub fn tecla(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    if s.acciones.menu.is_some() {
        s.tecla_de_menu(ev, tx);
        return Some(true);
    }
    if s.acciones.medida.is_some() {
        // Que escriban en el campo, pero que ningún atajo de la app actúe detrás.
        return Some(false);
    }
    let en = tx.focused().map(|f| f.to_string());
    if s.acciones.nombre.is_some() && en.as_deref() == Some(RENOMBRAR) {
        match ev.key {
            Key::Enter => s.confirmar_nombre(),
            Key::Command(_) => return None,
            _ => return Some(false),
        }
        tx.focus(barra::LISTA, false);
        return Some(true);
    }
    if en.as_deref() != Some(barra::LISTA) {
        return None;
    }
    let menu = match ev.key {
        Key::ContextMenu => true,
        Key::Function(10) => ev.mods.shift,
        // Lo que usa macOS para abrir un menú contextual.
        Key::Enter => ev.mods.ctrl,
        Key::Function(2) => false,
        _ => return None,
    };
    if !menu && ev.key != Key::Function(2) {
        return None;
    }
    let f = s.barra.bajo_cursor();
    let hallada = matches!(f, Some(Fila::Hallada(_)));
    let key = f.and_then(Fila::hilo).map(|r| r.key.clone())?;
    if menu {
        s.abrir_menu_de_hilo(&key, None, tx);
    } else if !hallada {
        s.renombrar(&key, tx);
    }
    Some(true)
}
