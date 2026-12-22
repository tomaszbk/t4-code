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

impl Css {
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
