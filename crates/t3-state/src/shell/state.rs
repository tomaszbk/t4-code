//! Los hilos y proyectos de un servidor, y cómo se mantienen al día. Sin red: quien lo usa hace el
//! pedido que indica [`State::begin`] y le entrega lo que llega.
//!
//! ```text
//!   copia guardada ─► begin() ─┬─ sirve para retomar ─► Subscribe(desde su secuencia) ─► receive()
//!                              │                              │ "snapshot-required"
//!                              │                              ▼
//!                              └─ no sirve ───────────► Snapshot ─► snapshot() ─► Subscribe ─► receive()
//!                                                             │ falló el HTTP
//!                                                             └─► Subscribe (el inicial va por el socket)
//! ```
//!
//! Reglas de `packages/client-runtime/src/state/{environmentShells,shellReducer,shellSnapshotHttp}.ts`
//! de T3 Code (MIT). Lo que ya se muestra no se borra nunca mientras se busca algo mejor.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_wire::Environment;

use super::record::{Shell, Strings};
use super::settled::Cut;
use crate::backoff::resubscribe_delay;
use crate::thread::Request;

pub const SUBSCRIBE: &str = "orchestration.subscribeShell";
/// Los eventos no cuentan todo (dónde corta Settled, por ejemplo): una copia vieja se pide de nuevo.
const RESUME_MAX_AGE_MS: i64 = 12 * 60 * 60 * 1_000;
/// Cuánto puede tardar el servidor en poner al día una suscripción sin mandar nada.
pub const SYNC_TIMEOUT: Duration = Duration::from_secs(30);

/// De qué servidor y con qué recortes salieron los datos. Si cambia, no se puede retomar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub server_version: String,
    pub database_migration: Option<u64>,
    pub omit_idle_subagents: bool,
    pub omit_older_settled: bool,
}

impl Identity {
    /// `None` si el servidor es tan viejo que no dice qué recortes acepta.
    pub fn of(environment: &Environment) -> Option<Identity> {
        let named = environment.capabilities.contains_key("shellThreadFamilies");
        let families = environment.has("shellThreadFamilies");
        named.then(|| Identity {
            server_version: environment.server_version.clone(),
            database_migration: environment.database_migration,
            omit_idle_subagents: families,
            omit_older_settled: families && environment.has("shellOlderSettled"),
        })
    }
}

/// El estado inicial del que descienden los datos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Origin {
    identity: Identity,
    at: i64,
}

/// Ajustes y proveedores del servidor que cambian la lista. Vienen de `subscribeServerConfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// `threadGroupsEnabled`.
    pub groups: bool,
    /// `hiddenThreadTags`, si `hideTaggedThreads` está prendido.
    pub hidden_tags: Option<Vec<String>>,
    hide: bool,
    tags: Vec<String>,
    /// Programa de cada proveedor configurado (`claudeAgent`, `codex`…).
    pub drivers: HashMap<Arc<str>, String>,
}

impl Config {
    /// Entrega un evento. `true` si cambió algo que la lista mira.
    pub fn receive(&mut self, event: &Value) -> bool {
        let before = self.clone();
        let payload = &event["payload"];
        match event["type"].as_str() {
            Some("snapshot" | "compactSnapshot") => {
                let config = &event["config"];
                // Los valores por defecto pueden no venir.
                let settings = config.get("sparseSettings").unwrap_or(&config["settings"]);
                (self.groups, self.hide, self.tags) = Default::default();
                self.settings(settings);
                self.providers(&config["providers"]);
            }
            Some("settingsUpdated") => self.settings(&payload["settings"]),
            Some("settingsPatched") => {
                for name in payload["reset"].as_array().into_iter().flatten() {
                    match name.as_str() {
                        Some("threadGroupsEnabled") => self.groups = false,
                        Some("hideTaggedThreads") => self.hide = false,
                        Some("hiddenThreadTags") => self.tags.clear(),
                        _ => {}
                    }
                }
                self.settings(&payload["set"]);
            }
            Some("providerStatuses" | "providerStatusDeltas") => {
                self.providers(&payload["providers"]);
            }
            _ => {}
        }
        self.hidden_tags = Some(self.tags.clone()).filter(|tags| self.hide && !tags.is_empty());
        *self != before
    }

