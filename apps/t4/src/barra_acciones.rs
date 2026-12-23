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
use t3_actions::{Config, Failure, Receipt, Server};
use t3_state::LinkState;
use t3_state::sidebar::{Row, Section, ThreadKey};

use crate::app::App;
use crate::barra::{self, Fila};
use crate::barra_acciones_visita::{Envio, Toca, Visita};
use crate::borrar::Borrar;
use crate::iconos as i;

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
/// Segundos entre dos clics para que cuenten juntos.
const DOS_CLICS: f64 = 0.4;
const TITULO_FALLO: &str = "Failed to regenerate thread title";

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
    /// Que el servidor escriba otro título.
    Retitular,
    Archivar,
    Desarchivar,
    /// Deja el hilo como estaba antes de lo último que se le hizo.
    Deshacer(Deshacer),
    Visitar(Envio),
    /// Descarta el aviso de que volvió de una pausa.
    Enterado(i64),
    Borrar,
    /// Pregunta si al borrar el hilo su copia de trabajo queda sin nadie que la use.
    Huerfana(Copia),
    BorrarCopia(Copia),
    /// En la PC del servidor. No es del hilo, pero se pide y falla igual que lo demás.
    AbrirCarpeta {
        carpeta: String,
        programa: &'static str,
    },
    AbrirArchivo {
        ruta: String,
        /// La línea y la columna.
        lugar: (Option<u32>, Option<u32>),
        carpeta: String,
        programa: &'static str,
    },
}

pub const NO_ABRIO: &str = "Could not open the file";

/// Una copia de trabajo, y de qué proyecto es.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copia {
    pub proyecto: String,
    pub ruta: String,
}

/// Lo que se puede deshacer enseguida, con lo que hace falta para volver.
///
/// Una versión corta de `planThreadUndo`: vuelve a la sección en la que estaba. Si se lo había
/// ordenado a mano entre los fijados, queda primero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deshacer {
    Cerrar {
        reabierto: Option<i64>,
        fijado: bool,
        pausa: Option<i64>,
    },
    Posponer {
        pausa: Option<i64>,
    },
    Desfijar {
        pausa: Option<i64>,
    },
    Archivar,
}

impl Deshacer {
    /// `antes`: la fila cuando se pidió.
    fn de(accion: &Accion, antes: Option<&Row>) -> Option<Self> {
        let pausa = antes.and_then(|r| r.snoozed_until);
        Some(match accion {
            Accion::Cerrar => Self::Cerrar {
                reabierto: antes.and_then(|r| r.unsettled_at),
                fijado: antes.is_some_and(|r| r.pinned),
                pausa,
            },
            Accion::Posponer(_) => Self::Posponer { pausa },
            Accion::Desfijar => Self::Desfijar { pausa },
            Accion::Archivar => Self::Archivar,
            _ => return None,
        })
    }

    pub fn dice(self) -> &'static str {
        match self {
            Self::Cerrar { .. } => "Settled",
            Self::Posponer { .. } => "Snoozed",
            Self::Desfijar { .. } => "Unpinned",
            Self::Archivar => "Archived",
        }
    }

    /// Fijar quita la pausa, así que la pausa va última. La que ya venció no se pone.
    fn hacer(self, s: &Server, hilo: &str) -> Result<Receipt, Failure> {
        let vigente = |p: &i64| *p > jiff::Timestamp::now().as_millisecond();
        let (hecho, pausa) = match self {
            Self::Cerrar {
                reabierto,
                fijado,
                pausa,
            } => {
                let hecho = s.undo_settle(hilo, reabierto)?;
                (if fijado { s.pin(hilo)? } else { hecho }, pausa)
            }
            Self::Desfijar { pausa } => (s.pin(hilo)?, pausa),
            Self::Posponer { pausa } => match pausa.filter(vigente) {
                Some(p) => return s.snooze(hilo, p),
                None => return s.wake(hilo),
            },
            Self::Archivar => return s.unarchive(hilo),
        };
        match pausa.filter(vigente) {
            Some(p) => s.snooze(hilo, p),
            None => Ok(hecho),
        }
    }
}

impl Accion {
    /// `true` solo si preguntaba algo y la respuesta es que sí.
    fn hacer(&self, s: &Server, hilo: &str, config: Option<&Config>) -> Result<bool, Failure> {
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
            Accion::Deshacer(d) => d.hacer(s, hilo),
            Accion::Visitar(e) => s.visit(hilo, e.at, e.abierto),
            Accion::Enterado(at) => s.visit(hilo, *at, false),
            Accion::Retitular => s.retitle(hilo),
            Accion::Borrar => s.delete(hilo),
            Accion::AbrirCarpeta { carpeta, programa } => {
                return s.open_in(carpeta, programa).map(|()| false);
            }
            Accion::AbrirArchivo {
                ruta,
                lugar,
                carpeta,
                programa,
            } => {
                let hecho = s.open_file(ruta, *lugar, carpeta, programa);
                return hecho.map(|()| false);
            }
            Accion::BorrarCopia(c) => {
                let hecho = s.remove_worktree(hilo, &c.proyecto, &c.ruta);
                return hecho.map(|()| false);
            }
            Accion::Huerfana(c) => {
                let Some(config) = config else {
                    return Ok(false);
                };
                return s.orphans_worktree(config, hilo, &c.proyecto, &c.ruta);
            }
        }
        .map(|_| false)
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
            Accion::Desarchivar | Accion::Deshacer(Deshacer::Archivar) => {
                "Failed to restore thread"
            }
            Accion::Deshacer(Deshacer::Cerrar { .. }) => "Failed to undo settle",
            Accion::Deshacer(Deshacer::Posponer { .. }) => "Failed to wake thread",
            Accion::Deshacer(Deshacer::Desfijar { .. }) => "Failed to undo unpin",
            Accion::AbrirCarpeta { .. } => "Could not open the folder",
            Accion::AbrirArchivo { .. } => NO_ABRIO,
            Accion::Retitular => TITULO_FALLO,
            Accion::Borrar => "Failed to delete thread",
            Accion::BorrarCopia(_) => "Failed to delete worktree",
            Accion::Visitar(_) | Accion::Enterado(_) | Accion::Huerfana(_) => return None,
        })
    }
}

