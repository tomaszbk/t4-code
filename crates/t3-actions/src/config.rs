//! Lo que un servidor ofrece: proveedores, modelos y sus opciones, permisos, comandos y ajustes.
//!
//! Sigue a `subscribeServerConfig`. Reglas de `packages/client-runtime/src/state/
//! serverConfigProjection.ts` y `packages/contracts/src/{server,model}.ts` de T3 Code (MIT).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use t3_state::Link;
use t3_state::record::{flag, str_of, text};
use t3_wire::Canceller;

use crate::Failure;
use crate::server::Server;

const SUBSCRIBE: &str = "subscribeServerConfig";
/// Sin pedir nada optativo, para recibir siempre estados completos.
fn subscribe_input() -> Value {
    json!({ "omitKeybindings": true })
}

/// Qué puede hacer el agente sin preguntar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuntimeMode {
    /// Pregunta antes de cada comando y cambio de archivos.
    ApprovalRequired,
    /// Edita solo y pregunta por lo demás.
    AutoAcceptEdits,
    /// El proveedor aprueba lo rutinario; si no sabe, pregunta.
    Auto,
    FullAccess,
}

impl RuntimeMode {
    /// En el orden en que se muestran.
    pub const ALL: [RuntimeMode; 4] = [
        RuntimeMode::ApprovalRequired,
        RuntimeMode::AutoAcceptEdits,
        RuntimeMode::Auto,
        RuntimeMode::FullAccess,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeMode::ApprovalRequired => "approval-required",
            RuntimeMode::AutoAcceptEdits => "auto-accept-edits",
            RuntimeMode::Auto => "auto",
            RuntimeMode::FullAccess => "full-access",
        }
    }

    pub fn parse(s: &str) -> Option<RuntimeMode> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == s)
    }
}

/// Trabajar, o armar un plan primero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InteractionMode {
    #[default]
    Default,
    Plan,
}

impl InteractionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            InteractionMode::Default => "default",
            InteractionMode::Plan => "plan",
        }
    }
}

/// Un proveedor configurado en ese servidor. Puede haber dos del mismo tipo.
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    /// Con esto se lo elige (`claudeAgent`, `codex`, o el nombre propio).
    pub instance: String,
    /// El tipo: decide el ícono y las reglas.
    pub driver: String,
    pub name: String,
    pub enabled: bool,
    pub installed: bool,
    pub available: bool,
    /// `ready`, `warning`, `error`, `disabled`…
    pub status: String,
    /// Qué le pasa, si le pasa algo.
    pub message: Option<String>,
    /// `authenticated`, `unauthenticated` o `unknown`.
    pub auth: String,
    pub models: Vec<Model>,
    /// Los que acepta, en el orden en que se muestran. Nunca vacío.
    pub runtime_modes: Vec<RuntimeMode>,
    /// Mostrar el interruptor de planificar.
    pub plans: bool,
    pub commands: Vec<ProviderCommand>,
    pub skills: Vec<Skill>,
    /// Comandos y skills propios de una carpeta, que reemplazan a los generales.
    pub folders: Vec<FolderCatalog>,
    pub(crate) usage: Vec<Value>,
    /// Submodelos utilizables, para un proveedor con aviso.
    pub(crate) usable_groups: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FolderCatalog {
    pub cwd: String,
    pub commands: Vec<ProviderCommand>,
    pub skills: Vec<Skill>,
}

/// Un comando propio del agente. Se manda como texto: `/nombre argumentos`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCommand {
    pub name: String,
    pub description: String,
    /// Qué argumentos espera.
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub title: String,
    pub description: String,
    pub path: String,
    pub enabled: bool,
    /// `false`: solo la puede usar el agente.
    pub for_user: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub slug: String,
    pub name: String,
    pub short_name: Option<String>,
    pub aliases: Vec<String>,
    /// Para agrupar en la lista.
    pub group: Option<String>,
    pub is_default: bool,
    /// Los viejos van aparte.
    pub is_legacy: bool,
    pub is_custom: bool,
    /// Lo eligió el usuario y el servidor hoy no lo ofrece.
    pub is_missing: bool,
    pub options: Vec<ModelOption>,
}

