//! Estado local de T3: proyección de un hilo, lista de hilos, reconexión y reglas de la barra lateral.
//!
//! No puede depender de `rune` ni de crates de OpenCode: lo comparten escritorio y celular.

pub mod projection;

pub use projection::{Projection, VisibleItem};
