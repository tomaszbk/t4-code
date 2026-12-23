//! Lo que contesta Eco, a datos.

use std::collections::HashMap;

use super::{Ask, Computer, FULL, Folder, Rights, WATCH, Want, rows};

fn folder(name: &str, rights: &str) -> Folder {
    Folder {
        name: name.into(),
        write: rights.contains('w'),
        run: rights.contains('x'),
    }
}

fn agents(list: &str) -> Vec<String> {
    let all = list.split(',').filter(|a| !a.is_empty());
    all.map(str::to_owned).collect()
}

/// Lo que se permite una sola vez.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Once {
    Full,
    Watch,
    Folder(String),
    Agents(Vec<String>),
}

/// Las líneas `once` y `agents-once` de `status`.
pub fn once(text: &str) -> Vec<(String, Once)> {
    let one = |row: Vec<&str>| match row[..] {
        ["once", key, FULL, ..] => Some((key.to_owned(), Once::Full)),
        ["once", key, WATCH, ..] => Some((key.to_owned(), Once::Watch)),
        ["once", key, name, ..] => Some((key.to_owned(), Once::Folder(name.to_owned()))),
        ["agents-once", key, _, who, ..] => Some((key.to_owned(), Once::Agents(agents(who)))),
        _ => None,
    };
    rows(text).filter_map(one).collect()
}

/// Las filas de `host list`. Una misma computadora puede estar dos veces, entera y con una sola carpeta:
/// la entera va primero.
pub fn hosts(text: &str) -> Vec<Vec<&str>> {
    let mut all: Vec<_> = rows(text).collect();
    all.sort_by_key(|row| row.get(3).is_some_and(|share| !share.is_empty()));
    all
}

/// `known` son los que se vincularon con esta; `access`, lo que se le permite a cada uno.
pub fn computers(
    listed: &str,
    keys: &HashMap<String, String>,
    access: &str,
    known: &str,
    once: &[(String, Once)],
) -> Vec<Computer> {
    let mut here: HashMap<&str, Rights> = HashMap::new();
    let mut labels: HashMap<&str, &str> = HashMap::new();
    let mut order = Vec::new();
    for row in rows(known) {
        let [key, label, .., state] = row[..] else {
            continue;
        };
        if state == "active" {
            here.insert(key, Rights::default());
            labels.insert(key, label);
            order.push(key);
        }
    }
    for row in rows(access) {
        // Un permiso de alguien que ya no está vinculado no vale.
        let Some(rights) = row.get(1).and_then(|key| here.get_mut(key)) else {
            continue;
        };
        match row[..] {
            ["peer", _, role, ..] => {
                rights.full = role == "trusted";
                rights.watch = role == "view" || rights.full;
            }
            ["grant", _, name, what, ..] => rights.folders.push(folder(name, what)),
            ["agents", _, _, _, who, ..] => rights.agents = agents(who),
            _ => {}
        }
    }
    for (key, what) in once {
        let Some(rights) = here.get_mut(&**key) else {
            continue;
        };
        rights.once = true;
        match what {
            Once::Full => (rights.full, rights.watch) = (true, true),
            Once::Watch => rights.watch = true,
            // Con qué derechos no lo dice.
            Once::Folder(name) if !rights.folders.iter().any(|f| f.name == *name) => {
                rights.folders.push(folder(name, ""));
            }
            Once::Folder(_) => {}
            Once::Agents(who) => rights.agents.clone_from(who),
        }
    }
    let mut all: Vec<Computer> = Vec::new();
    for row in hosts(listed) {
        let alias = row[0].to_owned();
        let key = keys.get(&alias).cloned();
        let label = key.as_deref().and_then(|k| labels.get(k));
        // Eco inventa un nombre si la otra no dijo el suyo.
        let name = match label {
            Some(l) if alias.starts_with("pc-") && !l.is_empty() => (*l).to_owned(),
            _ => alias.clone(),
        };
        // Dos nombres para la misma: el primero.
        if key.is_some() && all.iter().any(|c| c.key == key) {
            continue;
        }
        all.push(Computer {
            name,
            here: key.as_deref().and_then(|k| here.get(k)).cloned(),
            alias: Some(alias),
            address: row
                .get(1)
                .and_then(|a| Some(a.rsplit_once(':')?.0.to_owned())),
            key,
        });
    }
    for key in order {
        if !all.iter().any(|c| c.key.as_deref() == Some(key)) {
            all.push(Computer {
                name: match labels[key] {
                    "" => format!("Computer {}", &key[..key.len().min(8)]),
                    label => label.to_owned(),
                },
                alias: None,
                address: None,
                key: Some(key.to_owned()),
                here: here.get(key).cloned(),
            });
        }
    }
    all
}

