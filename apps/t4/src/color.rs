//! Colores escritos como en CSS: `oklch`, `color-mix` y alfa.
//!
//! Las cuentas se hacen en sRGB sin recortar, igual que el navegador: `color-mix(in srgb, …)` puede
//! partir de un color que no entra en la pantalla. Se recorta recién al pintar.

/// sRGB con su curva, sin recortar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Css {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

pub const fn hex(rgb: u32) -> Css {
    let [_, r, g, b] = rgb.to_be_bytes();
    Css {
        r: r as f64 / 255.0,
        g: g as f64 / 255.0,
        b: b as f64 / 255.0,
        a: 1.0,
    }
}

/// `oklch(l c h)`, con `l` de 0 a 1 y `h` en grados.
pub fn oklch(l: f64, c: f64, h: f64) -> Css {
    let (seno, coseno) = h.to_radians().sin_cos();
    oklab(l, c * coseno, c * seno)
}

pub fn oklab(l: f64, a: f64, b: f64) -> Css {
    let l3 = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m3 = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s3 = (l - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
    Css {
        r: curva(4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3),
        g: curva(-1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3),
        b: curva(-0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3),
        a: 1.0,
    }
}

fn curva(v: f64) -> f64 {
    let m = v.abs();
    let c = if m <= 0.003_130_8 {
        m * 12.92
    } else {
        1.055 * m.powf(1.0 / 2.4) - 0.055
    };
    c.copysign(v)
}

/// Curva de sRGB, al revés.
fn lineal(v: f64) -> f64 {
    let m = v.abs();
    let l = if m <= 0.040_45 {
        m / 12.92
    } else {
        ((m + 0.055) / 1.055).powf(2.4)
    };
    l.copysign(v)
}

const LAB_E: f64 = 216.0 / 24_389.0;
const LAB_K: f64 = 24_389.0 / 27.0;

/// CIE Lab con el blanco D50, como lo define CSS.
fn a_lab(c: Css) -> [f64; 3] {
    let (r, g, b) = (lineal(c.r), lineal(c.g), lineal(c.b));
    let f = |v: f64| match v > LAB_E {
        true => v.cbrt(),
        false => (LAB_K * v + 16.0) / 116.0,
    };
    let x = f((0.436_065_7 * r + 0.385_151_5 * g + 0.143_078_4 * b) / 0.964_295_7);
    let y = f(0.222_493_2 * r + 0.716_887_0 * g + 0.060_616_9 * b);
    let z = f((0.013_923_9 * r + 0.097_081_3 * g + 0.714_098_6 * b) / 0.825_104_6);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

fn de_lab([l, a, b]: [f64; 3], alfa: f64) -> Css {
    let fy = (l + 16.0) / 116.0;
    let f = |v: f64| match v.powi(3) > LAB_E {
        true => v.powi(3),
        false => (116.0 * v - 16.0) / LAB_K,
    };
    let x = f(fy + a / 500.0) * 0.964_295_7;
    let y = f(fy);
    let z = f(fy - b / 200.0) * 0.825_104_6;
    Css {
        r: curva(3.134_187_2 * x - 1.617_209_1 * y - 0.490_694_1 * z),
        g: curva(-0.978_749_9 * x + 1.916_130_4 * y + 0.033_433_4 * z),
        b: curva(0.071_963_9 * x - 0.228_993_9 * y + 1.405_754_0 * z),
        a: alfa,
    }
}

impl Css {
    /// `color-mix(in lab, self P%, otro)`, entre colores opacos.
    pub fn mezcla_lab(self, p: f64, otro: Css) -> Css {
        let (x, y) = (a_lab(self), a_lab(otro));
        de_lab(std::array::from_fn(|i| x[i] * p + y[i] * (1.0 - p)), 1.0)
    }

    /// `color-mix(in srgb, self P%, transparent)`.
    pub fn alfa(self, a: f64) -> Css {
        Css {
            a: self.a * a,
            ..self
        }
    }

    /// `color-mix(in srgb, self P%, otro)`, con el alfa premultiplicado.
    pub fn mezcla(self, p: f64, otro: Css) -> Css {
        let a = self.a * p + otro.a * (1.0 - p);
        let m = |x: f64, y: f64| {
            if a == 0.0 {
                0.0
            } else {
                (x * self.a * p + y * otro.a * (1.0 - p)) / a
            }
        };
        Css {
            r: m(self.r, otro.r),
            g: m(self.g, otro.g),
            b: m(self.b, otro.b),
            a,
        }
    }

    pub fn bytes(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    pub fn hex(self) -> String {
        let [r, g, b, a] = self.bytes();
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }

    pub fn pintar(self) -> rune::Color {
        let [r, g, b, _] = self.bytes();
        rune::Color::srgb_u8(r, g, b).alpha(self.a as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los tres se midieron en T3, sobre negro.
    #[test]
    fn mezcla_en_lab_como_el_navegador() {
        let (negro, verde) = (hex(0), oklch(0.696, 0.17, 162.48));
        let linea = negro.mezcla_lab(0.8, negro.mezcla(0.7, verde));
        assert_eq!(linea.bytes()[..3], [0x02, 0x11, 0x0b]);
        let numero = negro.mezcla_lab(0.85, negro.mezcla(0.6, verde));
        assert_eq!(numero.bytes()[..3], [0x04, 0x11, 0x0b]);
        let blanco = hex(0xffffff);
        assert_eq!(blanco.mezcla_lab(0.3, blanco).bytes(), blanco.bytes());
    }
}
