//! Estado local de T3: proyección de un hilo, lista de hilos, reconexión y reglas de la barra lateral.
//!
//! No puede depender de `rune` ni de crates de OpenCode: lo comparten escritorio y celular.

pub mod bodies;
pub mod js;
pub mod projection;
pub mod record;
pub mod reducer;
pub mod timeline;

pub use projection::{Projection, VisibleItem};
pub use reducer::{Applied, Partial, ReduceError, Reducer};
