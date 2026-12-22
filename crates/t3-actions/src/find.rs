//! Buscar adentro de un hilo. Busca el servidor, en el hilo entero: también en lo que la app no cargó.
//!
//! `orchestration.searchThread` de T3 Code (MIT): `packages/contracts/src/orchestrationV2.ts` y
//! `apps/web/src/components/chat/{useThreadFind,threadFind}.ts`.

use serde_json::{Value, json};
use t3_state::record::{str_of, text};

use crate::failure::Failure;
use crate::server::Server;

/// Lo más largo que se puede buscar, contado como el servidor.
pub const LONGEST: usize = 200;

/// Una coincidencia: en qué entrada del hilo está y cuál de las suyas es.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// El `messageId` de un mensaje; si no es un mensaje, el id del ítem.
    pub entry: String,
    pub occurrence: usize,
}

/// Una entrada con coincidencias.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    id: String,
    /// Qué número tiene la primera en todo el hilo.
    first: usize,
    count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub total: usize,
    /// Cuál es la elegida, desde cero.
    pub index: usize,
    pub current: Option<Match>,
    /// Las entradas de alrededor: para pasar a la próxima sin preguntar de nuevo.
    near: Vec<Entry>,
}

impl Found {
    pub fn read(value: &Value) -> Found {
        let count = |v: &Value, field: &str| v[field].as_u64().unwrap_or(0) as usize;
        let near = value["navigation"].as_array().into_iter().flatten();
        Found {
            total: count(value, "totalMatches"),
            index: count(value, "activeIndex"),
            current: text(&value["match"], "entryId").map(|entry| Match {
                entry: entry.to_string(),
                occurrence: count(&value["match"], "occurrence"),
            }),
            near: near
                .map(|e| Entry {
                    id: str_of(e, "entryId").to_string(),
                    first: count(e, "startIndex"),
                    count: count(e, "count"),
                })
                .collect(),
        }
    }

    /// `delta` lugares más allá, dando la vuelta. `None`: queda lejos y hay que preguntarle al
    /// servidor.
    pub fn step(&self, delta: isize) -> Option<Found> {
        let total = isize::try_from(self.total).ok().filter(|t| *t > 0)?;
        let index = (self.index as isize + delta).rem_euclid(total) as usize;
        let near = self.near.iter();
        let entry = near
            .clone()
            .find(|e| (e.first..e.first + e.count).contains(&index))?;
        Some(Found {
            index,
            current: Some(Match {
                entry: entry.id.clone(),
                occurrence: index - entry.first,
            }),
            ..self.clone()
        })
    }
}

impl Server {
    /// `from`: desde dónde buscar; si no hay más abajo, sigue por el principio. `offset`: cuántas
    /// coincidencias más allá de esa.
    pub fn find_in_thread(
        &self,
        thread: &str,
        query: &str,
        dark: bool,
        from: Option<&Match>,
        offset: isize,
    ) -> Result<Found, Failure> {
        let mut payload = json!({
            "threadId": thread,
            "query": query.trim(),
            "theme": if dark { "dark" } else { "light" },
            "offset": offset,
        });
        if let Some(from) = from {
            payload["start"] = json!({"entryId": from.entry, "occurrence": from.occurrence});
        }
        let result = self.read("orchestration.searchThread", &payload)?;
        Ok(Found::read(&result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_pasa_de_una_a_otra_sin_preguntar_mientras_se_sepa_donde_esta() {
        let entry = |id: &str, first: usize, count: usize| json!({"entryId": id, "runId": null, "startIndex": first, "count": count});
        let found = Found::read(&json!({
            "snapshotSequence": 1, "totalMatches": 9, "activeIndex": 1,
            "match": {"entryId": "a", "runId": null, "occurrence": 1},
            "navigation": [entry("z", 8, 1), entry("a", 0, 2), entry("b", 2, 3)],
        }));
        let at = |f: &Found| {
            let m = f.current.clone().unwrap();
            (f.index, m.entry, m.occurrence)
        };
        let next = found.step(1).unwrap();
        assert_eq!(at(&next), (2, "b".into(), 0));
        // Hacia atrás da la vuelta.
        assert_eq!(at(&next.step(-3).unwrap()), (8, "z".into(), 0));
        // La sexta no se sabe de quién es.
        assert_eq!(found.step(4), None);
        assert_eq!(Found::default().step(1), None);
    }
}
