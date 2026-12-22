//! Lectura de campos de un registro JSON.

use serde_json::Value;

pub fn text<'a>(record: &'a Value, field: &str) -> Option<&'a str> {
    record.get(field).and_then(Value::as_str)
}

/// Como `text`, con cadena vacía si falta.
pub fn str_of<'a>(record: &'a Value, field: &str) -> &'a str {
    text(record, field).unwrap_or("")
}

pub fn id(record: &Value) -> &str {
    str_of(record, "id")
}

pub fn flag(record: &Value, field: &str) -> bool {
    record.get(field) == Some(&Value::Bool(true))
}

/// `null` o ausente.
pub fn is_nil(record: &Value, field: &str) -> bool {
    record.get(field).is_none_or(Value::is_null)
}

pub fn ordinal(record: &Value) -> i64 {
    record.get("ordinal").and_then(Value::as_i64).unwrap_or(0)
}

/// Milisegundos desde 1970 de una fecha ISO en UTC, que es como las manda el servidor.
/// Lo que no tenga esa forma vale 0.
pub fn millis(record: &Value, field: &str) -> i64 {
    fn parse(s: &str) -> Option<i64> {
        let number = |from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
        let (y, m, d) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (h, min, sec) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
        let mut ms = 0;
        if s.as_bytes().get(19) == Some(&b'.') {
            let digits: String = s[20..].chars().take_while(char::is_ascii_digit).collect();
            ms = format!("{digits:0<3}").get(..3)?.parse().ok()?;
        }
        // Días desde 1970 (algoritmo de Howard Hinnant).
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        Some((((days * 24 + h) * 60 + min) * 60 + sec) * 1000 + ms)
    }
    text(record, field).and_then(parse).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fechas() {
        let at = |s: &str| millis(&json!({ "t": s }), "t");
        assert_eq!(at("1970-01-01T00:00:00.000Z"), 0);
        assert_eq!(at("2026-06-20T00:00:01.250Z"), 1_781_913_601_250);
        assert_eq!(at("2024-02-29T12:00:00Z"), 1_709_208_000_000);
        assert_eq!(at("ayer"), 0);
    }
}
