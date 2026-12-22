//! Aplica los eventos y el texto en vivo de un hilo a su proyección.
//!
//! Portado de T3 Code: `packages/client-runtime/src/state/orchestrationV2Projection.ts`. Las reglas
//! son las mismas; cambia la forma. El original devuelve una proyección nueva por evento y acá se
//! modifica en el lugar, porque copiar el texto acumulado en cada `text-delta` es cuadrático. Por
//! eso todo lo que puede fallar se revisa antes de tocar nada.
//!
//! Costo por `text-delta`: proporcional al fragmento, no al texto ni al hilo. Si alguien conserva una
//! copia de la proyección (la interfaz, por cuadro), el fragmento siguiente copia ese mensaje una vez.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::bodies::{self, Bodies};
use crate::defaults;
use crate::js::{collapse, locale_compare, utf16_len};
use crate::projection::{Projection, Record, VisibleItem};
use crate::record::{flag, id, ordinal, str_of, text};
use crate::timeline::{self, Visibility};

/// La proyección es una ventana del hilo, no el hilo entero: un ítem desconocido y viejo es historia
/// sin cargar y no hay que mostrarlo suelto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Partial {
    pub latest_local_turn_ordinal: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReduceError {
    /// Un `text-delta` no encaja con el texto local. El original devuelve `null`: hay que pedir el
    /// estado inicial de nuevo. La proyección queda como estaba.
    Mismatch(&'static str),
    /// Un evento conocido sin la forma esperada.
    Malformed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    Changed,
    /// No corresponde a este hilo, es de un tipo que esta versión no conoce, o cae fuera de la ventana.
    Ignored,
    /// `thread.deleted`.
    Deleted,
}

/// Posición por id. Se arma con la primera búsqueda y sobrevive a reemplazos y agregados.
#[derive(Debug, Clone, Default)]
struct Index(Option<HashMap<String, usize>>);

impl Index {
    fn find(&mut self, records: &[Record], wanted: &str, last: bool) -> Option<usize> {
        // El texto en vivo cae en los registros más nuevos: mirar ahí primero evita armar el índice.
        if last && self.0.is_none() {
            let recent = records.iter().enumerate().rev().take(16);
            for (at, record) in recent {
                if id(record) == wanted {
                    return Some(at);
                }
            }
        }
        let map = self.0.get_or_insert_with(|| {
            let mut map = HashMap::with_capacity(records.len());
            for (at, record) in records.iter().enumerate() {
                if last {
                    map.insert(id(record).to_string(), at);
                } else {
                    map.entry(id(record).to_string()).or_insert(at);
                }
            }
            map
        });
        map.get(wanted).copied()
    }

    fn upsert(&mut self, records: &mut Vec<Record>, record: Record, last: bool) {
        match self.find(records, id(&record), last) {
            Some(at) => records[at] = record,
            None => {
                if let Some(map) = &mut self.0 {
                    map.insert(id(&record).to_string(), records.len());
                }
                records.push(record);
            }
        }
    }
}

/// Largo en UTF-16 del texto que está creciendo, para no medirlo entero en cada fragmento.
type Lengths = HashMap<String, usize>;

fn length(lengths: &Lengths, id: &str, text: &str) -> usize {
    lengths.get(id).copied().unwrap_or_else(|| utf16_len(text))
}

#[derive(Debug, Clone)]
pub struct Reducer {
    projection: Projection,
    nodes: Index,
    subagents: Index,
    messages: Index,
    turn_items: Index,
    /// Posición de cada fila por `sourceItemId`.
    rows: Option<HashMap<String, usize>>,
    message_lengths: Lengths,
    item_lengths: Lengths,
    plan_lengths: Lengths,
}

struct Latest<'a>(&'a Projection);

impl Bodies for Latest<'_> {
    fn message(&self, wanted: &str) -> Option<&Record> {
        self.0.messages.iter().rev().find(|r| id(r) == wanted)
    }
    fn checkpoint(&self, wanted: &str) -> Option<&Record> {
        self.0.checkpoints.iter().rev().find(|r| id(r) == wanted)
    }
    fn subagent(&self, wanted: &str) -> Option<&Record> {
        self.0.subagents.iter().rev().find(|r| id(r) == wanted)
    }
}

