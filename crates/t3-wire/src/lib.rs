//! Cliente del protocolo de T3 Code (servidor oficial, sin modificar).
//!
//! Este crate no puede depender de `rune` ni de crates de OpenCode: lo comparten escritorio y celular.

pub mod auth;
mod error;
pub mod json;
pub mod model;
pub mod preview;
pub mod rpc;
pub mod voice;

pub use auth::{Environment, Session};
pub use error::{Error, Result};
pub use rpc::{Canceller, Client, Subscription};

/// Bytes al azar del generador que ya trae rustls. Para ids y para repartir los reintentos.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut bytes)
        .expect("el sistema da números al azar");
    bytes
}

/// Un id nuevo con forma de UUID v4, para `commandId`, `threadId` y `messageId`.
pub fn new_id() -> String {
    let mut b = random::<16>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let parts = [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]];
    parts.join("-")
}

/// `ORCHESTRATION_PROTOCOL_VERSION` en `contracts/src/environment.ts`.
pub const PROTOCOL_VERSION: u32 = 2;
