//! Graba lo que pasa por la red de un hilo, y lo limpia para poder guardarlo en el repositorio.
//!
//! Un renglón por cosa: `{"request":…}`, `{"snapshot":…}`, `{"failed":404}`, `{"item":…}`,
//! `{"lost":true}`, `{"page":…,"cursor":…}`. Lo repite `crates/t3-state/tests/replay.rs`.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use serde_json::json;
use t3_state::{Request, Tap};

#[derive(Clone, Default)]
pub struct Tape(Arc<Mutex<String>>);

impl Tape {
    pub fn write(&self, tap: Tap<'_>) {
        let mut out = self.0.lock().unwrap();
        // Los cuerpos ya son JSON: van tal cual, para conservar hasta los escapes de JavaScript.
        let _ = match tap {
            Tap::Request(Request::Snapshot(path)) => {
                writeln!(out, "{}", json!({ "request": path }))
            }
            Tap::Request(Request::Subscribe(input)) => {
                writeln!(out, "{}", json!({ "request": input }))
            }
            Tap::Snapshot(body) => writeln!(out, r#"{{"snapshot":{body}}}"#),
            Tap::SnapshotFailed(status) => writeln!(out, "{}", json!({ "failed": status })),
            Tap::Item(body) => writeln!(out, r#"{{"item":{body}}}"#),
            Tap::Lost => writeln!(out, r#"{{"lost":true}}"#),
            Tap::Page(cursor, body) => {
                writeln!(out, r#"{{"page":{body},"cursor":{}}}"#, json!(cursor))
            }
        };
    }

    pub fn text(&self) -> String {
        self.0.lock().unwrap().clone()
    }
}

/// Reemplaza lo que identifica a una persona o a un equipo por algo **del mismo largo**, así las
/// posiciones de `text-delta` y los límites por tamaño no cambian. Da siempre el mismo resultado.
pub struct Sanitizer {
    replace: Vec<(String, String)>,
}

/// Algo inventado del mismo largo: `anon`, `anonanon`…
fn alias(real: &str) -> String {
    "anon".chars().cycle().take(real.len()).collect()
}

impl Sanitizer {
    /// `extra`: valores que no salen del entorno, como un token o un correo.
    pub fn new(extra: impl IntoIterator<Item = String>) -> Self {
        let run = |program: &str, args: &[&str]| {
            let output = std::process::Command::new(program).args(args).output();
            output.map_or(String::new(), |o| {
                String::from_utf8_lossy(&o.stdout).trim().to_string()
            })
        };
        let user = std::env::var("USER").unwrap_or_default();
        let host = run("hostname", &[]);
        let mut real = vec![
            host.split('.').next().unwrap_or("").to_string(),
            host,
            run("scutil", &["--get", "ComputerName"]),
            run("git", &["config", "--global", "user.email"]),
            run("git", &["config", "--global", "user.name"]),
            user,
        ];
        real.extend(extra);
        // Los cortos taparían texto cualquiera.
        real.retain(|r| r.len() >= 4);
        real.sort_by_key(|r| std::cmp::Reverse(r.len()));
        real.dedup();
        let mut replace: Vec<_> = real.into_iter().map(|r| (r.clone(), alias(&r))).collect();
        // Las carpetas personales, también como van dentro de un id.
        replace.push(("/Users/".into(), "/home0/".into()));
        replace.push(("%2FUsers%2F".into(), "%2Fhome0%2F".into()));
        Sanitizer { replace }
    }

    pub fn clean(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (real, fake) in &self.replace {
            out = out.replace(real, fake);
        }
        out
    }

    /// Lo que quedó sin limpiar. No muestra el valor.
    pub fn leaks(&self, text: &str) -> Vec<String> {
        let lower = text.to_lowercase();
        let mut found: Vec<String> = self
            .replace
            .iter()
            .filter(|(real, _)| lower.contains(&real.to_lowercase()))
            .map(|(real, _)| format!("un dato propio de {} letras", real.len()))
            .collect();
        for (mark, what) in [
            ("wsticket=", "un ticket"),
            ("bearer ", "un token"),
            ("access_token", "un token"),
            ("sk-ant-", "una clave"),
            ("ghp_", "una clave"),
            // Un JWT tiene dos partes que empiezan así, unidas por un punto. El cursor de la historia de
            // T3 también empieza con `eyJ`, pero es una sola y dice en qué ítem cortar.
            (".eyj", "algo con forma de JWT"),
        ] {
            if lower.contains(mark) {
                found.push(what.to_string());
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismo_largo_y_sin_restos() {
        let s = Sanitizer::new(["persona@ejemplo.com".to_string()]);
        let text = "correo persona@ejemplo.com fin";
        let clean = s.clean(text);
        assert_eq!(clean.len(), text.len());
        assert!(!clean.contains("ejemplo"));
        assert_eq!(s.leaks(text).len(), 1);
        assert!(s.leaks(&clean).is_empty());
    }
}
