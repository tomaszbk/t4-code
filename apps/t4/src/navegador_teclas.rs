//! De las teclas de Rune a las del DOM, que son las que espera el servidor. Viene de la prueba 0D
//! (`probes/t4-browser`).

use rune::{Key, KeyEvent, Mods, PhysicalKeyCode, dom_code, dom_key};
use t3_wire::preview::{Input, KeyAction, modifiers};

pub fn mods(m: Mods) -> u8 {
    let mut bits = 0;
    if m.alt {
        bits |= modifiers::ALT;
    }
    if m.ctrl {
        bits |= modifiers::CTRL;
    }
    // En macOS `cmd` es Cmd; en Windows y Linux Rune lo prende con Ctrl, y ahí Meta es `logo`.
    if m.logo || (cfg!(target_os = "macos") && m.cmd) {
        bits |= modifiers::META;
    }
    if m.shift {
        bits |= modifiers::SHIFT;
    }
    bits
}

/// La tecla para el servidor, o nada si la página no la recibe.
///
/// `physical` es la posición de la tecla: da `code` y, para las que escriben, el `keyCode`.
pub fn input(
    event: &KeyEvent,
    physical: Option<PhysicalKeyCode>,
    action: KeyAction,
) -> Option<Input> {
    let key = dom_key(&event.key)?.into_owned();
    let bits = mods(event.mods);
    let command = bits & (modifiers::CTRL | modifiers::META) != 0;
    let text = match &event.key {
        Key::Text(text) if !command => Some(text.clone()),
        // Enter lleva "\r", como en el cliente web: así envía formularios y corta líneas.
        Key::Enter if !command => Some("\r".to_owned()),
        _ => None,
    };
    let code = physical.and_then(dom_code).unwrap_or(match key.as_str() {
        "Enter" | "Backspace" | "Tab" | "Escape" | "Delete" | "ArrowLeft" | "ArrowRight"
        | "ArrowUp" | "ArrowDown" | "Home" | "End" | "PageUp" | "PageDown" => &key,
        _ => "",
    });
    Some(Input::Key {
        action,
        key_code: key_code(&key, code),
        code: code.to_owned(),
        key,
        text: text.filter(|_| action == KeyAction::Down),
        modifiers: bits,
    })
}

/// El `keyCode` del DOM (los virtuales de Windows). Cero si no tiene uno conocido.
fn key_code(key: &str, code: &str) -> u32 {
    if let Some(letter) = code.strip_prefix("Key") {
        return letter.bytes().next().map_or(0, u32::from);
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        return digit.bytes().next().map_or(0, u32::from);
    }
    if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        return 111 + n;
    }
    match key {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Escape" => 27,
        " " => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Insert" => 45,
        "Delete" => 46,
        _ => match code {
            "Semicolon" => 186,
            "Equal" => 187,
            "Comma" => 188,
            "Minus" => 189,
            "Period" => 190,
            "Slash" => 191,
            "Backquote" => 192,
            "BracketLeft" => 219,
            "Backslash" => 220,
            "BracketRight" => 221,
            "Quote" => 222,
            // Sin posición (un guion o un teclado virtual): alcanza con la letra o el número.
            _ => match key.as_bytes() {
                [c] if c.is_ascii_alphanumeric() => u32::from(c.to_ascii_uppercase()),
                _ => 0,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(key: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods }
    }

    #[test]
    fn letra_flecha_y_atajo() {
        let Some(Input::Key {
            key,
            code,
            key_code,
            text,
            ..
        }) = input(
            &event(Key::Text("ñ".into()), Mods::NONE),
            Some(PhysicalKeyCode::Semicolon),
            KeyAction::Down,
        )
        else {
            panic!()
        };
        assert_eq!(
            (key.as_str(), code.as_str(), key_code),
            ("ñ", "Semicolon", 186)
        );
        assert_eq!(text.as_deref(), Some("ñ"));

        let Some(Input::Key { code, key_code, .. }) =
            input(&event(Key::Left, Mods::NONE), None, KeyAction::Down)
        else {
            panic!()
        };
        assert_eq!((code.as_str(), key_code), ("ArrowLeft", 37));

        let mut cmd = Mods::NONE;
        cmd.cmd = true;
        cmd.logo = true;
        let Some(Input::Key {
            text, modifiers, ..
        }) = input(&event(Key::Command('c'), cmd), None, KeyAction::Down)
        else {
            panic!()
        };
        assert_eq!((text, modifiers), (None, modifiers::META));
    }
}