/// Las filas propias comparten puntero con `turn_items`. Al leerlas de JSON vienen duplicadas.
fn share_items(projection: &mut Projection) {
    let items: HashMap<&str, &Record> = projection.turn_items.iter().map(|r| (id(r), r)).collect();
    for row in &mut projection.visible_turn_items {
        if let Some(item) = items.get(row.source_item_id.as_str())
            && !Arc::ptr_eq(item, &row.item)
            && **item == row.item
        {
            row.item = (*item).clone();
        }
    }
}

fn renumber(rows: &mut [VisibleItem]) {
    for (at, row) in rows.iter_mut().enumerate() {
        row.position = at as u64;
    }
}

fn is_local(row: &VisibleItem) -> bool {
    row.visibility == "local"
}

fn is_unfinished(run: &Value) -> bool {
    matches!(
        str_of(run, "status"),
        "preparing" | "queued" | "starting" | "running" | "waiting"
    )
}

/// El resumen de un razonamiento es el texto final con los espacios juntados y cortado con `…`. Si no
/// coincide con lo recibido en vivo, el proveedor corrigió el texto y lo viejo no sirve.
fn preview_matches(preview: &str, text: &str) -> bool {
    collapse(text).starts_with(&collapse(preview.strip_suffix('…').unwrap_or(preview)))
}

/// Campo donde un ítem guarda su texto.
fn body_field(item: &Value) -> &'static str {
    if str_of(item, "type") == "proposed_plan" {
        "markdown"
    } else {
        "text"
    }
}

/// Un `text-delta` ya leído.
struct Delta<'a> {
    offset: usize,
    chunk: &'a str,
    occurred_at: &'a str,
    done: bool,
}

/// Agrega al final de `field` sin copiar lo anterior, si nadie más tiene el registro.
fn append(
    record: &mut Record,
    field: &str,
    delta: &Delta<'_>,
    updated_at: Option<&str>,
    settle: impl FnOnce(&mut Value),
) {
    let record = Arc::make_mut(record);
    if let Some(Value::String(text)) = record.get_mut(field) {
        text.push_str(delta.chunk);
    }
    if let Some(at) = updated_at {
        record["updatedAt"] = at.into();
    }
    if delta.done {
        settle(record);
    }
}

/// `attributePendingBackgroundTasks` en `apps/server/src/orchestration-v2/ProjectionStore.ts`.
///
/// Los agentes mandan la lista de tareas sin decir de qué turno son, y el servidor lo anota al guardar:
/// una tarea conserva el turno en que apareció. El evento viaja sin esa nota y el cliente oficial no
/// la agrega.
fn stamp_background_tasks(
    provider_thread: &mut Value,
    known: Option<&Value>,
    run_id: Option<&str>,
    occurred_at: &str,
) {
    let Some(Value::Array(tasks)) = provider_thread.get_mut("pendingBackgroundTasks") else {
        return;
    };
    for task in tasks {
        let known = known
            .and_then(|k| k["pendingBackgroundTasks"].as_array())
            .and_then(|all| all.iter().find(|t| t["taskId"] == task["taskId"]));
        if task.get("runId").is_none() {
            let run = match known {
                Some(known) => text(known, "runId"),
                None => run_id,
            };
            if let Some(run) = run {
                task["runId"] = run.into();
            }
        }
        if flag(task, "needsUserAction") && task.get("needsUserActionAt").is_none() {
            let since = known
                .filter(|known| flag(known, "needsUserAction"))
                .and_then(|known| text(known, "needsUserActionAt"));
            task["needsUserActionAt"] = since.unwrap_or(occurred_at).into();
        }
    }
}

fn track(lengths: &mut Lengths, id: &str, delta: &Delta<'_>) {
    if delta.done {
        lengths.remove(id);
    } else {
        let next = delta.offset + utf16_len(delta.chunk);
        match lengths.get_mut(id) {
            Some(length) => *length = next,
            None => drop(lengths.insert(id.to_string(), next)),
        }
    }
}

