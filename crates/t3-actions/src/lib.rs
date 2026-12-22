//! Lo que el usuario hace sobre un servidor de T3 Code: mensajes, cola, adjuntos, hilos, pedidos y
//! equipos vinculados.
//!
//! No puede depender de `rune` ni de crates de OpenCode: la comparten escritorio y celular.
//!
//! - [`Server`] junta las acciones. Todas bloquean: se llaman fuera del hilo de la interfaz.
//! - Las reglas (qué se puede hacer y cuándo) son funciones puras sobre [`Config`] y
//!   [`t3_state::Projection`], para llamarlas al dibujar.

pub mod config;
mod failure;
pub mod selection;
mod server;
pub mod slash;

pub use config::{Config, ConfigFeed, InteractionMode, Provider, RuntimeMode};
pub use failure::{Failure, Refusal};
pub use selection::{OptionValue, Selection};
pub use server::{Pending, Receipt, Server};