/// Una opción de un modelo: esfuerzo, velocidad, ventana de contexto…
#[derive(Debug, Clone, PartialEq)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    /// `reasoning` o `mode`, cuando el servidor lo aclara.
    pub role: Option<String>,
    pub kind: OptionKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OptionKind {
    Select {
        choices: Vec<Choice>,
        current: Option<String>,
        /// Valores que no se mandan como opción: se escriben en el mensaje (`ultrathink`).
        in_prompt: Vec<String>,
    },
    Toggle {
        current: Option<bool>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub is_default: bool,
}

/// Todo lo que hace falta para dibujar el compositor de un servidor.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub environment: String,
    pub label: String,
    pub version: String,
    pub capabilities: Map<String, Value>,
    pub home: String,
    /// Dónde T3 crea los proyectos nuevos.
    pub new_projects_root: Option<String>,
    /// La carpeta de los chats sin proyecto.
    pub scratch_root: Option<String>,
    pub providers: Vec<Arc<Provider>>,
    /// Los ajustes tal como los manda el servidor.
    pub settings: Arc<Value>,
}

fn list<'a>(value: &'a Value, field: &str) -> impl Iterator<Item = &'a Value> {
    value[field].as_array().into_iter().flatten()
}

fn strings(value: &Value, field: &str) -> Vec<String> {
    list(value, field)
        .filter_map(|one| one.as_str().map(str::to_string))
        .collect()
}

fn owned(value: &Value, field: &str) -> Option<String> {
    text(value, field).map(str::to_string)
}

impl ModelOption {
    /// `None` si es de un tipo que esta versión no conoce: no se ofrece.
    pub fn read(value: &Value) -> Option<ModelOption> {
        let id = owned(value, "id")?;
        let kind = match str_of(value, "type") {
            "select" => OptionKind::Select {
                choices: list(value, "options")
                    .filter_map(|choice| {
                        let id = owned(choice, "id")?;
                        Some(Choice {
                            label: owned(choice, "label").unwrap_or_else(|| id.clone()),
                            id,
                            description: owned(choice, "description"),
                            is_default: flag(choice, "isDefault"),
                        })
                    })
                    .collect(),
                current: owned(value, "currentValue"),
                in_prompt: strings(value, "promptInjectedValues"),
            },
            "boolean" => OptionKind::Toggle {
                current: value["currentValue"].as_bool(),
            },
            _ => return None,
        };
        Some(ModelOption {
            label: owned(value, "label").unwrap_or_else(|| id.clone()),
            id,
            description: owned(value, "description"),
            role: owned(value, "role"),
            kind,
        })
    }
}

impl Model {
    fn read(value: &Value) -> Option<Model> {
        let slug = owned(value, "slug")?;
        Some(Model {
            name: owned(value, "name").unwrap_or_else(|| slug.clone()),
            slug,
            short_name: owned(value, "shortName"),
            aliases: strings(value, "aliases"),
            group: owned(value, "subProvider"),
            is_default: flag(value, "isDefault"),
            is_legacy: flag(value, "isLegacy"),
            is_custom: flag(value, "isCustom"),
            is_missing: false,
            options: list(&value["capabilities"], "optionDescriptors")
                .filter_map(ModelOption::read)
                .collect(),
        })
    }

    /// Uno que el servidor no describe.
    pub(crate) fn bare(slug: &str, name: &str, is_custom: bool) -> Model {
        Model {
            slug: slug.into(),
            name: name.into(),
            short_name: None,
            aliases: Vec::new(),
            group: None,
            is_default: false,
            is_legacy: false,
            is_custom,
            is_missing: !is_custom,
            options: Vec::new(),
        }
    }

    /// Uno escrito por el usuario en los ajustes: el nombre solo, o un objeto.
    pub(crate) fn custom(value: &Value) -> Option<Model> {
        let slug = value
            .as_str()
            .or_else(|| text(value, "slug"))
            .map(str::trim)
            .filter(|slug| !slug.is_empty())?;
        let name = text(value, "name").map(str::trim).filter(|n| !n.is_empty());
        Some(Model {
            options: list(&value["capabilities"], "optionDescriptors")
                .filter_map(ModelOption::read)
                .collect(),
            ..Model::bare(slug, name.unwrap_or(slug), true)
        })
    }
}

fn commands(value: &Value) -> Vec<ProviderCommand> {
    list(value, "slashCommands")
        .filter_map(|command| {
            let hint = owned(&command["input"], "hint");
            Some(ProviderCommand {
                name: owned(command, "name")?,
                description: owned(command, "description")
                    .or_else(|| hint.clone())
                    .unwrap_or_default(),
                hint,
            })
        })
        .collect()
}

