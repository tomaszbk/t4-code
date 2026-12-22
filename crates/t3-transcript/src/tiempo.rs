//! Fechas ISO del protocolo a milisegundos, sin sumar una dependencia de calendario.

/// `2026-01-02T03:04:05.678Z` en milisegundos desde 1970; `None` si tiene otra forma.
pub fn ms(iso: &str) -> Option<i64> {
    let b = iso.as_bytes();
    let n = |r: std::ops::Range<usize>| -> Option<i64> {
        let s = b.get(r)?;
        s.iter()
            .all(u8::is_ascii_digit)
            .then(|| s.iter().fold(0, |n, d| n * 10 + i64::from(d - b'0')))
    };
    if b.len() < 20 || b.last() != Some(&b'Z') || b[4] != b'-' || b[10] != b'T' {
        return None;
    }
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let segundos = (n(11..13)? * 60 + n(14..16)?) * 60 + n(17..19)?;
    let fraccion = match b[19] {
        b'.' => {
            let cifras = &b[20..b.len() - 1];
            (0..3).try_fold(0, |f, i| match cifras.get(i) {
                None => Some(f * 10),
                Some(c) if c.is_ascii_digit() => Some(f * 10 + i64::from(c - b'0')),
                Some(_) => None,
            })?
        }
        _ => 0,
    };
    // Días civiles desde 1970 (algoritmo de Howard Hinnant, dominio público).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let dias = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((dias * 86_400 + segundos) * 1000 + fraccion)
}

#[cfg(test)]
mod tests {
    use super::ms;

    #[test]
    fn fechas() {
        assert_eq!(ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(ms("2024-02-29T12:30:15.250Z"), Some(1_709_209_815_250));
        assert_eq!(ms("2024-02-29T12:30:15.2Z"), Some(1_709_209_815_200));
        assert_eq!(ms("2024-02-29T12:30:15.250123Z"), Some(1_709_209_815_250));
        for raro in [
            "",
            "ayer",
            "2024-02-29",
            "2024-02-29T12:30:15+03:00",
            "2024-02-29T12:30:1ñZ",
        ] {
            assert_eq!(ms(raro), None, "{raro}");
        }
    }
}