impl Reducer {
    pub fn new(mut projection: Projection) -> Self {
        share_items(&mut projection);
        Reducer {
            projection,
            nodes: Index::default(),
            subagents: Index::default(),
            messages: Index::default(),
            turn_items: Index::default(),
            rows: None,
            message_lengths: HashMap::new(),
            item_lengths: HashMap::new(),
            plan_lengths: HashMap::new(),
        }
    }

    pub fn projection(&self) -> &Projection {
        &self.projection
    }

    pub fn into_projection(self) -> Projection {
        self.projection
    }

    /// Reemplaza la proyección entera (por ejemplo, al sumar historia vieja) y olvida los índices.
    pub fn edit(&mut self, change: impl FnOnce(&mut Projection)) {
        change(&mut self.projection);
        self.nodes = Index::default();
        self.subagents = Index::default();
        self.messages = Index::default();
        self.turn_items = Index::default();
        self.rows = None;
        self.message_lengths.clear();
        self.item_lengths.clear();
        self.plan_lengths.clear();
    }

    fn row(&mut self, item_id: &str) -> Option<usize> {
        if self.rows.is_none() {
            let recent = self.projection.visible_turn_items.iter().enumerate().rev();
            for (at, row) in recent.take(16) {
                if row.source_item_id == item_id {
                    return Some(at);
                }
            }
        }
        let rows = &self.projection.visible_turn_items;
        self.rows
            .get_or_insert_with(|| {
                rows.iter()
                    .enumerate()
                    .map(|(at, row)| (row.source_item_id.clone(), at))
                    .collect()
            })
            .get(item_id)
            .copied()
    }

    /// `applyOrchestrationV2ProjectionEvent`.
    pub fn apply_event(
        &mut self,
        mut event: Value,
        partial: Option<Partial>,
    ) -> Result<Applied, ReduceError> {
        if str_of(&event, "threadId") != id(&self.projection.thread) {
            return Ok(Applied::Ignored);
        }
        let kind = str_of(&event, "type").to_string();
        let occurred_at = str_of(&event, "occurredAt").to_string();
        let cleanup = flag(&event, "cleanup");
        let run_id = text(&event, "runId").map(str::to_string);
        let mut payload = event
            .get_mut("payload")
            .map(Value::take)
            .unwrap_or(Value::Null);
        let malformed = |what: &str| ReduceError::Malformed(format!("{kind}: {what}"));
        if !matches!(
            kind.as_str(),
            "thread.pull-request-link-updated" | "thread.visit-recorded"
        ) {
            defaults::fill(&kind, &mut payload);
        }
        // `None` deja `updatedAt` como estaba.
        let mut activity = (!cleanup).then_some(occurred_at);
        let p = &mut self.projection;
        if kind == "provider-thread.updated" {
            let known = p.provider_threads.iter().find(|r| id(r) == id(&payload));
            stamp_background_tasks(
                &mut payload,
                known.map(AsRef::as_ref),
                run_id.as_deref(),
                str_of(&event, "occurredAt"),
            );
        }
        match kind.as_str() {
            "thread.pull-request-link-updated" => {
                update_pull_request_link(Arc::make_mut(&mut p.thread), payload);
                activity = None;
            }
            "thread.deleted" => return Ok(Applied::Deleted),
            "thread.created"
            | "thread.archived"
            | "thread.unarchived"
            | "thread.settled"
            | "thread.unsettled"
            | "thread.snoozed"
            | "thread.unsnoozed"
            | "thread.auto-settle-set"
            | "thread.pinned"
            | "thread.unpinned"
            | "thread.pin-reordered"
            | "thread.metadata-updated"
            | "thread.runtime-mode-updated"
            | "thread.interaction-mode-updated"
            | "thread.model-selection-updated"
            | "thread.provider-switched"
            | "thread.guest-share-updated"
            | "thread.active-reordered"
            | "thread.pull-request-synced"
            | "thread.issue-synced"
            | "thread.visited"
            | "thread.tags-updated"
            | "thread.tool-overrides-updated"
            | "thread.marked-unread" => {
                if id(&payload) != id(&p.thread) {
                    return Err(malformed("no trae el hilo"));
                }
                match kind.as_str() {
                    // Reordenar o refrescar PRs conserva la hora de actividad del hilo.
                    "thread.active-reordered"
                    | "thread.pull-request-synced"
                    | "thread.issue-synced" => {
                        activity = text(&payload, "updatedAt").map(str::to_string);
                    }
                    // Mirar un hilo o etiquetarlo no es actividad.
                    "thread.visited"
                    | "thread.tags-updated"
                    | "thread.tool-overrides-updated"
                    | "thread.marked-unread" => activity = None,
                    _ => {}
                }
                p.thread = Arc::new(payload);
            }
            "thread.visit-recorded" => {
                let thread = Arc::make_mut(&mut p.thread);
                thread["lastVisitedAt"] = payload["lastVisitedAt"].take();
                if let Some(opens) = payload.get_mut("opens") {
                    thread["opens"] = opens.take();
                }
                activity = None;
            }
            "run.background-work-cancelled" | "run.output-submitted" => {
                let field = if kind == "run.output-submitted" {
                    "output"
                } else {
                    "restartCancelledBackgroundWork"
                };
                let run_id = str_of(&payload, "runId").to_string();
                let value = payload[field].take();
                for run in p.runs.iter_mut().filter(|run| id(run) == run_id) {
                    Arc::make_mut(run)[field] = value.clone();
                }
            }
            "provider-session.detached" => {
                let session = str_of(&payload, "providerSessionId");
                p.provider_sessions.retain(|s| id(s) != session);
                activity = None;
            }
            "checkpoint.rollback-requested" => {}
            "run.created"
            | "run.updated"
            | "run-attempt.created"
            | "run-attempt.updated"
            | "node.updated"
            | "subagent.updated"
            | "provider-session.attached"
            | "provider-session.updated"
            | "provider-thread.updated"
            | "provider-turn.updated"
            | "runtime-request.updated"
            | "message.updated"
            | "plan.updated"
            | "turn-item.updated"
            | "checkpoint-scope.created"
            | "checkpoint.captured"
            | "context-handoff.updated"
            | "context-transfer.created"
            | "context-transfer.updated" => {
                if text(&payload, "id").is_none() {
                    return Err(malformed("el registro no tiene id"));
                }
                if kind.starts_with("provider-session.") {
                    activity = None;
                }
                if self.apply_record(&kind, payload, partial) == Applied::Ignored {
                    if let Some(at) = &activity {
                        self.touch(at);
                    }
                    return Ok(Applied::Ignored);
                }
            }
            _ => return Ok(Applied::Ignored),
        }
        if let Some(at) = activity {
            if kind.starts_with("thread.") {
                self.projection.updated_at = at;
            } else {
                self.touch(&at);
            }
        }
        Ok(Applied::Changed)
    }

