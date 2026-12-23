//! Dónde cortar lo que se escucha para transcribirlo mientras sigue la reunión: en las pausas, o
//! en el lugar más callado si nadie para.

use crate::{FRECUENCIA, Quien};

/// 50 ms.
const CUADRO: usize = FRECUENCIA as usize / 20;
/// Más bajo que esto es ruido de fondo.
const VOZ: f32 = 0.006;
/// Con esto ya se transcribe bien.
const LARGO: usize = 4 * 20;
const PAUSA: usize = 14;
/// Una pausa más larga corta aunque se haya dicho poco.
const SILENCIO: usize = 24;
const MAXIMO: usize = 28 * 20;
/// Lo que se deja antes de la primera palabra.
const ANTES: usize = 6;

/// Un pedazo para transcribir.
#[derive(Clone, Debug, PartialEq)]
pub struct Parte {
    pub quien: Quien,
    /// Milisegundos desde que empezó la reunión.
    pub desde: u64,
    pub pcm: Vec<i16>,
}

pub struct Cortador {
    quien: Quien,
    pcm: Vec<i16>,
    /// La fuerza de cada cuadro entero de `pcm`.
    cuadros: Vec<f32>,
    /// Cuántas veces sonó algo que no fuera cero.
    pub sono: bool,
}

impl Cortador {
    pub fn nuevo(quien: Quien) -> Self {
        Self {
            quien,
            pcm: Vec::new(),
            cuadros: Vec::new(),
            sono: false,
        }
    }

    /// `hasta`: a qué altura de la reunión termina lo que entra.
    pub fn entra(&mut self, muestras: &[f32], hasta: u64) -> Vec<Parte> {
        let mut salen = Vec::new();
        self.sono |= muestras.iter().any(|m| *m != 0.0);
        let mut faltan = muestras.len();
        for m in muestras {
            self.pcm.push((m.clamp(-1.0, 1.0) * 32767.0) as i16);
            faltan -= 1;
            if self.pcm.len() == (self.cuadros.len() + 1) * CUADRO {
                let ultimo = &self.pcm[self.pcm.len() - CUADRO..];
                let suma: f32 = ultimo
                    .iter()
                    .map(|m| (f32::from(*m) / 32767.0).powi(2))
                    .sum();
                self.cuadros.push((suma / CUADRO as f32).sqrt());
                let ahora = hasta.saturating_sub(ms(faltan));
                salen.extend(self.cortar(ahora));
            }
        }
        salen
    }

    fn cortar(&mut self, ahora: u64) -> Option<Parte> {
        let Some(voz) = self.cuadros.iter().rposition(|f| *f > VOZ) else {
            // Nadie habló todavía: se guarda solo el final, por si justo empieza.
            let sobran = self.cuadros.len().saturating_sub(ANTES);
            self.sacar(sobran);
            return None;
        };
        let van = self.cuadros.len();
        let callado = van - 1 - voz;
        if callado >= SILENCIO || van >= LARGO && callado >= PAUSA {
            return Some(self.parte(van, ahora));
        }
        if van < MAXIMO {
            return None;
        }
        // Nadie para: el lugar más callado de los últimos segundos.
        let desde = van - 6 * 20;
        let mas_callado = (desde..van).min_by(|a, b| self.cuadros[*a].total_cmp(&self.cuadros[*b]));
        Some(self.parte(mas_callado.unwrap_or(van), ahora))
    }

    fn sacar(&mut self, cuadros: usize) -> Vec<i16> {
        self.cuadros.drain(..cuadros);
        self.pcm.drain(..cuadros * CUADRO).collect()
    }

    fn parte(&mut self, cuadros: usize, ahora: u64) -> Parte {
        let desde = ahora.saturating_sub(ms(self.pcm.len()));
        let pcm = self.sacar(cuadros);
        Parte {
            quien: self.quien,
            desde,
            pcm,
        }
    }

    /// Lo que quedó sin cortar al terminar la reunión.
    pub fn termina(&mut self, ahora: u64) -> Option<Parte> {
        let hay = self.cuadros.iter().any(|f| *f > VOZ);
        hay.then(|| self.parte(self.cuadros.len(), ahora))
    }
}

fn ms(muestras: usize) -> u64 {
    muestras as u64 * 1000 / u64::from(FRECUENCIA)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn habla(segundos: f32) -> Vec<f32> {
        let n = (segundos * FRECUENCIA as f32) as usize;
        (0..n).map(|i| (i as f32 * 0.1).sin() * 0.2).collect()
    }

    fn calla(segundos: f32) -> Vec<f32> {
        vec![0.0; (segundos * FRECUENCIA as f32) as usize]
    }

    fn todo(c: &mut Cortador, que: &[Vec<f32>]) -> Vec<Parte> {
        let mut van = 0;
        let mut salen = Vec::new();
        for p in que.concat().chunks(1_234) {
            van += p.len();
            salen.extend(c.entra(p, ms(van)));
        }
        salen.extend(c.termina(ms(van)));
        salen
    }

    #[test]
    fn corta_en_las_pausas_y_dice_cuando_empezo_cada_una() {
        let mut c = Cortador::nuevo(Quien::Ellos);
        let p = todo(
            &mut c,
            &[calla(10.0), habla(5.0), calla(3.0), habla(0.5), calla(5.0)],
        );
        assert_eq!(
            p.len(),
            2,
            "{:?}",
            p.iter().map(|p| p.desde).collect::<Vec<_>>()
        );
        assert!(p[0].desde.abs_diff(9_700) <= 100, "{}", p[0].desde);
        assert!(p[1].desde.abs_diff(17_700) <= 100, "{}", p[1].desde);
        // Con lo que se dijo adentro.
        assert!(p[0].pcm.len() >= 5 * FRECUENCIA as usize);
    }

    #[test]
    fn sin_pausas_no_pierde_nada_ni_se_pasa_de_largo() {
        let mut c = Cortador::nuevo(Quien::Yo);
        let p = todo(&mut c, &[habla(90.0)]);
        assert!(p.len() >= 3);
        assert!(p.iter().all(|p| p.pcm.len() <= MAXIMO * CUADRO));
        assert_eq!(p.iter().map(|p| p.pcm.len()).sum::<usize>(), 90 * 16_000);
    }

    #[test]
    fn el_silencio_no_se_transcribe() {
        let mut c = Cortador::nuevo(Quien::Yo);
        assert!(todo(&mut c, &[calla(120.0)]).is_empty());
        assert!(c.pcm.len() <= (ANTES + 1) * CUADRO);
        assert!(!c.sono);
    }
}