fn skills(value: &Value) -> Vec<Skill> {
    list(value, "skills")
        .filter_map(|skill| {
            let name = owned(skill, "name")?;
            Some(Skill {
                title: owned(skill, "displayName").unwrap_or_else(|| name.clone()),
                name,
                description: owned(skill, "shortDescription")
                    .or_else(|| owned(skill, "description"))
                    .unwrap_or_default(),
                path: str_of(skill, "path").into(),
                enabled: flag(skill, "enabled"),
                for_user: skill["userInvocable"] != Value::Bool(false),
            })
        })
        .collect()
}

impl Provider {
    pub fn read(value: &Value) -> Option<Provider> {
        let instance = owned(value, "instanceId")?;
        let supported: Vec<RuntimeMode> = strings(value, "supportedRuntimeModes")
            .iter()
            .filter_map(|mode| RuntimeMode::parse(mode))
            .collect();
        Some(Provider {
            driver: str_of(value, "driver").into(),
            name: owned(value, "displayName").unwrap_or_else(|| instance.clone()),
            instance,
            enabled: flag(value, "enabled"),
            installed: flag(value, "installed"),
            available: str_of(value, "availability") != "unavailable",
            status: str_of(value, "status").into(),
            message: owned(value, "message"),
            auth: str_of(&value["auth"], "status").into(),
            models: list(value, "models").filter_map(Model::read).collect(),
            // Uno que no dice nada los acepta todos.
            runtime_modes: RuntimeMode::ALL
                .into_iter()
                .filter(|mode| supported.is_empty() || supported.contains(mode))
                .collect(),
            plans: flag(value, "showInteractionModeToggle"),
            commands: commands(value),
            skills: skills(value),
            folders: list(value, "workspaceSnapshots")
                .filter_map(|folder| {
                    Some(FolderCatalog {
                        cwd: owned(folder, "cwd")?,
                        commands: commands(folder),
                        skills: skills(folder),
                    })
                })
                .collect(),
            usage: list(&value["usageLimits"], "windows").cloned().collect(),
            usable_groups: list(value, "subProviders")
                .filter(|group| group["unavailableReason"].is_null())
                .filter_map(|group| owned(group, "name"))
                .collect(),
        })
    }

    /// `isProviderInstanceHealthy` de `providerInstances.ts`.
    pub fn is_healthy(&self) -> bool {
        self.enabled
            && self.available
            && match self.status.as_str() {
                "ready" => true,
                "warning" => self.models.iter().any(|model| {
                    model
                        .group
                        .as_ref()
                        .is_some_and(|group| self.usable_groups.contains(group))
                }),
                _ => false,
            }
    }

    /// El modo que va a correr de verdad: el pedido, o el primero que acepte.
    pub fn runtime_mode(&self, wanted: RuntimeMode) -> RuntimeMode {
        if self.runtime_modes.contains(&wanted) {
            wanted
        } else {
            self.runtime_modes.first().copied().unwrap_or(wanted)
        }
    }

    /// Los comandos y skills que valen en una carpeta.
    pub fn catalog(&self, cwd: Option<&str>) -> (&[ProviderCommand], &[Skill]) {
        match self.folders.iter().find(|f| Some(f.cwd.as_str()) == cwd) {
            Some(folder) => (&folder.commands, &folder.skills),
            None => (&self.commands, &self.skills),
        }
    }
}

impl Config {
    pub fn read(value: &Value) -> Config {
        let environment = &value["environment"];
        Config {
            environment: str_of(environment, "environmentId").into(),
            label: str_of(environment, "label").into(),
            version: str_of(environment, "serverVersion").into(),
            capabilities: environment["capabilities"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
            home: str_of(value, "homeDirectory").into(),
            new_projects_root: owned(value, "newProjectsRoot"),
            scratch_root: owned(value, "scratchWorkspaceRoot"),
            providers: list(value, "providers")
                .filter_map(Provider::read)
                .map(Arc::new)
                .collect(),
            settings: Arc::new(value["settings"].clone()),
        }
    }

    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.get(capability) == Some(&Value::Bool(true))
    }

    pub fn provider(&self, instance: &str) -> Option<&Arc<Provider>> {
        self.providers.iter().find(|p| p.instance == instance)
    }
}