    /// La hora del último movimiento del hilo.
    ///
    /// El cliente oficial no la actualiza: su `thread.updatedAt` queda atrasado hasta el próximo evento
    /// `thread.*`. Acá se sigue al servidor (`threadTouch` en
    /// `apps/server/src/orchestration-v2/ProjectionStore.ts`), que la mueve con cualquier evento que
    /// no sea del propio hilo ni de una sesión.
    fn touch(&mut self, at: &str) {
        Arc::make_mut(&mut self.projection.thread)["updatedAt"] = at.into();
        self.projection.updated_at = at.to_string();
    }

    fn apply_record(
        &mut self,
        kind: &str,
        mut payload: Value,
        partial: Option<Partial>,
    ) -> Applied {
        // Las listas cortas no llevan índice: un hilo tiene pocos turnos, sesiones o checkpoints.
        fn upsert(records: &mut Vec<Record>, payload: Value) {
            match records.iter().position(|r| id(r) == id(&payload)) {
                Some(at) => records[at] = Arc::new(payload),
                None => records.push(Arc::new(payload)),
            }
        }
        let p = &mut self.projection;
        match kind {
            "run.created" | "run.updated" => {
                let known = p.runs.iter().find(|run| id(run) == id(&payload));
                // Las actualizaciones traen el turno como era al arrancar. Lo que devolvió se escribe
                // con un evento propio, y no traerlo no lo borra.
                if payload.get("output").is_none()
                    && let Some(output) = known.and_then(|run| run.get("output"))
                {
                    payload["output"] = output.clone();
                }
                let left_queue = known.is_some_and(|run| str_of(run, "status") == "queued")
                    && str_of(&payload, "status") != "queued";
                let run_id = id(&payload).to_string();
                upsert(&mut p.runs, payload);
                self.hide_rows();
                if left_queue {
                    self.restore_queued_inputs(Some(&run_id));
                }
            }
            "run-attempt.created" | "run-attempt.updated" => {
                upsert(&mut p.attempts, payload);
                self.hide_rows();
            }
            "node.updated" => self.nodes.upsert(&mut p.nodes, Arc::new(payload), false),
            "subagent.updated" => {
                let known = self.subagents.find(&p.subagents, id(&payload), false);
                let known = known.map(|at| p.subagents[at].clone());
                bodies::restore_subagent(&mut payload, known.as_deref());
                self.subagents
                    .upsert(&mut p.subagents, Arc::new(payload), false);
            }
            "provider-session.attached" | "provider-session.updated" => {
                upsert(&mut p.provider_sessions, payload);
            }
            "provider-thread.updated" => {
                if str_of(&payload, "appThreadId") == id(&p.thread)
                    && !timeline::is_queued_placeholder(&payload)
                {
                    Arc::make_mut(&mut p.thread)["activeProviderThreadId"] = payload["id"].clone();
                }
                upsert(&mut p.provider_threads, payload);
            }
            "provider-turn.updated" => {
                timeline::with_previous_usage(&p.provider_turns, &mut payload);
                upsert(&mut p.provider_turns, payload);
            }
            "runtime-request.updated" => upsert(&mut p.runtime_requests, payload),
            "message.updated" => {
                self.message_lengths.remove(id(&payload));
                self.messages
                    .upsert(&mut p.messages, Arc::new(payload), false);
            }
            "plan.updated" => {
                self.plan_lengths.remove(id(&payload));
                upsert(&mut p.plans, payload);
            }
            "turn-item.updated" => return self.apply_turn_item(payload, partial),
            "checkpoint-scope.created" => upsert(&mut p.checkpoint_scopes, payload),
            "checkpoint.captured" => upsert(&mut p.checkpoints, payload),
            "context-handoff.updated" => upsert(&mut p.context_handoffs, payload),
            _ => upsert(&mut p.context_transfers, payload),
        }
        Applied::Changed
    }