/// Lo que dice el servidor, si es corto y se entiende.
fn claro(dice: &str) -> Option<String> {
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
    let dice = dice.lines().next().unwrap_or("").trim();
    let corto = dice.len() <= 140 && dice.contains(' ');
    let se_entiende = corto && !raro.iter().any(|p| dice.to_lowercase().contains(p));
    se_entiende.then(|| dice.to_owned())
}

/// Por qué no, en pocas palabras. El texto del servidor se usa si se entiende.
pub fn motivo(f: &Failure) -> String {
    match f {
        Failure::Offline => "Not connected. Nothing changed.".into(),
        Failure::Refused(r) => {
            claro(&r.message).unwrap_or_else(|| "The server did not accept the change.".into())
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
    /// Abre lo que se puede copiar además del enlace.
    Copias,
    Copiar(Que),
    /// La ficha del hilo, que en una pantalla angosta no tiene botón propio.
    Detalles,
    /// Otro hilo en la misma rama.
    HiloAca,
    Borrar,
    Preajuste(Preset),
    AMedida,
    Renombrar,
    /// Abre el submenú "More" en el celular.
    Mas,
    /// Se da por enterado de que volvió de una pausa.
    Enterado,
}

impl Hace {
    /// Abre otro menú al costado.
    pub fn abre(&self) -> bool {
        matches!(self, Hace::Pausas | Hace::Copias | Hace::Mas)
    }
}

/// Qué se copia de un hilo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Que {
    Enlace,
    Id,
    Rama,
    Ruta,
}

#[derive(Debug, Clone)]
pub struct Renglon {
    pub dibujo: Option<&'static rune::Icon>,
    pub dice: String,
    /// A la derecha, en gris.
    pub detalle: String,
    pub apagado: bool,
    /// Lleva una raya arriba.
    pub raya: bool,
    /// Va en rojo.
    pub borra: bool,
    pub hace: Hace,
}

fn renglon(dice: &str, hace: Hace) -> Renglon {
    Renglon {
        dibujo: None,
        borra: false,
        dice: dice.into(),
        detalle: String::new(),
        apagado: false,
        raya: false,
        hace,
    }
}

/// Para quién es el menú.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Quien {
    /// La sesión no puede escribir.
    pub solo_mira: bool,
    /// Es un resultado de búsqueda.
    pub hallada: bool,
    /// Es el hilo que se está mirando: los atajos son para él.
    pub abierto: bool,
}

fn estado(r: &Row) -> [Accion; 2] {
    [
        match r.pinned {
            true => Accion::Desfijar,
            false => Accion::Fijar,
        },
        match r.section {
            Section::Settled => Accion::Reabrir,
            _ => Accion::Cerrar,
        },
    ]
}

/// Lo que no se puede sin permiso para escribir. Copiar se puede siempre.
fn trabar(m: &mut [Renglon], quien: Quien) {
    for r in m.iter_mut().filter(|_| quien.solo_mira) {
        r.apagado |= !matches!(r.hace, Hace::Copiar(_) | Hace::Copias | Hace::Mas);
    }
}

/// El menú de una fila en el celular (`layoutThreadListRowMenuActions` de T3 móvil): solo lo
/// principal arriba, y el resto adentro de "More".
pub fn menu_de_fila_movil(r: &Row, quien: Quien) -> Vec<Renglon> {
    use Hace::Pedir;
    let [fijar, cerrar] = estado(r);
    let con = |dice, dibujo, hace| Renglon {
        dibujo: Some(dibujo),
        ..renglon(dice, hace)
    };
    let mut m = Vec::new();
    match r.section {
        Section::Snoozed => m.push(con("Wake", &i::SIN_PAUSA, Pedir(Accion::Despertar))),
        Section::Settled => m.push(con("Un-settle", &i::DESHACER, Pedir(cerrar))),
        _ => m.push(con("Settle", &i::TILDE, Pedir(cerrar))),
    }
    if r.section != Section::Snoozed && r.can.snooze {
        m.push(con("Snooze", &i::HORA, Hace::Pausas));
    }
    if r.section != Section::Snoozed {
        let (dice, dibujo) = if r.pinned {
            ("Unpin", &i::SIN_FIJAR)
        } else {
            ("Pin", &i::FIJADO)
        };
        m.push(con(dice, dibujo, Pedir(fijar)));
    }
    m.push(Renglon {
        apagado: quien.hallada,
        ..con("Rename…", &i::LAPIZ, Hace::Renombrar)
    });
    m.push(Renglon {
        raya: true,
        ..con("More", &i::MAS_OPCIONES, Hace::Mas)
    });
    m.push(Renglon {
        borra: true,
        ..con("Delete…", &i::BORRAR, Hace::Borrar)
    });
    trabar(&mut m, quien);
    m
}

