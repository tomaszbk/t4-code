//! Señalar cosas en la pantalla de esta Mac mientras se habla: sacar las fotos, encontrar a cuál se
//! refiere cada «acá», y armar el texto que las nombra.
//!
//! La idea es de Hex (https://github.com/anomalyco/hex) y de Freefall, los dos MIT.

#[cfg(target_os = "macos")]
mod mac;
mod nota;
mod senas;

#[cfg(target_os = "macos")]
pub use mac::{
    Camara, al_frente, olvidar_permiso, pantalla_de, pedir_permiso, permiso, puntero, rect_de,
    ventana_en,
};
pub use nota::{Dicho, Nota, nombre};
pub use senas::{Ubicada, senas_en, ubicar};

/// En puntos, desde la esquina de arriba a la izquierda de la pantalla principal.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn tiene(&self, [x, y]: [f64; 2]) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// Lo que está en los dos. Vacío si no se tocan.
    pub fn comun(&self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect {
            x,
            y,
            w: ((self.x + self.w).min(o.x + o.w) - x).max(0.0),
            h: ((self.y + self.h).min(o.y + o.h) - y).max(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pantalla {
    pub id: u32,
    pub rect: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ventana {
    pub id: u32,
    pub rect: Rect,
}

/// Qué parte se fotografía.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Encuadre {
    /// La pantalla donde esté el puntero.
    #[default]
    Pantalla,
    Area(Rect),
    /// Donde esté esa ventana en el momento de la foto.
    Ventana(u32),
}
