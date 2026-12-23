//! Una conexión a un servidor que se rehace sola. La comparten todos los hilos abiertos.
//!
//! ```text
//!   Connecting ──► Connected ──(se cortó)──► Waiting ──(pasó la espera, o retry())──► Connecting
//!       │  └──(red)──► Waiting
//!       └──(401, 403, otra versión)──► Blocked ──(retry())──► Connecting
//!   cualquiera ──close()──► Closed
//! ```
//!
//! Reglas de `packages/client-runtime/src/connection/supervisor.ts`. Quedan afuera los avisos del
//! sistema (red de vuelta, equipo despierto): quien los tenga llama a [`Link::check`].

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use t3_wire::{Client, Error, Session};

use crate::backoff::Backoff;

#[derive(Debug, Clone)]
pub enum LinkState {
    Connecting,
    Connected,
    Waiting {
        until: Instant,
        error: Error,
    },
    /// Reintentar no lo arregla: hay que volver a emparejar o actualizar.
    Blocked(Error),
    Closed,
}

struct Inner {
    state: LinkState,
    client: Option<Client>,
    session: Session,
    retry: bool,
    /// Sin conexión a propósito, hasta el próximo [`Link::check`].
    resting: bool,
    connections: u32,
    /// Por qué no se pudo la última vez. Se olvida al conectar, y al pedir que pruebe ya.
    failed: Option<Error>,
}

type Watcher = Box<dyn Fn() -> bool + Send>;

struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
    watchers: Mutex<Vec<Watcher>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, state: LinkState) -> bool {
        let mut inner = self.lock();
        if matches!(inner.state, LinkState::Closed) {
            return false;
        }
        inner.state = state;
        drop(inner);
        self.announce();
        true
    }

    /// Avisa que cambió el estado. Sin el candado de `inner`, para que puedan mirarlo.
    fn announce(&self) {
        self.changed.notify_all();
        let mut watchers = self.watchers.lock().unwrap_or_else(PoisonError::into_inner);
        watchers.retain(|watcher| watcher());
    }
}

#[derive(Clone)]
pub struct Link(Arc<Shared>);

fn is_blocking(error: &Error) -> bool {
    matches!(
        error,
        Error::ProtocolMismatch
            | Error::Http {
                status: 401 | 403,
                ..
            }
    )
}

fn random() -> f64 {
    f64::from(u32::from_le_bytes(t3_wire::random())) / f64::from(u32::MAX)
}