/// Aplica un aviso de `subscribeServerConfig` sobre el último estado. `false` si no cambia nada que
/// se lea acá.
fn apply(raw: &mut Value, event: &Value) -> bool {
    let payload = &event["payload"];
    match str_of(event, "type") {
        "snapshot" => {
            *raw = event["config"].clone();
            true
        }
        // Los demás llegan después de un estado completo.
        _ if raw.is_null() => false,
        "providerStatuses" => {
            raw["providers"] = payload["providers"].clone();
            true
        }
        // No se piden, pero si llegan: cada uno reemplaza al suyo, y lo que falta queda igual.
        "providerStatusDeltas" => {
            for delta in list(payload, "providers") {
                let Some(all) = raw["providers"].as_array_mut() else {
                    return false;
                };
                let same = |one: &&mut Value| one["instanceId"] == delta["instanceId"];
                match all.iter_mut().find(same) {
                    Some(known) => {
                        let mut next = delta.clone();
                        for field in ["models", "slashCommands", "skills"] {
                            if next[field].is_null() {
                                next[field] = known[field].take();
                            }
                        }
                        *known = next;
                    }
                    None => all.push(delta.clone()),
                }
            }
            true
        }
        "settingsUpdated" => {
            raw["settings"] = payload["settings"].clone();
            true
        }
        _ => false,
    }
}

