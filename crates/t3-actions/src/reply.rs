//! Contestar una respuesta en particular: qué se cita, y cómo viaja con el mensaje.
//!
//! Portado de T3 Code (MIT): `packages/shared/src/{assistantCitations,composerContextReferences}.ts` y
//! `apps/web/src/lib/assistantTextSelection.ts` (`captureAssistantMessageOpening`).

use serde_json::{Value, json};
use t3_state::js::is_space;
use t3_state::record::{id, str_of, text};

use crate::mentions::{RESPONSE, is_context_id, label};

/// `RESPONSE_OPENING_LENGTH`, en unidades UTF-16.
const OPENING: usize = 300;
/// `ASSISTANT_CITATION_CONTEXT_LENGTH`.
const AROUND: usize = 32;
const LABEL: usize = 64;

/// La respuesta que se contesta: el registro que espera el servidor.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply(Value);

/// Hasta dónde llegan `units` unidades UTF-16, sin partir un carácter.
fn cut(text: &str, units: usize) -> &str {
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

fn cut_end(text: &str, units: usize) -> &str {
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
fn fold(text: &str) -> String {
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

fn units(text: &str) -> usize {
    t3_state::js::utf16_len(text)
}

/// `fnv1a64`.
fn digest(value: &str) -> String {
    let all: Vec<u16> = value.encode_utf16().collect();
    let run = |seed: u32, one: &mut dyn Iterator<Item = &u16>| {
        one.fold(seed, |h, c| (h ^ u32::from(*c)).wrapping_mul(0x0100_0193))
    };
    let forward = run(0x811c_9dc5, &mut all.iter());
    let reverse = run(0x9dc5_811c, &mut all.iter().rev());
    format!("{forward:08x}{reverse:08x}")
}

/// `toKindScopedComposerContextId("response", …)`.
fn context_id(message: &str) -> String {
    let whole = format!("response_{message}");
    if is_context_id(&whole) {
        return whole;
    }
    let mut slug = String::new();
    for c in whole.chars() {
        match c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            true => slug.push(c),
            false if slug.ends_with('\u{0}') => {}
            false => slug.push('\u{0}'),
        }
    }
    let slug = slug.replace('\u{0}', "-");
    let slug: String = slug.trim_matches('-').chars().take(48).collect();
    format!("{slug}-{}", digest(&whole))
}

impl Reply {
    /// El principio de una respuesta. `item`: su `assistant_message`; `thread`: el hilo donde está. `None`
    /// si no tiene texto.
    pub fn opening(environment: &str, thread: &str, item: &Value) -> Option<Reply> {
        let body = text(item, "text")?;
        let message = text(item, "messageId")?;
        let start = body.len() - body.trim_start_matches(is_space).len();
        let quote = cut(body[start..].trim_end_matches(is_space), OPENING);
        if quote.is_empty() || environment.is_empty() {
            return None;
        }
        let before = fold(&body[..start]);
        let through = fold(&body[..start + quote.len()]);
        let whole = fold(body);
        Some(Reply(json!({
            "version": 1,
            "kind": "response",
            "contextId": context_id(message),
            "label": label(cut(quote, LABEL), "response"),
            "itemId": id(item),
            "citation": {
                "version": 1, "environmentId": environment, "threadId": thread,
                "messageId": message, "text": quote,
                "start": units(&before), "end": units(&through),
                "prefix": cut_end(&before, AROUND),
                "suffix": cut(&whole[through.len()..], AROUND),
            },
        })))
    }

    /// Uno guardado con [`Reply::json`].
    pub fn read(record: &Value) -> Option<Reply> {
        let fine = str_of(record, "kind") == "response"
            && is_context_id(str_of(record, "contextId"))
            && record["citation"].is_object();
        fine.then(|| Reply(record.clone()))
    }

    pub fn json(&self) -> &Value {
        &self.0
    }

    /// `assistantCitationLabel`: el principio, para saber a cuál se contesta.
    pub fn preview(&self) -> String {
        let all = t3_state::js::collapse(str_of(&self.0["citation"], "text"));
        match cut(&all, LABEL) {
            short if short.len() < all.len() => format!("{short}…"),
            _ => all,
        }
    }

    /// Cómo se la nombra en el texto.
    fn reference(&self) -> String {
        let (name, to) = (str_of(&self.0, "label"), str_of(&self.0, "contextId"));
        format!("[{name}]({RESPONSE}{to})")
    }

    /// El mensaje que la contesta: la nombra al empezar.
    pub(crate) fn before(&self, message: &str) -> String {
        let one = self.reference();
        match message.contains(&one) {
            true => message.to_owned(),
            false => format!("{one} {message}"),
        }
    }

    /// Lo contrario de [`Reply::before`]: a cuál contesta un mensaje ya armado, y lo que dice.
    pub(crate) fn split<'a>(message: &'a str, context: &Value) -> (Option<Reply>, &'a str) {
        let mut all = context["records"].as_array().into_iter().flatten();
        let found = all.find_map(|one| {
            let reply = Reply::read(one)?;
            let rest = message.strip_prefix(&reply.reference())?;
            Some((Some(reply), rest.strip_prefix(' ').unwrap_or(rest)))
        });
        found.unwrap_or((None, message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn que_se_cita() {
        let item = json!({ "id": "i", "messageId": "m-1", "text": "\n\n Hola,\n  esto\tes 🙂 \n" });
        let r = Reply::opening("e", "h", &item).unwrap();
        let c = &r.json()["citation"];
        assert_eq!(c["text"], "Hola,\n  esto\tes 🙂");
        assert_eq!((&c["start"], &c["end"]), (&json!(1), &json!(17)));
        assert_eq!((&c["prefix"], &c["suffix"]), (&json!(" "), &json!(" ")));
        assert_eq!(r.json()["contextId"], "response_m-1");
        assert_eq!(r.preview(), "Hola, esto es 🙂");
        assert_eq!(Reply::read(r.json()), Some(r.clone()));

        let sent = r.before("¿Por qué?");
        assert_eq!(
            sent,
            "[Hola, esto es 🙂](t3-context://v1/response/response_m-1) ¿Por qué?"
        );
        assert_eq!(r.before(&sent), sent);
        let context = json!({ "records": [r.json()] });
        assert_eq!(Reply::split(&sent, &context), (Some(r), "¿Por qué?"));
        assert_eq!(Reply::split("nada", &context), (None, "nada"));

        // Sin texto no hay qué citar.
        let empty = json!({ "id": "i", "messageId": "m", "text": " \n" });
        assert_eq!(Reply::opening("e", "h", &empty), None);
    }

    #[test]
    fn una_respuesta_larga_no_parte_un_caracter() {
        let text = format!("{}🙂{}", "a".repeat(299), "b".repeat(80));
        let item = json!({ "id": "i", "messageId": "m", "text": text });
        let r = Reply::opening("e", "h", &item).unwrap();
        let c = &r.json()["citation"];
        assert_eq!((&c["start"], &c["end"]), (&json!(0), &json!(299)));
        assert_eq!(c["suffix"], format!("🙂{}", "b".repeat(30)));
        assert_eq!(r.preview(), format!("{}…", "a".repeat(64)));
    }

    /// Los valores salen de correr `toKindScopedComposerContextId` de T3 en Node.
    #[test]
    fn el_id_de_uno_con_signos() {
        assert_eq!(digest(""), "811c9dc59dc5811c");
        assert_eq!(
            context_id("message:run:1/é"),
            format!(
                "response_message-run-1-{}",
                digest("response_message:run:1/é")
            )
        );
        assert_eq!(context_id("m_1"), "response_m_1");
    }
}
