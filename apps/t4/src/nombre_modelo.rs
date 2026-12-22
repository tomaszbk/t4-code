//! El nombre corto de un modelo, para el botón: "6.1 Sol" en vez de "GPT-6.1-Sol". De
//! `packages/provider-core/src/modelShortName.ts` y `chat/providerIconUtils.ts` de T3 Code (MIT).

use t3_actions::config::Model;

const FAMILIAS: [&str; 6] = ["Claude ", "GPT-", "GPT ", "Gemini ", "Muse ", "Grok "];

/// Palabras que dicen la variante y no de qué modelo se habla: solas no alcanzan.
const VARIANTES: [&str; 29] = [
    "pro",
    "flash",
    "mini",
    "max",
    "lite",
    "nano",
    "ultra",
    "plus",
    "fast",
    "turbo",
    "preview",
    "latest",
    "thinking",
    "reasoning",
    "build",
    "code",
    "image",
    "vision",
    "audio",
    "live",
    "custom",
    "tools",
    "exp",
    "experimental",
    "chat",
    "tts",
    "stt",
    "non",
    "transcribe",
];

/// Las familias propias de cada agente: su ícono ya dice cuál es.
fn propias(agente: &str) -> &'static [&'static str] {
    match agente {
        "codex" => &["GPT-", "GPT "],
        "claudeAgent" => &["Claude "],
        "antigravity" => &["Gemini "],
        "cursor" => &["Grok "],
        "muse" => &["Muse "],
        _ => &[],
    }
}

/// `4`, `v3.1`, `4.5b`.
fn es_version(p: &str) -> bool {
    let p = p.strip_prefix(['v', 'V']).unwrap_or(p);
    let p = p
        .strip_suffix(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(p);
    p.split('.')
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn palabras(texto: &str) -> Vec<&str> {
    let mut adentro = false;
    texto
        .split(|c: char| {
            adentro = c == '(' || adentro && c != ')';
            adentro || c == ')' || c == '-' || c.is_whitespace()
        })
        .filter(|p| !p.is_empty() && !es_version(p))
        .collect()
}

fn dice_cual(texto: &str) -> bool {
    let todas = palabras(texto);
    let mut todas = todas.iter().map(|p| p.to_lowercase());
    todas.any(|p| !VARIANTES.contains(&p.as_str()))
}

/// Lo que sigue a "Vendor: ".
fn sin_vendedor(nombre: &str) -> &str {
    match nombre.split_once(": ") {
        Some((v, resto))
            if v.len() <= 25
                && v.starts_with(|c: char| c.is_ascii_uppercase())
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_.&- ".contains(c))
                && resto.starts_with(|c: char| !c.is_whitespace()) =>
        {
            resto
        }
        _ => nombre,
    }
}

fn sin_familia(nombre: &str, agente: &str) -> Option<String> {
    let familia = FAMILIAS.iter().find(|f| nombre.starts_with(**f))?;
    let resto = nombre[familia.len()..].trim();
    let alcanza = match propias(agente).contains(familia) {
        true => !palabras(resto).is_empty(),
        false => dice_cual(resto),
    };
    alcanza.then(|| match resto.contains(char::is_whitespace) {
        true => resto.to_owned(),
        false => resto.replace('-', " "),
    })
}

pub fn corto(m: &Model, agente: &str) -> String {
    let nombre = m.short_name.clone().unwrap_or_else(|| {
        let suelto = sin_vendedor(&m.name);
        sin_familia(suelto, agente).unwrap_or_else(|| match dice_cual(suelto) {
            true => suelto.to_owned(),
            false => m.name.clone(),
        })
    });
    // El grupo ya se ve en la lista: "OpenRouter/x" queda en "x".
    let grupo = m.group.as_deref().map_or("", str::trim);
    let resto = match nombre.get(..grupo.len()) {
        Some(p) if !grupo.is_empty() && p.eq_ignore_ascii_case(grupo) => &nombre[grupo.len()..],
        _ => return nombre,
    };
    let limpio = resto.trim_start();
    let limpio = limpio.strip_prefix(['.', ':', '/', '-']).unwrap_or(limpio);
    match limpio.len() < resto.len() && !limpio.trim().is_empty() {
        true => limpio.trim().to_owned(),
        false => nombre,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_acorta_solo_si_se_sigue_entendiendo() {
        let corto = |nombre: &str, agente: &str, grupo: Option<&str>| {
            let m = Model {
                slug: "m".into(),
                name: nombre.into(),
                short_name: None,
                aliases: vec![],
                group: grupo.map(str::to_owned),
                is_default: false,
                is_legacy: false,
                is_custom: false,
                is_missing: false,
                options: vec![],
            };
            super::corto(&m, agente)
        };
        assert_eq!(corto("Claude Opus 5.5", "claudeAgent", None), "Opus 5.5");
        assert_eq!(corto("GPT-6.1-Sol", "codex", None), "6.1 Sol");
        assert_eq!(corto("GPT-5.5", "codex", None), "GPT-5.5");
        assert_eq!(corto("Grok 4 Pro", "opencode", None), "Grok 4 Pro");
        assert_eq!(corto("Acme: Nube 2", "opencode", None), "Nube 2");
        assert_eq!(corto("Acme/Nube 2", "opencode", Some("acme")), "Nube 2");
        assert_eq!(corto("Acmex", "opencode", Some("acme")), "Acmex");
    }
}
