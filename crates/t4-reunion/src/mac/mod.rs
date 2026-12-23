//! El audio del sistema, ya a 16 kHz.

mod permiso;
mod ring;
mod tap;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub use permiso::{Permiso, pedir_permiso, permiso};

use crate::FRECUENCIA;
use crate::remuestreo::Remuestreo;

/// Core Audio llama unas 90 veces por segundo, suene algo o no.
const CORTADO: Duration = Duration::from_secs(3);

struct Abierto {
    // Va primero: se desarma antes que lo que lee.
    _tap: tap::Tap,
    lee: ring::SampleConsumer,
    pasa: Remuestreo,
}

/// Lo que suena en la Mac. Si se corta, por ejemplo al cambiar de auriculares, se vuelve a abrir solo.
pub struct Sistema {
    abierto: Option<Abierto>,
    vueltas: Arc<AtomicU64>,
    vistas: (u64, Instant),
    crudo: Vec<f32>,
}

impl Sistema {
    pub fn abrir() -> Result<Sistema, String> {
        let mut s = Sistema {
            abierto: None,
            vueltas: Arc::default(),
            vistas: (0, Instant::now()),
            crudo: Vec::new(),
        };
        s.reabrir()?;
        Ok(s)
    }

    fn reabrir(&mut self) -> Result<(), String> {
        self.abierto = None;
        self.vistas.1 = Instant::now();
        let (tap, de, lee) = tap::Tap::start(self.vueltas.clone())?;
        self.abierto = Some(Abierto {
            _tap: tap,
            lee,
            pasa: Remuestreo::nuevo(de, FRECUENCIA),
        });
        Ok(())
    }

    /// Agrega a `sale` lo que llegó desde la última vez.
    pub fn leer(&mut self, sale: &mut Vec<f32>) {
        if let Some(a) = &mut self.abierto {
            self.crudo.clear();
            a.lee.drain_into(&mut self.crudo);
            a.pasa.entra(&self.crudo, sale);
        }
        let van = self.vueltas.load(Ordering::Relaxed);
        if van != self.vistas.0 {
            self.vistas = (van, Instant::now());
        } else if self.vistas.1.elapsed() > CORTADO {
            let _ = self.reabrir();
        }
    }
}
