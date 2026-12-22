//! Hace visibles los caracteres que una pantalla no dibuja o que desordenan el texto de al lado, para
//! que lo que se aprueba sea lo que se ve.
//!
//! Regla de `approvalTextParts` en `packages/client-runtime/src/state/threadRequests.ts` de T3 Code
//! (MIT). Diferencia: acá las tablas son una lista de rangos, y un selector o unión se deja solo si está
//! pegado a un emoji.

/// Los rangos que no se dibujan: control, formato, separadores e ignorables.
fn is_undrawn(c: char) -> bool {
    matches!(u32::from(c),
        0x00..=0x08 | 0x0b..=0x1f | 0x7f..=0x9f | 0xad | 0x34f | 0x600..=0x605 | 0x61c | 0x6dd
        | 0x70f | 0x890..=0x891 | 0x8e2 | 0x115f..=0x1160 | 0x17b4..=0x17b5 | 0x180b..=0x180f
        | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f | 0x3164 | 0xfe00..=0xfe0f | 0xfeff
        | 0xffa0 | 0xfff0..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x1343f | 0x1bca0..=0x1bca3
        | 0x1d173..=0x1d17a | 0xe0000..=0xe0fff)
}

fn is_picture(c: char) -> bool {
    matches!(u32::from(c), 0x203c | 0x2049 | 0x2122 | 0x2139 | 0x2190..=0x2bff | 0x3030 | 0x303d
        | 0x3297 | 0x3299 | 0x1f000..=0x1faff)
}

fn name(c: char) -> String {
    match c {
        '\r' => "\\r".into(),
        '\u{8}' => "\\b".into(),
        '\u{1b}' => "\\e".into(),
        c => format!("U+{:04X}", u32::from(c)),
    }
}

/// El texto en partes. `true`: es el nombre de algo que no se vería, y conviene resaltarlo.
pub fn reveal(text: &str) -> Vec<(String, bool)> {
    let mut parts: Vec<(String, bool)> = Vec::new();
    let mut before = ' ';
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let next = rest.peek().copied().unwrap_or(' ');
        let in_emoji = match c {
            '\u{200d}' => (is_picture(before) || before == '\u{fe0f}') && is_picture(next),
            '\u{fe0f}' | '\u{fe0e}' => is_picture(before) || next == '\u{20e3}',
            _ => false,
        };
        let hidden = is_undrawn(c) && !in_emoji;
        let piece = if hidden { name(c) } else { c.to_string() };
        match parts.last_mut() {
            Some((text, was)) if *was == hidden => text.push_str(&piece),
            _ => parts.push((piece, hidden)),
        }
        before = c;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hidden(text: &str) -> Vec<String> {
        let parts = reveal(text).into_iter();
        parts
            .filter(|(_, named)| *named)
            .map(|(text, _)| text)
            .collect()
    }

    #[test]
    fn nombra_lo_que_no_se_ve() {
        assert_eq!(
            reveal("rm \u{202e}gpj.txt\r"),
            [
                ("rm ".to_string(), false),
                ("U+202E".to_string(), true),
                ("gpj.txt".to_string(), false),
                ("\\r".to_string(), true),
            ]
        );
        assert_eq!(hidden("a\u{200b}\u{feff}b"), ["U+200BU+FEFF"]);
        assert_eq!(hidden("a\u{200d}b\u{fe0f}"), ["U+200D", "U+FE0F"]);
    }

    #[test]
    fn deja_lo_normal() {
        for text in ["ls -la\n\tñandú", "👩‍💻 ❤️ 1️⃣", "日本語", ""] {
            assert_eq!(hidden(text), Vec::<String>::new(), "{text}");
        }
    }
}
