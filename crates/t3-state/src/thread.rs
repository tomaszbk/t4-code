//! Un hilo abierto: estado inicial, eventos, puesta al día y resincronización. Sin red ni hilos: quien
//! lo usa hace los pedidos que indica [`Thread::begin`] y le entrega lo que llega.
//!
//! ```text
//!              begin()=Snapshot           snapshot()
//!   ┌─ Offline ───────────────► Loading ─────────────┐
//!   │    ▲                         │ snapshot_failed()│
//!   │    │ lost() · refused()      ▼                  │
//!   │    ├───────────────────── Offline               │
//!   │    │                                            │
//!   │    │   resync (un delta no encaja)              │
//!   │    ├────────────◄───────────┐                   │
//!   │  begin()=Subscribe           │                   │
//!   └────┴────► CatchingUp ───► Live                  │
//!                  ▲  "synchronized"                  │
//!                  └──────────────────────────────────┘
//!   Live · CatchingUp ──"thread.deleted"──► Deleted
//! ```
//!
//! Reglas de T3 Code: `packages/client-runtime/src/state/{environmentThreads,threadStream}.ts`. Quedan
//! afuera el trabajo plegado (`deferredWork`), los huecos de historia, los ids compactos, los cuerpos
//! resumidos (`acceptCompactItemBodies`), volver a buscar un hilo borrado y el guardado a disco: acá
//! solo se arma lo que hay que guardar.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_wire::Error;

use crate::backoff::resubscribe_delay;
use crate::bodies;
use crate::history::{self, History, Page};
use crate::projection::Projection;
use crate::record::{ordinal, str_of};
use crate::reducer::{Applied, Partial, ReduceError, Reducer};
use crate::timeline;

/// Después de tantos deltas que no encajan, se piden eventos completos.
const MAX_DELTA_RESYNCS: u32 = 2;

pub const SUBSCRIBE: &str = "orchestration.subscribeThread";

/// Qué se le pide al servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Abrir con los últimos turnos y traer lo anterior a pedido. Apagado trae el hilo entero.
    pub window: bool,
    /// No repetir en los ítems el texto que ya viaja en su registro. Se restaura exacto.
    pub dedupe: bool,
    /// Recibir el texto en vivo por fragmentos, no entero en cada actualización.
    pub text_deltas: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            window: true,
            dedupe: true,
            text_deltas: true,
        }
    }
}

/// Un estado completo del hilo en una secuencia. Es la forma de
/// `OrchestrationV2ThreadDetailSnapshot`, y también la de la copia guardada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub snapshot_sequence: u64,
    pub projection: Projection,
    #[serde(flatten)]
    pub history: History,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    turn_items_omit_local_visible: bool,
}

impl Snapshot {
    /// Deshace los recortes pedidos (`boundedSnapshotProjection`).
    fn restore(mut self) -> Self {
        if std::mem::take(&mut self.turn_items_omit_local_visible) {
            bodies::restore_omitted_items(&mut self.projection);
        }
        bodies::restore_snapshot(&mut self.projection);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Sin suscripción. Puede haber datos guardados para mostrar.
    Offline,
    /// Pidiendo el estado inicial por HTTP.
    Loading,
    /// Suscripto, juntando lo que falta hasta la marca `synchronized`.
    CatchingUp,
    Live,
    /// El servidor no tiene el hilo. Puede no haberse creado todavía.
    Missing,
    Deleted,
}

/// El próximo pedido.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// GET a esta ruta, y entregar el cuerpo a [`Thread::snapshot`]. Va por HTTP porque ahí la
    /// respuesta viaja comprimida.
    Snapshot(String),
    /// Suscribirse a [`SUBSCRIBE`] con estos datos, y entregar cada ítem a [`Thread::receive`].
    Subscribe(Value),
}

/// Qué hacer después de entregar algo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Seguir leyendo. `changed` dice si hay algo nuevo para dibujar.
    Continue { changed: bool },
    /// Soltar la suscripción, esperar y volver a llamar a [`Thread::begin`].
    Restart(Duration),
    /// El hilo se borró.
    Deleted,
}