    fn settings(&mut self, settings: &Value) {
        if let Some(groups) = settings.get("threadGroupsEnabled") {
            self.groups = groups == true;
        }
        if let Some(hide) = settings.get("hideTaggedThreads") {
            self.hide = hide == true;
        }
        if let Some(tags) = settings["hiddenThreadTags"].as_array() {
            let tags = tags.iter().filter_map(Value::as_str).map(str::trim);
            self.tags = tags.filter(|tag| !tag.is_empty()).map(Into::into).collect();
        }
    }

    fn providers(&mut self, providers: &Value) {
        let Some(providers) = providers.as_array() else {
            return;
        };
        let known = providers.iter().filter_map(|provider| {
            let id = provider["instanceId"].as_str()?;
            Some((id.into(), provider["driver"].as_str()?.to_string()))
        });
        self.drivers = known.collect();
    }
}

/// Qué hacer después de entregar algo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Seguir leyendo. `changed`: hay algo distinto para mostrar.
    Continue { changed: bool },
    /// Soltar la suscripción, esperar y volver a llamar a [`State::begin`].
    Restart(Duration),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    threads: Vec<Shell>,
    projects: HashMap<Arc<str>, String>,
    sequence: u64,
    cut: Option<Cut>,
    origin: Option<Origin>,
    /// Hay algo para mostrar: una copia guardada o un estado inicial.
    loaded: bool,

    #[serde(skip)]
    places: HashMap<Arc<str>, usize>,
    /// Hilos borrados desde el último estado inicial, y en qué secuencia.
    #[serde(skip)]
    removed: HashMap<Arc<str>, u64>,
    /// Sube con cada estado inicial. Cero: lo que hay es de la copia guardada.
    #[serde(skip)]
    generation: u64,
    #[serde(skip)]
    live: bool,
    #[serde(skip)]
    identity: Option<Identity>,
    #[serde(skip)]
    fresh: Fresh,
    /// La suscripción actual retoma y todavía no mandó un estado inicial propio.
    #[serde(skip)]
    resuming: bool,
    #[serde(skip)]
    retries: u32,
}

/// De dónde sale el próximo pedido.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Fresh {
    #[default]
    No,
    /// Acaba de llegar un estado inicial por HTTP, con la marca de sus proyectos.
    Http(Option<String>),
    /// El HTTP falló: que el estado inicial venga por el socket.
    Socket,
}

impl State {
    /// Prepara una copia recién leída del disco.
    pub fn restored(mut self) -> State {
        self.index();
        self
    }

    pub fn threads(&self) -> &[Shell] {
        &self.threads
    }

    pub fn thread(&self, id: &str) -> Option<&Shell> {
        self.places.get(id).map(|at| &self.threads[*at])
    }