struct State {
    config: Option<Arc<Config>>,
    current: Option<Canceller>,
    stopped: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// La configuración de un servidor, siempre al día. Al soltarla deja de escuchar.
pub struct ConfigFeed(Arc<Shared>);

impl ConfigFeed {
    /// `wake` se llama desde otro hilo cuando cambia algo.
    pub fn open(link: Link, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                config: None,
                current: None,
                stopped: false,
            }),
            changed: Condvar::new(),
            wake: Box::new(wake),
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("t3-config".into())
            .spawn(move || follow(&link, &worker))?;
        Ok(ConfigFeed(shared))
    }

    /// La última conocida, aunque ahora no haya conexión.
    pub fn get(&self) -> Option<Arc<Config>> {
        self.0.lock().config.clone()
    }

    /// Espera la primera, o una que cumpla algo.
    pub fn wait(&self, limit: Duration, ok: impl Fn(&Config) -> bool) -> Option<Arc<Config>> {
        let until = Instant::now() + limit;
        let mut state = self.0.lock();
        loop {
            if let Some(config) = state.config.as_ref().filter(|config| ok(config)) {
                return Some(config.clone());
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

impl Drop for ConfigFeed {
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

fn follow(link: &Link, shared: &Shared) {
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
        let subscription = client.subscribe(SUBSCRIBE, &subscribe_input());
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
            if !apply(&mut raw, &event) {
                continue;
            }
            let next = Config::read(&raw);
            {
                let mut state = shared.lock();
                // Cada reconexión manda todo de nuevo, casi siempre igual.
                if state.config.as_deref() == Some(&next) {
                    continue;
                }
                state.config = Some(Arc::new(next));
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

impl Server {
    /// La configuración leída una vez, sin quedarse escuchando.
    pub fn config(&self) -> Result<Config, Failure> {
        Ok(Config::read(&self.read("server.getConfig", &json!({}))?))
    }

    /// Hace que un proveedor vuelva a mirar los comandos y skills de una carpeta. Llegan por
    /// [`ConfigFeed`].
    pub fn refresh_folder(&self, instance: &str, cwd: &str) -> Result<(), Failure> {
        self.read(
            "server.refreshProviders",
            &json!({ "instanceId": instance, "cwd": cwd }),
        )?;
        Ok(())
    }

    /// Modos de permisos que un proveedor no puede usar en una carpeta, con el motivo:
    /// `managed-settings`, `user-settings`, `project-settings` o `settings`.
    pub fn blocked_modes(
        &self,
        instance: &str,
        cwd: &str,
    ) -> Result<Vec<(RuntimeMode, String)>, Failure> {
        let found = self.read(
            "server.getProviderRuntimeModeLimits",
            &json!({ "instanceId": instance, "cwd": cwd }),
        )?;
        Ok(list(&found, "limits")
            .filter_map(|limit| {
                let mode = RuntimeMode::parse(str_of(limit, "mode"))?;
                Some((mode, str_of(limit, "reason").to_string()))
            })
            .collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn raw() -> Value {
        json!({
            "environment": { "environmentId": "e1", "label": "PC", "serverVersion": "0.1.17",
                "capabilities": { "threadStop": true, "otra": false } },
            "homeDirectory": "/home/u",
            "newProjectsRoot": "/home/u/t3/projects",
            "providers": [
                { "instanceId": "codex", "driver": "codex", "displayName": "Codex", "enabled": true,
                  "installed": true, "status": "ready", "auth": { "status": "authenticated" },
                  "showInteractionModeToggle": true,
                  "models": [
                    { "slug": "viejo", "name": "Viejo", "isLegacy": true },
                    { "slug": "nuevo", "name": "Nuevo", "aliases": ["n"], "isDefault": true,
                      "capabilities": { "optionDescriptors": [
                        { "id": "reasoningEffort", "label": "Reasoning", "type": "select",
                          "currentValue": "medium",
                          "options": [{ "id": "low", "label": "Low" },
                                      { "id": "medium", "label": "Medium", "isDefault": true }] },
                        { "id": "futura", "label": "?", "type": "slider" } ] } } ],
                  "slashCommands": [{ "name": "goal", "input": { "hint": "Objetivo" } }],
                  "skills": [{ "name": "s1", "path": "/s1", "enabled": true }] },
                { "instanceId": "claudeAgent", "driver": "claudeAgent", "displayName": "Claude",
                  "enabled": false, "installed": true, "status": "disabled",
                  "supportedRuntimeModes": ["full-access", "approval-required", "futuro"],
                  "models": [{ "slug": "opus", "name": "Opus", "isDefault": true,
                    "capabilities": { "optionDescriptors": [
                      { "id": "effort", "label": "Reasoning", "type": "select",
                        "options": [{ "id": "medium", "label": "Medium", "isDefault": true },
                                    { "id": "xhigh", "label": "Extra High" },
                                    { "id": "ultrathink", "label": "Ultrathink" }],
                        "promptInjectedValues": ["ultrathink"] },
                      { "id": "ultracode", "label": "Ultracode", "type": "boolean" },
                      { "id": "fastMode", "label": "Fast", "type": "boolean" } ] } }] }
            ],
            "settings": { "defaultModelSelection": null, "defaultRuntimeMode": "full-access",
                "providerInstances": {}, "projectSettingsOverrides": {} }
        })
    }

    #[test]
    fn lee_proveedores_y_opciones() {
        let config = Config::read(&raw());
        assert!(config.has("threadStop") && !config.has("otra") && !config.has("nada"));
        let codex = config.provider("codex").unwrap();
        // Una opción de un tipo desconocido no se ofrece, y no rompe.
        assert_eq!(codex.models[1].options.len(), 1);
        assert_eq!(codex.runtime_modes, RuntimeMode::ALL);
        assert_eq!(codex.commands[0].description, "Objetivo");
        let claude = config.provider("claudeAgent").unwrap();
        assert_eq!(
            claude.runtime_modes,
            [RuntimeMode::ApprovalRequired, RuntimeMode::FullAccess]
        );
        assert_eq!(
            claude.runtime_mode(RuntimeMode::Auto),
            RuntimeMode::ApprovalRequired
        );
        assert!(codex.is_healthy() && !claude.is_healthy());
    }

    #[test]
    fn aplica_los_avisos() {
        let mut state = Value::Null;
        let event = |kind: &str, payload: Value| json!({ "type": kind, "payload": payload });
        assert!(!apply(
            &mut state,
            &event("settingsUpdated", json!({ "settings": {} }))
        ));
        assert!(apply(
            &mut state,
            &json!({ "type": "snapshot", "config": raw() })
        ));
        assert!(!apply(&mut state, &event("algoNuevo", json!({}))));
        assert!(apply(
            &mut state,
            &event(
                "settingsUpdated",
                json!({ "settings": { "defaultRuntimeMode": "auto" } })
            )
        ));
        assert_eq!(state["settings"]["defaultRuntimeMode"], "auto");
        let delta = json!({ "providers": [{ "instanceId": "codex", "driver": "codex", "status": "error" }] });
        assert!(apply(&mut state, &event("providerStatusDeltas", delta)));
        let config = Config::read(&state);
        let codex = config.provider("codex").unwrap();
        assert_eq!((codex.status.as_str(), codex.models.len()), ("error", 2));
        assert_eq!(config.providers.len(), 2);
    }

    #[test]
    fn catalogo_por_carpeta() {
        let mut value = raw();
        value["providers"][0]["workspaceSnapshots"] =
            json!([{ "cwd": "/p", "slashCommands": [], "skills": [] }]);
        let config = Config::read(&value);
        let codex = config.provider("codex").unwrap();
        assert_eq!(codex.catalog(Some("/p")).1.len(), 0);
        assert_eq!(codex.catalog(Some("/q")).1.len(), 1);
        assert_eq!(codex.catalog(None).0.len(), 1);
    }
}