/// Cuántas veces pasó cada cosa. Para diagnóstico.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counters {
    pub snapshots: u32,
    pub subscriptions: u32,
    pub events: u32,
    pub text_deltas: u32,
    /// Tipos de evento que esta versión no conoce, o de otro hilo.
    pub ignored: u32,
    /// Ya aplicados: llegaron de nuevo después de reconectar.
    pub repeated: u32,
    pub resyncs: u32,
}

#[derive(Debug, Clone)]
pub struct Thread {
    id: String,
    options: Options,
    state: Option<Reducer>,
    sequence: u64,
    history: History,
    phase: Phase,
    /// Lo recibido antes de `synchronized`. Se aplica junto, para dibujar una sola vez.
    held: Vec<Value>,
    /// La secuencia local no sirve para retomar: empezar de un estado inicial.
    needs_snapshot: bool,
    /// El HTTP falló: pedir el estado inicial por el socket.
    snapshot_by_socket: bool,
    /// La suscripción actual retoma desde una secuencia.
    resuming: bool,
    delta_resyncs: u32,
    retries: u32,
    error: Option<String>,
    counters: Counters,
}

impl Thread {
    pub fn new(id: impl Into<String>, options: Options) -> Self {
        Thread {
            id: id.into(),
            options,
            state: None,
            sequence: 0,
            history: History::default(),
            phase: Phase::Offline,
            held: Vec::new(),
            needs_snapshot: true,
            snapshot_by_socket: false,
            resuming: false,
            delta_resyncs: 0,
            retries: 0,
            error: None,
            counters: Counters::default(),
        }
    }

