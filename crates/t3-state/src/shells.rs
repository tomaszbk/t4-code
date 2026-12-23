//! La barra lateral de varios servidores a la vez: junta [`crate::shell`] (las reglas) con [`Link`]
//! (la red) y [`crate::cache`] (el disco).
//!
//! ```text
//!   por servidor:  t3-shell   lista: HTTP, después `subscribeShell`
//!                  t3-config  ajustes: `subscribeServerConfig`
//!                  t3-ask     a pedido: páginas de Settled, totales, hilos mudados
//!   uno para todos: t3-cache  guarda la copia
//! ```
//!
//! Cada servidor tiene sus hilos: uno caído no frena a los demás.

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use t3_wire::rpc::{Canceller, Subscription};
use t3_wire::{Client, Error};

use crate::backoff::resubscribe_delay;
use crate::cache;
use crate::link::{Link, LinkState};
use crate::shell::act::seen;
use crate::shell::alert::{Alerts, alerts};
use crate::shell::family::{self, Asking};
use crate::shell::list::{Memory, Preferences, Source, Wants, arrange};
use crate::shell::record::Strings;
use crate::shell::rules::Phase;
use crate::shell::settled::{self, Load, Page, Pages};
use crate::shell::state::{Config, Identity, Next, SUBSCRIBE, SYNC_TIMEOUT, State};
use crate::shell::time;
use crate::sidebar::{Connection, Seen, Sidebar, ThreadKey};
use crate::thread::Request;

const CONFIG: &str = "subscribeServerConfig";
const FAMILY: &str = "orchestration.getThreadFamily";
/// Muchos cambios juntos cuestan un solo pedido de totales (`COUNT_REREAD_DELAY`).
const COUNT_DELAY: Duration = Duration::from_millis(500);
/// Cuánto esperar para guardar después de un cambio, y cada cuánto si no paran de llegar.
const SAVE_DELAY: Duration = Duration::from_millis(500);
const SAVE_EVERY: Duration = Duration::from_secs(10);

/// Un servidor guardado. `id` es su `environmentId`.
pub struct Server {
    pub id: Arc<str>,
    pub name: String,
    pub link: Link,
}

/// Lo que se sabe de un servidor.
struct Home {
    id: Arc<str>,
    name: String,
    link: Link,
    state: State,
    config: Config,
    pages: Pages,
    missing: HashSet<Arc<str>>,
    /// Hilos por los que ya se preguntó si siguen, desde el último estado inicial.
    asked: HashSet<Arc<str>>,
    families: bool,
    /// Falló al menos una conexión: ya no está "conectando" por primera vez.
    troubled: bool,
    /// En esa dirección contesta otro servidor.
    impostor: bool,
    /// Para cuándo valen los totales de Settled que hay.
    counted: Option<u64>,
    count_at: Option<Instant>,
    /// Lo que pidió la lista.
    want_page: bool,
    want_families: Vec<Arc<str>>,
    /// Para cortar las suscripciones desde otro hilo: la lista y los ajustes.
    current: [Option<Canceller>; 2],
    save_at: Option<Instant>,
    saved_at: Option<Instant>,
}

impl Home {
    fn new(server: Server, cache: Option<&PathBuf>) -> Home {
        let copy = cache.and_then(|dir| cache::load_shell(dir, &server.id));
        let (state, config) = copy.unwrap_or_default();
        Home {
            id: server.id,
            name: server.name,
            link: server.link,
            state,
            config,
            pages: Pages::default(),
            missing: HashSet::new(),
            asked: HashSet::new(),
            families: false,
            troubled: false,
            impostor: false,
            counted: None,
            count_at: None,
            want_page: false,
            want_families: Vec::new(),
            current: [None, None],
            save_at: None,
            saved_at: None,
        }
    }