/// El submenú "More" de un hilo en el celular.
fn menu_mas(r: &Row, quien: Quien) -> Vec<Renglon> {
    use Hace::Pedir;
    let mut m = Vec::new();
    if r.can.unread {
        m.push(renglon("Mark unread", Pedir(Accion::NoLeido)));
    }
    m.push(otro_titulo(r));
    m.push(Renglon {
        raya: true,
        ..renglon("Copy link", Hace::Copiar(Que::Enlace))
    });
    m.push(renglon("Copy thread ID", Hace::Copiar(Que::Id)));
    if r.branch.is_some() {
        m.push(renglon("Copy branch", Hace::Copiar(Que::Rama)));
    }
    if r.worktree.is_some() {
        m.push(renglon("Copy path", Hace::Copiar(Que::Ruta)));
    }
    m.push(Renglon {
        raya: true,
        apagado: !r.can.archive,
        ..renglon("Archive", Pedir(Accion::Archivar))
    });
    trabar(&mut m, quien);
    m
}

/// El menú de una fila (`buildSidebarThreadMenuItems`), sin lo que T4 no hace todavía.
pub fn menu_de_fila(r: &Row, quien: Quien) -> Vec<Renglon> {
    use Hace::Pedir;
    let atajo = |cual: &str| if quien.abierto { cual } else { "" }.to_owned();
    let [fijar, cerrar] = estado(r);
    let mut m = vec![
        Renglon {
            detalle: atajo(FIJA),
            ..renglon(if r.pinned { "Unpin" } else { "Pin" }, Pedir(fijar))
        },
        match r.section {
            Section::Snoozed => renglon("Wake", Pedir(Accion::Despertar)),
            _ => Renglon {
                apagado: !r.can.snooze,
                ..renglon("Snooze", Hace::Pausas)
            },
        },
        Renglon {
            detalle: atajo(CIERRA),
            ..match r.section {
                Section::Settled => renglon("Un-settle", Pedir(cerrar)),
                _ => renglon("Settle", Pedir(cerrar)),
            }
        },
    ];
    if r.can.unread {
        m.push(renglon("Mark unread", Pedir(Accion::NoLeido)));
    }
    m.push(Renglon {
        raya: true,
        apagado: quien.hallada,
        ..renglon("Rename…", Hace::Renombrar)
    });
    m.push(otro_titulo(r));
    m.push(Renglon {
        raya: true,
        ..renglon("Copy link", Hace::Copiar(Que::Enlace))
    });
    m.push(renglon("Copy other", Hace::Copias));
    m.push(Renglon {
        raya: true,
        apagado: !r.can.archive,
        ..renglon("Archive", Pedir(Accion::Archivar))
    });
    m.push(Renglon {
        borra: true,
        ..renglon("Delete…", Hace::Borrar)
    });
    trabar(&mut m, quien);
    m
}

fn otro_titulo(r: &Row) -> Renglon {
    let dice = match r.retitling {
        true => "Regenerating…",
        false => "Regenerate title",
    };
    Renglon {
        apagado: r.retitling,
        ..renglon(dice, Hace::Pedir(Accion::Retitular))
    }
}

/// Fijar y cerrar el hilo abierto (`thread.pin` y `thread.settle`).
const FIJA: &str = "⇧⌘P";
const CIERRA: &str = "⇧⌘S";

/// El menú del título (`buildThreadActionMenuItems`), sin lo que T4 no hace todavía. `rama`: en la que
/// se puede empezar otro hilo.
pub fn menu_de_titulo(r: &Row, quien: Quien, rama: Option<&str>) -> Vec<Renglon> {
    use Hace::Pedir;
    let con = |dibujo: &'static rune::Icon, r: Renglon| Renglon {
        dibujo: Some(dibujo),
        ..r
    };
    let [fijar, cerrar] = estado(r);
    let mut m = Vec::new();
    if let Some(rama) = rama {
        let dice = format!("New thread on {rama}");
        m.push(con(&i::OTRO_HILO, renglon(&dice, Hace::HiloAca)));
    }
    let (dibujo, dice) = match r.pinned {
        true => (&i::SIN_FIJAR, "Unpin thread"),
        false => (&i::FIJADO, "Pin thread"),
    };
    m.push(Renglon {
        detalle: FIJA.into(),
        ..con(dibujo, renglon(dice, Pedir(fijar)))
    });
    let dice = match r.section {
        Section::Settled => "Un-settle thread",
        _ => "Settle thread",
    };
    m.push(Renglon {
        detalle: CIERRA.into(),
        ..con(&i::ISSUE_CERRADO, renglon(dice, Pedir(cerrar)))
    });
    m.push(match r.section {
        Section::Snoozed => con(&i::HORA, renglon("Wake thread", Pedir(Accion::Despertar))),
        _ => Renglon {
            apagado: !r.can.snooze,
            ..con(&i::HORA, renglon("Snooze", Hace::Pausas))
        },
    });
    m.push(Renglon {
        raya: true,
        ..con(&i::LAPIZ, renglon("Rename thread", Hace::Renombrar))
    });
    m.push(con(&i::REINTENTAR, otro_titulo(r)));
    if r.can.unread {
        let r = renglon("Mark unread", Pedir(Accion::NoLeido));
        m.push(con(&i::SOBRE, r));
    }
    m.push(Renglon {
        raya: true,
        ..con(&i::MENSAJE, renglon("Copy link", Hace::Copiar(Que::Enlace)))
    });
    m.push(con(&i::COPIAR, renglon("Copy other", Hace::Copias)));
    m.push(Renglon {
        raya: true,
        apagado: !r.can.archive,
        ..con(
            &i::GUARDAR,
            renglon("Archive thread", Pedir(Accion::Archivar)),
        )
    });
    m.push(Renglon {
        borra: true,
        ..con(&i::BORRAR, renglon("Delete", Hace::Borrar))
    });
    trabar(&mut m, quien);
    m
}