    fn apply_turn_item(&mut self, mut payload: Value, partial: Option<Partial>) -> Applied {
        bodies::restore_item(&mut payload, &Latest(&self.projection));
        let p = &mut self.projection;
        let at = self.turn_items.find(&p.turn_items, id(&payload), true);
        let mut was_request = false;
        if let Some(previous) = at.map(|at| &p.turn_items[at]) {
            was_request = str_of(previous, "type") == "run_interrupt_request";
            if let Some(work) = previous.get("deferredWork") {
                payload["deferredWork"] = work.clone();
            }
            // El texto que ya se vio en vivo no se cambia por su resumen.
            if str_of(&payload, "type") == "reasoning"
                && flag(&payload, "textOmitted")
                && str_of(previous, "type") == "reasoning"
                && !flag(previous, "textOmitted")
                && utf16_len(str_of(previous, "text")) > utf16_len(str_of(&payload, "text"))
                && preview_matches(str_of(&payload, "text"), str_of(previous, "text"))
            {
                payload["text"] = previous["text"].clone();
            }
        } else if let Some(partial) = partial
            && self.is_outside_window(&payload, partial)
        {
            return Applied::Ignored;
        }
        self.item_lengths.remove(id(&payload));
        let item = Arc::new(payload);
        let p = &mut self.projection;
        self.turn_items
            .upsert(&mut p.turn_items, item.clone(), true);
        // Solo un pedido de interrupción cambia si se ven otras filas.
        if was_request || str_of(&item, "type") == "run_interrupt_request" {
            self.hide_rows();
        }
        self.place(&item, partial);
        Applied::Changed
    }

    /// Muestra u oculta la fila de un ítem que ya está en `turn_items`.
    fn place(&mut self, item: &Record, partial: Option<Partial>) {
        let p = &self.projection;
        if timeline::is_visible(item, &p.runs, &p.attempts, &p.turn_items) {
            self.upsert_row(item, partial);
        } else if let Some(at) = self.row(id(item)) {
            let rows = &mut self.projection.visible_turn_items;
            rows.remove(at);
            renumber(rows);
            self.rows = None;
        }
    }