    fn connection(&self) -> (Phase, Connection) {
        if self.impostor {
            let why = "Another server answers at this address".into();
            return (Phase::Offline, Connection::Offline(why));
        }
        let phase = match self.link.state() {
            LinkState::Connected => Phase::Connected,
            LinkState::Connecting if !self.troubled && self.link.connections() == 0 => {
                Phase::Connecting
            }
            LinkState::Connecting | LinkState::Waiting { .. } => Phase::Reconnecting,
            LinkState::Blocked(error) => {
                let why = match error {
                    Error::ProtocolMismatch => "Update needed",
                    _ => "Sign in again",
                };
                return (Phase::Offline, Connection::Offline(why.into()));
            }
            LinkState::Closed => {
                return (Phase::Offline, Connection::Offline("Disconnected".into()));
            }
        };
        let connection = match phase {
            Phase::Connected if self.state.is_live() => Connection::Online,
            Phase::Reconnecting => Connection::Reconnecting,
            _ if !self.state.is_loaded() => Connection::Connecting,
            _ if self.state.generation() == 0 => Connection::Cached,
            _ => Connection::Reconnecting,
        };
        (phase, connection)
    }

    /// Después de tocar `state`: lo que se había pedido para otro estado inicial ya no vale.
    fn settle(&mut self, generation: u64) {
        let key = self.state.older_key();
        if self.state.generation() != generation {
            self.pages = self.state.cut().map_or_else(Pages::default, Pages::below);
            self.missing.clear();
            self.asked.clear();
            let exact = |cut: &settled::Cut| cut.sequence == self.state.sequence();
            self.counted = key.filter(|_| self.state.cut().is_some_and(exact));
            self.count_at = None;
        }
        if self.state.generation() > 0 && key.is_some() && key != self.counted {
            // Los totales que hay son de antes de este cambio.
            self.counted = key;
            self.count_at = Some(Instant::now() + COUNT_DELAY);
        }
    }

    fn save_soon(&mut self) {
        let earliest = self.saved_at.map(|at| at + SAVE_EVERY);
        let soon = Instant::now() + SAVE_DELAY;
        let at = earliest.map_or(soon, |earliest| earliest.max(soon));
        self.save_at.get_or_insert(at);
    }
}

struct Inner {
    homes: Vec<Home>,
    memory: Memory,
    preferences: Preferences,
    settled_limit: usize,
    sidebar: Arc<Sidebar>,
    dirty: bool,
}

struct Shared {
    inner: Mutex<Inner>,
    /// Se prende con el candado de `inner` tomado, y se puede mirar sin él.
    stopped: AtomicBool,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
    cache: Option<PathBuf>,
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn wait<'a>(&self, inner: MutexGuard<'a, Inner>, limit: Duration) -> MutexGuard<'a, Inner> {
        let waited = self.changed.wait_timeout(inner, limit);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    /// Cambia un servidor. `f` dice si cambió algo a la vista.
    fn update(&self, at: usize, f: impl FnOnce(&mut Home) -> bool) {
        let mut inner = self.lock();
        let home = &mut inner.homes[at];
        let changed = f(home);
        if changed {
            home.save_soon();
            inner.dirty = true;
        }
        drop(inner);
        self.changed.notify_all();
        if changed {
            (self.wake)();
        }
    }

    /// Entrega algo a la lista de un servidor. Lo que se ve cambia también si dejó de estar al día.
    fn advance(&self, at: usize, f: impl FnOnce(&mut State) -> Next) -> Next {
        let mut next = Next::Continue { changed: false };
        self.update(at, |home| {
            let (generation, live) = (home.state.generation(), home.state.is_live());
            next = f(&mut home.state);
            home.settle(generation);
            next == Next::Continue { changed: true } || home.state.is_live() != live
        });
        next
    }

    /// `false` si hay que terminar.
    fn pause(&self, delay: Duration) -> bool {
        let until = Instant::now() + delay;
        let mut inner = self.lock();
        while !self.is_stopped() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            inner = self.wait(inner, left);
        }
        false
    }

    fn link(&self, at: usize) -> Link {
        self.lock().homes[at].link.clone()
    }

    /// Espera una conexión sana. `None` si hay que terminar.
    fn client(&self, link: &Link) -> Option<Client> {
        link.client_unless(|| self.is_stopped())
    }

    /// Se suscribe y deja a mano con qué cortarla. `None` si hay que terminar.
    fn subscribe(
        &self,
        at: usize,
        slot: usize,
        method: &str,
        input: &Value,
    ) -> Option<Subscription> {
        let client = self.client(&self.link(at))?;
        let subscription = client.subscribe(method, input);
        let mut inner = self.lock();
        inner.homes[at].current[slot] = Some(subscription.canceller());
        (!self.is_stopped()).then_some(subscription)
    }
}

