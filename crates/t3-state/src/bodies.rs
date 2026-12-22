//! Cuerpos que el servidor no repite. Con `acceptDedupedBodies`, un ítem cuyo texto ya viajó en su
//! registro llega vacío y marcado, y el cliente lo copia de ese registro.
//!
//! Portado de T3 Code: `packages/shared/src/orchestrationV2DedupedBodies.ts` (solo la mitad del
//! cliente) y `packages/shared/src/orchestrationV2BoundedSnapshot.ts`.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::projection::{Projection, Record};
use crate::record::{flag, id, str_of};

/// Dónde buscar los registros que tienen el cuerpo entero.
pub trait Bodies {
    fn message(&self, id: &str) -> Option<&Record>;
    fn checkpoint(&self, id: &str) -> Option<&Record>;
    fn subagent(&self, id: &str) -> Option<&Record>;
}

fn remove(value: &mut Value, field: &str) {
    if let Some(map) = value.as_object_mut() {
        map.shift_remove(field);
    }
}

/// Copia `prompt` y `result` de `previous`. Si ahí también son un resumen, la marca queda.
pub fn restore_subagent(value: &mut Value, previous: Option<&Value>) {
    let Some(previous) = previous else { return };
    let empty = Value::String(String::new());
    for (field, mark, blank) in [
        ("prompt", "promptOmitted", &empty),
        ("result", "resultOmitted", &Value::Null),
    ] {
        let source = previous.get(field).unwrap_or(blank);
        if flag(value, mark) && value.get(field) == Some(blank) && source != blank {
            value[field] = source.clone();
            if !flag(previous, mark) {
                remove(value, mark);
            }
        }
    }
}

pub fn restore_item(item: &mut Value, source: &impl Bodies) {
    match str_of(item, "type") {
        "user_message" | "assistant_message" if flag(item, "textOmitted") => {
            let found = source
                .message(str_of(item, "messageId"))
                .and_then(|message| message.get("text"));
            if let Some(text) = found.cloned() {
                item["text"] = text;
                remove(item, "textOmitted");
            }
        }
        "checkpoint" if flag(item, "filesOmitted") => {
            let found = source
                .checkpoint(str_of(item, "checkpointId"))
                .and_then(|checkpoint| checkpoint.get("files"));
            let Some(files) = found.cloned() else { return };
            let have = files.as_array().map_or(0, Vec::len) as u64;
            let total = item["filesTotal"]["count"].as_u64();
            if have == 0 && total.unwrap_or(0) > 0 {
                return;
            }
            item["files"] = files;
            if total.is_none_or(|total| have >= total) {
                remove(item, "filesOmitted");
                remove(item, "filesTotal");
            }
        }
        "subagent" if flag(item, "promptOmitted") || flag(item, "resultOmitted") => {
            let previous = source.subagent(str_of(item, "subagentId")).cloned();
            restore_subagent(item, previous.as_deref());
        }
        _ => {}
    }
}

/// Registros indexados por id. El último repetido gana, como al construir un `Map`.
pub struct Indexed<'a> {
    messages: HashMap<&'a str, &'a Record>,
    checkpoints: HashMap<&'a str, &'a Record>,
    subagents: HashMap<&'a str, &'a Record>,
}

impl<'a> Indexed<'a> {
    pub fn new(messages: &'a [Record], checkpoints: &'a [Record], subagents: &'a [Record]) -> Self {
        fn by_id(records: &[Record]) -> HashMap<&str, &Record> {
            records.iter().map(|r| (id(r), r)).collect()
        }
        Indexed {
            messages: by_id(messages),
            checkpoints: by_id(checkpoints),
            subagents: by_id(subagents),
        }
    }
}

impl Bodies for Indexed<'_> {
    fn message(&self, id: &str) -> Option<&Record> {
        self.messages.get(id).copied()
    }
    fn checkpoint(&self, id: &str) -> Option<&Record> {
        self.checkpoints.get(id).copied()
    }
    fn subagent(&self, id: &str) -> Option<&Record> {
        self.subagents.get(id).copied()
    }
}

fn is_marked(item: &Value) -> bool {
    [
        "textOmitted",
        "filesOmitted",
        "promptOmitted",
        "resultOmitted",
    ]
    .iter()
    .any(|mark| flag(item, mark))
}

/// `restoreSnapshotBodies`. Las filas heredadas son de otro hilo, cuyos registros no están acá.
pub fn restore_snapshot(projection: &mut Projection) {
    let Projection {
        thread,
        messages,
        checkpoints,
        subagents,
        turn_items,
        visible_turn_items,
        ..
    } = projection;
    let thread_id = id(thread);
    let rows = visible_turn_items
        .iter_mut()
        .filter(|row| row.visibility == "local" || row.source_thread_id == thread_id)
        .map(|row| &mut row.item);
    let mut marked: Vec<&mut Record> = turn_items
        .iter_mut()
        .chain(rows)
        .filter(|item| is_marked(item))
        .collect();
    if marked.is_empty() {
        return;
    }
    let source = Indexed::new(messages, checkpoints, subagents);
    for item in &mut marked {
        restore_item(Arc::make_mut(item), &source);
    }
}

/// `restoreHistoryPageBodies`, sobre las filas crudas de una página.
pub fn restore_page(page: &mut Map<String, Value>) {
    let records = |field: &str| -> Vec<Record> {
        page.get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .cloned()
            .map(Arc::new)
            .collect()
    };
    let (messages, subagents) = (records("messages"), records("subagents"));
    if messages.is_empty() && subagents.is_empty() {
        return;
    }
    let source = Indexed::new(&messages, &[], &subagents);
    let rows = page.get_mut("items").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        if let Some(item) = row.get_mut("item")
            && is_marked(item)
        {
            restore_item(item, &source);
        }
    }
}

/// `restoreLocalVisibleTurnItems`: con `turnItemsOmitLocalVisible`, los ítems de las filas propias
/// no se repiten en `turnItems` y van al principio.
pub fn restore_omitted_items(projection: &mut Projection) {
    let thread_id = id(&projection.thread);
    let mut items: Vec<Record> = projection
        .visible_turn_items
        .iter()
        .filter(|row| row.visibility == "local" || row.source_thread_id == thread_id)
        .map(|row| row.item.clone())
        .collect();
    items.append(&mut projection.turn_items);
    projection.turn_items = items;
}
