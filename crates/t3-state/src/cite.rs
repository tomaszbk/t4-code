//! Un tramo citado de una respuesta, con su comentario: viaja adentro del mensaje como un enlace que
//! T3 sabe leer.
//!
//! Portado de T3 Code (MIT): `packages/shared/src/assistantCitations.ts`.

use std::ops::Range;

use crate::js::{collapse, is_space, utf16_len};

const OPEN: &str = "[Assistant quote](";
const HREF: &str = "t3-citation://v1/";
/// `ASSISTANT_CITATION_MAX_TEXT_LENGTH` y `ASSISTANT_CITATION_MAX_COMMENT_LENGTH`, en UTF-16.
pub const MAX: usize = 8_000;
/// `ASSISTANT_CITATION_CONTEXT_LENGTH`.
const AROUND: usize = 32;
const LABEL: usize = 64;
/// Cuánto se muestra de lo citado en un mensaje ya mandado.
const SHOWN: usize = 280;

/// Las posiciones son unidades UTF-16 del texto dibujado, con cada tramo de espacios como uno solo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    pub environment: String,
    pub thread: String,
    pub message: String,
    pub text: String,
    pub comment: Option<String>,
    pub start: usize,
    pub end: usize,
    pub prefix: String,
    pub suffix: String,
}

/// Hasta dónde llegan `units` unidades UTF-16, sin partir un carácter.
pub fn cut(text: &str, units: usize) -> &str {
    let mut left = units;
    let end = text
        .char_indices()
        .find(|(_, c)| {
            let fits = left >= c.len_utf16();
            left = left.saturating_sub(c.len_utf16());
            !fits
        })
        .map_or(text.len(), |(at, _)| at);
    &text[..end]
}

pub fn cut_end(text: &str, units: usize) -> &str {
    let mut left = units;
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| {
            let fits = left >= c.len_utf16();
            left = left.saturating_sub(c.len_utf16());
            fits
        })
        .last()
        .map_or(text.len(), |(at, _)| at);
    &text[start..]
}

/// `normalizeWhitespace`: cada tramo de espacios es uno solo. Los de las puntas quedan.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut spaced = false;
    for c in text.chars() {
        match is_space(c) {
            true if spaced => {}
            true => out.push(' '),
            false => out.push(c),
        }
        spaced = is_space(c);
    }
    out
}

/// Con puntos suspensivos si no entra.
pub fn shorten(text: &str, units: usize) -> String {
    let all = collapse(text);
    match cut(&all, units) {
        short if short.len() < all.len() => format!("{}…", short.trim_end()),
        _ => all,
    }
}