/// La barra lateral al día. Al soltarla se cortan sus suscripciones y se guarda la copia; los
/// enlaces siguen abiertos.
pub struct Shells {
    shared: Arc<Shared>,
    writer: Option<JoinHandle<()>>,
}

/// Mirar los hilos desde otro lado, sin mantener abierta la barra.
pub struct Watch(Weak<Shared>);

impl Watch {
    /// Como [`Shells::alerts`]. Vacía si la barra ya se soltó.
    pub fn alerts(&self, now_ms: i64) -> Vec<Alerts> {
        self.0.upgrade().map_or_else(Vec::new, |shared| {
            alerts(&sources(&shared.lock().homes), now_ms)
        })
    }

    /// [`Link::check`] en todos los servidores. `false` si la barra ya se soltó.
    pub fn check(&self) -> bool {
        let Some(shared) = self.0.upgrade() else {
            return false;
        };
        shared.lock().homes.iter().for_each(|h| h.link.check());
        true
    }

    /// [`Link::rest`] en todos los servidores.
    pub fn rest(&self) {
        if let Some(shared) = self.0.upgrade() {
            shared.lock().homes.iter().for_each(|h| h.link.rest());
        }
    }

    /// Si la hora avanzó de golpe, la computadora estuvo dormida.
    fn check_on_wake(&self) {
        const EVERY: Duration = Duration::from_secs(2);
        loop {
            let before = SystemTime::now();
            std::thread::sleep(EVERY);
            let slept = before.elapsed().is_ok_and(|t| t > EVERY * 3);
            if slept && !self.check() || self.0.strong_count() == 0 {
                return;
            }
        }
    }
}

impl Shells {
    pub fn watch(&self) -> Watch {
        Watch(Arc::downgrade(&self.shared))
    }

