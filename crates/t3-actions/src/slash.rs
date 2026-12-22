//! El menú que se abre al escribir `/`.
//!
//! Portado de T3 Code (MIT): `apps/web/src/components/chat/{useComposerMenuItems,
//! composerSlashCommandSearch}.ts`, `apps/web/src/providerSkillSearch.ts`,
//! `packages/client-runtime/src/providerSkills.ts` y `packages/shared/src/searchRanking.ts`.

use t3_state::js::{locale_compare, utf16_len};

use crate::config::{Provider, ProviderCommand, Skill};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashItem {
    /// Abre el selector de modelos. Lo resuelve la interfaz.
    Model,
    /// Guarda un secreto sin que pase por el chat. Lo resuelve la interfaz.
    Secret,
    /// Otro hilo que sale de la última respuesta. Lo resuelve la interfaz.
    Fork,
    /// El próximo mensaje empieza de cero. Lo resuelve la interfaz.
    Clear,
    /// Se manda como texto al agente.
    Command(ProviderCommand),
    /// Se escribe con [`skill_text`].
    Skill(Skill),
}

impl SlashItem {
    /// Lo que se lee en el menú, con la barra.
    pub fn label(&self) -> String {
        match self {
            SlashItem::Model => "/model".into(),
            SlashItem::Secret => "/secret".into(),
            SlashItem::Fork => "/fork".into(),
            SlashItem::Clear => "/clear".into(),
            SlashItem::Command(command) => format!("/{}", command.name),
            SlashItem::Skill(skill) => format!("/skill:{}", skill.name),
        }
    }
}

/// Dónde está el cursor y qué se puede hacer ahí.
#[derive(Debug, Clone, Copy, Default)]
pub struct SlashPlace<'a> {
    /// La carpeta del hilo: puede tener comandos propios.
    pub cwd: Option<&'a str>,
    /// Es lo primero del mensaje. Más adentro solo sirven modelo, secreto y skills.
    pub at_start: bool,
    /// Hay algo que compactar: el hilo ya empezó y no está trabajando.
    pub can_compact: bool,
    /// El hilo existe: guardar un secreto necesita uno.
    pub can_store_secret: bool,
    /// Hay una respuesta de la que bifurcar, y nada más que texto en el mensaje.
    pub can_fork: bool,
    /// El servidor sabe empezar de cero, y hay algo que dejar atrás.
    pub can_clear: bool,
}

/// Lo que corresponde a `query` (lo escrito después de la barra), lo mejor primero.
pub fn menu(provider: &Provider, place: SlashPlace<'_>, query: &str) -> Vec<SlashItem> {
    let (commands, skills) = provider.catalog(place.cwd);
    let named = for_people(skills);
    let is_skill = |name: &str| named.iter().any(|skill| key(&skill.name) == key(name));
    // Antigravity ejecuta sus comandos aunque haya una skill con el mismo nombre.
    let commands_win = provider.driver == "antigravity";
    let commands: Vec<&ProviderCommand> = commands
        .iter()
        .filter(|c| commands_win || !is_skill(&c.name))
        .filter(|c| c.name != "compact" || place.can_compact)
        // Bifurcar y vaciar los hace T3 a su modo: el del agente dejaría a T3 creyendo que sigue igual.
        .filter(|c| c.name != "fork" && c.name != "clear")
        .collect();
    let mut items = vec![SlashItem::Model];
    if place.can_store_secret {
        items.push(SlashItem::Secret);
    }
    if place.at_start {
        items.extend(place.can_fork.then_some(SlashItem::Fork));
        items.extend(place.can_clear.then_some(SlashItem::Clear));
        items.extend(commands.iter().map(|c| SlashItem::Command((*c).clone())));
    }
    items.extend(
        named
            .iter()
            .filter(|s| !commands.iter().any(|c| key(&c.name) == key(&s.name)))
            .map(|s| SlashItem::Skill((*s).clone())),
    );

    let query = query.trim().trim_start_matches('/').to_lowercase();
    if query.is_empty() {
        return items;
    }
    let mut ranked: Vec<(usize, String, SlashItem)> = items
        .into_iter()
        .filter_map(|item| Some((score(&item, &query)?, tie(&item), item)))
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| locale_compare(&a.1, &b.1)));
    ranked.into_iter().map(|(_, _, item)| item).collect()
}