/// `keep`: los signos que van como son. Un espacio es `%20`, o `+` en la búsqueda.
fn encode(out: &mut String, value: &str, keep: &[u8], plus: bool) {
    for byte in value.bytes() {
        match byte {
            b' ' if plus => out.push('+'),
            b if b.is_ascii_alphanumeric() || keep.contains(&b) => out.push(b as char),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
}

fn decode(value: &str, plus: bool) -> Option<String> {
    let mut out = Vec::with_capacity(value.len());
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' if plus => b' ',
            b'%' => {
                let digit = |b: Option<u8>| (b? as char).to_digit(16);
                (digit(bytes.next())? * 16 + digit(bytes.next())?) as u8
            }
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

impl Citation {
    /// Lo elegido de una respuesta. `whole`: su texto entero como se ve; `range`: qué parte. `None` si
    /// son solo espacios.
    pub fn select(
        [environment, thread, message]: [&str; 3],
        whole: &str,
        range: Range<usize>,
    ) -> Option<Citation> {
        let text = whole.get(range.clone())?;
        if text.trim_matches(is_space).is_empty() || environment.is_empty() {
            return None;
        }
        let all = fold(whole);
        let before = fold(&whole[..range.start]);
        let through = fold(&whole[..range.end]);
        // El primer espacio de lo elegido es el mismo que termina lo de antes.
        let joined = whole[..range.start].ends_with(is_space) && text.starts_with(is_space);
        let before = match joined {
            true => &before[..before.len() - 1],
            false => &before,
        };
        Some(Citation {
            environment: environment.into(),
            thread: thread.into(),
            message: message.into(),
            text: text.into(),
            comment: None,
            start: utf16_len(before),
            end: utf16_len(&through),
            prefix: cut_end(before, AROUND).into(),
            suffix: cut(&all[through.len()..], AROUND).into(),
        })
    }

    pub fn is_too_long(&self) -> bool {
        utf16_len(&self.text) > MAX
    }

    /// Con otro comentario. Vacío lo saca.
    pub fn commented(mut self, comment: &str) -> Citation {
        let comment = cut(comment.trim_matches(is_space), MAX);
        self.comment = (!comment.is_empty()).then(|| comment.to_owned());
        self
    }

    /// `assistantCitationLabel`: el comentario, o lo citado.
    pub fn label(&self) -> String {
        let says = self.comment.as_deref().unwrap_or(&self.text);
        shorten(says, LABEL)
    }

    /// `serializeAssistantCitation`.
    pub fn link(&self) -> String {
        let mut out = format!("{OPEN}{HREF}");
        for (i, part) in [&self.environment, &self.thread, &self.message]
            .into_iter()
            .enumerate()
        {
            out.push_str(if i == 0 { "" } else { "/" });
            encode(&mut out, part, b"-_.~", false);
        }
        let (start, end) = (self.start.to_string(), self.end.to_string());
        let all = [
            ("?text=", Some(&self.text)),
            ("&start=", Some(&start)),
            ("&end=", Some(&end)),
            ("&prefix=", Some(&self.prefix)),
            ("&suffix=", Some(&self.suffix)),
            ("&comment=", self.comment.as_ref()),
        ];
        for (name, value) in all {
            let Some(value) = value else { continue };
            out.push_str(name);
            encode(&mut out, value, b"*-._", true);
        }
        out + ")"
    }

    /// La que está al empezar `text`, y cuánto ocupa.
    pub fn read(text: &str) -> Option<(usize, Citation)> {
        let href = text.strip_prefix(OPEN)?.strip_prefix(HREF)?;
        let href = &href[..href.find(')')?];
        if href.contains(is_space) {
            return None;
        }
        let (path, query) = href.split_once('?')?;
        let mut ids = path.split('/').map(|part| decode(part, false));
        let (environment, thread, message) = (ids.next()??, ids.next()??, ids.next()??);
        if ids.next().is_some() {
            return None;
        }
        let mut found = [const { None::<String> }; 6];
        for pair in query.split('&') {
            let (name, value) = pair.split_once('=')?;
            let names = ["text", "start", "end", "prefix", "suffix", "comment"];
            let at = names.iter().position(|one| *one == name)?;
            if found[at].replace(decode(value, true)?).is_some() {
                return None;
            }
        }
        let [quote, start, end, prefix, suffix, comment] = found;
        let one = Citation {
            environment,
            thread,
            message,
            text: quote?,
            comment,
            start: start?.parse().ok()?,
            end: end?.parse().ok()?,
            prefix: prefix?,
            suffix: suffix?,
        };
        let fine = one.end > one.start && !one.text.trim_matches(is_space).is_empty();
        fine.then(|| (OPEN.len() + HREF.len() + href.len() + 1, one))
    }

    /// Como se lee en un mensaje ya mandado: lo citado y abajo el comentario.
    fn markdown(&self) -> String {
        let mut out = String::from("> ");
        for c in shorten(&self.text, SHOWN).chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                c if "\\`*_[]{}()#+.!|~-".contains(c) => out.extend(['\\', c]),
                c => out.push(c),
            }
        }
        if let Some(comment) = &self.comment {
            out.push_str("\n\n");
            out.push_str(comment);
        }
        out
    }
}

/// `renderAssistantCitationsAsText`: el mensaje con sus citas a la vista. `None`: no tiene ninguna.
pub fn readable(message: &str) -> Option<String> {
    let mut out = String::new();
    let (mut from, mut found) = (0, false);
    while let Some(at) = message[from..].find(OPEN).map(|at| from + at) {
        let Some((len, one)) = Citation::read(&message[at..]) else {
            out.push_str(&message[from..at + OPEN.len()]);
            from = at + OPEN.len();
            continue;
        };
        found = true;
        out.push_str(&message[from..at]);
        out.truncate(out.trim_end().len());
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&one.markdown());
        out.push_str("\n\n");
        from = message.len() - message[at + len..].trim_start().len();
    }
    out.push_str(&message[from..]);
    out.truncate(out.trim_end().len());
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHERE: [&str; 3] = ["e/1", "h", "m (2)"];

    fn of(whole: &str, quote: &str) -> Citation {
        let at = whole.find(quote).unwrap();
        Citation::select(WHERE, whole, at..at + quote.len()).unwrap()
    }

    #[test]
    fn lo_que_rodea_a_lo_elegido() {
        let one = of("Uno  dos\n🙂 tres cuatro", " dos\n🙂");
        assert_eq!((one.start, one.end), (3, 10));
        assert_eq!((&*one.prefix, &*one.suffix), ("Uno", " tres cuatro"));
        assert_eq!(one.text, " dos\n🙂");
        assert_eq!(Citation::select(WHERE, "a  b", 1..3), None);
    }

    /// El enlace es el que arma `formatAssistantCitationHref` de T3.
    #[test]
    fn va_y_vuelve() {
        let one = of("Corré algo-asi (ya).", "algo-asi (ya)").commented(" ¿Por qué?\nNo sé ");
        let link = one.link();
        assert_eq!(
            link,
            "[Assistant quote](t3-citation://v1/e%2F1/h/m%20%282%29?text=algo-asi+%28ya%29\
             &start=6&end=19&prefix=Corr%C3%A9+&suffix=.\
             &comment=%C2%BFPor+qu%C3%A9%3F%0ANo+s%C3%A9)"
        );
        assert_eq!(Citation::read(&link), Some((link.len(), one.clone())));
        assert_eq!(one.label(), "¿Por qué? No sé");
        assert_eq!(one.clone().commented("  ").label(), "algo-asi (ya)");
        for bad in [
            link.replace("start=6", "start=19"),
            link.replace("&end=19", ""),
            link.replace("suffix=.", "suffix=.&suffix="),
            link.replace("/h/", "/h/x/"),
            link.replace("Assistant quote", "otra"),
        ] {
            assert_eq!(Citation::read(&bad), None, "{bad}");
        }
    }

    #[test]
    fn como_se_lee_un_mensaje_con_citas() {
        let a = of("usá *esto*", "*esto*").commented("obvio");
        let b = of("y b", "b");
        let message = format!("Hola {} {} eso.", a.link(), b.link());
        assert_eq!(
            readable(&message).unwrap(),
            "Hola\n\n> \\*esto\\*\n\nobvio\n\n> b\n\neso."
        );
        assert_eq!(readable("nada [Assistant quote](x)"), None);
        assert_eq!(readable(&b.link()).unwrap(), "> b");
    }
}
