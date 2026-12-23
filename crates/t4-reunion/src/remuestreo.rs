//! De la frecuencia de la placa a otra más baja, de a pedazos: un filtro pasabajos (sinc con ventana
//! de Hann) evaluado donde cae cada muestra nueva.

/// Cruces por cero de cada lado.
const LADO: f64 = 12.0;

pub struct Remuestreo {
    paso: f64,
    /// La mitad del filtro, en muestras de entrada.
    medio: f64,
    quedan: Vec<f32>,
    /// Dónde cae la próxima muestra, dentro de `quedan`.
    en: f64,
}

impl Remuestreo {
    pub fn nuevo(de: u32, a: u32) -> Self {
        let paso = f64::from(de) / f64::from(a);
        let medio = LADO * paso.max(1.0);
        Self {
            paso,
            medio,
            quedan: vec![0.0; medio.ceil() as usize],
            en: medio.ceil(),
        }
    }

    pub fn entra(&mut self, muestras: &[f32], sale: &mut Vec<f32>) {
        if self.paso == 1.0 {
            sale.extend_from_slice(muestras);
            return;
        }
        self.quedan.extend_from_slice(muestras);
        let ancho = self.paso.max(1.0);
        while self.en + self.medio < self.quedan.len() as f64 {
            let desde = (self.en - self.medio).ceil().max(0.0) as usize;
            let hasta = (self.en + self.medio).floor() as usize;
            let (mut suma, mut peso) = (0.0, 0.0);
            for (i, m) in self.quedan[desde..=hasta].iter().enumerate() {
                let x = ((desde + i) as f64 - self.en) / ancho;
                let sinc = match x == 0.0 {
                    true => 1.0,
                    false => (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x),
                };
                let w = sinc * (0.5 + 0.5 * (std::f64::consts::PI * x / LADO).cos());
                suma += w * f64::from(*m);
                peso += w;
            }
            sale.push((suma / peso) as f32);
            self.en += self.paso;
        }
        let sobran = ((self.en - self.medio).floor().max(0.0) as usize).min(self.quedan.len());
        self.quedan.drain(..sobran);
        self.en -= sobran as f64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tono(hz: f64, de: u32, n: usize) -> Vec<f32> {
        let w = std::f64::consts::TAU * hz / f64::from(de);
        (0..n).map(|i| (w * i as f64).sin() as f32).collect()
    }

    fn fuerza(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn deja_la_voz_y_saca_lo_que_no_entra() {
        for de in [44_100, 48_000] {
            for (hz, minimo, maximo) in [(440.0, 0.69, 0.72), (12_000.0, 0.0, 0.01)] {
                let mut r = Remuestreo::nuevo(de, 16_000);
                let mut sale = Vec::new();
                // De a pedazos desparejos, como llegan.
                for p in tono(hz, de, de as usize).chunks(517) {
                    r.entra(p, &mut sale);
                }
                assert!((15_980..=16_000).contains(&sale.len()), "{}", sale.len());
                let f = fuerza(&sale[100..15_900]);
                assert!((minimo..=maximo).contains(&f), "{de} {hz}: {f}");
            }
        }
    }
}
