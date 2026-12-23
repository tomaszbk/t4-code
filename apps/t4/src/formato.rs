//! Horas y siglas como las escribe T3.

/// `formatCompactRelativeElapsed` de `packages/client-runtime/src/relativeTime.ts` (T3 Code, MIT).
pub fn hace(ahora: i64, cuando: i64) -> String {
    let min = (ahora - cuando).max(0) / 60_000;
    match min {
        0 => "now".into(),
        1..60 => format!("{min}m"),
        60..1440 => format!("{}h", min / 60),
        _ => format!("{}d", min / 1440),
    }
}

/// `formatRelativeTimeLabel`, del mismo archivo.
pub fn hace_tanto(ahora: i64, cuando: i64) -> String {
    match hace(ahora, cuando).as_str() {
        "now" => "just now".into(),
        x => format!("{x} ago"),
    }
}

/// La hora del reloj de esta PC: `3:45 PM` o `15:45`.
pub fn hora(ms: i64, doce: bool) -> String {
    aca(ms)
        .strftime(if doce { "%-I:%M %p" } else { "%H:%M" })
        .to_string()
}

fn aca(ms: i64) -> jiff::Zoned {
    let cuando = jiff::Timestamp::from_millisecond(ms).unwrap_or_default();
    cuando.to_zoned(jiff::tz::TimeZone::system())
}

/// `Dec 23`.
pub fn dia(ms: i64) -> String {
    aca(ms).strftime("%b %-d").to_string()
}

/// `2026-12-23-1545`, para el nombre de un archivo.
pub fn para_archivo(ms: i64) -> String {
    aca(ms).strftime("%Y-%m-%d-%H%M").to_string()
}

/// Una hora escrita por la persona, con AM y PM o sin, como `HH:MM`: `9:30`, `19:42`, `7:42 pm`.
pub fn leer_hora(escrita: &str) -> Option<String> {
    let junta: String = escrita.to_lowercase().split_whitespace().collect();
    let junta = junta.replace("a.m.", "am").replace("p.m.", "pm");
    let (numeros, tarde) = match (junta.strip_suffix("am"), junta.strip_suffix("pm")) {
        (Some(n), _) => (n, Some(false)),
        (_, Some(n)) => (n, Some(true)),
        _ => (&*junta, None),
    };
    // Sin minutos solo se entiende con AM o PM.
    let (h, m) = match numeros.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h, m),
        None if tarde.is_some() => (numeros, "00"),
        _ => return None,
    };
    let cifras = |x: &str| x.bytes().all(|b| b.is_ascii_digit()) && (1..=2).contains(&x.len());
    let (h, m): (u32, u32) = match cifras(h) && cifras(m) {
        true => (h.parse().ok()?, m.parse().ok()?),
        false => return None,
    };
    let h = match tarde {
        Some(tarde) if (1..=12).contains(&h) => h % 12 + if tarde { 12 } else { 0 },
        None if h < 24 => h,
        _ => return None,
    };
    (m < 60).then(|| format!("{h:02}:{m:02}"))
}

/// macOS muestra las horas con AM y PM: lo dice el formato que arma para la región y lo que la
/// persona haya elegido en System Settings.
#[cfg(target_os = "macos")]
pub fn doce_en_el_sistema() -> bool {
    use core_foundation::base::TCFType;
    use core_foundation::string::CFString;
    use core_foundation_sys::{date_formatter, locale};

    let plantilla = CFString::from_static_string("j");
    // SAFETY: son llamadas de CoreFoundation sin estado. Las dos primeras devuelven objetos propios
    // (o nada), que los envoltorios sueltan una sola vez.
    let formato = unsafe {
        let region = locale::CFLocaleCopyCurrent();
        if region.is_null() {
            return true;
        }
        let formato = date_formatter::CFDateFormatterCreateDateFormatFromTemplate(
            std::ptr::null(),
            plantilla.as_concrete_TypeRef(),
            0,
            region,
        );
        core_foundation_sys::base::CFRelease(region.cast());
        if formato.is_null() {
            return true;
        }
        CFString::wrap_under_create_rule(formato)
    };
    formato.to_string().contains(['a', 'b', 'B'])
}

#[cfg(not(target_os = "macos"))]
pub fn doce_en_el_sistema() -> bool {
    true
}

/// `formatWorkingDurationLabel` de `state/models.ts`.
pub fn trabajo(ahora: i64, desde: i64) -> String {
    let s = (ahora - desde).max(0) / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        _ => format!("{}h {}m", s / 3600, s / 60 % 60),
    }
}

/// `snoozeWakeLabel` de `state/threadSettled.ts`. Una pausa sin fin llega con el año 9999.
pub fn despierta(ahora: i64, cuando: i64) -> String {
    const SIN_FIN: i64 = 32_503_680_000_000;
    if cuando >= SIN_FIN {
        return "∞".into();
    }
    if cuando <= ahora {
        return "now".into();
    }
    match (cuando.div_euclid(60_000) - ahora.div_euclid(60_000)).max(1) {
        m @ 1..60 => format!("{m}m"),
        m @ 60..1440 => format!("{}h", (m + 59) / 60),
        m => format!("{}d", (m + 1439) / 1440),
    }
}