    pub fn project(&self, id: &str) -> Option<&str> {
        self.projects.get(id).map(String::as_str)
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn cut(&self) -> Option<&Cut> {
        self.cut.as_ref()
    }

    pub fn removed(&self, id: &str) -> Option<u64> {
        self.removed.get(id).copied()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Al día con el servidor.
    pub fn is_live(&self) -> bool {
        self.live
    }

    fn index(&mut self) {
        let places = self.threads.iter().enumerate();
        self.places = places.map(|(at, shell)| (shell.id.clone(), at)).collect();
    }

    fn can_resume(&self, now: i64) -> bool {
        let (Some(origin), Some(identity)) = (&self.origin, &self.identity) else {
            return false;
        };
        let age = now - origin.at;
        self.loaded && origin.identity == *identity && (0..RESUME_MAX_AGE_MS).contains(&age)
    }

    /// Empieza un intento contra un servidor que ya dijo quién es.
    pub fn begin(&mut self, identity: Option<Identity>, now: i64) -> Request {
        self.live = false;
        self.identity = identity;
        let fresh = std::mem::take(&mut self.fresh);
        let held = fresh == Fresh::No && self.can_resume(now);
        let trims = self.identity.as_ref();
        let trims = [
            (
                "omitIdleSubagents",
                trims.is_some_and(|i| i.omit_idle_subagents),
            ),
            (
                "omitOlderSettled",
                trims.is_some_and(|i| i.omit_older_settled),
            ),
        ];
        let trims = trims.into_iter().filter(|(_, on)| *on);
        if fresh == Fresh::No && !held {
            let trims: String = trims.map(|(name, _)| format!("{name}=1&")).collect();
            return Request::Snapshot(format!(
                "/api/orchestration/shell?{trims}compactShell=1&compactIds=1"
            ));
        }
        let mut input = json!({
            "requestCompletionMarker": true, "compactShell": true, "compactIds": true,
            "acceptShellDeltas": true,
        });
        for (name, _) in trims {
            input[name] = true.into();
        }
        self.resuming = fresh != Fresh::Socket;
        if self.resuming {
            input["afterSequence"] = self.sequence.into();
        }
        if held {
            // Solo lo que ya se tenía puede rechazarse; si no, un rechazo se repetiría sin fin.
            input["httpSnapshotFallback"] = true.into();
        }
        if let Fresh::Http(Some(identities)) = fresh {
            input["knownProjectIdentities"] = identities.into();
        }
        Request::Subscribe(input)
    }

    /// Llegó el estado inicial por HTTP.
    pub fn snapshot(&mut self, body: &Value, now: i64) -> Next {
        if !self.install(body, body, now) {
            return self.snapshot_failed();
        }
        self.fresh = Fresh::Http(body["projectIdentities"].as_str().map(Into::into));
        Next::Continue { changed: true }
    }

    pub fn snapshot_failed(&mut self) -> Next {
        self.fresh = Fresh::Socket;
        Next::Continue { changed: false }
    }

    /// Cambia todo por un estado inicial. `marks` lleva las marcas del formato compacto.
    fn install(&mut self, marks: &Value, snapshot: &Value, now: i64) -> bool {
        let Some(sequence) = snapshot["snapshotSequence"].as_u64() else {
            return false;
        };
        let strings = Strings::read(marks.get("ids"));
        let compact = marks["compactShell"] == true;
        let list = |name: &str| snapshot[name].as_array().into_iter().flatten();
        self.threads = list("threads")
            .filter_map(|thread| Shell::read(thread, compact, &strings))
            .collect();
        self.projects = list("projects")
            .filter_map(|project| {
                let title = project["title"].as_str().unwrap_or("").to_string();
                Some((strings.get(&project["id"])?, title))
            })
            .collect();
        self.cut = Cut::read(&snapshot["olderSettled"], &strings);
        self.sequence = sequence;
        self.origin = self
            .identity
            .clone()
            .map(|identity| Origin { identity, at: now });
        self.loaded = true;
        self.removed.clear();
        self.generation += 1;
        self.index();
        true
    }

    /// Las filas siguen a la vista, pero no se retoma desde ellas.
    fn reload(&mut self, delay: Duration) -> Next {
        self.origin = None;
        self.live = false;
        Next::Restart(delay)
    }

    fn retry_delay(&mut self) -> Duration {
        let delay = resubscribe_delay(self.retries);
        self.retries += 1;
        delay
    }

    /// Se cortó la conexión: lo que hay sirve para retomar.
    pub fn lost(&mut self) {
        self.live = false;
    }

    /// El servidor rechazó o terminó la suscripción. Si no llegó a ponerla al día, desde cero.
    pub fn ended(&mut self) -> Next {
        let delay = self.retry_delay();
        if self.live {
            self.live = false;
            return Next::Restart(delay);
        }
        self.reload(delay)
    }

    /// Entrega lo que llegó, en orden.
    pub fn receive(&mut self, items: &[Value], now: i64) -> Next {
        self.retries = 0;
        let mut changed = false;
        for item in items {
            let kind = item["kind"].as_str().unwrap_or("");
            match kind {
                "snapshot" => {
                    // Con esta lista solo completa la identidad de los repositorios, que acá no se usa.
                    if item.get("resolvedRepositoryIdentityRoots").is_some() {
                        continue;
                    }
                    if !self.install(item, &item["snapshot"], now) {
                        return self.retry_from_zero();
                    }
                    self.resuming = false;
                    changed = true;
                }
                "synchronized" => {
                    if !self.loaded {
                        return self.retry_from_zero();
                    }
                    if let Some(through) = item["throughSequence"].as_u64()
                        && !self.live
                        && self.resuming
                    {
                        self.sequence = self.sequence.max(through);
                    }
                    // Una copia puesta al día vale tanto como un estado inicial.
                    self.generation = self.generation.max(1);
                    changed |= !self.live;
                    self.live = true;
                }
                "snapshot-required" => return self.reload(Duration::ZERO),
                _ => match self.apply(kind, item) {
                    Some(applied) => changed |= applied,
                    // Un cambio para un hilo que no está: falta algo.
                    None => return self.reload(Duration::ZERO),
                },
            }
        }
        Next::Continue { changed }
    }

    fn retry_from_zero(&mut self) -> Next {
        let delay = self.retry_delay();
        self.reload(delay)
    }

    /// `applyShellStreamEvent`. `Some(true)` si cambió algo a la vista.
    fn apply(&mut self, kind: &str, item: &Value) -> Option<bool> {
        let Some(sequence) = item["sequence"].as_u64() else {
            return Some(false);
        };
        if !self.loaded || sequence <= self.sequence {
            return Some(false);
        }
        let none = Strings::default();
        let active = item["location"] == "active";
        let changed = match kind {
            "project.updated" => {
                let project = &item["project"];
                let title = project["title"].as_str().unwrap_or("");
                match none.get(&project["id"]) {
                    Some(id) if self.projects.get(&id).is_none_or(|t| t != title) => {
                        self.projects.insert(id, title.to_string());
                        true
                    }
                    _ => false,
                }
            }
            "project.removed" => {
                let id = item["projectId"].as_str().unwrap_or("");
                self.projects.remove(id).is_some()
            }
            "thread.updated" => {
                let compact = item["compactShell"] == true;
                match Shell::read(&item["thread"], compact, &none) {
                    Some(shell) if active => self.put(shell),
                    Some(shell) => self.remove(&shell.id),
                    None => false,
                }
            }
            "thread.patched" => {
                let id = item["threadId"].as_str().unwrap_or("");
                if active {
                    let mut shell = self.thread(id)?.clone();
                    if let Some(patch) = item["patch"].as_object() {
                        shell.patch(patch, &none);
                    }
                    self.put(shell)
                } else {
                    self.remove(id)
                }
            }
            "thread.removed" => {
                let id = item["threadId"].as_str().unwrap_or("");
                self.removed.insert(id.into(), sequence);
                self.remove(id)
            }
            // Un tipo que esta versión no conoce, o solo el avance de la secuencia.
            _ => false,
        };
        self.sequence = sequence;
        Some(changed)
    }

    /// Reemplaza en su lugar, o agrega al final.
    fn put(&mut self, shell: Shell) -> bool {
        let Some(&at) = self.places.get(&shell.id) else {
            self.places.insert(shell.id.clone(), self.threads.len());
            self.threads.push(shell);
            return true;
        };
        let held = &mut self.threads[at];
        // Mientras trabaja, la fecha de modificación cambia con cada letra y no mueve nada.
        let quiet = shell.is_active() && {
            let updated = std::mem::replace(&mut held.updated, shell.updated);
            let same = *held == shell;
            held.updated = updated;
            same
        };
        let changed = !quiet && *held != shell;
        *held = shell;
        changed
    }

    fn remove(&mut self, id: &str) -> bool {
        let Some(at) = self.places.get(id).copied() else {
            return false;
        };
        self.threads.remove(at);
        self.index();
        true
    }

    /// Cambia cuando pueden cambiar los totales de Settled que cuenta el servidor
    /// (`olderSettledCountKey`).
    pub fn older_key(&self) -> Option<u64> {
        let before = self.cut.as_ref()?.before;
        let mut hasher = DefaultHasher::new();
        self.removed.values().max().hash(&mut hasher);
        let mut rows: Vec<_> = self
            .threads
            .iter()
            .filter(|shell| shell.is_listed())
            .map(|shell| (shell, shell.is_older_settled(before)))
            .filter(|(shell, older)| *older || shell.created < before)
            .map(|(shell, older)| (&shell.id, &shell.project, older))
            .collect();
        rows.sort_unstable();
        rows.hash(&mut hasher);
        Some(hasher.finish())
    }

    /// Los totales que contestó el servidor.
    pub fn set_counts(&mut self, counts: HashMap<Arc<str>, u64>) -> bool {
        match &mut self.cut {
            Some(cut) if cut.counts != counts => {
                cut.counts = counts;
                true
            }
            _ => false,
        }
    }

    /// Los ids de los hilos, para comprobar.
    pub fn ids(&self) -> HashSet<&str> {
        self.threads.iter().map(|shell| &*shell.id).collect()
    }
}