    /// `activeVisibleTurnItems`: saca las filas propias que dejaron de verse.
    fn hide_rows(&mut self) {
        let p = &mut self.projection;
        let Some(visibility) = Visibility::new(&p.runs, &p.attempts, &p.turn_items) else {
            return;
        };
        let before = p.visible_turn_items.len();
        p.visible_turn_items
            .retain(|row| !is_local(row) || visibility.shows(&row.item));
        if p.visible_turn_items.len() != before {
            renumber(&mut p.visible_turn_items);
            self.rows = None;
        }
    }

    /// `restoreQueuedUserItems`: el mensaje de un turno encolado aparece cuando sale de la cola, y su
    /// actualización puede llegar antes o después de la del turno.
    fn restore_queued_inputs(&mut self, run_id: Option<&str>) {
        let queued: Vec<Record> = self
            .projection
            .turn_items
            .iter()
            .filter(|item| {
                str_of(item, "type") == "user_message"
                    && str_of(item, "inputIntent") == "queued_turn"
                    && run_id.is_none_or(|run| text(item, "runId") == Some(run))
            })
            .cloned()
            .collect();
        for item in queued {
            let p = &self.projection;
            if timeline::is_visible(&item, &p.runs, &p.attempts, &p.turn_items) {
                self.upsert_row(&item, None);
            }
        }
    }

    /// `restoreCachedProjectionVisibility`: una copia guardada puede venir de otra versión de las reglas.
    pub fn restore_visibility(&mut self) {
        self.hide_rows();
        self.restore_queued_inputs(None);
    }

    /// `shouldDropMissingPartialTurnItem`.
    fn is_outside_window(&mut self, item: &Value, partial: Partial) -> bool {
        let run_id = text(item, "runId");
        // Los ítems de un turno sin terminar son nuevos, aunque su orden quede debajo de la marca.
        if let Some(run_id) = run_id
            && self
                .projection
                .runs
                .iter()
                .any(|run| id(run) == run_id && is_unfinished(run))
        {
            return false;
        }
        if self.row(id(item)).is_some() {
            return false;
        }
        let rows = &self.projection.visible_turn_items;
        let place = ordinal(item);
        if let Some(run_id) = run_id
            && rows.iter().any(|row| {
                is_local(row)
                    && text(&row.item, "runId") == Some(run_id)
                    && ordinal(&row.item) <= place
            })
        {
            return false;
        }
        partial
            .latest_local_turn_ordinal
            .is_some_and(|latest| place <= latest)
            || rows
                .iter()
                .filter(|row| is_local(row))
                .map(|row| ordinal(&row.item))
                .min()
                .is_some_and(|oldest| place < oldest)
    }

    /// `upsertVisibleTurnItem`.
    fn upsert_row(&mut self, item: &Record, partial: Option<Partial>) {
        let place = ordinal(item);
        let thread_id = str_of(item, "threadId");
        let at = self.row(id(item));
        if let Some(at) = at {
            let row = &mut self.projection.visible_turn_items[at];
            if is_local(row)
                && row.source_thread_id == thread_id
                && (Arc::ptr_eq(&row.item, item) || ordinal(&row.item) == place)
            {
                row.item = item.clone();
                return;
            }
        } else if let Some(partial) = partial
            && self.is_outside_window(item, partial)
        {
            return;
        }
        let rows = &mut self.projection.visible_turn_items;
        // Va antes de la primera fila propia posterior, como si la suya se hubiera sacado primero.
        let insertion = rows.iter().enumerate().position(|(candidate, row)| {
            Some(candidate) != at
                && is_local(row)
                && (ordinal(&row.item) > place
                    || (ordinal(&row.item) == place
                        && locale_compare(id(&row.item), id(item)).is_gt()))
        });
        let mut row = VisibleItem {
            position: rows.len() as u64,
            visibility: "local".to_string(),
            source_thread_id: thread_id.to_string(),
            source_item_id: id(item).to_string(),
            item: item.clone(),
        };
        let mut insertion = insertion.unwrap_or(rows.len());
        if let Some(at) = at {
            rows.remove(at);
            insertion -= usize::from(at < insertion);
        }
        let first_moved = at.map_or(insertion, |at| at.min(insertion));
        if at.is_none() && insertion == rows.len() {
            row.position = insertion as u64;
            if let Some(index) = &mut self.rows {
                index.insert(row.source_item_id.clone(), insertion);
            }
            rows.push(row);
            return;
        }
        rows.insert(insertion, row);
        renumber(rows);
        if let Some(index) = &mut self.rows {
            for (at, row) in rows.iter().enumerate().skip(first_moved) {
                match index.get_mut(&row.source_item_id) {
                    Some(position) => *position = at,
                    None => drop(index.insert(row.source_item_id.clone(), at)),
                }
            }
        }
    }

