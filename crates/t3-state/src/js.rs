//! Reglas de cadenas de JavaScript que el protocolo de T3 da por sentadas.

use std::cmp::Ordering;

/// `String.length`: unidades UTF-16, no bytes ni caracteres. Los `offset` de `text-delta` son esto.
pub fn utf16_len(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.chars().map(char::len_utf16).sum()
    }
}

/// Orden de ICU (raíz) para la puntuación y los dígitos ASCII, sacado de `localeCompare` en el
/// Node que trae T3 (ICU 78). No es el orden de bytes: `_` y `:` van antes que los dígitos.
const PUNCTUATION: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789";

fn weight(c: char) -> u32 {
    if c.is_ascii_alphabetic() {
        1_000 + c.to_ascii_lowercase() as u32
    } else if let Some(at) = PUNCTUATION.find(c) {
        at as u32
    } else {
        10_000 + c as u32
    }
}

/// `a.localeCompare(b)` para ids. Exacto en ASCII; el resto se ordena por punto de código.
///
/// Las letras se comparan sin mirar mayúsculas, y solo si todo lo demás empata gana la minúscula.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    a.chars()
        .map(weight)
        .cmp(b.chars().map(weight))
        .then_with(|| {
            let case = |s: &str| {
                s.chars()
                    .map(|c| c.is_ascii_uppercase())
                    .collect::<Vec<_>>()
            };
            case(a).cmp(&case(b))
        })
}

/// `\s` y `trim()` de JavaScript: como Unicode, más U+FEFF y menos U+0085.
pub fn is_space(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

/// `value.replace(/\s+/gu, " ").trim()`.
pub fn collapse(s: &str) -> String {
    s.split(is_space)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn largo_en_utf16() {
        assert_eq!(utf16_len("hola"), 4);
        assert_eq!(utf16_len("canción"), 7);
        assert_eq!(utf16_len("👋🏽"), 4);
        assert_eq!(utf16_len("👩‍💻"), 5);
    }

    #[test]
    fn orden_como_icu() {
        // Salida de `localeCompare` sobre todo el ASCII imprimible.
        let order = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789aAbBcCdDeEfFgGhHiIjJkKlLmMnNoOpPqQrRsStTuUvVwWxXyYzZ";
        let mut all: Vec<String> = (33u8..127).map(|b| (b as char).to_string()).collect();
        all.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(all.concat(), order);
        // Casos en los que comparar bytes da al revés.
        assert_eq!(locale_compare("item:a", "item0a"), Ordering::Less);
        assert_eq!(locale_compare("aa", "Ab"), Ordering::Less);
        assert_eq!(locale_compare("aB", "Ab"), Ordering::Less);
        assert_eq!(locale_compare("a", "ab"), Ordering::Less);
    }

    #[test]
    fn espacios() {
        assert_eq!(collapse("\u{feff} a \n\t b\u{a0}"), "a b");
        assert_eq!(collapse("a\u{85}b"), "a\u{85}b");
    }
}
