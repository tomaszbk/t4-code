//! Las acciones de la lista de hilos. Solo [`Server::delete`] borra.
//!
//! Comandos de T3 Code (MIT): `packages/client-runtime/src/operations/commands.ts`. Lo que cambia cada
//! uno en el hilo está en `apps/server/src/orchestration-v2/Orchestrator.ts`.

use serde_json::Value;
use t3_state::record::{is_nil, millis, str_of};
use t3_state::shell::time::iso;

use crate::failure::Failure;
use crate::selection::Selection;
use crate::server::{Receipt, Server, typed};

impl Server {
    /// Un comando que se comprueba mirando los campos del hilo.
    fn on_row(
        &self,
        thread: &str,
        payload: Value,
        seen: impl Fn(&Value) -> bool + Send + Sync + 'static,
    ) -> Result<Receipt, Failure> {
        self.on_thread(thread, payload, move |p| seen(&p["thread"]))
    }

    /// Lo esconde hasta `until` (milisegundos; ver [`crate::snooze`]). Vuelve antes si pregunta algo o
    /// falla.
    pub fn snooze(&self, thread: &str, until: i64) -> Result<Receipt, Failure> {
        let mut payload = typed("thread.snooze");
        payload["snoozedUntil"] = iso(until).into();
        self.on_row(thread, payload, move |t| millis(t, "snoozedUntil") == until)
    }

    /// Lo despierta ya.
    pub fn wake(&self, thread: &str) -> Result<Receipt, Failure> {
        self.by_user(thread, "thread.unsnooze", |t| is_nil(t, "snoozedUntil"))
    }

    /// Lo da por resuelto. También lo despierta y le quita el fijado.
    pub fn settle(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_row(thread, typed("thread.settle"), |t| {
            str_of(t, "settledOverride") == "settled"
        })
    }

    /// Lo vuelve a la lista de activos.
    pub fn unsettle(&self, thread: &str) -> Result<Receipt, Failure> {
        self.by_user(thread, "thread.unsettle", |t| {
            str_of(t, "settledOverride") == "active"
        })
    }

    /// Deshace [`Server::settle`]: vuelve al lugar que tenía, no arriba de todo.
    pub fn undo_settle(&self, thread: &str, unsettled_at: Option<i64>) -> Result<Receipt, Failure> {
        let mut payload = typed("thread.unsettle");
        payload["reason"] = "user".into();
        payload["restoreUnsettledAt"] = unsettled_at.map(iso).into();
        self.on_row(thread, payload, |t| {
            str_of(t, "settledOverride") != "settled"
        })
    }

    fn by_user(
        &self,
        thread: &str,
        kind: &str,
        seen: impl Fn(&Value) -> bool + Send + Sync + 'static,
    ) -> Result<Receipt, Failure> {
        let mut payload = typed(kind);
        payload["reason"] = "user".into();
        self.on_row(thread, payload, seen)
    }

    /// Lo fija arriba. También lo despierta y lo saca de los resueltos.
    pub fn pin(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_row(thread, typed("thread.pin"), |t| !is_nil(t, "pinnedAt"))
    }

    pub fn unpin(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_row(thread, typed("thread.unpin"), |t| is_nil(t, "pinnedAt"))
    }

    /// El usuario lo vio. `at` en milisegundos: el mayor entre la hora local y la del último turno
    /// terminado, por si el reloj de la otra PC va adelantado. `opened` si además lo abrió.
    pub fn visit(&self, thread: &str, at: i64, opened: bool) -> Result<Receipt, Failure> {
        let mut payload = typed("thread.visit");
        payload["visitedAt"] = iso(at).into();
        if opened {
            payload["opened"] = true.into();
        }
        self.on_row(thread, payload, move |t| millis(t, "lastVisitedAt") >= at)
    }

    /// Solo si terminó algún turno.
    pub fn mark_unread(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_thread(thread, typed("thread.mark-unread"), |p| {
            let ended = p["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|run| millis(run, "completedAt"))
                .max();
            millis(&p["thread"], "lastVisitedAt") < ended.unwrap_or(0)
        })
    }

    /// El modelo de los próximos mensajes. Puede ser de otro proveedor.
    pub fn set_model(&self, thread: &str, selection: &Selection) -> Result<Receipt, Failure> {
        let mut payload = typed("thread.model-selection.set");
        payload["modelSelection"] = selection.json();
        let wanted = selection.clone();
        self.on_row(thread, payload, move |t| {
            Selection::read(&t["modelSelection"]).is_some_and(|now| now.same(&wanted))
        })
    }

    pub fn rename(&self, thread: &str, title: &str) -> Result<Receipt, Failure> {
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err(Failure::not_allowed("The title cannot be empty."));
        }
        let mut payload = typed("thread.metadata.update");
        payload["title"] = title.as_str().into();
        self.on_row(thread, payload, move |t| str_of(t, "title") == title)
    }

    /// Le pide al servidor que escriba otro título. Llega después, solo.
    pub fn retitle(&self, thread: &str) -> Result<Receipt, Failure> {
        let mut payload = typed("thread.metadata.update");
        payload["regenerateTitle"] = true.into();
        self.on_row(thread, payload, |t| !is_nil(t, "titleRegeneration"))
    }

    /// Lo saca de la lista sin borrarlo. Antes, mirar [`Turn::can_archive`](crate::Turn::can_archive).
    pub fn archive(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_row(thread, typed("thread.archive"), |t| {
            !is_nil(t, "archivedAt")
        })
    }

    pub fn unarchive(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_row(thread, typed("thread.unarchive"), |t| {
            is_nil(t, "archivedAt")
        })
    }

    /// Lo borra con toda su conversación, sus chats al costado y sus subagentes. No se puede deshacer.
    pub fn delete(&self, thread: &str) -> Result<Receipt, Failure> {
        self.on_row(thread, typed("thread.delete"), |t| !is_nil(t, "deletedAt"))
    }
}