    /// `applyOrchestrationV2ThreadTextDelta`. Con error, la proyección no cambió.
    pub fn apply_text_delta(
        &mut self,
        delta: &Value,
        partial: Option<Partial>,
    ) -> Result<(), ReduceError> {
        let malformed = |what: &str| ReduceError::Malformed(format!("text-delta: {what}"));
        let target_id = text(delta, "id").ok_or_else(|| malformed("sin id"))?;
        let occurred_at = text(delta, "occurredAt").ok_or_else(|| malformed("sin hora"))?;
        let text_delta = Delta {
            offset: delta["offset"]
                .as_u64()
                .ok_or_else(|| malformed("sin posición"))? as usize,
            chunk: text(delta, "chunk").ok_or_else(|| malformed("sin texto"))?,
            occurred_at,
            done: flag(delta, "done"),
        };
        let updated_at = text(delta, "updatedAt").unwrap_or(occurred_at);
        let mirror = text(delta, "mirrorItemId");
        match str_of(delta, "target") {
            "message" => {
                let messages = &self.projection.messages;
                let at = messages
                    .iter()
                    .rposition(|m| id(m) == target_id)
                    .ok_or(ReduceError::Mismatch("el mensaje no está"))?;
                let message = &messages[at];
                let have = length(&self.message_lengths, target_id, str_of(message, "text"));
                if !flag(message, "streaming") || have != text_delta.offset {
                    return Err(ReduceError::Mismatch("el mensaje no sigue ahí"));
                }
                let mirror = mirror
                    .map(|item| {
                        self.streaming_item(
                            item,
                            Some(("assistant_message", target_id)),
                            text_delta.offset,
                        )
                        .map(|at| (item, at))
                    })
                    .transpose()?;
                append(
                    &mut self.projection.messages[at],
                    "text",
                    &text_delta,
                    Some(updated_at),
                    |message| message["streaming"] = false.into(),
                );
                track(&mut self.message_lengths, target_id, &text_delta);
                if let Some((item, at)) = mirror {
                    let at_time = text(delta, "mirrorUpdatedAt").unwrap_or(updated_at);
                    self.append_item(item, at, &text_delta, at_time, partial);
                }
            }
            "turn-item" => {
                let at = self.streaming_item(target_id, None, text_delta.offset)?;
                self.append_item(target_id, at, &text_delta, updated_at, partial);
            }
            "plan" => {
                let plans = &self.projection.plans;
                let at = plans
                    .iter()
                    .rposition(|p| id(p) == target_id)
                    .ok_or(ReduceError::Mismatch("el plan no está"))?;
                let plan = &plans[at];
                let have = length(&self.plan_lengths, target_id, str_of(plan, "markdown"));
                if str_of(plan, "kind") != "proposed_plan"
                    || !matches!(str_of(plan, "status"), "draft" | "active")
                    || have != text_delta.offset
                {
                    return Err(ReduceError::Mismatch("el plan no sigue ahí"));
                }
                // Un plan no termina con un delta: lo cierra su propio evento.
                let text_delta = Delta {
                    done: false,
                    ..text_delta
                };
                let mirror = mirror
                    .map(|item| {
                        self.streaming_item(
                            item,
                            Some(("proposed_plan", target_id)),
                            text_delta.offset,
                        )
                        .map(|at| (item, at))
                    })
                    .transpose()?;
                append(
                    &mut self.projection.plans[at],
                    "markdown",
                    &text_delta,
                    None,
                    |_| {},
                );
                track(&mut self.plan_lengths, target_id, &text_delta);
                if let Some((item, at)) = mirror {
                    let at_time = text(delta, "mirrorUpdatedAt").unwrap_or(occurred_at);
                    self.append_item(item, at, &text_delta, at_time, partial);
                }
            }
            other => return Err(malformed(&format!("destino {other}"))),
        }
        self.touch(occurred_at);
        Ok(())
    }