    /// Arranca mostrando una copia guardada y se pone al día desde su secuencia.
    pub fn from_saved(id: impl Into<String>, options: Options, saved: Snapshot) -> Self {
        let mut thread = Thread::new(id, options);
        let p = &saved.projection;
        // Una copia sin la tarjeta de una pregunta pendiente no se arregla con eventos.
        if str_of(&p.thread, "id") != thread.id
            || timeline::misses_question_card(&p.runtime_requests, &p.turn_items)
        {
            return thread;
        }
        // Un subagente puede terminar en el servidor sin un evento que lo cuente.
        thread.needs_snapshot = p
            .subagents
            .iter()
            .any(|agent| timeline::is_work_active(str_of(agent, "status")));
        thread.sequence = saved.snapshot_sequence;
        thread.history = saved.history;
        let mut reducer = Reducer::new(saved.projection);
        reducer.restore_visibility();
        thread.state = Some(reducer);
        thread
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn projection(&self) -> Option<&Projection> {
        self.state.as_ref().map(Reducer::projection)
    }

    /// Última secuencia aplicada.
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// Por qué no está al día, si el servidor contestó con un error.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    /// Lo que hay que guardar para arrancar rápido la próxima vez. Sirve también en medio de un turno:
    /// la secuencia y la proyección siempre se corresponden.
    pub fn save(&self) -> Option<Snapshot> {
        Some(Snapshot {
            snapshot_sequence: self.sequence,
            projection: self.projection()?.clone(),
            history: self.history.clone(),
            turn_items_omit_local_visible: false,
        })
    }

    /// Empieza un intento nuevo. Llamarlo con una conexión lista.
    pub fn begin(&mut self) -> Request {
        self.held.clear();
        let cold = self.needs_snapshot || self.state.is_none();
        if cold && !self.snapshot_by_socket {
            self.phase = Phase::Loading;
            return Request::Snapshot(self.snapshot_path());
        }
        self.snapshot_by_socket = false;
        self.resuming = !cold;
        self.phase = Phase::CatchingUp;
        self.counters.subscriptions += 1;
        let mut input = json!({ "threadId": self.id, "requestCompletionMarker": true });
        if self.resuming {
            input["afterSequence"] = self.sequence.into();
        }
        let Options {
            window,
            dedupe,
            text_deltas,
        } = self.options;
        for (name, on) in [
            ("acceptBoundedSnapshot", window),
            ("acceptPrunedOffWindowMessages", window),
            ("acceptCompactTurnItems", window && dedupe),
            ("acceptDedupedBodies", dedupe),
            (
                "acceptTextDeltas",
                text_deltas && self.delta_resyncs < MAX_DELTA_RESYNCS,
            ),
        ] {
            if on {
                input[name] = true.into();
            }
        }
        Request::Subscribe(input)
    }

    fn snapshot_path(&self) -> String {
        let base = format!("/api/orchestration/threads/{}", self.id);
        match (self.options.window, self.options.dedupe) {
            (false, _) => base,
            (true, false) => format!("{base}/bounded?pruneOffWindowMessages=1"),
            (true, true) => {
                format!("{base}/bounded?pruneOffWindowMessages=1&compactTurnItems=1&dedupeBodies=1")
            }
        }
    }

    /// Llegó el estado inicial por HTTP.
    pub fn snapshot(&mut self, body: &str) -> Step {
        match t3_wire::json::parse::<Snapshot>(body) {
            Ok(snapshot) => {
                self.install(snapshot);
                self.phase = Phase::Offline;
                Step::Continue { changed: true }
            }
            Err(error) => self.snapshot_failed(&error),
        }
    }

    /// No se pudo traer el estado inicial por HTTP.
    pub fn snapshot_failed(&mut self, error: &Error) -> Step {
        if let Error::Http { status: 404, .. } = error {
            // También significa "todavía no se creó": se vuelve a preguntar.
            self.state = None;
            self.phase = Phase::Missing;
            return Step::Restart(self.retry_delay());
        }
        self.phase = Phase::Offline;
        self.snapshot_by_socket = true;
        Step::Restart(Duration::ZERO)
    }

    fn install(&mut self, snapshot: Snapshot) {
        let snapshot = snapshot.restore();
        self.sequence = snapshot.snapshot_sequence;
        self.history = snapshot.history;
        self.state = Some(Reducer::new(snapshot.projection));
        self.needs_snapshot = false;
        self.error = None;
        self.counters.snapshots += 1;
    }

    fn retry_delay(&mut self) -> Duration {
        let delay = resubscribe_delay(self.retries);
        self.retries += 1;
        delay
    }

    /// Se cortó la conexión. Lo retenido se descarta: la secuencia local lo vuelve a pedir.
    pub fn lost(&mut self) {
        self.held.clear();
        if !matches!(self.phase, Phase::Deleted | Phase::Missing) {
            self.phase = Phase::Offline;
        }
    }

    /// El servidor rechazó la suscripción.
    pub fn refused(&mut self, error: &Error) -> Duration {
        self.lost();
        self.error = Some(error.to_string());
        self.retry_delay()
    }

    /// El servidor terminó la suscripción sin error.
    pub fn ended(&mut self) -> Duration {
        self.lost();
        self.retry_delay()
    }

    /// Llegó algo que no es JSON válido.
    pub fn unreadable(&mut self, error: &Error) -> Step {
        self.recover(ReduceError::Malformed(error.to_string()))
    }

    /// Entrega lo que llegó, en orden.
    pub fn receive(&mut self, items: impl IntoIterator<Item = Value>) -> Step {
        let was_live = self.phase == Phase::Live;
        let mut synchronized = false;
        for item in items {
            synchronized |= item["kind"] == "synchronized";
            self.held.push(item);
        }
        if !was_live && !synchronized {
            return Step::Continue { changed: false };
        }
        let mut changed = false;
        for item in std::mem::take(&mut self.held) {
            match self.apply(item) {
                Ok(Applied::Changed) => changed = true,
                Ok(Applied::Ignored) => {}
                Ok(Applied::Deleted) => {
                    self.state = None;
                    self.phase = Phase::Deleted;
                    return Step::Deleted;
                }
                Err(error) => return self.recover(error),
            }
        }
        self.retries = 0;
        if self.phase != Phase::Live {
            self.phase = Phase::Live;
            self.error = None;
            changed = true;
        }
        Step::Continue { changed }
    }

    fn apply(&mut self, mut item: Value) -> Result<Applied, ReduceError> {
        let kind = str_of(&item, "kind").to_string();
        if kind == "synchronized" {
            return Ok(Applied::Ignored);
        }
        if kind == "snapshot" {
            let snapshot = serde_json::from_value(item)
                .map_err(|e| ReduceError::Malformed(format!("estado inicial: {e}")))?;
            self.install(snapshot);
            return Ok(Applied::Changed);
        }
        let sequence = item["sequence"]
            .as_u64()
            .ok_or_else(|| ReduceError::Malformed(format!("{kind}: sin secuencia")))?;
        if sequence <= self.sequence {
            self.counters.repeated += 1;
            return Ok(Applied::Ignored);
        }
        let state = self
            .state
            .as_mut()
            .ok_or(ReduceError::Mismatch("llegó un evento sin estado inicial"))?;
        let partial = self.history.is_partial().then_some(Partial {
            latest_local_turn_ordinal: self.history.latest_local_turn_ordinal,
        });
        let applied = match kind.as_str() {
            "text-delta" => {
                state.apply_text_delta(&item, partial)?;
                self.counters.text_deltas += 1;
                Applied::Changed
            }
            "event" => {
                let event = item["event"].take();
                let place = (partial.is_some() && event["type"] == "turn-item.updated")
                    .then(|| ordinal(&event["payload"]));
                let applied = state.apply_event(event, partial)?;
                // La marca sube aunque el ítem haya quedado fuera de la ventana, como en el original.
                let latest = &mut self.history.latest_local_turn_ordinal;
                *latest = (*latest).max(place);
                self.counters.events += 1;
                applied
            }
            _ => Applied::Ignored,
        };
        if applied == Applied::Ignored {
            self.counters.ignored += 1;
        }
        self.sequence = sequence;
        Ok(applied)
    }

    /// Algo no se pudo aplicar. Lo anterior queda aplicado y se pide un estado inicial.
    fn recover(&mut self, error: ReduceError) -> Step {
        self.held.clear();
        self.phase = Phase::Offline;
        self.needs_snapshot = true;
        self.counters.resyncs += 1;
        match error {
            ReduceError::Mismatch(_) => {
                self.delta_resyncs += 1;
                let extra = self.delta_resyncs.saturating_sub(MAX_DELTA_RESYNCS);
                Step::Restart(if extra == 0 {
                    Duration::ZERO
                } else {
                    resubscribe_delay(extra - 1)
                })
            }
            ReduceError::Malformed(what) => {
                // Repetir la misma secuencia fallaría igual. Con un estado inicial puede andar.
                if std::mem::take(&mut self.resuming) {
                    return Step::Restart(Duration::ZERO);
                }
                self.error = Some(what);
                Step::Restart(self.retry_delay())
            }
        }
    }

    /// Dónde pedir la página anterior a lo cargado, con el cursor que hay que devolver a
    /// [`Thread::prepend`]. `None` si ya está todo.
    pub fn older(&self) -> Option<(String, String)> {
        let cursor = self
            .history
            .cursor
            .clone()
            .filter(|_| self.history.has_more)?;
        let dedupe = if self.options.dedupe {
            "&dedupeBodies=1"
        } else {
            ""
        };
        let path = format!(
            "/api/orchestration/threads/{}/history?cursor={}{dedupe}",
            self.id,
            t3_wire::auth::percent_encode(&cursor)
        );
        Some((cursor, path))
    }

    /// Suma una página de historia adelante. `false` si mientras tanto un estado inicial cambió el
    /// cursor: la página ya no corresponde.
    pub fn prepend(&mut self, cursor: &str, body: &str) -> Result<bool, Error> {
        let mut raw: Value = t3_wire::json::parse(body)?;
        if let Some(page) = raw.as_object_mut() {
            bodies::restore_page(page);
        }
        let page: Page = serde_json::from_value(raw)?;
        let Some(state) = &mut self.state else {
            return Ok(false);
        };
        if self.history.cursor.as_deref() != Some(cursor) {
            return Ok(false);
        }
        state.edit(|projection| history::merge(projection, &page));
        self.history.has_more = page.has_more_history && page.next_cursor.is_some();
        self.history.cursor = page.next_cursor.filter(|_| self.history.has_more);
        Ok(true)
    }
}
