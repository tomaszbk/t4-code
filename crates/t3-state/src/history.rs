//! Páginas de historia anterior a la ventana.
//!
//! Portado de T3 Code: `packages/client-runtime/src/state/threadHistoryMerge.ts`. Quedan afuera los
//! huecos dentro de un turno (`acceptHistoryGap`), los saltos a una página lejana (`detach`) y el
//! trabajo plegado (`acceptDeferredWork`): este cliente no los pide, así que el servidor no los manda.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projection::{Projection, Record, VisibleItem};
use crate::record::{flag, id, is_nil, millis, ordinal, str_of, text};
use crate::timeline;

/// Qué parte del hilo está cargada.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct History {
    /// Opaco. Sirve para pedir la página anterior a lo cargado.
    #[serde(rename = "historyCursor")]
    pub cursor: Option<String>,
    #[serde(rename = "hasMoreHistory")]
    pub has_more: bool,
    pub latest_local_turn_ordinal: Option<i64>,
}

impl History {
    pub fn is_partial(&self) -> bool {
        self.has_more || self.cursor.is_some()
    }
}

/// `GET /api/orchestration/threads/:id/history`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub items: Vec<VisibleItem>,
    pub next_cursor: Option<String>,
    pub has_more_history: bool,
    /// Registros que la ventana puede omitir.
    #[serde(default)]
    pub subagents: Vec<Record>,
    #[serde(default)]
    pub messages: Vec<Record>,
}

fn rolled_back(projection: &Projection) -> HashSet<String> {
    let runs = projection.runs.iter();
    runs.filter(|run| str_of(run, "status") == "rolled_back")
        .map(|run| id(run).to_string())
        .collect()
}

fn is_own(row: &VisibleItem, thread_id: &str) -> bool {
    row.visibility == "local" || row.source_thread_id == thread_id
}

/// Suma una página adelante. Lo que ya estaba es más nuevo y queda.
pub fn merge(projection: &mut Projection, page: &Page) {
    merge_items(projection, &page.items);
    merge_subagents(projection, &page.subagents);
    merge_messages(projection, &page.messages, &page.items);
}

/// `mergeOlderHistoryIntoProjection`.
fn merge_items(projection: &mut Projection, older: &[VisibleItem]) {
    let thread_id = id(&projection.thread).to_string();
    let undone = rolled_back(projection);
    let key = |row: &VisibleItem| (row.source_thread_id.clone(), row.source_item_id.clone());
    let held: HashMap<_, usize> = projection
        .visible_turn_items
        .iter()
        .enumerate()
        .map(|(at, row)| (key(row), at))
        .collect();
    let known: HashMap<&str, &Record> = projection.turn_items.iter().map(|i| (id(i), i)).collect();
    let mut seen = HashSet::new();
    let mut added_items: Vec<Record> = Vec::new();
    // Cada fila de la página, con su posición actual si ya estaba.
    let mut page: Vec<(Option<usize>, VisibleItem)> = Vec::new();
    for row in older {
        let key = key(row);
        if seen.contains(&key) {
            continue;
        }
        let at = held.get(&key).copied();
        let mut row = at.map_or_else(
            || row.clone(),
            |at| projection.visible_turn_items[at].clone(),
        );
        let own = is_own(&row, &thread_id);
        if at.is_none() && own {
            if let Some(&current) = known.get(row.source_item_id.as_str()) {
                // Lo oculto sigue oculto. Pero la ventana retiene pedidos fuera de su rango, y esos se
                // muestran al llegar su página.
                let retained = matches!(
                    str_of(current, "type"),
                    "run_interrupt_request" | "approval_request" | "user_input_request"
                );
                if !retained
                    || !timeline::is_visible(
                        current,
                        &projection.runs,
                        &projection.attempts,
                        &projection.turn_items,
                    )
                {
                    continue;
                }
                row.item = current.clone();
            }
            // Se pudo deshacer un turno antes de que llegara su página.
            if text(&row.item, "runId").is_some_and(|run| undone.contains(run)) {
                continue;
            }
        }
        seen.insert(key);
        if own && !known.contains_key(row.source_item_id.as_str()) {
            added_items.push(row.item.clone());
        }
        page.push((at, row));
    }
    if page.is_empty() {
        return;
    }
    let replaced: HashSet<usize> = page.iter().filter_map(|(at, _)| *at).collect();
    let mut current = projection
        .visible_turn_items
        .drain(..)
        .enumerate()
        .peekable();
    let mut merged: Vec<VisibleItem> = Vec::with_capacity(held.len() + page.len());
    // `interleavePage`: la página es un tramo corrido. Lo nuevo va justo antes de la próxima fila que
    // las dos listas comparten; sin ninguna en común, va todo adelante.
    let mut pending = Vec::new();
    let shares = !replaced.is_empty();
    for (at, row) in page {
        if let Some(at) = at {
            while let Some((next, old)) = current.next_if(|(next, _)| *next <= at) {
                if !replaced.contains(&next) {
                    merged.push(old);
                }
            }
            merged.append(&mut pending);
            merged.push(row);
        } else if shares {
            pending.push(row);
        } else {
            merged.push(row);
        }
    }
    merged.append(&mut pending);
    merged.extend(
        current
            .filter(|(at, _)| !replaced.contains(at))
            .map(|(_, row)| row),
    );
    for (at, row) in merged.iter_mut().enumerate() {
        row.position = at as u64;
    }
    projection.visible_turn_items = merged;
    projection.turn_items.append(&mut added_items);
}