    /// Comprueba que un ítem pueda recibir texto en `offset` y devuelve su posición.
    fn streaming_item(
        &mut self,
        item_id: &str,
        expected: Option<(&str, &str)>,
        offset: usize,
    ) -> Result<usize, ReduceError> {
        let items = &self.projection.turn_items;
        let at = self
            .turn_items
            .find(items, item_id, true)
            .ok_or(ReduceError::Mismatch("el ítem no está"))?;
        let item = &items[at];
        let kind = str_of(item, "type");
        let owner = match kind {
            "assistant_message" => str_of(item, "messageId"),
            "proposed_plan" => str_of(item, "planId"),
            "reasoning" => "",
            _ => return Err(ReduceError::Mismatch("el ítem no lleva texto en vivo")),
        };
        if expected.is_some_and(|expected| expected != (kind, owner)) {
            return Err(ReduceError::Mismatch("el ítem es de otro registro"));
        }
        let have = length(&self.item_lengths, item_id, str_of(item, body_field(item)));
        if !flag(item, "streaming") || str_of(item, "status") != "running" || have != offset {
            return Err(ReduceError::Mismatch("el ítem no sigue ahí"));
        }
        Ok(at)
    }

    /// `applyTurnItemTextDelta`, con las comprobaciones ya hechas.
    fn append_item(
        &mut self,
        item_id: &str,
        at: usize,
        delta: &Delta<'_>,
        updated_at: &str,
        partial: Option<Partial>,
    ) {
        let row = self.row(item_id).filter(|&row| {
            let row = &self.projection.visible_turn_items[row];
            let item = &self.projection.turn_items[at];
            is_local(row)
                && row.source_thread_id == str_of(item, "threadId")
                && ordinal(&row.item) == ordinal(item)
        });
        let p = &mut self.projection;
        if let Some(row) = row {
            // La fila comparte el registro. Soltarlo antes de escribir evita copiar todo el texto.
            p.visible_turn_items[row].item = p.thread.clone();
        }
        let item = &mut p.turn_items[at];
        let field = body_field(item);
        append(item, field, delta, Some(updated_at), |item| {
            item["status"] = "completed".into();
            item["streaming"] = false.into();
            item["completedAt"] = updated_at.into();
        });
        track(&mut self.item_lengths, item_id, delta);
        let item = p.turn_items[at].clone();
        p.updated_at = delta.occurred_at.to_string();
        Arc::make_mut(&mut p.thread)["updatedAt"] = delta.occurred_at.into();
        match row {
            Some(row) => p.visible_turn_items[row].item = item,
            None => self.place(&item, partial),
        }
    }
}

/// `applyThreadPullRequestLinkUpdate` (`source-control-core/src/shared/threadPullRequests.ts`).
///
/// Versión reducida: iguala por servidor, repositorio y número, sin los alias de cada plataforma.
/// Una diferencia dura hasta el siguiente evento que traiga el hilo entero.
fn update_pull_request_link(thread: &mut Value, updated: Value) {
    let key = |link: &Value| {
        (
            str_of(link, "host").trim().to_lowercase(),
            str_of(link, "repository").trim().to_lowercase(),
            link["number"].as_u64(),
        )
    };
    let wanted = key(&updated);
    let mut updated = Some(updated);
    let links = thread["pullRequests"].take();
    let links = match links {
        Value::Array(links) => links,
        _ => Vec::new(),
    };
    thread["pullRequests"] = links
        .into_iter()
        .filter_map(|link| {
            if key(&link) == wanted {
                updated.take()
            } else {
                Some(link)
            }
        })
        .collect();
}
