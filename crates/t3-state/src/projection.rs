//! La proyección de un hilo: los mismos registros que devuelve `orchestration.getThreadProjection`.
//!
//! Los registros quedan como JSON compartido (`Arc<Value>`) y no como structs, por tres razones: los
//! campos que esta versión no conoce se conservan, comparar con el servidor es una igualdad, y
//! aplicar un evento reemplaza un puntero en vez de copiar el hilo. Quien dibuja interpreta solo lo
//! que muestra (`t3_wire::model`).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Record = Arc<Value>;

/// Una fila de la conversación, ya en orden y filtrada por visibilidad.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisibleItem {
    pub position: u64,
    /// `local`, `inherited` o `synthetic`.
    pub visibility: String,
    pub source_thread_id: String,
    pub source_item_id: String,
    pub item: Record,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Projection {
    pub thread: Record,
    pub runs: Vec<Record>,
    pub attempts: Vec<Record>,
    pub nodes: Vec<Record>,
    pub subagents: Vec<Record>,
    pub provider_sessions: Vec<Record>,
    pub provider_threads: Vec<Record>,
    pub provider_turns: Vec<Record>,
    pub runtime_requests: Vec<Record>,
    pub messages: Vec<Record>,
    pub plans: Vec<Record>,
    pub turn_items: Vec<Record>,
    pub checkpoint_scopes: Vec<Record>,
    pub checkpoints: Vec<Record>,
    pub context_handoffs: Vec<Record>,
    pub context_transfers: Vec<Record>,
    pub visible_turn_items: Vec<VisibleItem>,
    pub updated_at: String,
}
