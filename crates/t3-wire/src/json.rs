//! JSON escrito por JavaScript.

use serde::de::DeserializeOwned;

use crate::Result;

/// Como `serde_json::from_str`, y además acepta mitades sueltas de un par UTF-16.
///
/// JavaScript corta cadenas por unidades UTF-16, y si corta un emoji al medio lo escribe como
/// `"\ud83d"`. En Rust eso no es texto válido. Se cambia por U+FFFD, que ocupa la misma unidad, así
/// las posiciones de `text-delta` no se corren.
pub fn parse<T: DeserializeOwned>(text: &str) -> Result<T> {
    match serde_json::from_str(text) {
        Ok(value) => Ok(value),
        Err(error) => match repair(text) {
            Some(repaired) => Ok(serde_json::from_str(&repaired)?),
            None => Err(error.into()),
        },
    }
}

/// `None` si no había mitades sueltas.
fn repair(text: &str) -> Option<String> {
    let unit = |at: usize| {
        let escape = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(escape, 16).ok()
    };
    let bytes = text.as_bytes();
    let mut out = String::new();
    let (mut at, mut copied) = (0, 0);
    while at < bytes.len() {
        if bytes[at] != b'\\' {
            at += 1;
            continue;
        }
        match unit(at) {
            Some(0xD800..=0xDBFF) if matches!(unit(at + 6), Some(0xDC00..=0xDFFF)) => at += 12,
            Some(0xD800..=0xDFFF) => {
                out.push_str(&text[copied..at]);
                out.push_str("\\ufffd");
                at += 6;
                copied = at;
            }
            _ => at += 2,
        }
    }
    (copied > 0).then(|| out + &text[copied..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mitades_sueltas() {
        let read = |s: &str| parse::<String>(s).ok();
        assert_eq!(read(r#""a\ud83d\ude00b""#).as_deref(), Some("a😀b"));
        assert_eq!(read(r#""a\ud83d""#).as_deref(), Some("a\u{fffd}"));
        assert_eq!(
            read(r#""\ude00b\ud83d\n""#).as_deref(),
            Some("\u{fffd}b\u{fffd}\n")
        );
        assert_eq!(
            read(r#""\ud83d\ud83d\ude00""#).as_deref(),
            Some("\u{fffd}😀")
        );
        // Una barra escapada no es un escape unicode.
        assert_eq!(read(r#""\\ud83d""#).as_deref(), Some("\\ud83d"));
        assert_eq!(read(r#""\ud83"#), None);
        assert_eq!(read("no"), None);
    }
}