    /// `cache`: carpeta donde guardar y de donde arrancar. `wake` se llama desde otro hilo.
    pub fn open(
        servers: Vec<Server>,
        cache: Option<PathBuf>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Shells> {
        let homes: Vec<Home> = servers
            .into_iter()
            .map(|server| Home::new(server, cache.as_ref()))
            .collect();
        let count = homes.len();
        let links: Vec<Link> = homes.iter().map(|home| home.link.clone()).collect();
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                homes,
                memory: Memory::default(),
                preferences: Preferences::default(),
                settled_limit: settled::FIRST,
                sidebar: Arc::new(Sidebar {
                    environments: Vec::new(),
                    shelves: Vec::new(),
                    refresh_at: None,
                }),
                dirty: true,
            }),
            stopped: AtomicBool::new(false),
            changed: Condvar::new(),
            wake: Box::new(wake),
            cache,
        });
        let mut shells = Shells {
            shared: shared.clone(),
            writer: None,
        };
        for (at, link) in links.iter().enumerate() {
            let shared = Arc::downgrade(&shared);
            link.watch(move || watch(&shared, at));
        }
        let spawn = |name: &str, run: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name(name.into()).spawn(run)
        };
        for at in 0..count {
            for (name, run) in [
                ("t3-shell", follow as fn(&Shared, usize)),
                ("t3-config", follow_config),
                ("t3-ask", ask),
            ] {
                let shared = shared.clone();
                spawn(name, Box::new(move || run(&shared, at)))?;
            }
        }
        // En Android avisa el sistema: `Principal.kt`.
        if cfg!(not(target_os = "android")) {
            let watch = shells.watch();
            spawn("t3-wake", Box::new(move || watch.check_on_wake()))?;
        }
        if shared.cache.is_some() {
            shells.writer = Some(spawn("t3-cache", Box::new(move || write(&shared)))?);
        }
        Ok(shells)
    }

    /// Barato si nada cambió: devuelve el mismo `Arc`.
    pub fn sidebar(&self, now_ms: i64) -> Arc<Sidebar> {
        let mut inner = self.shared.lock();
        let due = inner.sidebar.refresh_at.is_some_and(|at| now_ms >= at);
        if !inner.dirty && !due {
            return inner.sidebar.clone();
        }
        let inner = &mut *inner;
        inner.dirty = false;
        let sources = sources(&inner.homes);
        let limit = inner.settled_limit;
        let (sidebar, wants) = arrange(
            &sources,
            &mut inner.memory,
            inner.preferences,
            limit,
            now_ms,
        );
        if order(&mut inner.homes, wants) {
            self.shared.changed.notify_all();
        }
        if !same(&inner.sidebar, &sidebar) {
            inner.sidebar = Arc::new(sidebar);
        }
        inner.sidebar.clone()
    }

    /// Los hilos vistos ahora, para decidir si avisar de alguno.
    pub fn alerts(&self, now_ms: i64) -> Vec<Alerts> {
        let inner = self.shared.lock();
        alerts(&sources(&inner.homes), now_ms)
    }

    /// Hasta dónde se vio un hilo. `None`: no está, o lo que hay es viejo.
    pub fn seen(&self, thread: &ThreadKey, now_ms: i64) -> Option<Seen> {
        let inner = self.shared.lock();
        seen(&sources(&inner.homes), thread, now_ms)
    }

    /// Los subagentes de un hilo que esperan algo de la persona.
    pub fn asking(&self, key: &ThreadKey) -> Vec<Asking> {
        let inner = self.shared.lock();
        let home = inner.homes.iter().find(|home| home.id == key.environment);
        home.map_or_else(Vec::new, |home| {
            family::asking(home.state.threads(), &key.thread)
        })
    }

    /// El título de un hilo, aunque no se muestre en la barra (los subagentes no se muestran).
    pub fn title(&self, key: &ThreadKey) -> Option<String> {
        let inner = self.shared.lock();
        let home = inner.homes.iter().find(|home| home.id == key.environment)?;
        Some(home.state.thread(&key.thread)?.title.clone())
    }

    /// Los hilos de un servidor que se pueden nombrar en un mensaje: id, título y último uso. Sin los
    /// archivados, los subagentes, las charlas al costado ni los que se mudaron.
    pub fn titles(&self, environment: &str) -> Vec<(Arc<str>, String, i64)> {
        let inner = self.shared.lock();
        let home = inner.homes.iter().find(|home| *home.id == *environment);
        let all = home.map_or(&[][..], |home| home.state.threads());
        all.iter()
            .filter(|t| t.archived.is_none() && t.deleted.is_none() && t.departed_to.is_none())
            .filter(|t| !t.subagent && !t.side_chat && !t.workflow_step)
            .filter(|t| t.delegated_from.is_none())
            .map(|t| {
                let used = t.user_message.unwrap_or(t.created);
                (t.id.clone(), t.title.clone(), used)
            })
            .collect()
    }

    /// Pide la próxima página de Settled. Si la anterior falló, la vuelve a pedir.
    pub fn more_settled(&self) {
        let mut inner = self.shared.lock();
        inner.settled_limit += settled::PAGE;
        inner.dirty = true;
        for home in &mut inner.homes {
            if home.pages.load == Load::Failed {
                home.pages.load = Load::Ready;
            }
        }
        drop(inner);
        (self.shared.wake)();
    }

    /// `sidebarWorkingShelfEnabled`: si los que trabajan van en su propia sección.
    pub fn set_preferences(&self, preferences: Preferences) {
        let mut inner = self.shared.lock();
        inner.preferences = preferences;
        inner.dirty = true;
        drop(inner);
        (self.shared.wake)();
    }
}

