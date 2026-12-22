//! La sección Settled llega en partes: el servidor manda las últimas y cuenta las demás, que se piden
//! de a páginas.
//!
//! Portado de `packages/client-runtime/src/state/olderSettledThreads.ts` de T3 Code (MIT).

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::record::{Shell, Strings};
use super::time;

pub const METHOD: &str = "orchestration.getOlderSettledThreads";
pub const PAGE: usize = 25;
/// Cuántas se muestran al abrir (`THREAD_LIST_SETTLED_INITIAL_COUNT`).
pub const FIRST: usize = 10;

/// Hasta dónde se cargó, en el orden del servidor: fecha de la más nueva a la más vieja, id al revés.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub at: i64,
    pub thread: Option<Arc<str>>,
}

impl Cursor {
    /// `atOrAboveCursor`.
    pub fn covers(&self, shell: &Shell) -> bool {
        let Some(at) = shell.settled_at else {
            return true;
        };
        let below = self.thread.as_ref().is_some_and(|id| shell.id > *id);
        !(at < self.at || (at == self.at && below))
    }

    /// Si corta antes que `other`: es más nuevo, o a igual fecha deja afuera más.
    fn is_above(&self, other: &Cursor) -> bool {
        self.at > other.at
            || (self.at == other.at
                && match (&self.thread, &other.thread) {
                    (Some(id), Some(other)) => id < other,
                    (Some(_), None) => true,
                    (None, _) => false,
                })
    }
}

/// Dónde cortó el servidor y cuántas hay más viejas, por proyecto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub before: i64,
    pub sequence: u64,
    pub counts: HashMap<Arc<str>, u64>,
}

impl Cut {
    pub fn read(value: &Value, strings: &Strings) -> Option<Cut> {
        Some(Cut {
            before: time::parse(value["before"].as_str()?)?,
            sequence: value["asOfSequence"].as_u64().unwrap_or(0),
            counts: counts(&value["counts"], strings),
        })
    }

    pub fn total(&self) -> u64 {
        self.counts.values().sum()
    }
}

pub fn counts(value: &Value, strings: &Strings) -> HashMap<Arc<str>, u64> {
    let entries = value.as_array().into_iter().flatten();
    entries
        .filter_map(|entry| Some((strings.get(&entry["projectId"])?, entry["count"].as_u64()?)))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Load {
    Ready,
    Pending,
    Failed,
}

/// Una página que contestó el servidor.
#[derive(Debug, Clone)]
pub struct Page {
    pub sequence: u64,
    pub threads: Vec<Shell>,
}

impl Page {
    pub fn read(value: &Value) -> Option<Page> {
        let strings = Strings::read(value.get("ids"));
        let compact = value["compactShell"] == true;
        // El formato compacto no manda las listas vacías.
        let threads = value["threads"].as_array().into_iter().flatten();
        Some(Page {
            sequence: value["snapshotSequence"].as_u64()?,
            threads: threads
                .filter_map(|thread| Shell::read(thread, compact, &strings))
                .collect(),
        })
    }
}

/// Las páginas leídas de un servidor desde su último estado inicial.
#[derive(Debug, Clone)]
pub struct Pages {
    pub read: Vec<Page>,
    /// `None`: no hay más para cargar.
    pub frontier: Option<Cursor>,
    pub load: Load,
}

impl Default for Pages {
    /// Sin corte: el servidor mandó todas, o todavía se muestra la copia guardada.
    fn default() -> Self {
        Pages {
            read: Vec::new(),
            frontier: None,
            load: Load::Ready,
        }
    }
}

impl Pages {
    pub fn below(cut: &Cut) -> Pages {
        Pages {
            frontier: Some(Cursor {
                at: cut.before,
                thread: None,
            }),
            ..Pages::default()
        }
    }

    /// Una página corta es la última.
    pub fn add(&mut self, page: Page) {
        let last = page.threads.last().filter(|_| page.threads.len() >= PAGE);
        self.frontier = last.and_then(|last| {
            Some(Cursor {
                at: last.settled_at?,
                thread: Some(last.id.clone()),
            })
        });
        self.load = Load::Ready;
        self.read.push(page);
    }

    pub fn request(&self) -> Option<Value> {
        let frontier = self.frontier.as_ref()?;
        let mut before = json!({ "settledAt": time::iso(frontier.at) });
        if let Some(thread) = &frontier.thread {
            before["threadId"] = json!(thread);
        }
        Some(json!({
            "before": before, "limit": PAGE, "compactShell": true, "compactIds": true,
        }))
    }
}

/// `settledShelfFrontier`: hasta dónde se puede mostrar sin dejar huecos entre servidores.
pub fn frontier<'a>(pages: impl Iterator<Item = &'a Pages>) -> Option<&'a Cursor> {
    let loading = pages.filter(|pages| pages.load != Load::Failed);
    loading.filter_map(|pages| pages.frontier.as_ref()).fold(
        None,
        |highest, cursor| match highest {
            Some(highest) if !cursor.is_above(highest) => Some(highest),
            _ => Some(cursor),
        },
    )
}
