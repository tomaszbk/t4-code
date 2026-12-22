//! Quién sigue en Working y cuándo volvió cada hilo a la lista.
//!
//! Un agente que coordina puede terminar un turno un instante antes de empezar el siguiente. Para que la
//! fila no salte de sección, sigue en Working dos segundos más, salvo que pida algo, haya fallado o la
//! persona la haya movido.
//!
//! Portado de `createInboxReturnTracker`, `packages/client-runtime/src/state/threadInbox.ts` de T3
//! Code (MIT). Allá un reloj avisa cuando vence la espera; acá lo hace [`Inbox::deadline`].

use std::collections::HashMap;
use std::sync::Arc;

use super::record::{Run, Shell};
use super::rules::View;
use super::sort::Origins;

const EXIT_GRACE_MS: i64 = 2_000;
/// Un turno que terminó hace tanto ya no tiene continuación.
const STALE_EXIT_MS: i64 = 60_000;

/// Lo que cambia cuando la persona mueve un hilo.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    dates: [Option<i64>; 6],
    settled: Option<bool>,
    order_key: Option<String>,
}

impl Place {
    fn of(shell: &Shell) -> Place {
        Place {
            dates: [
                shell.archived,
                shell.deleted,
                shell.pinned_at,
                shell.settled_at,
                shell.snoozed_at,
                shell.snoozed_until,
            ],
            settled: shell.settled_override,
            order_key: shell.order_key.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Grace {
    deadline: i64,
    completed: Option<i64>,
}

#[derive(Debug)]
struct Seen {
    working: bool,
    grace: Option<Grace>,
    /// Solo mientras trabaja: antes no importa.
    place: Option<Place>,
    ended: Option<i64>,
    ordered: Option<i64>,
    returned: Option<i64>,
    epoch: u64,
}

type Key = (Arc<str>, Arc<str>);

#[derive(Debug, Default)]
pub struct Inbox {
    seen: HashMap<Key, Seen>,
    epoch: u64,
    pub origins: Origins,
}

impl Inbox {
    /// Mira los hilos de la lista. Hay que llamarlo antes de repartirlos en secciones.
    pub fn observe<'a>(
        &mut self,
        views: impl Iterator<Item = (&'a Arc<str>, &'a View<'a>)>,
        now: i64,
    ) {
        self.epoch += 1;
        for (environment, view) in views {
            let key = (environment.clone(), view.shell.id.clone());
            let next = Self::look(self.seen.get(&key), view, now, self.epoch);
            self.seen.insert(key, next);
        }
        let epoch = self.epoch;
        self.seen.retain(|_, seen| seen.epoch == epoch);
    }

    fn look(previous: Option<&Seen>, view: &View<'_>, now: i64, epoch: u64) -> Seen {
        let shell = view.shell;
        let actual = view.is_working();
        let was_working = previous.is_some_and(|p| p.working);
        let place = (actual || was_working).then(|| Place::of(shell));
        let ended = shell.latest_run().and_then(|(_, at)| at);
        let mut returned = previous.and_then(|p| p.returned);
        let mut grace = None;
        if let Some(previous) = previous.filter(|_| was_working && !actual) {
            let completed = if ended != previous.ended {
                ended
            } else {
                previous.grace.and_then(|grace| grace.completed)
            };
            let stays = previous.place == place
                && !Self::is_actionable(view)
                && !Self::is_excluded(view, now);
            // Un final que ya se había visto mientras seguía trabajando no cuenta como viejo.
            let stale =
                previous.ended != ended && ended.is_some_and(|at| at <= now - STALE_EXIT_MS);
            if stays && !stale {
                let deadline = previous.grace.map_or(now + EXIT_GRACE_MS, |g| g.deadline);
                grace = (deadline > now).then_some(Grace {
                    deadline,
                    completed,
                });
            }
            if grace.is_none() {
                returned = Some(completed.unwrap_or(now));
            }
        }
        // Moverlo a mano después de que volvió reemplaza a la vuelta.
        if previous.is_some_and(|p| p.ordered != shell.order_at) {
            returned = None;
        }
        Seen {
            working: actual || grace.is_some(),
            grace,
            place,
            ended,
            ordered: shell.order_at,
            returned,
            epoch,
        }
    }

    fn is_actionable(view: &View<'_>) -> bool {
        let shell = view.shell;
        view.approvals()
            || view.user_input()
            || view.ask.is_some()
            || shell.guests > 0
            || (shell.plan_mode && shell.has_plan)
            || (shell.has_error && shell.runtime().is_some())
            || matches!(shell.latest_run(), Some((Run::Failed, _)))
    }

    fn is_excluded(view: &View<'_>, now: i64) -> bool {
        let shell = view.shell;
        shell.archived.is_some()
            || shell.deleted.is_some()
            || shell.pinned_at.is_some()
            || shell.is_settled()
            || view.is_snoozed(now)
    }

    fn get(&self, environment: &Arc<str>, thread: &Arc<str>) -> Option<&Seen> {
        self.seen.get(&(environment.clone(), thread.clone()))
    }

    pub fn is_working(&self, environment: &Arc<str>, view: &View<'_>) -> bool {
        self.get(environment, &view.shell.id)
            .map_or_else(|| view.is_working(), |seen| seen.working)
    }

    /// Cuándo volvió, si se lo vio volver.
    pub fn returned(&self, environment: &Arc<str>, thread: &Arc<str>) -> Option<i64> {
        self.get(environment, thread)?.returned
    }

    /// Cuándo vence la primera espera.
    pub fn deadline(&self) -> Option<i64> {
        let graces = self.seen.values().filter_map(|seen| seen.grace);
        graces.map(|grace| grace.deadline).min()
    }
}
