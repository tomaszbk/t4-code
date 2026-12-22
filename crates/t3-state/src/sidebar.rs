//! Lo que la barra lateral necesita para dibujarse, ya resuelto.
//!
//! Las reglas salen de `packages/client-runtime/src/state/{threadList,threadStatus,threadSettled,
//! threadSort,threadInbox,threadGroups}.ts` de T3 Code (MIT). La interfaz no decide nada: dibuja esto.

use std::sync::Arc;

pub use crate::shell::record::Retitled;

/// Un hilo de un servidor. El mismo id puede existir en dos servidores.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ThreadKey {
    pub environment: Arc<str>,
    pub thread: Arc<str>,
}

/// En el orden en que se muestran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Pinned,
    Active,
    Working,
    Snoozed,
    Settled,
}

/// `ThreadListStatus` de `threadStatus.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Connecting,
    Reconnecting,
    Offline,
    Approval,
    Input,
    Action,
    Request,
    Preparing,
    Working,
    Waiting,
    Failed,
    Limited,
    Ready,
}

/// Un PR o issue enlazado. El clic abre `url` en el navegador del sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Cero si la clave no es un número, como `ENG-7`. Para mostrar, `label`.
    pub number: u64,
    /// `#123`, `ENG-7`…
    pub label: String,
    pub url: String,
    pub title: String,
    /// `open`, `draft`, `merged`, `closed`… tal como lo manda el servidor.
    pub state: String,
}

/// Las acciones que dependen de cómo está el hilo. Las demás se ofrecen siempre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Can {
    pub snooze: bool,
    pub archive: bool,
    /// Hay un turno terminado que volver a mostrar como nuevo.
    pub unread: bool,
}

/// Hasta dónde se vio un hilo y qué pasó después, en milisegundos desde 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub updated: i64,
    pub visited: Option<i64>,
    pub completed: Option<i64>,
    /// Cuándo volvió de una pausa.
    pub woke: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: ThreadKey,
    pub title: String,
    pub section: Section,
    pub status: Status,
    /// Terminó y no se abrió desde entonces.
    pub unread: bool,
    /// Volvió de una pausa y no se abrió desde entonces.
    pub woke: bool,
    /// `shouldRecedeThreadListRow`, sin contar si está abierta o seleccionada.
    pub recede: bool,
    pub project_id: String,
    pub project: String,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    /// Drivers de los proveedores usados, del más viejo al actual (`claudeAgent`, `codex`…).
    pub providers: Vec<String>,
    pub model: Option<String>,
    /// La hora que se muestra, en milisegundos desde 1970: última actividad, o la de la sección.
    pub at: Option<i64>,
    /// Desde cuándo trabaja, o desde cuándo espera si el estado es `Waiting`.
    pub working_since: Option<i64>,
    pub snoozed_until: Option<i64>,
    /// Cuándo se lo reabrió la última vez: decide su lugar entre los activos.
    pub unsettled_at: Option<i64>,
    /// Fijado, aunque esté pausado o cerrado y se muestre en otra sección.
    pub pinned: bool,
    pub can: Can,
    /// El servidor está escribiendo otro título.
    pub retitling: bool,
    /// Cómo terminó el último pedido de otro título.
    pub retitled: Option<Retitled>,
    pub group: Option<Arc<str>>,
    pub group_name: Option<String>,
    pub pull_requests: Vec<Link>,
    pub issues: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shelf {
    pub section: Section,
    /// Ya ordenadas. Una fila sin cambios conserva su `Arc`.
    pub rows: Vec<Arc<Row>>,
    /// Las que el servidor dice que existen y todavía no se pidieron. Solo pasa en `Settled`.
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    pub id: Arc<str>,
    pub name: String,
    pub link: Connection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    /// Mostrando la copia guardada, sin confirmar con el servidor.
    Cached,
    Connecting,
    Online,
    Reconnecting,
    Offline(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sidebar {
    pub environments: Vec<Environment>,
    /// Siempre las cinco secciones, en orden, aunque estén vacías.
    pub shelves: Vec<Shelf>,
    /// Cuándo hay que recalcular aunque no llegue nada: despertar de una pausa, vencer una espera.
    pub refresh_at: Option<i64>,
}