impl Link {
    /// Empieza a conectar en un hilo propio y vuelve enseguida.
    pub fn open(session: Session) -> std::io::Result<Link> {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                state: LinkState::Connecting,
                client: None,
                session,
                retry: false,
                resting: false,
                connections: 0,
                failed: None,
            }),
            changed: Condvar::new(),
            watchers: Mutex::default(),
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("t3-link".into())
            .spawn(move || supervise(&worker))?;
        Ok(Link(shared))
    }

    pub fn state(&self) -> LinkState {
        self.0.lock().state.clone()
    }

    /// Cuántas veces se conectó.
    pub fn connections(&self) -> u32 {
        self.0.lock().connections
    }

    /// Por qué no conecta. `None` mientras se está probando por primera vez.
    pub fn failure(&self) -> Option<Error> {
        self.0.lock().failed.clone()
    }

    /// Para pedidos HTTP. Se renueva con cada conexión, para no reusar sockets muertos.
    pub fn session(&self) -> Session {
        self.0.lock().session.clone()
    }

    /// Espera una conexión sana. `None` si el enlace se cerró.
    pub fn client(&self) -> Option<Client> {
        self.client_unless(|| false)
    }

    /// Como `client`, con un límite. `None` si venció, o si el enlace se cerró.
    pub fn client_within(&self, limit: Duration) -> Option<Client> {
        let until = Instant::now() + limit;
        let mut inner = self.0.lock();
        loop {
            if let Some(client) = inner.client.as_ref().filter(|c| !c.is_closed()) {
                return Some(client.clone());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || matches!(inner.state, LinkState::Closed) {
                return None;
            }
            inner = self
                .0
                .changed
                .wait_timeout(inner, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Como `client`, y también deja de esperar cuando `stop` da `true` después de un [`Link::poke`].
    pub(crate) fn client_unless(&self, stop: impl Fn() -> bool) -> Option<Client> {
        let mut inner = self.0.lock();
        loop {
            if stop() || matches!(inner.state, LinkState::Closed) {
                return None;
            }
            if let Some(client) = inner.client.as_ref().filter(|c| !c.is_closed()) {
                return Some(client.clone());
            }
            inner = self
                .0
                .changed
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// `watcher` se llama desde otro hilo después de cada cambio de estado, hasta que dé `false`.
    pub(crate) fn watch(&self, watcher: impl Fn() -> bool + Send + 'static) {
        let watchers = self.0.watchers.lock();
        let mut watchers = watchers.unwrap_or_else(PoisonError::into_inner);
        watchers.push(Box::new(watcher));
    }

    pub(crate) fn poke(&self) {
        // Con el candado tomado, nadie puede estar entre mirar `stop` y dormirse.
        drop(self.0.lock());
        self.0.changed.notify_all();
    }

    /// Conectar ya, sin esperar.
    pub fn retry(&self) {
        self.0.lock().retry = true;
        self.0.changed.notify_all();
    }

    /// El equipo despertó o cambió de red. Si había conexión se comprueba; si no, se conecta ya.
    pub fn check(&self) {
        let mut inner = self.0.lock();
        let rested = std::mem::take(&mut inner.resting);
        match &inner.client {
            Some(client) if !rested => client.check(),
            _ if !matches!(inner.state, LinkState::Connecting) => inner.retry = true,
            _ => {}
        }
        drop(inner);
        self.0.changed.notify_all();
    }

    /// Nadie mira y no hay nada que esperar: suelta la conexión y no insiste hasta [`Link::check`].
    pub fn rest(&self) {
        let mut inner = self.0.lock();
        inner.resting = true;
        inner.retry = false;
        if let Some(client) = &inner.client {
            client.close();
        }
    }

    pub fn close(&self) {
        let client = {
            let mut inner = self.0.lock();
            inner.state = LinkState::Closed;
            inner.client.take()
        };
        self.0.announce();
        if let Some(client) = client {
            client.close();
        }
    }
}

fn supervise(shared: &Shared) {
    let mut backoff = Backoff::default();
    loop {
        let session = {
            let mut inner = shared.lock();
            if std::mem::take(&mut inner.retry) {
                backoff.reset();
                inner.failed = None;
            }
            inner.session = Session::new(inner.session.base(), inner.session.token().to_string());
            inner.session.clone()
        };
        if !shared.set(LinkState::Connecting) {
            return;
        }
        let (error, delay) = match Client::connect(&session) {
            Ok(client) => {
                {
                    let mut inner = shared.lock();
                    if matches!(inner.state, LinkState::Closed) {
                        client.close();
                        return;
                    }
                    // Se pidió descansar mientras se conectaba.
                    if inner.resting {
                        client.close();
                    }
                    inner.state = LinkState::Connected;
                    inner.client = Some(client.clone());
                    inner.connections += 1;
                    inner.failed = None;
                }
                shared.announce();
                let since = Instant::now();
                client.wait_closed();
                shared.lock().client = None;
                (Error::Disconnected, backoff.lost(since.elapsed(), random()))
            }
            Err(error) => {
                shared.lock().failed = Some(error.clone());
                (error, backoff.failed(random()))
            }
        };
        let until = if is_blocking(&error) {
            shared.set(LinkState::Blocked(error));
            None
        } else {
            let until = Instant::now() + delay;
            shared.set(LinkState::Waiting { until, error });
            Some(until)
        };
        if !pause(shared, until) {
            return;
        }
    }
}

/// Espera hasta la hora dada o hasta `retry()`. `false` si el enlace se cerró.
fn pause(shared: &Shared, until: Option<Instant>) -> bool {
    let mut inner = shared.lock();
    loop {
        if matches!(inner.state, LinkState::Closed) {
            return false;
        }
        let until = until.filter(|_| !inner.resting);
        let left = until.map_or(Duration::MAX, |at| {
            at.saturating_duration_since(Instant::now())
        });
        if inner.retry || left.is_zero() {
            return true;
        }
        inner = shared
            .changed
            .wait_timeout(inner, left.min(Duration::from_secs(3_600)))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn descansa_hasta_que_se_lo_llama() {
        // Un servidor que corta a todos: el enlace insiste.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let tries = Arc::new(AtomicU32::new(0));
        let seen = tries.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                drop(stream);
                seen.fetch_add(1, Ordering::SeqCst);
            }
        });
        let reaches = |n: u32, within: Duration| {
            let until = Instant::now() + within;
            while tries.load(Ordering::SeqCst) < n && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            tries.load(Ordering::SeqCst) >= n
        };
        let link = Link::open(Session::new(&base, "t".into())).unwrap();
        assert!(reaches(1, Duration::from_secs(2)));
        link.rest();
        std::thread::sleep(Duration::from_millis(200));
        let before = tries.load(Ordering::SeqCst);
        assert!(link.failure().is_some());
        // La primera espera no pasa de 2 s.
        assert!(!reaches(before + 1, Duration::from_millis(2_500)));
        link.check();
        assert!(reaches(before + 1, Duration::from_millis(500)));
        link.close();
    }
}