/// Las skills que corresponden a lo escrito después de `$`, lo mejor primero.
pub fn skills(provider: &Provider, cwd: Option<&str>, query: &str) -> Vec<Skill> {
    let all = for_people(provider.catalog(cwd).1);
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return all.into_iter().cloned().collect();
    }
    let mut ranked: Vec<(usize, String, &Skill)> = all
        .into_iter()
        .filter_map(|s| {
            let tie = format!("{} {}", s.title.to_lowercase(), s.name);
            Some((score_skill(s, &query)?, tie, s))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| locale_compare(&a.1, &b.1)));
    ranked.into_iter().map(|(_, _, s)| s.clone()).collect()
}

/// Las que puede pedir una persona, sin repetir nombres.
fn for_people(skills: &[Skill]) -> Vec<&Skill> {
    let mut named: Vec<&Skill> = Vec::new();
    for skill in skills.iter().filter(|s| s.enabled && s.for_user) {
        if !named.iter().any(|one| key(&one.name) == key(&skill.name)) {
            named.push(skill);
        }
    }
    named
}

/// Cómo se nombra una skill dentro del mensaje.
pub fn skill_text(skill: &Skill) -> String {
    format!("${} ", skill.name)
}

fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

fn tie(item: &SlashItem) -> String {
    match item {
        SlashItem::Model => "0 model".into(),
        SlashItem::Secret => "0 secret".into(),
        SlashItem::Fork => "0 fork".into(),
        SlashItem::Clear => "0 clear".into(),
        SlashItem::Command(command) => format!("1 {}", command.name),
        SlashItem::Skill(skill) => format!("2 {}", skill.name),
    }
}

fn score(item: &SlashItem, query: &str) -> Option<usize> {
    let (name, description) = match item {
        SlashItem::Model => ("model", "switch model"),
        SlashItem::Secret => ("secret", "store a secret"),
        SlashItem::Fork => ("fork", "fork from the last response"),
        SlashItem::Clear => (
            "clear",
            "start a fresh session; earlier messages stay visible",
        ),
        SlashItem::Command(command) => (command.name.as_str(), command.description.as_str()),
        SlashItem::Skill(skill) => {
            if query == "skill" {
                return Some(0);
            }
            let asked = query.strip_prefix("skill:").unwrap_or(query);
            if asked.is_empty() {
                return Some(0);
            }
            return score_skill(skill, asked)
                .or_else(|| "skill".starts_with(query).then_some(usize::MAX));
        }
    };
    [
        rank(name, query, [0, 2, 4, 6], Some(100)),
        rank(description, query, [20, 22, 24, 26], None),
    ]
    .into_iter()
    .flatten()
    .min()
}

