//! Un enlace que abre T3 Code con un pedido ya escrito ("Copy prompt link").
//!
//! Portado de T3 Code (MIT): `packages/shared/src/{promptLinks,model}.ts` y
//! `apps/web/src/components/promptLinks/copyPromptLink.ts`.

use t3_state::js::{is_space, utf16_len};

use crate::mentions::plain;

/// `PROMPT_LINK_MAX_PROMPT_LENGTH`, en unidades UTF-16.
const MAX: usize = 8_000;

/// `trimMessageText`: un pedido de varios renglones conserva la sangría del primero.
fn trim(text: &str) -> &str {
    let end = text.trim_end_matches(is_space);
    let body = end.trim_start_matches(is_space);
    let line = end[..end.len() - body.len()]
        .rfind('\n')
        .map_or(0, |at| at + 1);
    match body.contains('\n') && !body.starts_with('/') {
        true => &end[line..],
        false => body,
    }
}

/// Algo que se lee, y no solo caracteres que no se ven.
fn is_visible(c: char) -> bool {
    !is_space(c)
        && !c.is_control()
        && !matches!(
            c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180b}'..='\u{180f}'
        )
        && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
        && !matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e0fff}')
}

/// `None` si no entra en un enlace, o si no dice nada.
pub fn prompt_link(prompt: &str) -> Option<String> {
    let plain = plain(prompt);
    let prompt = trim(&plain);
    if utf16_len(prompt) > MAX || !prompt.chars().any(is_visible) {
        return None;
    }
    let mut out = String::from("https://app.t3.codes/new?prompt=");
    // Como `URLSearchParams`.
    for byte in prompt.bytes() {
        match byte {
            b' ' => out.push('+'),
            b if b.is_ascii_alphanumeric() || b"*-._".contains(&b) => out.push(b as char),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_enlace_de_un_pedido() {
        let of = |prompt: &str| {
            prompt_link(prompt).map(|l| l.replace("https://app.t3.codes/new?prompt=", ""))
        };
        assert_eq!(of("  ¿Qué hay? ~1 ").unwrap(), "%C2%BFQu%C3%A9+hay%3F+%7E1");
        assert_eq!(of("\n\n  a\n b\n").unwrap(), "++a%0A+b");
        // Lo nombrado va con su nombre: en otra máquina la referencia no dice nada.
        assert_eq!(of("mirá [a.rs](src/a.rs)").unwrap(), "mir%C3%A1+a.rs");
        assert_eq!(of(" \n\u{200b}"), None);
        assert_eq!(of(&"a".repeat(8_001)), None);
    }
}