/// `useDiffTotalFormat`: entero hasta 99,999 y después abreviado.
pub fn total(n: u64) -> String {
    if n >= 100_000 {
        let (de, letra) = match n {
            1_000_000.. => (1_000_000, "M"),
            _ => (1_000, "K"),
        };
        let decimos = n * 10 / de;
        return match decimos {
            0..100 if !decimos.is_multiple_of(10) => {
                format!("{}.{}{letra}", decimos / 10, decimos % 10)
            }
            _ => format!("{}{letra}", decimos / 10),
        };
    }
    match n / 1000 {
        0 => n.to_string(),
        miles => format!("{miles},{:03}", n % 1000),
    }
}

/// `projectMonogram` de `packages/shared/src/projectMonogram.ts`, sin las reglas para escrituras
/// que apilan letras.
pub fn sigla(proyecto: &str) -> String {
    let palabras: Vec<&str> = proyecto
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect();
    let Some(primera) = palabras.first() else {
        return "PR".into();
    };
    let mut letras = primera.chars();
    let a = letras.next().unwrap_or('P');
    if ('\u{3040}'..='\u{30ff}').contains(&a)
        || ('\u{3400}'..='\u{9fff}').contains(&a)
        || ('\u{ac00}'..='\u{d7a3}').contains(&a)
    {
        return a.into();
    }
    let b = letras
        .clone()
        .find(|c| c.is_numeric())
        .or_else(|| match palabras.len() {
            1 => letras.next_back(),
            _ => palabras.last()?.chars().next(),
        })
        .unwrap_or(a);
    let mayuscula = |c: char| c.to_uppercase().next().unwrap_or(c);
    [mayuscula(a), mayuscula(b)].iter().collect()
}

/// El lugar del color de un proyecto en la lista de T3 (`apps/web/src/projectIdentity.ts`).
pub fn color_de(proyecto: &str, cuantos: usize) -> usize {
    let nombre = proyecto.trim().to_lowercase();
    let semilla = if nombre.is_empty() {
        "project"
    } else {
        &nombre
    };
    semilla
        .chars()
        .fold(0, |i, c| (i * 31 + c as usize) % cuantos)
}

/// Un título puede traer saltos de línea. Se muestran como un espacio, igual que en la web.
pub fn una_linea(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn una_hora_se_puede_escribir_de_varias_formas() {
        for (escrita, es) in [
            ("9:30", "09:30"),
            (" 19:42 ", "19:42"),
            ("7:42 PM", "19:42"),
            ("7:42pm", "19:42"),
            ("12:05 a.m.", "00:05"),
            ("12 pm", "12:00"),
            ("0:00", "00:00"),
        ] {
            assert_eq!(leer_hora(escrita).as_deref(), Some(es), "{escrita}");
        }
        for mala in [
            "", "9", "25:99", "24:00", "13:00 pm", "0:10 am", "9:3", "nueve", "+9:30",
        ] {
            assert_eq!(leer_hora(mala), None, "{mala}");
        }
    }

    #[test]
    fn un_titulo_ocupa_un_solo_renglon() {
        assert_eq!(super::una_linea(" uno\n\ndos  tres\t"), "uno dos tres");
    }

    use super::*;

    #[test]
    fn horas() {
        const MIN: i64 = 60_000;
        for (min, texto) in [
            (0, "now"),
            (5, "5m"),
            (59, "59m"),
            (60, "1h"),
            (1439, "23h"),
            (1440, "1d"),
            (90_000, "62d"),
        ] {
            assert_eq!(hace(min * MIN + 1, 0), texto);
        }
        assert_eq!(hace(0, MIN), "now", "un reloj adelantado");
        assert_eq!(
            [trabajo(9_999, 0), trabajo(61_000, 0), trabajo(3_720_000, 0)],
            ["9s", "1m", "1h 2m"]
        );
        assert_eq!(
            [
                despierta(0, MIN),
                despierta(0, 61 * MIN),
                despierta(0, 1441 * MIN)
            ],
            ["1m", "2h", "2d"]
        );
        assert_eq!([despierta(5, 5), despierta(0, i64::MAX)], ["now", "∞"]);
    }

    #[test]
    fn siglas() {
        let casos = [
            ("bench", "BH"),
            ("t4", "T4"),
            ("Mi App", "MA"),
            ("x", "XX"),
            ("", "PR"),
            ("web-site v2", "WV"),
            ("漢字", "漢"),
            ("ßeta", "SA"),
        ];
        for (nombre, esperada) in casos {
            assert_eq!(sigla(nombre), esperada, "{nombre}");
        }
        // «bench» es verde azulado en la app oficial: el noveno de dieciocho.
        assert_eq!(color_de("bench", 18), 8);
    }
}
