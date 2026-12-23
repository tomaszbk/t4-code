//! Cuánto esperar antes de reintentar.
//!
//! Tiempos de T3 Code: `packages/client-runtime/src/connection/supervisor.ts` (conexión) y
//! `packages/client-runtime/src/rpc/client.ts` (suscripción).

use std::time::Duration;

const BASE: u64 = 1_000;
/// T3 Code espera hasta 5 minutos. Acá la PC puede volver mientras se mira la pantalla.
const MAX: u64 = 30_000;
const FIRST_LOSS: f64 = 250.0;
/// Una conexión que duró esto se considera sana, y la próxima caída empieza de cero.
const STABLE: Duration = Duration::from_secs(30);

/// Espera creciente entre conexiones.
#[derive(Debug, Clone, Default)]
pub struct Backoff {
    failures: u32,
}

impl Backoff {
    /// Se cayó una conexión que llegó a abrirse. `random` va de 0 a 1.
    pub fn lost(&mut self, connected_for: Duration, random: f64) -> Duration {
        if connected_for >= STABLE {
            self.failures = 0;
        }
        if self.failures == 0 {
            // La primera caída se reintenta casi enseguida, pero cuenta para las siguientes.
            self.failures = 1;
            return Duration::from_millis((FIRST_LOSS * (0.5 + random / 2.0)) as u64);
        }
        self.failed(random)
    }

    /// No se pudo abrir.
    pub fn failed(&mut self, random: f64) -> Duration {
        self.failures += 1;
        let ceiling = BASE.saturating_mul(1 << self.failures.min(20)).min(MAX) as f64;
        Duration::from_millis((ceiling / 2.0 + ceiling / 2.0 * random) as u64)
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }
}

/// Espera entre suscripciones sobre una conexión sana: 250 ms, 500 ms… hasta 30 s.
pub fn resubscribe_delay(retries: u32) -> Duration {
    Duration::from_millis((250u64 << retries.min(10)).min(30_000))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(d: Duration) -> u128 {
        d.as_millis()
    }

    #[test]
    fn crece_y_se_reinicia() {
        let short = Duration::from_secs(1);
        let mut b = Backoff::default();
        assert_eq!(ms(b.lost(short, 0.0)), 125);
        assert_eq!(ms(b.failed(0.0)), 2_000);
        assert_eq!(ms(b.failed(1.0)), 8_000);
        // Volvió a abrir y se cayó enseguida: no se reinicia.
        assert_eq!(ms(b.lost(short, 0.0)), 8_000);
        for _ in 0..40 {
            assert!(ms(b.failed(1.0)) <= 30_000);
        }
        assert_eq!(ms(b.lost(Duration::from_secs(31), 1.0)), 250);
        let mut cold = Backoff::default();
        assert_eq!(ms(cold.failed(0.0)), 1_000);
    }

    #[test]
    fn suscripcion() {
        assert_eq!(
            [0, 1, 2, 7, 90].map(|n| ms(resubscribe_delay(n))),
            [250, 500, 1_000, 30_000, 30_000]
        );
    }
}
