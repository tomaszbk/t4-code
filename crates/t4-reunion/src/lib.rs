//! Escuchar una reunión en esta Mac: el audio del sistema (los demás) y el del micrófono (uno),
//! partidos en pedazos para transcribir, y el acta con lo que dijo cada uno.
//!
//! El audio no se guarda en el disco: lo que queda es el texto.

mod acta;
mod cortador;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(test, target_os = "macos"))]
mod remuestreo;

pub use acta::{Acta, Dicho, Libreta, Quien, reloj};
pub use cortador::{Cortador, Parte};
#[cfg(target_os = "macos")]
pub use mac::{Permiso, Sistema, pedir_permiso, permiso};

/// La que espera el modelo de voz.
pub const FRECUENCIA: u32 = 16_000;