fn score_skill(skill: &Skill, query: &str) -> Option<usize> {
    [
        rank(&skill.name, query, [0, 2, 4, 6], Some(100)),
        rank(&skill.title, query, [1, 3, 5, 7], Some(110)),
        rank(&skill.description, query, [20, 22, 24, 26], None),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// `scoreQueryMatch`: igual, empieza, empieza una palabra, contiene, o las letras salteadas.
fn rank(value: &str, query: &str, bases: [usize; 4], fuzzy: Option<usize>) -> Option<usize> {
    let value = value.to_lowercase();
    if value.is_empty() || query.is_empty() {
        return None;
    }
    if value == query {
        return Some(bases[0]);
    }
    let longer = utf16_len(&value).saturating_sub(utf16_len(query)).min(64);
    if value.starts_with(query) {
        return Some(bases[1] + longer);
    }
    let at = |byte: usize| utf16_len(&value[..byte]);
    let starts_word = |byte: &usize| value[..*byte].ends_with([' ', '-', '_', '/']);
    if let Some(byte) = value
        .match_indices(query)
        .map(|(byte, _)| byte)
        .find(starts_word)
    {
        return Some(bases[2] + at(byte) * 2 + longer);
    }
    if let Some(byte) = value.find(query) {
        return Some(bases[3] + at(byte) * 2 + longer);
    }
    Some(fuzzy? + scattered(&value, query)? + longer)
}

fn scattered(value: &str, query: &str) -> Option<usize> {
    let (mut from, mut first, mut last, mut gaps) = (0, None, 0, 0);
    for c in query.chars() {
        let byte = from + value[from..].find(c)?;
        let here = utf16_len(&value[..byte]);
        match first {
            None => first = Some(here),
            Some(_) => gaps += here - last - 1,
        }
        last = here + c.len_utf16() - 1;
        from = byte + c.len_utf8();
    }
    let first = first?;
    let span = last - first + 1 - utf16_len(query);
    Some(first * 2 + gaps * 3 + span)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Provider;
    use serde_json::{Value, json};

    fn provider(driver: &str) -> Provider {
        let command = |name: &str| json!({ "name": name });
        let skill = |name: &str, extra: Value| {
            let mut one = json!({ "name": name, "path": "/s", "enabled": true });
            for (k, v) in extra.as_object().unwrap() {
                one[k] = v.clone();
            }
            one
        };
        Provider::read(&json!({
            "instanceId": driver, "driver": driver, "enabled": true, "status": "ready",
            "slashCommands": [command("compact"), command("review"), command("clear"),
                command("fork"), command("Deploy")],
            "skills": [skill("deploy", json!({})), skill("deploy", json!({})),
                skill("apagada", json!({ "enabled": false })),
                skill("interna", json!({ "userInvocable": false })),
                skill("pdf", json!({ "description": "Review documents" }))],
        }))
        .unwrap()
    }

    fn labels(provider: &Provider, place: SlashPlace<'_>, query: &str) -> Vec<String> {
        menu(provider, place, query)
            .iter()
            .map(SlashItem::label)
            .collect()
    }

    #[test]
    fn que_se_ofrece() {
        let start = SlashPlace {
            at_start: true,
            ..Default::default()
        };
        let codex = provider("codex");
        assert_eq!(
            labels(&codex, start, ""),
            ["/model", "/review", "/skill:deploy", "/skill:pdf"]
        );
        let all = SlashPlace {
            can_compact: true,
            can_store_secret: true,
            ..start
        };
        assert_eq!(
            labels(&codex, all, "")[..3],
            ["/model", "/secret", "/compact"]
        );
        let own = SlashPlace {
            can_fork: true,
            can_clear: true,
            ..start
        };
        // Los de T3, no los del agente que se llaman igual.
        assert_eq!(
            menu(&codex, own, "")[1..3],
            [SlashItem::Fork, SlashItem::Clear]
        );
        assert_eq!(labels(&codex, own, "fo"), ["/fork"]);
        // Adentro del mensaje un comando no se ejecuta.
        assert_eq!(
            labels(&codex, SlashPlace::default(), ""),
            ["/model", "/skill:deploy", "/skill:pdf"]
        );
        // Donde el comando gana, la skill repetida se va.
        assert_eq!(
            labels(&provider("antigravity"), start, ""),
            ["/model", "/review", "/Deploy", "/skill:pdf"]
        );
    }

    #[test]
    fn busqueda() {
        let start = SlashPlace {
            at_start: true,
            ..Default::default()
        };
        let codex = provider("codex");
        assert_eq!(labels(&codex, start, "rev"), ["/review", "/skill:pdf"]);
        assert_eq!(labels(&codex, start, "/RVW"), ["/review"]);
        assert_eq!(
            labels(&codex, start, "skill"),
            ["/skill:deploy", "/skill:pdf"]
        );
        assert_eq!(labels(&codex, start, "skill:pd"), ["/skill:pdf"]);
        let names = |query| -> Vec<String> {
            let all = skills(&codex, None, query);
            all.into_iter().map(|s| s.name).collect()
        };
        assert_eq!(names(""), ["deploy", "pdf"]);
        assert_eq!(names("docu"), ["pdf"]);
        assert!(labels(&codex, start, "zzz").is_empty());
    }

    #[test]
    fn puntaje() {
        let score = |value, query| rank(value, query, [0, 2, 4, 6], Some(100));
        assert_eq!(score("review", "review"), Some(0));
        assert_eq!(score("review", "rev"), Some(5));
        assert_eq!(score("pr-review", "review"), Some(4 + 6 + 3));
        assert_eq!(score("preview", "review"), Some(6 + 2 + 1));
        // r·v·w: dos huecos de una letra, tramo de cinco, tres letras de más.
        assert_eq!(score("review", "rvw"), Some(100 + 3 * 3 + 3 + 3));
        assert_eq!(score("review", "x"), None);
    }
}
