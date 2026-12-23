//! Estado local de T3: proyección de un hilo, lista de hilos, reconexión y reglas de la barra lateral.
//!
//! No puede depender de `rune` ni de crates de OpenCode: lo comparten escritorio y celular.

pub mod backoff;
pub mod bodies;
pub mod cache;
pub mod cite;
pub mod command;
pub mod defaults;
pub mod history;
pub mod js;
pub mod link;
pub mod live;
pub mod order;
pub mod projection;
pub mod record;
pub mod reducer;
pub mod shell;
pub mod shells;
pub mod sidebar;
pub mod thread;
pub mod timeline;

pub use cite::Citation;
pub use command::{Check, Command, Effect, Sent};
pub use link::{Link, LinkState};
pub use live::{Live, Tap};
pub use projection::{Projection, VisibleItem};
pub use reducer::{Applied, Partial, ReduceError, Reducer};
pub use shells::{Server, Shells};
pub use thread::{Options, Phase, Request, Snapshot, Step, Thread};