impl Drop for Shells {
    fn drop(&mut self) {
        let mut inner = self.shared.lock();
        self.shared.stopped.store(true, Ordering::SeqCst);
        let homes = inner.homes.iter_mut();
        let ends: Vec<_> = homes
            .map(|home| (home.link.clone(), std::mem::take(&mut home.current)))
            .collect();
        drop(inner);
        self.shared.changed.notify_all();
        for (link, current) in ends {
            current.iter().flatten().for_each(Canceller::cancel);
            link.poke();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn sources(homes: &[Home]) -> Vec<Source<'_>> {
    let source = |home| {
        let (phase, connection) = Home::connection(home);
        Source {
            id: &home.id,
            name: &home.name,
            phase,
            connection,
            state: &home.state,
            config: &home.config,
            pages: &home.pages,
            missing: &home.missing,
        }
    };
    homes.iter().map(source).collect()
}

/// Las filas sin cambios conservan su `Arc`, así que alcanza con comparar punteros.
fn same(a: &Sidebar, b: &Sidebar) -> bool {
    a.refresh_at == b.refresh_at
        && a.environments == b.environments
        && a.shelves.len() == b.shelves.len()
        && a.shelves.iter().zip(&b.shelves).all(|(a, b)| {
            let mut rows = a.rows.iter().zip(&b.rows);
            a.more == b.more && a.rows.len() == b.rows.len() && rows.all(|(a, b)| Arc::ptr_eq(a, b))
        })
}

/// Anota lo que falta pedir. `true` si hay algo nuevo.
fn order(homes: &mut [Home], wants: Wants) -> bool {
    let mut any = false;
    for (at, home) in homes.iter_mut().enumerate() {
        home.want_page = wants.pages.contains(&at);
        any |= home.want_page;
    }
    for remote in wants.families {
        let home = homes.iter_mut().find(|home| home.id == remote.environment);
        if let Some(home) = home
            && home.asked.insert(remote.thread.clone())
        {
            home.want_families.push(remote.thread);
            any = true;
        }
    }
    any
}

/// Cambió el estado de un enlace. `false` si ya no hay a quién avisarle.
fn watch(shared: &Weak<Shared>, at: usize) -> bool {
    let Some(shared) = shared.upgrade() else {
        return false;
    };
    let mut inner = shared.lock();
    if shared.is_stopped() {
        return false;
    }
    let home = &mut inner.homes[at];
    home.troubled |= matches!(
        home.link.state(),
        LinkState::Waiting { .. } | LinkState::Blocked(_)
    );
    inner.dirty = true;
    drop(inner);
    (shared.wake)();
    true
}

/// Mantiene la lista de un servidor al día.
fn follow(shared: &Shared, at: usize) {
    let mut failures = 0;
    loop {
        let session = shared.link(at).session();
        let environment = match t3_wire::auth::discover(session.base()) {
            Ok(environment) => environment,
            Err(_) => {
                // Con el servidor caído, el enlace sabe cuándo volvió.
                let delay = match failures {
                    0 => Duration::ZERO,
                    failures => resubscribe_delay(failures),
                };
                if shared.client(&shared.link(at)).is_none() || !shared.pause(delay) {
                    return;
                }
                failures += 1;
                continue;
            }
        };
        let impostor = environment.environment_id != *shared.lock().homes[at].id;
        let identity = Identity::of(&environment);
        shared.update(at, |home| {
            home.families = identity.as_ref().is_some_and(|i| i.omit_idle_subagents);
            std::mem::replace(&mut home.impostor, impostor) != impostor
        });
        if impostor {
            if !shared.pause(SYNC_TIMEOUT) {
                return;
            }
            continue;
        }
        failures = 0;
        let Some(delay) = follow_known(shared, at, &identity) else {
            return;
        };
        if !shared.pause(delay) {
            return;
        }
    }
}

/// Hasta que haya que empezar de nuevo, y después de cuánto. `None` si hay que terminar.
fn follow_known(shared: &Shared, at: usize, identity: &Option<Identity>) -> Option<Duration> {
    loop {
        let mut request = None;
        shared.advance(at, |state| {
            request = Some(state.begin(identity.clone(), now_ms()));
            Next::Continue { changed: false }
        });
        let next = match request? {
            Request::Snapshot(path) => {
                // Por HTTP no hace falta esperar al socket: los dos avanzan a la vez.
                let body = shared.link(at).session().get(&path);
                let body = body.and_then(|body| t3_wire::json::parse::<Value>(body.get()));
                shared.advance(at, |state| match &body {
                    Ok(body) => state.snapshot(body, now_ms()),
                    Err(_) => state.snapshot_failed(),
                })
            }
            Request::Subscribe(input) => listen(shared, at, &input)?,
        };
        if shared.is_stopped() {
            return None;
        }
        if let Next::Restart(delay) = next {
            return Some(delay);
        }
    }
}

fn listen(shared: &Shared, at: usize, input: &Value) -> Option<Next> {
    let subscription = shared.subscribe(at, 0, SUBSCRIBE, input)?;
    let mut live = false;
    loop {
        let first = if live {
            subscription.next()
        } else {
            match subscription.next_timeout(SYNC_TIMEOUT) {
                Ok(first) => first,
                Err(()) => return Some(shared.advance(at, State::ended)),
            }
        };
        let (raw, end) = batch(first, &subscription);
        // Convertir el JSON afuera del candado, para no frenar a quien dibuja.
        let items: Result<Vec<Value>, Error> = raw
            .iter()
            .map(|item| t3_wire::json::parse(item.get()))
            .collect();
        let Ok(items) = items else {
            return Some(shared.advance(at, State::ended));
        };
        if !items.is_empty() {
            let next = shared.advance(at, |state| {
                let next = state.receive(&items, now_ms());
                live = state.is_live();
                next
            });
            if matches!(next, Next::Restart(_)) {
                return Some(next);
            }
        }
        match end {
            None => {}
            _ if shared.is_stopped() => return None,
            Some(Some(Error::Disconnected | Error::Transport(_))) => {
                return Some(shared.advance(at, |state| {
                    state.lost();
                    Next::Restart(Duration::ZERO)
                }));
            }
            Some(_) => return Some(shared.advance(at, State::ended)),
        }
    }
}

type Item = Result<Box<serde_json::value::RawValue>, Error>;

/// Lo que ya esté en la cola se aplica junto. Al final, cómo terminó la suscripción, si terminó.
fn batch(
    first: Option<Item>,
    subscription: &Subscription,
) -> (Vec<Box<serde_json::value::RawValue>>, Option<Option<Error>>) {
    let mut raw = Vec::new();
    let mut next = first;
    loop {
        match next {
            Some(Ok(item)) => raw.push(item),
            Some(Err(error)) => return (raw, Some(Some(error))),
            None => return (raw, Some(None)),
        }
        match subscription.try_next() {
            Ok(item) => next = Some(item),
            Err(_) => return (raw, None),
        }
    }
}

/// Mantiene los ajustes de un servidor al día.
fn follow_config(shared: &Shared, at: usize) {
    let mut retries = 0;
    let input = json!({ "omitKeybindings": true });
    while let Some(subscription) = shared.subscribe(at, 1, CONFIG, &input) {
        while let Some(Ok(item)) = subscription.next() {
            retries = 0;
            if let Ok(event) = t3_wire::json::parse::<Value>(item.get()) {
                shared.update(at, |home| home.config.receive(&event));
            }
        }
        drop(subscription);
        if !shared.pause(resubscribe_delay(retries)) {
            return;
        }
        retries += 1;
    }
}

enum Errand {
    Page(Value),
    Counts(Value),
    Family(Arc<str>),
}

/// Hace los pedidos sueltos de un servidor, de a uno.
fn ask(shared: &Shared, at: usize) {
    loop {
        let mut inner = shared.lock();
        let (errand, generation) = loop {
            if shared.is_stopped() {
                return;
            }
            let home = &mut inner.homes[at];
            if let Some(errand) = next_errand(home) {
                break (errand, home.state.generation());
            }
            let due = home.count_at.map(|at| at - Instant::now().min(at));
            inner = shared.wait(inner, due.unwrap_or(Duration::from_secs(3_600)));
        };
        drop(inner);
        let Some(client) = shared.client(&shared.link(at)) else {
            return;
        };
        let answer = match &errand {
            Errand::Page(input) | Errand::Counts(input) => client.call(settled::METHOD, input),
            Errand::Family(thread) => client.call(
                FAMILY,
                &json!({ "threadId": thread, "compactShell": true, "compactIds": true }),
            ),
        };
        drop(client);
        let lost = matches!(answer, Err(Error::Disconnected | Error::Transport(_)));
        let answer = answer.and_then(|body| t3_wire::json::parse::<Value>(body.get()));
        shared.update(at, |home| {
            // La contestación es sobre un estado inicial que ya no está.
            if home.state.generation() != generation {
                return false;
            }
            finish(home, errand, answer.ok(), lost)
        });
    }
}

fn next_errand(home: &mut Home) -> Option<Errand> {
    if home.want_page && home.pages.load == Load::Ready {
        home.want_page = false;
        if let Some(input) = home.pages.request() {
            home.pages.load = Load::Pending;
            return Some(Errand::Page(input));
        }
    }
    while let Some(thread) = home.want_families.pop() {
        if home.families {
            return Some(Errand::Family(thread));
        }
        // Un servidor que no recorta la lista ya mandó todos los que tiene.
        home.missing.insert(thread);
    }
    if home.count_at.is_some_and(|at| at <= Instant::now()) {
        home.count_at = None;
        let before = time::iso(home.state.cut()?.before);
        return Some(Errand::Counts(json!({
            "before": { "settledAt": before }, "limit": 0,
        })));
    }
    None
}

/// Guarda una contestación. `None`: falló. `true` si cambió algo a la vista.
fn finish(home: &mut Home, errand: Errand, answer: Option<Value>, lost: bool) -> bool {
    match (errand, answer) {
        (Errand::Page(_), answer) => {
            match answer.as_ref().and_then(Page::read) {
                Some(page) => home.pages.add(page),
                // Un corte no es una falla: se vuelve a pedir al reconectar.
                None if lost => home.pages.load = Load::Ready,
                None => home.pages.load = Load::Failed,
            }
            true
        }
        (Errand::Counts(_), Some(answer)) => {
            let strings = Strings::read(answer.get("ids"));
            home.state
                .set_counts(settled::counts(&answer["counts"], &strings))
        }
        (Errand::Counts(_), None) => {
            if lost {
                home.count_at = Some(Instant::now() + COUNT_DELAY);
            }
            false
        }
        (Errand::Family(thread), Some(answer)) => {
            let strings = Strings::read(answer.get("ids"));
            let mut threads = answer["threads"].as_array().into_iter().flatten();
            let is_there = threads.any(|t| strings.get(&t["id"]).is_some_and(|id| id == thread));
            !is_there && home.missing.insert(thread)
        }
        (Errand::Family(thread), None) => {
            // Sin respuesta no se esconde nada. Tras un corte se pregunta de nuevo.
            lost && home.asked.remove(&thread)
        }
    }
}

/// Guarda las copias que cambiaron, y todas las pendientes al terminar.
fn write(shared: &Shared) {
    let Some(dir) = &shared.cache else {
        return;
    };
    let mut inner = shared.lock();
    loop {
        let stopped = shared.is_stopped();
        let now = Instant::now();
        let ready = |home: &&mut Home| home.save_at.is_some_and(|at| stopped || at <= now);
        if let Some(home) = inner.homes.iter_mut().find(ready) {
            home.save_at = None;
            home.saved_at = Some(now);
            if !home.state.is_loaded() {
                continue;
            }
            let (id, state, config) = (home.id.clone(), home.state.clone(), home.config.clone());
            // Escribir afuera del candado. Si falla, la próxima vez se arranca sin copia.
            drop(inner);
            let _ = cache::save_shell(dir, &id, &state, &config);
            inner = shared.lock();
            continue;
        }
        if stopped {
            return;
        }
        let due = inner.homes.iter().filter_map(|home| home.save_at).min();
        let left = due.map_or(Duration::from_secs(3_600), |at| {
            at.saturating_duration_since(now)
        });
        inner = shared.wait(inner, left);
    }
}