/// `eco permissions`.
pub fn there(text: &str) -> Rights {
    let mut rights = Rights::default();
    for row in rows(text) {
        match row[..] {
            [FULL, ..] => (rights.full, rights.watch) = (true, true),
            [WATCH, ..] => rights.watch = true,
            ["--agents", who, ..] => rights.agents = agents(who),
            [name, what, ..] if !name.starts_with("--") => rights.folders.push(folder(name, what)),
            _ => {}
        }
    }
    rights
}

pub fn asks(text: &str) -> Vec<Ask> {
    let one = |row: Vec<&str>| {
        let (ticket, key, name, what) = match row[..] {
            ["pending", digits, key, label, _, ticket, ..] => {
                // `both:PUERTO:nombre`: se vincula en los dos sentidos.
                let (both, name) = match label.strip_prefix("both:") {
                    Some(rest) => (true, rest.split_once(':').map_or("", |(_, n)| n)),
                    None => (false, label),
                };
                let digits = digits.to_owned();
                (ticket, key, name, Want::Pair { digits, both })
            }
            ["request", ticket, key, name, what, rights, ..] => {
                let what = match what {
                    FULL => Want::Full,
                    WATCH => Want::Watch,
                    name => Want::Folder(folder(name, rights)),
                };
                (ticket, key, name, what)
            }
            ["agents-request", ticket, key, name, folder, ..] => {
                let folder = folder.to_owned();
                (ticket, key, name, Want::Agents { folder })
            }
            _ => return None,
        };
        Some(Ask {
            ticket: ticket.into(),
            key: key.into(),
            name: if name.is_empty() { "A computer" } else { name }.into(),
            what,
        })
    };
    rows(text).filter_map(one).collect()
}

/// De `server-runtime.json`.
pub fn port(text: &str) -> Option<u16> {
    let runtime: serde_json::Value = serde_json::from_str(text).ok()?;
    runtime["port"].as_u64()?.try_into().ok()
}

pub const CHANGED: &str = "Its permissions just changed. Try again.";

/// Un error de Eco, en palabras de quien usa la app.
pub fn plain(why: &str) -> String {
    let why = why.trim().trim_start_matches("eco: ").trim();
    let known = [
        ("client unavailable", "That computer did not answer."),
        ("timed out", "That computer did not answer."),
        ("control endpoint", "Eco is not running on this computer."),
        ("listener first", "Eco is not running on this computer."),
        ("LAN discovery", "Eco cannot search this network."),
        ("access changed", CHANGED),
        ("declined", "The other computer said no."),
        ("no matching", "That request is no longer waiting."),
        ("no pending", "That request is no longer waiting."),
        ("request changed", "That request is no longer waiting."),
        (
            "raise this computer",
            "Eco limits every computer here. Choose Always, or raise the limit in Eco.",
        ),
        (
            "limits all devices",
            "Eco limits every computer there. Raise the limit in Eco on that computer.",
        ),
        (
            "already pending",
            "There is already a request waiting there.",
        ),
        ("only paired guests", "It already has full access."),
        ("invitation", "That code is not valid or has expired."),
        (
            "choose a new",
            "There is already a computer with that name.",
        ),
        (
            "forwarding is disabled",
            "It needs full access to that computer.",
        ),
        (
            "execution is disabled",
            "It needs full access to that computer.",
        ),
    ];
    let found = known.iter().find(|(part, _)| why.contains(part));
    match (found, why.lines().next_back()) {
        (Some((_, say)), _) => (*say).into(),
        (None, Some(last)) if !last.trim().is_empty() => last.trim().into(),
        _ => "Eco could not do it.".into(),
    }
}
