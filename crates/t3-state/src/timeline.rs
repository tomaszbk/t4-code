//! Qué filas de la conversación se ven.
//!
//! Portado de T3 Code: `packages/shared/src/orchestrationV2Timeline.ts`. Queda afuera
//! `looksLikeInterimNarration`, que es de presentación.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::projection::Record;
use crate::record::{id, is_nil, str_of, text};

/// Conserva el uso de tokens que una actualización posterior del turno no repite.
pub fn with_previous_usage(turns: &[Record], next: &mut Value) {
    if next.get("tokenUsage").is_some() {
        return;
    }
    // El último informe de OpenCode omite el tamaño del contexto si se compactó después del paso.
    if next["nativeTurnRef"]["driver"] == "opencode"
        && !is_nil(next, "completedAt")
        && next.get("turnTokenUsage").is_some()
    {
        return;
    }
    let usage = turns
        .iter()
        .find(|turn| id(turn) == id(next))
        .and_then(|turn| turn.get("tokenUsage"))
        .cloned();
    if let Some(usage) = usage {
        next["tokenUsage"] = usage;
    }
}

/// Un turno que no arrancó todavía no recibió su mensaje encolado.
fn is_held(run: &Value) -> bool {
    match str_of(run, "status") {
        "queued" => true,
        "cancelled" => is_nil(run, "startedAt"),
        _ => false,
    }
}

fn is_queued_input(item: &Value) -> bool {
    str_of(item, "type") == "user_message" && str_of(item, "inputIntent") == "queued_turn"
}

fn is_live_interrupt_request(item: &Value) -> bool {
    str_of(item, "type") == "run_interrupt_request" && str_of(item, "status") != "cancelled"
}

/// `isOrchestrationV2TurnItemVisible`, para una sola fila.
pub fn is_visible(item: &Value, runs: &[Record], attempts: &[Record], items: &[Record]) -> bool {
    let run_id = text(item, "runId");
    let run = run_id.and_then(|wanted| runs.iter().rev().find(|run| id(run) == wanted));
    if let Some(run) = run
        && (str_of(run, "status") == "rolled_back" || (is_queued_input(item) && is_held(run)))
    {
        return false;
    }
    let (Some(run_id), Some(node_id)) = (run_id, text(item, "nodeId")) else {
        return true;
    };
    if str_of(item, "type") != "run_interrupt_result" {
        return true;
    }
    let superseded = attempts.iter().any(|attempt| {
        str_of(attempt, "runId") == run_id
            && str_of(attempt, "rootNodeId") == node_id
            && str_of(attempt, "status") == "superseded"
    });
    !superseded
        || items.iter().any(|candidate| {
            is_live_interrupt_request(candidate) && str_of(candidate, "runId") == run_id
        })
}

/// `createOrchestrationV2TurnItemVisibility`: la misma regla preparada para muchas filas.
/// `None` si no hay nada que ocultar.
pub struct Visibility<'a> {
    /// `true` si el turno se deshizo, `false` si sigue retenido en la cola.
    runs: HashMap<&'a str, bool>,
    superseded: HashSet<(&'a str, &'a str)>,
    interrupted: HashSet<&'a str>,
}

impl<'a> Visibility<'a> {
    pub fn new(
        runs: &'a [Record],
        attempts: &'a [Record],
        items: &'a [Record],
    ) -> Option<Visibility<'a>> {
        let mut hidden = HashMap::new();
        for run in runs {
            if str_of(run, "status") == "rolled_back" {
                hidden.insert(id(run), true);
            } else if is_held(run) {
                hidden.insert(id(run), false);
            } else {
                hidden.remove(id(run));
            }
        }
        let superseded: HashSet<_> = attempts
            .iter()
            .filter(|attempt| str_of(attempt, "status") == "superseded")
            .map(|attempt| (str_of(attempt, "runId"), str_of(attempt, "rootNodeId")))
            .collect();
        if hidden.is_empty() && superseded.is_empty() {
            return None;
        }
        let interrupted = if superseded.is_empty() {
            HashSet::new()
        } else {
            items
                .iter()
                .filter(|item| is_live_interrupt_request(item))
                .map(|item| str_of(item, "runId"))
                .collect()
        };
        Some(Visibility {
            runs: hidden,
            superseded,
            interrupted,
        })
    }

    pub fn shows(&self, item: &Value) -> bool {
        let run_id = text(item, "runId");
        match run_id.and_then(|run| self.runs.get(run)) {
            Some(true) => return false,
            Some(false) if is_queued_input(item) => return false,
            _ => {}
        }
        let (Some(run), Some(node)) = (run_id, text(item, "nodeId")) else {
            return true;
        };
        !(str_of(item, "type") == "run_interrupt_result"
            && self.superseded.contains(&(run, node))
            && !self.interrupted.contains(run))
    }
}

/// `isQueuedProviderThreadPlaceholder` (`contracts/src/orchestrationV2.ts`).
pub fn is_queued_placeholder(provider_thread: &Value) -> bool {
    str_of(provider_thread, "status") == "not_loaded"
        && ["firstRunOrdinal", "nativeThreadRef", "providerSessionId"]
            .iter()
            .all(|field| provider_thread.get(field) == Some(&Value::Null))
}

/// `isOrchestrationV2WorkActive` (`contracts/src/orchestrationV2.ts`).
pub fn is_work_active(status: &str) -> bool {
    matches!(status, "pending" | "running" | "waiting")
}

/// Una pregunta pendiente cuya tarjeta no está entre los ítems: la copia guardada no alcanza.
/// (`hasMissingPendingQuestionCard`, `client-runtime/src/state/environmentThreads.ts`)
pub fn misses_question_card(requests: &[Record], items: &[Record]) -> bool {
    let mut pending: HashSet<&str> = requests
        .iter()
        .filter(|r| str_of(r, "kind") == "user_input" && str_of(r, "status") == "pending")
        .map(|r| id(r))
        .collect();
    for item in items {
        if pending.is_empty() {
            break;
        }
        if str_of(item, "type") == "user_input_request" {
            pending.remove(str_of(item, "requestId"));
        }
    }
    !pending.is_empty()
}
