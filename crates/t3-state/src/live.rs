//! Un hilo abierto y conectado: junta [`Thread`] (las reglas) con [`Link`] (la red).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;
use t3_wire::{Canceller, Error};

use crate::link::Link;
use crate::thread::{Request, SUBSCRIBE, Step, Thread};

/// Lo que pasa por la red, en orden. Para grabar una sesión y repetirla sin red.
#[derive(Debug, Clone, Copy)]
pub enum Tap<'a> {
    Request(&'a Request),
    /// Cuerpo del estado inicial.
    Snapshot(&'a str),
    /// El estado inicial falló, con el código HTTP si hubo respuesta.
    SnapshotFailed(Option<u16>),
    Item(&'a str),
    Lost,
    /// Cuerpo de una página de historia, con el cursor pedido.
    Page(&'a str, &'a str),
}

type TapFn = dyn Fn(Tap<'_>) + Send + Sync;

struct Inner {
    thread: Thread,
    /// Para cortar la lectura desde otro hilo.
    current: Option<Canceller>,
    stopped: bool,
}

struct Shared {
    link: Link,
    inner: Mutex<Inner>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
    tap: Option<Box<TapFn>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cambia el estado y avisa a quien esté mirando.
    fn update<R>(&self, f: impl FnOnce(&mut Thread) -> R) -> R {
        let result = f(&mut self.lock().thread);
        self.changed.notify_all();
        (self.wake)();
        result
    }

    fn tap(&self, what: Tap<'_>) {
        if let Some(tap) = &self.tap {
            tap(what);
        }
    }

    /// `false` si hay que terminar.
    fn pause(&self, delay: Duration) -> bool {
        let until = Instant::now() + delay;
        let mut inner = self.lock();
        while !inner.stopped {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            inner = self
                .changed
                .wait_timeout(inner, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        false
    }
}

/// Mantiene un hilo al día hasta que se suelta.
pub struct Live(Arc<Shared>);

impl Live {
    /// `wake` se llama desde otro hilo cada vez que hay algo nuevo para dibujar.
    pub fn open(
        link: Link,
        thread: Thread,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Live> {
        Self::start(link, thread, Box::new(wake), None)
    }

    /// Como `open`, y además entrega a `tap` todo lo que pasa por la red.
    pub fn open_tapped(
        link: Link,
        thread: Thread,
        tap: impl Fn(Tap<'_>) + Send + Sync + 'static,
    ) -> std::io::Result<Live> {
        Self::start(link, thread, Box::new(|| {}), Some(Box::new(tap)))
    }

    fn start(
        link: Link,
        thread: Thread,
        wake: Box<dyn Fn() + Send + Sync>,
        tap: Option<Box<TapFn>>,
    ) -> std::io::Result<Live> {
        let shared = Arc::new(Shared {
            link,
            inner: Mutex::new(Inner {
                thread,
                current: None,
                stopped: false,
            }),
            changed: Condvar::new(),
            wake,
            tap,
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("t3-thread".into())
            .spawn(move || run(&worker))?;
        Ok(Live(shared))
    }

    pub fn read<R>(&self, f: impl FnOnce(&Thread) -> R) -> R {
        f(&self.0.lock().thread)
    }

    /// Espera a que se cumpla algo. `None` si venció el tiempo.
    pub fn wait<R>(&self, limit: Duration, mut f: impl FnMut(&Thread) -> Option<R>) -> Option<R> {
        let until = Instant::now() + limit;
        let mut inner = self.0.lock();
        loop {
            if let Some(found) = f(&inner.thread) {
                return Some(found);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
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

    /// Trae la página anterior a lo cargado. Bloquea. `false` si no se sumó nada.
    pub fn load_older(&self) -> Result<bool, Error> {
        let Some((cursor, path)) = self.read(Thread::older) else {
            return Ok(false);
        };
        let body = self.0.link.session().get(&path)?;
        self.0.update(|thread| {
            let added = thread.prepend(&cursor, body.get())?;
            // Con el candado tomado, para grabarla en el lugar exacto en que se aplicó.
            if added {
                self.0.tap(Tap::Page(&cursor, body.get()));
            }
            Ok(added)
        })
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let current = {
            let mut inner = self.0.lock();
            inner.stopped = true;
            inner.current.take()
        };
        if let Some(current) = current {
            current.cancel();
        }
        self.0.changed.notify_all();
        self.0.link.poke();
    }
}

fn run(shared: &Shared) {
    loop {
        if shared.lock().stopped {
            return;
        }
        let request = shared.update(Thread::begin);
        let step = match &request {
            // Por HTTP no hace falta esperar al socket: los dos avanzan a la vez.
            Request::Snapshot(path) => {
                shared.tap(Tap::Request(&request));
                match shared.link.session().get(path) {
                    Ok(body) => shared.update(|thread| {
                        shared.tap(Tap::Snapshot(body.get()));
                        thread.snapshot(body.get())
                    }),
                    Err(error) => {
                        shared.tap(Tap::SnapshotFailed(match &error {
                            Error::Http { status, .. } => Some(*status),
                            _ => None,
                        }));
                        shared.update(|thread| thread.snapshot_failed(&error))
                    }
                }
            }
            Request::Subscribe(input) => match subscribe(shared, &request, input) {
                Some(step) => step,
                None => return,
            },
        };
        match step {
            Step::Continue { .. } => {}
            Step::Restart(delay) => {
                if !shared.pause(delay) {
                    return;
                }
            }
            Step::Deleted => return,
        }
    }
}

/// Lee hasta que haya que empezar de nuevo. `None` si hay que terminar.
fn subscribe(shared: &Shared, request: &Request, input: &Value) -> Option<Step> {
    let client = shared
        .link
        .client_unless(|| shared.inner.try_lock().is_ok_and(|inner| inner.stopped))?;
    let subscription = client.subscribe(SUBSCRIBE, input);
    // El que suelta `Live` corta esta suscripción; si ya la soltó, terminar.
    {
        let mut inner = shared.lock();
        if inner.stopped {
            return None;
        }
        inner.current = Some(subscription.canceller());
    }
    drop(client);
    shared.tap(Tap::Request(request));
    loop {
        // Lo que ya esté en la cola se aplica junto.
        let first = subscription.next();
        let mut raw = Vec::new();
        let mut end = None;
        let mut next = first;
        loop {
            match next {
                Some(Ok(item)) => raw.push(item),
                Some(Err(error)) => end = Some(Some(error)),
                None => end = Some(None),
            }
            if end.is_some() {
                break;
            }
            match subscription.try_next() {
                Ok(item) => next = Some(item),
                Err(_) => break,
            }
        }
        // Convertir el JSON afuera del candado, para no frenar a quien dibuja.
        let parsed: Result<Vec<Value>, Error> = raw
            .iter()
            .map(|item| t3_wire::json::parse(item.get()))
            .collect();
        let step = match parsed {
            Ok(items) if items.is_empty() => Step::Continue { changed: false },
            Ok(items) => {
                let mut inner = shared.lock();
                raw.iter()
                    .for_each(|item| shared.tap(Tap::Item(item.get())));
                let step = inner.thread.receive(items);
                drop(inner);
                if step != (Step::Continue { changed: false }) {
                    shared.changed.notify_all();
                    (shared.wake)();
                }
                step
            }
            Err(error) => shared.update(|thread| thread.unreadable(&error)),
        };
        if !matches!(step, Step::Continue { .. }) {
            return Some(step);
        }
        match end {
            None => {}
            _ if shared.lock().stopped => return None,
            Some(None) => {
                shared.tap(Tap::Lost);
                return Some(Step::Restart(shared.update(Thread::ended)));
            }
            Some(Some(Error::Disconnected | Error::Transport(_))) => {
                shared.tap(Tap::Lost);
                shared.update(Thread::lost);
                return Some(Step::Restart(Duration::ZERO));
            }
            Some(Some(error)) => {
                shared.tap(Tap::Lost);
                return Some(Step::Restart(
                    shared.update(|thread| thread.refused(&error)),
                ));
            }
        }
    }
}
