//! El orden en que el servidor devuelve cada lista de un hilo entero.
//!
//! Un registro nuevo que llega por evento se agrega al final, igual que en el cliente oficial, y el
//! servidor en cambio ordena al leer su base (los `ORDER BY` de `ProjectionStore.ts`, y
//! `sortMessagesByTurnItemOrder`). Las filas visibles ya salen en el orden correcto sin esto: sirve para
//! comparar con el servidor, y para no depender del orden de llegada de lo demás.
//!
//! `contextHandoffs` y `contextTransfers` van por orden de alta en la base, que es el de llegada: no se
//! tocan.

use std::cmp::Ordering;
use std::collections::HashMap;

use serde_json::Value;

use crate::projection::{Projection, Record};
use crate::record::{id, ordinal, str_of};

fn number(record: &Value, field: &str) -> i64 {
    record[field].as_i64().unwrap_or(0)
}

fn by<K: Ord>(records: &mut [Record], key: impl Fn(&Value) -> K) {
    records.sort_by_cached_key(|r| key(r));
}

/// Ordena todo como el servidor.
pub fn like_server(p: &mut Projection) {
    let text = |r: &Value, field: &str| str_of(r, field).to_string();
    let own = |r: &Value| id(r).to_string();
    by(&mut p.runs, ordinal);
    by(&mut p.attempts, |r| {
        (text(r, "runId"), number(r, "attemptOrdinal"))
    });
    by(&mut p.nodes, |r| (text(r, "startedAt"), own(r)));
    by(&mut p.subagents, |r| (text(r, "startedAt"), own(r)));
    by(&mut p.provider_sessions, |r| (text(r, "updatedAt"), own(r)));
    by(&mut p.provider_threads, |r| {
        (number(r, "firstRunOrdinal"), own(r))
    });
    by(&mut p.provider_turns, |r| {
        (text(r, "providerThreadId"), ordinal(r))
    });
    by(&mut p.runtime_requests, |r| (text(r, "createdAt"), own(r)));
    by(&mut p.plans, own);
    by(&mut p.turn_items, |r| (ordinal(r), own(r)));
    by(&mut p.checkpoint_scopes, |r| {
        (number(r, "ordinalWithinParent"), own(r))
    });
    by(&mut p.checkpoints, |r| {
        (text(r, "scopeId"), number(r, "ordinalWithinScope"))
    });
    let place = message_places(p.turn_items.iter().map(AsRef::as_ref));
    p.messages.sort_by(|a, b| compare_messages(&place, a, b));
}

/// El menor ordinal de los ítems de cada mensaje.
pub(crate) fn message_places<'a>(items: impl Iterator<Item = &'a Value>) -> HashMap<String, i64> {
    let mut place = HashMap::new();
    for item in items {
        let message = str_of(item, "messageId");
        if matches!(str_of(item, "type"), "user_message" | "assistant_message") {
            let at = place.entry(message.to_string()).or_insert(i64::MAX);
            *at = ordinal(item).min(*at);
        }
    }
    place
}

/// Por el lugar de su ítem, después por hora de creación, después por id.
pub(crate) fn compare_messages(place: &HashMap<String, i64>, a: &Value, b: &Value) -> Ordering {
    let key = |m: &Value| place.get(id(m)).copied().unwrap_or(i64::MAX);
    key(a)
        .cmp(&key(b))
        .then_with(|| str_of(a, "createdAt").cmp(str_of(b, "createdAt")))
        .then_with(|| crate::js::locale_compare(id(a), id(b)))
}
