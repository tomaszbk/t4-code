//! Fechas ISO a milisegundos desde 1970, como `Date.parse`.

/// `None` si no es una fecha con zona horaria.
pub fn parse(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let digits = |from: usize, to: usize| -> Option<i64> {
        let part = b.get(from..to)?;
        part.iter().try_fold(0i64, |sum, c| {
            c.is_ascii_digit().then(|| sum * 10 + i64::from(c - b'0'))
        })
    };
    // Los años fuera de 0–9999 se escriben con signo y seis cifras.
    let (sign, start) = match b.first()? {
        b'+' => (1, 7),
        b'-' => (-1, 7),
        _ => (1, 4),
    };
    let year = sign * digits(start - if start == 7 { 6 } else { 4 }, start)?;
    let at = |offset: usize| b.get(start + offset).copied();
    if at(0) != Some(b'-') || at(3) != Some(b'-') || !matches!(at(6), Some(b'T' | b't' | b' ')) {
        return None;
    }
    let two = |offset: usize| digits(start + offset, start + offset + 2);
    let (month, day, hour, minute) = (two(1)?, two(4)?, two(7)?, two(10)?);
    if at(9) != Some(b':') {
        return None;
    }
    let mut next = start + 12;
    let mut second = 0;
    if b.get(next) == Some(&b':') {
        second = digits(next + 1, next + 3)?;
        next += 3;
    }
    let mut millis = 0;
    if b.get(next) == Some(&b'.') {
        let from = next + 1;
        next = from + b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        for place in 0..3 {
            millis = millis * 10
                + b.get(from + place)
                    .filter(|_| from + place < next)
                    .map_or(0, |c| i64::from(c - b'0'));
        }
    }
    let zone = match b.get(next)? {
        b'Z' | b'z' if next + 1 == b.len() => 0,
        c @ (b'+' | b'-') if next + 6 == b.len() && b[next + 3] == b':' => {
            let minutes = digits(next + 1, next + 3)? * 60 + digits(next + 4, next + 6)?;
            if *c == b'-' { -minutes } else { minutes }
        }
        _ => return None,
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 {
        return None;
    }
    let minutes = (days(year, month, day) * 24 + hour) * 60 + minute - zone;
    Some((minutes * 60 + second) * 1_000 + millis)
}

/// Días desde 1970 en el calendario gregoriano (`days_from_civil` de Howard Hinnant).
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// Como `new Date(ms).toISOString()`, para los pedidos que llevan una fecha.
pub fn iso(ms: i64) -> String {
    let (day, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let shifted = day + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let m = (5 * of_year + 2) / 153;
    let day = of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let year = match year {
        0..=9_999 => format!("{year:04}"),
        _ => format!("{}{:06}", if year < 0 { '-' } else { '+' }, year.abs()),
    };
    let (hour, minute) = (rest / 3_600_000, rest / 60_000 % 60);
    let (second, milli) = (rest / 1_000 % 60, rest % 1_000);
    format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta() {
        // Valores de `Date.parse` en Node.
        for (text, ms) in [
            ("1970-01-01T00:00:00.000Z", 0),
            ("2026-12-22T03:04:05.678Z", 1_797_908_645_678),
            ("2024-02-29T23:59:59.999Z", 1_709_251_199_999),
            ("1969-12-31T23:59:59.999Z", -1),
            ("9999-12-31T23:59:59.999Z", 253_402_300_799_999),
            ("+010000-01-01T00:00:00.000Z", 253_402_300_800_000),
        ] {
            assert_eq!(parse(text), Some(ms), "{text}");
            assert_eq!(iso(ms), text);
        }
        assert_eq!(parse("2026-12-22T03:04:05Z"), Some(1_797_908_645_000));
        assert_eq!(parse("2026-12-22T03:04:05.6Z"), Some(1_797_908_645_600));
        assert_eq!(
            parse("2026-12-22T00:04:05.678912-03:00"),
            Some(1_797_908_645_678)
        );
        for bad in [
            "",
            "ayer",
            "2026-12-22",
            "2026-13-01T00:00:00Z",
            "2026-12-22T03:04:05",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
