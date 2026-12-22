//! Cuánta calidad de imagen aguanta la conexión.
//!
//! La medida es el ancho de banda: cuánto tardó en entrar cada cuadro desde que empezó a llegar. La
//! demora de ida y vuelta no cuenta, porque bajar la calidad no la mejora. De ahí sale cuánto
//! tardaría un cuadro quieto en calidad normal, y eso decide.

use std::collections::VecDeque;
use std::time::Duration;

/// Calidad JPEG (sin valor, la del servidor: 70) y tope del tamaño, como parte del normal.
const NIVELES: [(Option<u8>, f32); 3] = [(None, 1.0), (Some(35), 1.0), (Some(35), 0.6)];
/// Cuánto pesa en cada nivel un cuadro que en el normal pesa 1. Medido en 0D para el segundo.
const PESO: [f64; 3] = [1.0, 0.45, 0.2];
/// Un cuadro quieto que tarda más que esto en entrar se nota al escribir.
const LENTO: Duration = Duration::from_millis(60);
/// Para volver a subir hace falta que sobre: si no, iría y vendría.
const HOLGADO: Duration = Duration::from_millis(30);
/// Con menos no alcanza para medir.
const MINIMO: u64 = 48 * 1024;
const VENTANA: usize = 12;
/// Cuánto se queda abajo antes de probar subir. Se duplica si subir no anduvo.
const ESPERA: f64 = 10.0;
const ESPERA_MAX: f64 = 160.0;

#[derive(Debug)]
pub struct Enlace {
    nivel: usize,
    muestras: VecDeque<(u64, Duration)>,
    /// El cuadro más pesado de los últimos, llevado al nivel normal.
    pesado: f64,
    desde: f64,
    espera: f64,
}

impl Default for Enlace {
    fn default() -> Self {
        Self {
            nivel: 0,
            muestras: VecDeque::new(),
            pesado: 0.0,
            desde: 0.0,
            espera: ESPERA,
        }
    }
}

impl Enlace {
    pub fn nivel(&self) -> usize {
        self.nivel
    }

    pub fn calidad(&self) -> Option<u8> {
        NIVELES[self.nivel].0
    }

    pub fn tope(&self) -> f32 {
        NIVELES[self.nivel].1
    }

    /// Bytes por segundo, si ya se midió bastante.
    pub fn ancho_de_banda(&self) -> Option<f64> {
        let (bytes, tiempo) = self
            .muestras
            .iter()
            .fold((0, Duration::ZERO), |(b, t), m| (b + m.0, t + m.1));
        // En la misma máquina entra todo junto: se cuenta como mucho, y no como infinito.
        (bytes >= MINIMO && self.muestras.len() >= 3)
            .then(|| bytes as f64 / tiempo.as_secs_f64().max(1e-4))
    }

    /// Anota un cuadro. `bytes` y `tiempo` son los de la entrada; `peso`, lo que mide el JPEG.
    pub fn anotar(&mut self, bytes: u64, tiempo: Duration, peso: usize) {
        if bytes > 0 {
            self.muestras.push_back((bytes, tiempo));
            if self.muestras.len() > VENTANA {
                self.muestras.pop_front();
            }
        }
        // Baja de a poco: una página liviana deja de contar como pesada.
        self.pesado = (self.pesado * 0.98).max(peso as f64 / PESO[self.nivel]);
    }

    /// El nivel al que convendría ir, si no es el de ahora.
    pub fn conviene(&self, ahora: f64) -> Option<usize> {
        let banda = self.ancho_de_banda()?;
        let en = |nivel: usize| Duration::from_secs_f64(self.pesado * PESO[nivel] / banda);
        if self.nivel + 1 < NIVELES.len() && en(self.nivel) > LENTO {
            // De una al que alcance: cada cambio cuesta una reconexión.
            let muy_lenta = self.nivel == 0 && en(1) > LENTO * 2;
            return Some(self.nivel + 1 + usize::from(muy_lenta));
        }
        let puede_subir = self.nivel > 0 && ahora - self.desde >= self.espera;
        (puede_subir && en(self.nivel - 1) < HOLGADO).then(|| self.nivel - 1)
    }

    /// Cambia de nivel si hace falta. `true` si cambió: hay que volver a conectar.
    pub fn decidir(&mut self, ahora: f64) -> bool {
        let Some(nuevo) = self.conviene(ahora) else {
            return false;
        };
        if nuevo > self.nivel && self.desde > 0.0 && ahora - self.desde < self.espera {
            self.espera = (self.espera * 2.0).min(ESPERA_MAX);
        }
        self.nivel = nuevo;
        self.desde = ahora;
        self.muestras.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manda `n` cuadros de `kb` por una línea de `mbps`.
    fn mandar(e: &mut Enlace, n: usize, kb: usize, mbps: f64) {
        for _ in 0..n {
            let bytes = (kb as f64 * PESO[e.nivel()] * 1024.0) as u64;
            let t = Duration::from_secs_f64(bytes as f64 * 8.0 / (mbps * 1e6));
            e.anotar(bytes, t, bytes as usize);
        }
    }

    #[test]
    fn baja_con_la_linea_lenta_y_vuelve() {
        let mut e = Enlace::default();
        mandar(&mut e, 10, 250, 500.0);
        assert!(!e.decidir(1.0), "en una línea rápida queda como está");
        mandar(&mut e, 12, 250, 20.0);
        assert!(e.decidir(2.0) && e.calidad() == Some(35));
        // A 20 Mbit/s la calidad baja alcanza: ni sube ni sigue bajando.
        for s in 3..60 {
            mandar(&mut e, 5, 250, 20.0);
            assert!(!e.decidir(f64::from(s)), "segundo {s}");
        }
        mandar(&mut e, 12, 250, 200.0);
        assert!(e.decidir(61.0) && e.calidad().is_none());
    }

    #[test]
    fn muy_lenta_achica_la_imagen() {
        let mut e = Enlace::default();
        mandar(&mut e, 5, 250, 3.0);
        assert!(e.decidir(1.0));
        assert_eq!((e.nivel(), e.tope()), (2, 0.6));
    }

    #[test]
    fn si_subir_falla_espera_mas() {
        let mut e = Enlace::default();
        let mut cambios = 0;
        let mut t = 0.0;
        // Una línea que mide bien quieta y mal con uso.
        while t < 300.0 {
            t += 1.0;
            let linea = if e.nivel() == 0 { 20.0 } else { 200.0 };
            mandar(&mut e, 12, 250, linea);
            cambios += usize::from(e.decidir(t));
        }
        assert!(cambios < 14, "{cambios} cambios en 5 minutos");
    }

    #[test]
    fn poco_trafico_no_decide() {
        let mut e = Enlace::default();
        mandar(&mut e, 2, 10, 0.5);
        assert!(!e.decidir(1.0) && e.ancho_de_banda().is_none());
    }
}
