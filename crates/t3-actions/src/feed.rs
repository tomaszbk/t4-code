//! Algo del servidor que se mantiene al día solo: un estado completo y después avisos.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use t3_state::Link;
use t3_wire::Canceller;

/// De dónde sale y cómo se arma.
pub(crate) struct Source<T> {
    pub method: &'static str,
    pub input: Value,
    /// Aplica un aviso. `false` si no cambia nada.
    pub apply: fn(&mut Value, &Value) -> bool,
    pub read: fn(&Value) -> T,
}

struct State<T> {
    value: Option<Arc<T>>,
    current: Option<Canceller>,
    stopped: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Un estado del servidor, siempre al día. Al soltarlo deja de escuchar.
pub struct Feed<T>(Arc<Shared<T>>);

impl<T: PartialEq + Send + Sync + 'static> Feed<T> {
    pub(crate) fn open(
        link: Link,
        source: Source<T>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                value: None,
                current: None,
                stopped: false,
            }),
            changed: Condvar::new(),
            wake: Box::new(wake),
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("t3-feed".into())
            .spawn(move || follow(&link, &source, &worker))?;
        Ok(Feed(shared))
    }

    /// Lo último conocido, aunque ahora no haya conexión.
    pub fn get(&self) -> Option<Arc<T>> {
        self.0.lock().value.clone()
    }

    /// Espera el primero, o uno que cumpla algo.
    pub fn wait(&self, limit: Duration, ok: impl Fn(&T) -> bool) -> Option<Arc<T>> {
        let until = Instant::now() + limit;
        let mut state = self.0.lock();
        loop {
            if let Some(value) = state.value.as_ref().filter(|value| ok(value)) {
                return Some(value.clone());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            state = self
                .0
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl<T> Drop for Feed<T> {
    fn drop(&mut self) {
        let current = {
            let mut state = self.0.lock();
            state.stopped = true;
            state.current.take()
        };
        if let Some(current) = current {
            current.cancel();
        }
    }
}

fn follow<T: PartialEq>(link: &Link, source: &Source<T>, shared: &Shared<T>) {
    let mut raw = Value::Null;
    let mut retries = 0;
    loop {
        // Con límite, para enterarse de que ya nadie mira.
        let client = link.client_within(Duration::from_secs(5));
        let closed = matches!(link.state(), t3_state::LinkState::Closed);
        if shared.lock().stopped || closed {
            return;
        }
        let Some(client) = client else { continue };
        let subscription = client.subscribe(source.method, &source.input);
        {
            let mut state = shared.lock();
            if state.stopped {
                return;
            }
            state.current = Some(subscription.canceller());
        }
        while let Some(Ok(item)) = subscription.next() {
            let Ok(event) = t3_wire::json::parse::<Value>(item.get()) else {
                continue;
            };
            retries = 0;
            if !(source.apply)(&mut raw, &event) {
                continue;
            }
            let next = (source.read)(&raw);
            {
                let mut state = shared.lock();
                // Cada reconexión manda todo de nuevo, casi siempre igual.
                if state.value.as_deref() == Some(&next) {
                    continue;
                }
                state.value = Some(Arc::new(next));
            }
            shared.changed.notify_all();
            (shared.wake)();
        }
        if shared.lock().stopped {
            return;
        }
        // Si se cortó la conexión, `client_within` espera la próxima. Si el servidor cerró el flujo, no.
        if !client.is_closed() {
            std::thread::sleep(t3_state::backoff::resubscribe_delay(retries));
            retries += 1;
        }
    }
}