/// `mergeOlderSubagentsIntoProjection`.
fn merge_subagents(projection: &mut Projection, older: &[Record]) {
    let held: HashSet<&str> = projection.subagents.iter().map(|a| id(a)).collect();
    let mut merged: Vec<Record> = older
        .iter()
        .filter(|agent| !held.contains(id(agent)))
        .cloned()
        .collect();
    merged.append(&mut projection.subagents);
    projection.subagents = merged;
}

/// `messageFromHistoryTurnItem`: el mensaje que la ventana podó, rearmado desde su ítem.
fn message_from_item(item: &Value) -> Option<Value> {
    let user = match str_of(item, "type") {
        "user_message" => true,
        "assistant_message" => false,
        _ => return None,
    };
    if flag(item, "textOmitted") {
        return None;
    }
    let started = if is_nil(item, "startedAt") {
        "updatedAt"
    } else {
        "startedAt"
    };
    let mut message = json!({
        "id": item["messageId"], "threadId": item["threadId"], "runId": item["runId"],
        "nodeId": item["nodeId"], "role": if user { "user" } else { "assistant" }, "text": item["text"],
        "attachments": item.get("attachments").cloned().unwrap_or_else(|| json!([])),
        "streaming": !user && flag(item, "streaming"),
        "createdBy": if user { item["createdBy"].clone() } else { json!("agent") },
        "creationSource": if user { item["creationSource"].clone() } else { json!("provider") },
        "createdAt": item[started], "updatedAt": item["updatedAt"],
    });
    let optional: &[&str] = if user {
        &[
            "context",
            "scheduledTaskId",
            "senderThreadId",
            "linkedSender",
            "idleCompaction",
            "workflowScript",
        ]
    } else {
        &["mediaSizes"]
    };
    for &field in optional {
        if let Some(value) = item.get(field) {
            message[field] = value.clone();
        }
    }
    Some(message)
}

/// `mergeOlderMessagesIntoProjection` y `mergeRestoredHistoryMessagesIntoProjection`.
///
/// El original intercala con dos reglas casi iguales. Acá se usa el orden que el servidor le da a la
/// lista completa (`ProjectionStore.ts`, `sortMessagesByTurnItemOrder`): por el menor ordinal de su ítem,
/// después por fecha y después por id. Los que ya estaban conservan su orden entre ellos.
fn merge_messages(projection: &mut Projection, older: &[Record], items: &[VisibleItem]) {
    let thread_id = id(&projection.thread).to_string();
    let undone = rolled_back(projection);
    let mut held: HashSet<String> = projection
        .messages
        .iter()
        .map(|m| id(m).to_string())
        .collect();
    let rebuilt = items
        .iter()
        .filter(|row| is_own(row, &thread_id))
        .filter_map(|row| message_from_item(&row.item))
        .map(Arc::new);
    let mut added: Vec<Record> = Vec::new();
    for message in older.iter().cloned().chain(rebuilt) {
        let gone = text(&message, "runId").is_some_and(|run| undone.contains(run));
        if !gone && held.insert(id(&message).to_string()) {
            added.push(message);
        }
    }
    if added.is_empty() {
        return;
    }
    let mut ordinals: HashMap<&str, i64> = HashMap::new();
    for item in &projection.turn_items {
        if matches!(str_of(item, "type"), "user_message" | "assistant_message")
            && !text(item, "runId").is_some_and(|run| undone.contains(run))
        {
            let place = ordinal(item);
            ordinals
                .entry(str_of(item, "messageId"))
                .and_modify(|known| *known = place.min(*known))
                .or_insert(place);
        }
    }
    let place = |message: &Record| {
        let place = ordinals.get(id(message)).copied().unwrap_or(i64::MAX);
        (place, millis(message, "createdAt"))
    };
    added.sort_by(|a, b| {
        place(a)
            .cmp(&place(b))
            .then_with(|| crate::js::locale_compare(id(a), id(b)))
    });
    let mut added = added.into_iter().peekable();
    let mut merged = Vec::with_capacity(held.len());
    for message in &projection.messages {
        let limit = place(message);
        while let Some(next) = added.next_if(|next| place(next) < limit) {
            merged.push(next);
        }
        merged.push(message.clone());
    }
    merged.extend(added);
    projection.messages = merged;
}