/// Lo demás que se puede copiar. Los dibujos, solo en el menú del título.
pub fn menu_de_copias(con_rama: bool, con_dibujos: bool) -> Vec<Renglon> {
    let con = |dibujo: &'static rune::Icon, r: Renglon| Renglon {
        dibujo: con_dibujos.then_some(dibujo),
        ..r
    };
    let mut m = vec![con(
        &i::NUMERAL,
        renglon("Thread ID", Hace::Copiar(Que::Id)),
    )];
    if con_rama {
        m.push(con(&i::RAMA, renglon("Branch", Hace::Copiar(Que::Rama))));
    }
    m.push(con(&i::CARPETA, renglon("Path", Hace::Copiar(Que::Ruta))));
    m[1].raya = true;
    m
}

/// `hostedThreadLink` de `packages/shared/src/threadLinks.ts`: abre el hilo desde cualquier lado.
pub fn enlace_de(key: &ThreadKey) -> String {
    let parte = |id: &str| -> String {
        id.bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' => char::from(b).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    let (entorno, hilo) = (parte(&key.environment), parte(&key.thread));
    format!("https://app.t3.codes/threads/{entorno}/{hilo}")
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
    /// Del título, en el encabezado.
    Titulo,
}

#[derive(Debug, Clone)]
pub struct Menu {
    pub key: ThreadKey,
    pub donde: Donde,
    pub renglones: Vec<Renglon>,
    pub mirado: Option<usize>,
    /// El menú abierto al costado, y el renglón mirado de ese.
    pub costado: Option<(Vec<Renglon>, Option<usize>)>,
    /// El renglón del que sale el del costado.
    pub abierto_de: usize,
    quien: Quien,
    /// Es el del título: lleva dibujos.
    de_titulo: bool,
    /// Cuándo se abrió: un segundo clic enseguida es para cambiar el título.
    desde: f64,
    /// Se armó sin los ajustes del servidor, que todavía no habían llegado.
    a_ciegas: bool,
}

impl Menu {
    fn nuevo(key: &ThreadKey, renglones: Vec<Renglon>, quien: Quien) -> Menu {
        Menu {
            key: key.clone(),
            donde: Donde::Fila,
            renglones,
            mirado: None,
            costado: None,
            abierto_de: 0,
            quien,
            de_titulo: false,
            desde: 0.0,
            a_ciegas: false,
        }
    }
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
    /// Se escribe en el encabezado y no en la fila.
    en_titulo: bool,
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
    fn nuevo(key: ThreadKey, ahora: i64, doce: bool) -> Self {
        let en_una_hora = local(ahora + 3_600_000);
        Self {
            key,
            modo: Modo::Fecha,
            fecha: en_una_hora.date(),
            mes: None,
            hora: TextEdit::new(crate::formato::hora(ahora + 3_600_000, doce)),
            cantidad: TextEdit::new("2"),
            unidad: Unit::Hours,
            falla: None,
        }
    }

    fn hasta(&self, ahora: i64) -> Result<i64, &'static str> {
        match self.modo {
            Modo::Fecha => crate::formato::leer_hora(&self.hora.text)
                .and_then(|hora| snooze::at_date(&self.fecha.to_string(), &hora, ahora))
                .ok_or("Choose a valid date and time in the future."),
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
    /// Informa: no es una falla.
    pub informa: bool,
    hasta: f64,
}

struct Tarea {
    id: u64,
    hilo: Arc<str>,
    accion: Accion,
    config: Option<Arc<Config>>,
}

/// Algo pedido que todavía no volvió.
struct Curso {
    id: u64,
    key: ThreadKey,
    accion: Accion,
    /// A dónde ir si el hilo abierto deja la lista.
    siguiente: Option<ThreadKey>,
    deshacer: Option<Deshacer>,
}

/// Lo último que se hizo y se puede deshacer, y si el hilo era el que estaba abierto.
struct Hecho {
    key: ThreadKey,
    como: Deshacer,
    abierto: bool,
    hasta: f64,
}

type Vueltas = Arc<Mutex<Vec<(u64, Result<bool, String>)>>>;

#[derive(Default)]
pub struct Acciones {
    pub menu: Option<Menu>,
    pub medida: Option<AMedida>,
    pub nombre: Option<Nombre>,
    /// La fila deslizada a la izquierda en el celular: qué hilo y cuántos píxeles se corrió.
    pub deslizado: Option<(ThreadKey, f32)>,
    /// La fila bajo el puntero.
    pub encima: Option<ThreadKey>,
    pub carteles: Vec<Cartel>,
    /// Lo que se está por borrar.
    pub borrar: Option<Borrar>,
    /// El que se está por soltar, si se eligió que se pregunte.
    pub desfijar: Option<ThreadKey>,
    /// Lo mismo, por archivar.
    pub archivar: Option<ThreadKey>,
    /// Los hilos a los que se les pidió otro título, y el pedido anterior.
    retitulos: HashMap<ThreadKey, Option<Arc<str>>>,
    hecho: Option<Hecho>,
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
pub struct Version(bool, bool, u64, Option<String>, u16);

impl Acciones {
    /// El nombre que se escribe en la fila.
    pub fn renombrando(&self, key: &ThreadKey) -> Option<&TextEdit> {
        let n = self.nombre.as_ref().filter(|n| n.key == *key)?;
        (!n.en_titulo).then_some(&n.texto)
    }

    /// El que se escribe en el encabezado.
    pub fn renombrando_arriba(&self, key: &ThreadKey) -> Option<&TextEdit> {
        let n = self.nombre.as_ref().filter(|n| n.key == *key)?;
        n.en_titulo.then_some(&n.texto)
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
        let deslizado = self
            .deslizado
            .as_ref()
            .filter(|(k, _)| k == key)
            .map_or(0, |(_, x)| (*x * 2.0).round() as u16);
        Version(
            self.encima.as_ref() == Some(key),
            self.con_menu_de_boton(key),
            escribe,
            self.titulo_puesto(key).map(str::to_owned),
            deslizado,
        )
    }

    pub fn deslizado_de(&self, key: &ThreadKey) -> f32 {
        self.deslizado
            .as_ref()
            .filter(|(k, _)| k == key)
            .map_or(0.0, |(_, x)| *x)
    }

    pub fn cerrar_deslizado(&mut self) {
        self.deslizado = None;
    }

    /// El puntero entró en la fila de ese hilo, o salió.
    pub fn pasar_por(&mut self, key: &ThreadKey, dentro: bool) {
        if dentro {
            self.encima = Some(key.clone());
        } else if self.encima.as_ref() == Some(key) {
            self.encima = None;
        }
    }

    pub fn olvidar_hecho(&mut self) {
        self.hecho = None;
    }

    pub fn se_puede_deshacer(&self) -> Option<Deshacer> {
        self.hecho.as_ref().map(|h| h.como)
    }

    pub fn cartel(&mut self, titulo: &'static str, detalle: String, reloj: f64) {
        self.poner_cartel(titulo, detalle, false, reloj);
    }

    fn poner_cartel(&mut self, titulo: &'static str, detalle: String, informa: bool, reloj: f64) {
        self.carteles.retain(|c| c.titulo != titulo);
        self.numero += 1;
        self.carteles.push(Cartel {
            id: self.numero,
            titulo,
            detalle,
            informa,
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
        self.hecho = self.hecho.take().filter(|a| otro(&a.key));
        self.visita = self.visita.take().filter(|v| otro(&v.key));
        self.borrar = self.borrar.take().filter(|b| otro(&b.key));
        self.retitulos.retain(|k, _| otro(k));
    }

    /// Contesta lo más viejo que esté en curso.
    #[cfg(test)]
    pub fn contestar(&mut self, como: Result<(), &str>) -> (ThreadKey, Accion) {
        self.contestar_si(como.map(|()| false))
    }

    /// Igual, para lo que pregunta algo.
    #[cfg(test)]
    pub fn contestar_si(&mut self, como: Result<bool, &str>) -> (ThreadKey, Accion) {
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
                let como = t.accion.hacer(&server, &t.hilo, t.config.as_deref());
                let como = como.map_err(|f| motivo(&f));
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
        (
            snooze::presets(&ajustes, self.ahora_ms(), self.doce()),
            !hay,
        )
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
        let quien = Quien {
            solo_mira: self.comp.solo_mira(&key.environment),
            hallada: !self.barra.buscar.text.trim().is_empty(),
            abierto: self.activo.as_ref() == Some(key),
        };
        let renglones = if self.angosta() {
            menu_de_fila_movil(&r, quien)
        } else {
            menu_de_fila(&r, quien)
        };
        let mirado = desde.is_none().then(|| util(&renglones, None, 1)).flatten();
        self.barra.cursor = Some(barra::clave(key));
        self.acciones.nombre = None;
        self.acciones.menu = Some(Menu {
            donde: desde.map_or(Donde::Fila, Donde::Punto),
            mirado,
            ..Menu::nuevo(key, renglones, quien)
        });
        tx.request_poll();
    }

    /// El menú del título del hilo abierto. `desde`: con clic derecho en el encabezado.
    pub fn abrir_menu_de_titulo(&mut self, desde: Option<[f32; 2]>, tx: &mut Tx) {
        let Some(key) = self.activo.clone() else {
            return;
        };
        let Some(r) = self.barra.fila_de(&key).cloned() else {
            return;
        };
        if let Some(l) = self.enlaces.get(&key.environment) {
            self.comp.reconectar(&key.environment, l);
        }
        let quien = Quien {
            solo_mira: self.comp.solo_mira(&key.environment),
            hallada: false,
            abierto: true,
        };
        let rama = self.rama_para_otro(&r);
        let mut renglones = menu_de_titulo(&r, quien, rama.as_deref());
        if self.angosta() {
            let detalles = renglon("Thread details", Hace::Detalles);
            let dibujo = Some(&i::DETALLES);
            renglones.insert(0, Renglon { dibujo, ..detalles });
        }
        self.acciones.nombre = None;
        self.acciones.menu = Some(Menu {
            donde: desde.map_or(Donde::Titulo, Donde::Punto),
            de_titulo: true,
            desde: self.reloj,
            ..Menu::nuevo(&key, renglones, quien)
        });
        tx.request_poll();
    }

    /// La rama, si un hilo nuevo en el proyecto va a trabajar en ella: la carpeta la tiene puesta.
    fn rama_para_otro(&self, r: &Row) -> Option<String> {
        if r.worktree.is_some() {
            return None;
        }
        let puesta = self.detalles.visto.as_ref()?.rama.as_ref()?;
        (r.branch.as_ref() == Some(puesta)).then(|| puesta.clone())
    }

    /// El menú del botón de posponer.
    pub fn abrir_menu_de_pausa(&mut self, key: &ThreadKey, tx: &mut Tx) {
        self.acciones.cerrar_deslizado();
        let Some(r) = self.barra.fila_de(key).cloned() else {
            return;
        };
        if let Some(l) = self.enlaces.get(&key.environment) {
            self.comp.reconectar(&key.environment, l);
        }
        let (tiempos, a_ciegas) = self.tiempos(&key.environment);
        let renglones = menu_de_pausa(&tiempos, volvio(&r));
        self.acciones.menu = Some(Menu {
            donde: Donde::Boton,
            a_ciegas,
            ..Menu::nuevo(key, renglones, Quien::default())
        });
        tx.request_poll();
    }

    /// Vuelve del submenú al menú principal en pantallas angostas.
    pub fn volver_del_submenu(&mut self) {
        if let Some(m) = &mut self.acciones.menu {
            m.costado = None;
        }
    }

    /// Mueve una fila deslizada a la izquierda en el celular.
    pub fn deslizar_fila(&mut self, key: &ThreadKey, dx: f32, max_ancho: f32) {
        let x = dx.clamp(0.0, max_ancho + 36.0);
        self.acciones.deslizado = (x > 0.5).then(|| (key.clone(), x));
    }

    /// Al soltar el dedo tras deslizar: si pasó de largo cierra/reabre el hilo; si pasó la mitad
    /// deja visibles los botones; si no, vuelve a su lugar.
    pub fn soltar_deslizado(
        &mut self,
        key: &ThreadKey,
        max_ancho: f32,
        accion_total: Option<Accion>,
    ) {
        let x = self.acciones.deslizado_de(key);
        if x >= max_ancho + 28.0
            && let Some(accion) = accion_total
        {
            self.acciones.cerrar_deslizado();
            self.pedir_con(key, accion);
        } else if x >= max_ancho * 0.45 {
            self.acciones.deslizado = Some((key.clone(), max_ancho));
        } else {
            self.acciones.cerrar_deslizado();
        }
    }

    /// Un clic afuera del menú. Si el menú salió del título recién, son dos clics sobre él.
    pub fn tocar_afuera(&mut self, tx: &mut Tx) {
        let m = self.acciones.menu.as_ref();
        let dos = m.is_some_and(|m| m.donde == Donde::Titulo && self.reloj - m.desde < DOS_CLICS);
        match dos {
            true => self.renombrar_arriba(tx),
            false => self.cerrar_menu_de_hilo(tx),
        }
    }

    pub fn cerrar_menu_de_hilo(&mut self, tx: &mut Tx) {
        let m = self.acciones.menu.take();
        self.soltar_foco(m.is_some_and(|m| m.de_titulo), tx);
    }

    /// Después de usar algo del encabezado se vuelve a escribir; de la barra, a la barra.
    fn soltar_foco(&self, de_arriba: bool, tx: &mut Tx) {
        match de_arriba && !self.sin_destino() {
            true => self.a_escribir(tx),
            false => tx.focus(barra::LISTA, false),
        }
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
        let otro = m.costado.is_some() && m.abierto_de != n;
        m.mirado = Some(n);
        let r = &m.renglones[n];
        let abre = r.hace.abre() && !r.apagado;
        if otro || !abre {
            m.costado = None;
        }
        if abre {
            self.abrir_costado(n, false, tx);
        }
    }

    fn abrir_costado(&mut self, n: usize, con_teclado: bool, tx: &mut Tx) {
        let Some(m) = &self.acciones.menu else { return };
        let (key, hace) = (m.key.clone(), m.renglones[n].hace.clone());
        let (de_titulo, abierto, quien) = (
            m.de_titulo,
            m.costado.is_some() && m.abierto_de == n,
            m.quien,
        );
        if !abierto {
            let (renglones, a_ciegas) = match hace {
                Hace::Copias => {
                    let rama = self.barra.fila_de(&key).and_then(|r| r.branch.as_ref());
                    (menu_de_copias(rama.is_some(), de_titulo), false)
                }
                Hace::Mas => match self.barra.fila_de(&key) {
                    Some(r) => (menu_mas(r, quien), false),
                    None => (Vec::new(), false),
                },
                _ => {
                    let (tiempos, a_ciegas) = self.tiempos(&key.environment);
                    (menu_de_pausa(&tiempos, false), a_ciegas)
                }
            };
            if let Some(m) = &mut self.acciones.menu {
                m.costado = Some((renglones, None));
                (m.abierto_de, m.a_ciegas) = (n, a_ciegas);
            }
        }
        let m = self.acciones.menu.as_mut();
        if let (true, Some((r, mirado))) = (con_teclado, m.and_then(|m| m.costado.as_mut())) {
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
        let (key, hace, de_titulo) = (m.key.clone(), r.hace.clone(), m.de_titulo);
        if hace.abre() {
            self.abrir_costado(n, true, tx);
            return;
        }
        self.cerrar_menu_de_hilo(tx);
        match hace {
            Hace::Pausas | Hace::Copias | Hace::Mas => {}
            Hace::Copiar(que) => self.copiar_de(&key, que, tx),
            Hace::HiloAca => self.hilo_nuevo_aca(tx),
            Hace::Detalles => self.alternar_detalles(tx),
            Hace::Borrar => self.preguntar_borrar(&key, tx),
            Hace::Renombrar if de_titulo => self.renombrar_arriba(tx),
            Hace::Pedir(a) => self.pedir_con(&key, a),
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
                self.acciones.medida = Some(AMedida::nuevo(key, self.ahora_ms(), self.doce()));
                tx.focus_when_shown(HORA, false);
            }
        }
    }

    fn copiar_de(&mut self, key: &ThreadKey, que: Que, tx: &mut Tx) {
        let r = self.barra.fila_de(key).cloned();
        let texto = match que {
            Que::Enlace => Some(enlace_de(key)),
            Que::Id => Some(key.thread.to_string()),
            Que::Rama => r.and_then(|r| r.branch.clone()),
            Que::Ruta => r.and_then(|r| {
                let propia = r.worktree.clone();
                propia.or_else(|| self.raiz_de(&key.environment, &r.project_id))
            }),
        };
        let Some(texto) = texto.filter(|t| !t.is_empty()) else {
            return self.acciones.cartel(
                "Path unavailable",
                "This thread does not have a workspace path to copy.".into(),
                self.reloj,
            );
        };
        tx.copy(texto);
    }

    /// ⇧⌘P y ⇧⌘S, sobre el hilo abierto.
    fn atajo_de_hilo(&mut self, ev: &KeyEvent, tx: &Tx) -> bool {
        let n = match ev.key {
            Key::Command('p') if ev.mods.shift => 0,
            Key::Command('s') if ev.mods.shift => 1,
            _ => return false,
        };
        let key = self.activo.clone().filter(|_| !self.devices.abierta);
        let fila = key.and_then(|k| self.barra.fila_de(&k).cloned());
        if let Some(r) = fila
            && !tx.key_repeat()
            && !self.comp.solo_mira(&r.key.environment)
        {
            let [fijar, cerrar] = estado(&r);
            self.pedir_con(&r.key, if n == 0 { fijar } else { cerrar });
        }
        true
    }

    /// El servidor terminó con un título: si no lo cambió, se dice por qué.
    fn mirar_titulos(&mut self) -> bool {
        let barra = &self.barra;
        let mut hechos = Vec::new();
        self.acciones.retitulos.retain(|k, antes| {
            let ahora = barra.fila_de(k).and_then(|r| r.retitled.clone());
            let Some(ahora) = ahora.filter(|a| Some(&a.request) != antes.as_ref()) else {
                return true;
            };
            hechos.push(ahora);
            false
        });
        let hubo = !hechos.is_empty();
        for x in hechos {
            let reloj = self.reloj;
            match x.status.as_str() {
                "failed" => {
                    let por = x.message.as_deref().and_then(claro);
                    let por = por.unwrap_or_else(|| "Title generation failed.".into());
                    self.acciones.cartel(TITULO_FALLO, por, reloj);
                }
                "unchanged" => self.acciones.poner_cartel(
                    "Title kept",
                    "The current title already fits this thread.".into(),
                    true,
                    reloj,
                ),
                _ => {}
            }
        }
        hubo
    }

    fn darse_por_enterado(&mut self, key: &ThreadKey) {
        let ahora = self.ahora_ms();
        let visto = self.lista.as_ref().and_then(|l| l.seen(key, ahora));
        let at = visto.and_then(|v| v.woke).unwrap_or(ahora);
        self.hacer_con(key, Accion::Enterado(at));
    }

    /// Un clic abre el hilo; dos, sobre su fila, le cambian el nombre.
    pub fn tocar_fila(&mut self, key: &ThreadKey, tx: &mut Tx) {
        if self.acciones.deslizado.is_some() {
            self.acciones.cerrar_deslizado();
            return;
        }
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

    /// En el encabezado, el hilo abierto.
    pub fn renombrar_arriba(&mut self, tx: &mut Tx) {
        if let Some(k) = self.activo.clone() {
            self.acciones.menu = None;
            self.renombrar(&k, tx);
            if let Some(n) = &mut self.acciones.nombre {
                n.en_titulo = true;
            }
        }
    }

    pub fn dejar_nombre(&mut self, tx: &mut Tx) {
        let n = self.acciones.nombre.take();
        self.soltar_foco(n.is_some_and(|n| n.en_titulo), tx);
    }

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
            en_titulo: false,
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
        let siguiente = matches!(
            accion,
            Accion::Cerrar | Accion::Posponer(_) | Accion::Borrar
        )
        .then(|| siguiente(&self.barra.filas, key))
        .flatten()
        .filter(|_| abierto);
        if accion == Accion::Retitular {
            let antes = self.barra.fila_de(key).and_then(|r| r.retitled.as_ref());
            let antes = antes.map(|r| r.request.clone());
            self.acciones.retitulos.insert(key.clone(), antes);
        }
        // Lo que se haga después con el hilo es lo que vale.
        if !matches!(accion, Accion::Visitar(_) | Accion::Enterado(_)) {
            let a = &mut self.acciones;
            a.hecho = a.hecho.take().filter(|h| h.key != *key);
            // También lo que todavía no contestó.
            let suyas = a.en_curso.iter_mut().filter(|c| c.key == *key);
            suyas.for_each(|c| c.deshacer = None);
        }
        let deshacer = Deshacer::de(&accion, self.barra.fila_de(key).map(|r| &**r));
        self.acciones.numero += 1;
        let id = self.acciones.numero;
        self.acciones.en_curso.push(Curso {
            id,
            key: key.clone(),
            accion: accion.clone(),
            siguiente,
            deshacer,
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
        let config = self.comp.config(&key.environment);
        let tarea = Tarea {
            id,
            hilo,
            accion,
            config,
        };
        a.obreros[&key.environment].send(tarea).is_ok()
    }

    fn contestaron(&mut self, c: Curso, como: Result<bool, String>, tx: &mut Tx) {
        let salio = como.is_ok();
        if let Accion::Huerfana(_) = c.accion {
            // Si no se pudo saber, la copia se queda.
            return self.decir_huerfana(&c.key, como.unwrap_or(false), tx);
        }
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
        if let Some(como) = c.deshacer.filter(|_| salio) {
            self.olvidar_tirado();
            self.acciones.hecho = Some(Hecho {
                key: c.key.clone(),
                como,
                abierto,
                hasta: self.reloj + DESHACER,
            });
        }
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
            // Si estaba abierto y no se abrió otro, se vuelve a él.
            Accion::Deshacer(_) if salio && self.activo.is_none() => {
                if let Some(k) = c.siguiente {
                    self.pasar_a(Some(k), tx);
                }
            }
            Accion::Archivar if salio && abierto => self.pasar_a(None, tx),
            Accion::Retitular if !salio => {
                self.acciones.retitulos.remove(&c.key);
            }
            Accion::Borrar => self.borrado(&c.key, salio, c.siguiente, tx),
            _ => {}
        }
    }

    pub(crate) fn pasar_a(&mut self, key: Option<ThreadKey>, tx: &mut Tx) {
        match key {
            Some(k) if self.devices.abierta => self.poner_activo(k),
            Some(k) => self.abrir(&k, tx),
            None => self.activo = None,
        }
        self.anotar(tx);
    }

    /// Deshace lo último que se le hizo a un hilo, si se está a tiempo.
    pub fn deshacer(&mut self, tx: &mut Tx) {
        if self.devolver_borrador() {
            return;
        }
        let Some(h) = self.acciones.hecho.take() else {
            return;
        };
        self.hacer_con(&h.key, Accion::Deshacer(h.como));
        if let Some(c) = self.acciones.en_curso.last_mut().filter(|_| h.abierto) {
            c.siguiente = Some(h.key);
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
        cambio |= self.mirar_titulos();
        let espera = self.mirar_visita(tx);
        let reloj = self.reloj;
        let barra = &self.barra;
        let a = &mut self.acciones;
        let antes = (a.carteles.len(), a.puestos.len(), a.hecho.is_some());
        a.carteles.retain(|c| c.hasta > reloj);
        a.hecho = a.hecho.take().filter(|x| x.hasta > reloj);
        a.puestos.retain(|k, p| {
            let igual = barra.fila_de(k).is_none_or(|r| r.title == p.viejo);
            igual && p.hasta.is_none_or(|h| h > reloj)
        });
        cambio |= antes != (a.carteles.len(), a.puestos.len(), a.hecho.is_some());
        let vencen = a.carteles.iter().map(|c| c.hasta);
        let vencen = vencen
            .chain(a.hecho.iter().map(|x| x.hasta))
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
        let (quien, rama) = (m.quien, self.rama_para_otro(&r));
        let Some(m) = &mut self.acciones.menu else {
            return false;
        };
        m.a_ciegas = false;
        if m.donde == Donde::Boton {
            m.renglones = menu_de_pausa(&tiempos, volvio(&r));
        } else {
            m.renglones = match m.de_titulo {
                true => menu_de_titulo(&r, quien, rama.as_deref()),
                false => menu_de_fila(&r, quien),
            };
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
        let abre = |n: &usize| m.renglones[*n].hace.abre() && !m.renglones[*n].apagado;
        let con_costado = m.mirado.filter(abre);
        match &ev.key {
            Key::Tab => self.cerrar_menu_de_hilo(tx),
            Key::Enter => self.elegir_mirado(false, tx),
            Key::Text(t) if t == " " => self.elegir_mirado(false, tx),
            Key::Right if con_costado.is_some() => {
                self.abrir_costado(con_costado.unwrap_or(0), true, tx)
            }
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
    if s.acciones.medida.is_some()
        || s.acciones.borrar.is_some()
        || s.term.cerrar.is_some()
        || s.term.superficie.pending_paste.is_some()
    {
        // Que escriban en el campo, pero que ningún atajo de la app actúe detrás.
        return Some(false);
    }
    let en = tx.focused().map(|f| f.to_string());
    if s.acciones.nombre.is_some() && en.as_deref() == Some(RENOMBRAR) {
        match ev.key {
            Key::Enter => {
                let arriba = s.acciones.nombre.as_ref().is_some_and(|n| n.en_titulo);
                s.confirmar_nombre();
                s.soltar_foco(arriba, tx);
                return Some(true);
            }
            Key::Command(_) => {}
            _ => return Some(false),
        }
    }
    if s.atajo_de_hilo(ev, tx) {
        return Some(true);
    }
    // En un campo donde se escribió, ⌘Z es del campo.
    if ev.key == Key::Command('z')
        && !ev.mods.shift
        && (s.acciones.hecho.is_some() || s.tirado.is_some())
    {
        s.deshacer(tx);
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
