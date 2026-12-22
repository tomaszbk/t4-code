//! Cliente del protocolo de T3 Code (servidor oficial, sin modificar).
//!
//! Este crate no puede depender de `rune` ni de crates de OpenCode: lo comparten escritorio y celular.

pub mod auth;
mod error;
pub mod preview;
pub mod rpc;

pub use auth::{Environment, Session};
pub use error::{Error, Result};
pub use rpc::{Client, Subscription};

/// `ORCHESTRATION_PROTOCOL_VERSION` en `contracts/src/environment.ts`.
pub const PROTOCOL_VERSION: u32 = 2;
