//! Los proveedores de un servidor en Settings: cuáles hay, cómo están, qué se les puede cambiar y sus
//! modelos.
//!
//! Portado de T3 Code (MIT): `apps/web/src/components/settings/{ProviderSettingsPanel,
//! ProviderInstanceCard,ProviderModelsSection,AddProviderInstanceDialog}.tsx`, `providerStatus.ts`,
//! `packages/client-runtime/src/providerInstanceIds.ts` y los esquemas de `packages/contracts/src/
//! settings.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value, json};
use t3_state::record::{str_of, text};

use crate::config::{Config, Model, Provider};
use crate::failure::Failure;
use crate::feed::{Feed, Source};
use crate::selection::DRIVERS;
use crate::server::Server;

/// Los que vienen con su lugar aunque nadie los haya tocado.
const ALWAYS: [&str; 2] = ["codex", "claudeAgent"];
pub const ACP: &str = "acpRegistry";
const MAX_MODEL: usize = 256;

pub fn driver_name(driver: &str) -> &str {
    match driver {
        "codex" => "Codex",
        "claudeAgent" => "Claude",
        "antigravity" => "Antigravity",
        ACP => "ACP agent",
        other => other,
    }
}

/// Un proveedor en la lista, esté configurado o como viene.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub instance: String,
    pub driver: String,
    /// Lo guardado, con todo lo que esta versión no conoce. Se manda entero al cambiar algo.
    pub saved: Value,
    /// El que trae T3: no se borra, se vuelve a como viene.
    pub is_default: bool,
    pub is_changed: bool,
    pub enabled: bool,
    /// Lo que averiguó el servidor. `None` si todavía no lo miró.
    pub live: Option<Arc<Provider>>,
}

impl Row {
    pub fn name(&self) -> &str {
        text(&self.saved, "displayName")
            .or(self.live.as_ref().map(|p| p.name.as_str()))
            .unwrap_or(driver_name(&self.driver))
    }

    pub fn config(&self, key: &str) -> &Value {
        &self.saved["config"][key]
    }

    /// Lo guardado con un campo cambiado. Con `None` queda sin elegir.
    pub fn with(&self, key: &str, value: Option<Value>) -> Value {
        let mut next = self.saved.clone();
        put(&mut next, key, value);
        next
    }

    pub fn with_config(&self, key: &str, value: Option<Value>) -> Value {
        let mut next = self.saved.clone();
        if !next["config"].is_object() {
            next["config"] = json!({});
        }
        put(&mut next["config"], key, value);
        next
    }

    /// Lo instala y lo mantiene T3: no tiene un programa que elegir.
    pub fn is_managed(&self) -> bool {
        self.driver == "codex" && self.config("setupMode") == "managed"
    }

    /// Lo que se le puede cambiar tal como está.
    pub fn fields(&self) -> impl Iterator<Item = &'static Field> {
        let all = fields(&self.driver).iter();
        all.filter(|f| match (f.when, f.key) {
            (Some((key, values)), _) => {
                values.contains(&self.config(key).as_str().unwrap_or(""))
                    || (self.config(key).is_null() && values.contains(&""))
            }
            (None, "binaryPath" | "homePath" | "shadowHomePath") => !self.is_managed(),
            _ => true,
        })
    }

    /// Los que escribió el usuario, tal como están guardados.
    fn typed(&self) -> Vec<Value> {
        let all = self.config("customModels").as_array();
        all.cloned().unwrap_or_default()
    }

    /// Con un modelo más escrito a mano, o por qué no se puede.
    pub fn with_model(&self, slug: &str) -> Result<Value, String> {
        let slug = slug.trim();
        if slug.is_empty() {
            return Err("Enter a model slug.".into());
        }
        if slug.encode_utf16().count() > MAX_MODEL {
            return Err(format!(
                "Model slugs must be {MAX_MODEL} characters or less."
            ));
        }
        let live = self.live.iter().flat_map(|p| &p.models);
        if live.clone().any(|m| !m.is_custom && m.slug == slug) {
            return Err("That model is already built in.".into());
        }
        let mut typed = self.typed();
        let known = |one: &Value| Model::custom(one).is_some_and(|m| m.slug == slug);
        if typed.iter().any(known) {
            return Err("That custom model is already saved.".into());
        }
        typed.push(slug.into());
        Ok(self.with_config("customModels", Some(typed.into())))
    }

    pub fn without_model(&self, slug: &str) -> Value {
        let mut typed = self.typed();
        typed.retain(|one| Model::custom(one).is_none_or(|m| m.slug != slug));
        self.with_config("customModels", Some(typed.into()))
    }

    /// Agregar modelos a mano. A Antigravity no se le puede.
    pub fn takes_models(&self) -> bool {
        self.driver != "antigravity"
    }

    /// Qué lee T3 si se le deja ver el consumo (`UsageAccessReads`).
    pub fn usage_reads(&self) -> Option<&'static str> {
        Some(match self.driver.as_str() {
            "claudeAgent" => {
                "Reads its session history, and its sign-in to match limits to your account and ask \
                 Anthropic for your reset credits."
            }
            "antigravity" => {
                "Reads its conversation history, and its sign-in to ask Google for your limits."
            }
            "codex" => "Reads its session history.",
            _ => return None,
        })
    }
}

fn put(object: &mut Value, key: &str, value: Option<Value>) {
    let Some(object) = object.as_object_mut() else {
        return;
    };
    match value {
        Some(value) => object.insert(key.into(), value),
        None => object.remove(key),
    };
}

/// `resolveProviderInstanceEnabled`.
pub(crate) fn is_on(saved: &Value) -> bool {
    let (outer, inner) = (
        saved["enabled"].as_bool(),
        saved["config"]["enabled"].as_bool(),
    );
    if outer == Some(false) || inner == Some(false) {
        return false;
    }
    outer
        .or(inner)
        .unwrap_or(str_of(saved, "driver") != "antigravity")
}

/// Un modelo en la lista de un proveedor.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRow {
    pub model: Model,
    pub favorite: bool,
    /// No se ofrece al elegir modelo.
    pub hidden: bool,
    /// En qué grupo está. No es lo mismo que `hidden` en uno recién tocado, que no se mueve.
    pub group: Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Favorites,
    All,
    Hidden,
}

impl Config {
    /// Los que se muestran en Settings, juntos por tipo y primero el que trae T3.
    pub fn provider_rows(&self) -> Vec<Row> {
        let empty = Map::new();
        let saved = self.settings["providerInstances"]
            .as_object()
            .unwrap_or(&empty);
        let row = |instance: &str, driver: &str, own: Option<&Value>| {
            let is_default = instance == driver;
            let value = own.cloned().unwrap_or(json!({ "driver": driver }));
            Row {
                enabled: is_on(&value),
                saved: value,
                is_default,
                is_changed: is_default && own.is_some(),
                live: self
                    .providers
                    .iter()
                    .find(|p| p.instance == instance)
                    .cloned(),
                instance: instance.into(),
                driver: driver.into(),
            }
        };
        let mut rows = Vec::new();
        for driver in DRIVERS {
            let own = saved.get(driver).filter(|v| str_of(v, "driver") == driver);
            let taken = own.is_none() && saved.contains_key(driver);
            if own.is_some() || (ALWAYS.contains(&driver) && !taken) {
                rows.push(row(driver, driver, own));
            }
            let others = saved
                .iter()
                .filter(|(id, v)| *id != driver && str_of(v, "driver") == driver);
            rows.extend(others.map(|(id, v)| row(id, driver, Some(v))));
        }
        rows
    }

    /// Todos los modelos de un proveedor: favoritos, los que se ofrecen y los que no. `held` deja en su
    /// grupo a los recién tocados: dice si estaban escondidos.
    pub fn model_rows(&self, row: &Row, held: &HashMap<String, bool>) -> Vec<ModelRow> {
        let live = row.live.iter().flat_map(|p| &p.models);
        let mut all: Vec<Model> = live.clone().filter(|m| !m.is_custom).cloned().collect();
        for one in row.typed().iter().filter_map(Model::custom) {
            if !all.iter().any(|m| m.slug == one.slug) {
                let known = live.clone().find(|m| m.is_custom && m.slug == one.slug);
                all.push(match known {
                    Some(known) if one.options.is_empty() => Model {
                        name: one.name,
                        ..known.clone()
                    },
                    _ => one,
                });
            }
        }
        let favorites: HashSet<String> = self
            .favorites()
            .into_iter()
            .filter(|(instance, _)| *instance == row.instance)
            .map(|(_, model)| model)
            .collect();
        // Uno que hoy no se ofrece igual tiene que poder dejar de ser favorito.
        let mut lost: Vec<&String> = favorites
            .iter()
            .filter(|slug| !all.iter().any(|m| m.slug == **slug))
            .collect();
        lost.sort();
        all.extend(lost.into_iter().map(|slug| Model::bare(slug, slug, false)));
        let preferences = &self.settings["providerModelPreferences"][&row.instance];
        let listed = |field: &str, slug: &str| {
            let all = preferences[field].as_array()?;
            all.iter().position(|one| one == slug)
        };
        let mut rows: Vec<ModelRow> = all
            .into_iter()
            .map(|model| {
                let favorite = favorites.contains(&model.slug);
                let hidden = !model.is_custom && listed("hiddenModels", &model.slug).is_some();
                let placed = held.get(&model.slug).copied().unwrap_or(hidden);
                ModelRow {
                    group: match (favorite, placed && !model.is_custom) {
                        (true, _) => Group::Favorites,
                        (_, true) => Group::Hidden,
                        _ => Group::All,
                    },
                    model,
                    favorite,
                    hidden,
                }
            })
            .collect();
        rows.sort_by_key(|r| {
            let order = listed("modelOrder", &r.model.slug).unwrap_or(usize::MAX);
            (r.group, order)
        });
        rows
    }

    /// Un id libre para uno nuevo (`deriveAvailableInstanceId`).
    pub fn free_instance(&self, driver: &str, label: &str) -> String {
        let slug = slug(label);
        let base = match (slug.as_str(), driver) {
            ("", ACP) => format!("{driver}_custom"),
            ("", _) => driver.to_owned(),
            _ if label.trim() == driver_name(driver) && driver != ACP => driver.to_owned(),
            (slug, _) => format!("{driver}_{slug}"),
        };
        let saved = &self.settings["providerInstances"];
        let taken = |id: &str| ALWAYS.contains(&id) || saved.get(id).is_some();
        let numbered = (2..).map(|n| {
            let end = format!("_{n}");
            format!("{}{end}", &base[..base.len().min(64 - end.len())])
        });
        std::iter::once(base.clone())
            .chain(numbered)
            .find(|id| !taken(id))
            .expect("los números no se terminan")
    }
}

/// `slugifyLabel`: solo letras sin acento y números.
fn slug(label: &str) -> String {
    let mut out = String::new();
    for c in label.trim().to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            _ if out.is_empty() || out.ends_with('_') => {}
            _ => out.push('_'),
        }
    }
    let mut out = out.trim_end_matches('_').to_owned();
    out.truncate(48);
    out
}

/// Cómo está, en una línea, y qué más se sabe (`getProviderSummary`).
pub fn summary(provider: Option<&Provider>) -> (String, Option<String>) {
    let Some(p) = provider else {
        return (
            "Checking provider status".into(),
            Some(
                "Waiting for the server to report installation and authentication details.".into(),
            ),
        );
    };
    let said = |or: &str| Some(p.message.clone().unwrap_or_else(|| or.to_owned()));
    let signed = |dice: &str| match p.plan.as_deref().or(p.auth_type.as_deref()) {
        Some(plan) => format!("{dice} \u{b7} {plan}"),
        None => dice.to_owned(),
    };
    if !p.enabled || p.status == "disabled" {
        let or = "This provider is installed but disabled for new sessions.";
        return ("Disabled".into(), said(or));
    }
    if !p.installed {
        return ("Not found".into(), said("CLI not detected on PATH."));
    }
    if p.auth == "unauthenticated" {
        return (signed("Not authenticated"), p.message.clone());
    }
    // Lo que se mira de Antigravity es si está instalado, no si entró a su cuenta.
    let personal = matches!(
        p.auth_type.as_deref(),
        None | Some("oauth-personal" | "oauth-business")
    );
    if p.driver == "antigravity" && p.status == "warning" && p.auth == "unknown" && personal {
        return (
            "Installed \u{b7} Sign-in not checked".into(),
            p.message.clone(),
        );
    }
    match p.status.as_str() {
        "warning" => {
            let or = "The provider is installed, but the server could not fully verify it.";
            ("Needs attention".into(), said(or))
        }
        "error" => (
            "Unavailable".into(),
            said("The provider failed its startup checks."),
        ),
        _ if p.auth == "authenticated" => (signed("Authenticated"), p.message.clone()),
        _ => ("Available".into(), p.message.clone()),
    }
}

/// `getProviderVersionLabel`.
pub fn version_label(version: &str) -> String {
    if let Some(rest) = version.strip_prefix("agy_acp_server_") {
        let day = rest.split('_').next().unwrap_or("");
        if day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit()) {
            return format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]);
        }
    }
    match version.starts_with(|c: char| c.is_ascii_digit()) {
        true => format!("v{version}"),
        false => version.to_owned(),
    }
}

/// Una versión más nueva que se puede instalar de un toque.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Update {
    pub latest: Option<String>,
    /// El servidor la está poniendo ahora.
    pub running: bool,
    /// Por qué no se pudo la última vez.
    pub problem: Option<String>,
}

impl Update {
    /// `isProviderSettingsUpdateCandidate`.
    pub(crate) fn read(value: &Value) -> Option<Update> {
        let advisory = &value["versionAdvisory"];
        let state = &value["updateState"];
        let running = matches!(str_of(state, "status"), "queued" | "running");
        let unusable = matches!(
            str_of(&value["compatibilityAdvisory"], "latestVersionStatus"),
            "broken" | "unsupported"
        );
        let newer = str_of(advisory, "status") == "behind_latest"
            && advisory["canUpdate"] == true
            && value["enabled"] == true
            && !unusable;
        (newer || running).then(|| Update {
            latest: text(advisory, "latestVersion").map(str::to_owned),
            running,
            problem: (str_of(state, "status") == "failed").then(|| {
                text(state, "message")
                    .unwrap_or("The update failed.")
                    .to_owned()
            }),
        })
    }
}

// ---- lo que se puede cambiar de cada uno ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    /// Se guarda aparte y no vuelve.
    Secret,
    /// Argumentos: se escriben en una línea y se guardan en una lista.
    Args,
    /// La primera es la que vale si no se eligió.
    Choice(&'static [(&'static str, &'static str)]),
}

#[derive(Debug, PartialEq)]
pub struct Field {
    pub key: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    /// Lo que vale vacío.
    pub empty: &'static str,
    pub kind: Kind,
    /// Solo si otro vale una de estas; `""` es sin elegir.
    pub when: Option<(&'static str, &'static [&'static str])>,
}

const fn field(
    key: &'static str,
    title: &'static str,
    detail: &'static str,
    empty: &'static str,
) -> Field {
    Field {
        key,
        title,
        detail,
        empty,
        kind: Kind::Text,
        when: None,
    }
}

const REGISTRY: Option<(&str, &[&str])> = Some(("source", &["", "registry"]));
const LOCAL: Option<(&str, &[&str])> = Some(("source", &["local"]));
const CLOUD: Option<(&str, &[&str])> = Some(("authMethod", &["oauth-business", "agent-platform"]));

static CODEX: [Field; 4] = [
    field(
        "binaryPath",
        "Binary path",
        "Path to the Codex binary used by this instance.",
        "codex",
    ),
    field(
        "homePath",
        "CODEX_HOME path",
        "Custom Codex home and config directory.",
        "~/.codex",
    ),
    field(
        "shadowHomePath",
        "Shadow home path",
        "Account-specific Codex home. Keeps auth.json separate while sharing state from CODEX_HOME.",
        "~/.codex-t3/personal",
    ),
    field(
        "launchArgs",
        "Launch arguments",
        "Additional CLI arguments passed to codex app-server on session start.",
        "",
    ),
];
static CLAUDE: [Field; 5] = [
    field(
        "binaryPath",
        "Binary path",
        "Path to the Claude binary used by this instance.",
        "claude",
    ),
    field(
        "homePath",
        "CLAUDE_CONFIG_DIR path",
        "Custom Claude home and config directory. Keeps .claude.json and .claude separate.",
        "~/.claude",
    ),
    field(
        "autoCompactWindow",
        "Auto-compact after",
        "Compact after 100,000 to 1,000,000 tokens. Leave empty to use Claude's default.",
        "e.g. 300000",
    ),
    Field {
        kind: Kind::Choice(&[
            ("default", "Use default"),
            ("onReturn", "When you return"),
            ("beforeCacheExpires", "Before the cache expires (beta)"),
            ("off", "Never"),
        ]),
        ..field(
            "idleCompaction",
            "Compact idle threads",
            "When to compact an idle thread over 200,000 tokens. Overrides the default in Threads.",
            "",
        )
    },
    field(
        "launchArgs",
        "Launch arguments",
        "Additional CLI arguments passed on session start.",
        "e.g. --chrome",
    ),
];
static ANTIGRAVITY: [Field; 5] = [
    Field {
        kind: Kind::Choice(&[
            ("oauth-personal", "Google account"),
            ("oauth-business", "Gemini Enterprise"),
            ("gemini-api-key", "Gemini API key"),
            ("agent-platform", "Agent Platform (Vertex AI)"),
        ]),
        ..field(
            "authMethod",
            "Sign-in method",
            "Google account and Gemini Enterprise use your existing plan. Gemini API key and Agent \
             Platform charge per use to your key or Google Cloud project.",
            "",
        )
    },
    Field {
        kind: Kind::Secret,
        when: Some(("authMethod", &["gemini-api-key", "agent-platform"])),
        ..field(
            "apiKey",
            "API key",
            "Gemini or Vertex AI express key. Stored separately on the host.",
            "Optional",
        )
    },
    Field {
        when: CLOUD,
        ..field(
            "gcpProject",
            "GCP project",
            "Required for Gemini Enterprise. Agent Platform uses it when no API key is set.",
            "my-project-id",
        )
    },
    Field {
        when: CLOUD,
        ..field(
            "gcpLocation",
            "GCP location",
            "Region for Gemini Enterprise or Agent Platform.",
            "us-central1",
        )
    },
    field(
        "binaryPath",
        "Binary path",
        "Custom ACP executable. Leave empty to select automatically.",
        "Automatic",
    ),
];
static AGENT: [Field; 5] = [
    Field {
        when: REGISTRY,
        ..field(
            "agentId",
            "Registry agent ID",
            "Agent identifier from the official ACP Registry, for example 'devin'.",
            "devin",
        )
    },
    Field {
        when: REGISTRY,
        ..field(
            "commandPath",
            "Executable override",
            "Overrides the registry's executable while keeping its arguments and environment.",
            "Registry default",
        )
    },
    Field {
        when: REGISTRY,
        ..field(
            "authMethodId",
            "Authentication method",
            "Optional ACP authentication method ID. By default, the first agent-managed method is \
             selected.",
            "auto",
        )
    },
    Field {
        when: LOCAL,
        ..field(
            "commandPath",
            "Executable",
            "The ACP agent to run on this environment.",
            "my-agent",
        )
    },
    Field {
        when: LOCAL,
        kind: Kind::Args,
        ..field(
            "commandArgs",
            "Arguments",
            "Use quotes for arguments with spaces.",
            "--acp",
        )
    },
];

pub fn fields(driver: &str) -> &'static [Field] {
    match driver {
        "codex" => &CODEX,
        "claudeAgent" => &CLAUDE,
        "antigravity" => &ANTIGRAVITY,
        ACP => &AGENT,
        _ => &[],
    }
}

impl Field {
    /// Lo guardado, como se escribe.
    pub fn shown(&self, value: &Value) -> String {
        match self.kind {
            Kind::Secret => String::new(),
            Kind::Args => {
                let all = value.as_array().into_iter().flatten();
                let all: Vec<_> = all.filter_map(Value::as_str).map(quoted).collect();
                all.join(" ")
            }
            Kind::Choice(all) => value.as_str().unwrap_or(all[0].0).to_owned(),
            Kind::Text => value.as_str().unwrap_or("").to_owned(),
        }
    }

    /// Lo escrito, como se guarda; `None` es sin elegir. `Err` dice por qué no vale.
    pub fn parse(&self, typed: &str) -> Result<Option<Value>, String> {
        let typed = typed.trim();
        if self.key == "autoCompactWindow" && !typed.is_empty() {
            let tokens = typed.parse::<u32>().ok();
            if !tokens.is_some_and(|n| (100_000..=1_000_000).contains(&n)) {
                return Err("Enter a number from 100000 to 1000000.".into());
            }
        }
        if self.kind == Kind::Args {
            return Ok(Some(split(typed).into()));
        }
        // Vacío no es lo mismo que sin elegir para estos dos (`clearWhenEmpty: "persist"`).
        let keeps =
            self.key == "agentId" || (self.key == "binaryPath" && self.empty == "Automatic");
        Ok((keeps || !typed.is_empty()).then(|| typed.into()))
    }
}

fn quoted(one: &str) -> String {
    match one.is_empty() || one.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\\')) {
        true => format!("\"{}\"", one.replace('\\', "\\\\").replace('"', "\\\"")),
        false => one.to_owned(),
    }
}

/// Separa por espacios; entre comillas dobles, `\` deja pasar la comilla.
fn split(line: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut one: Option<String> = None;
    let mut inside = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                inside = !inside;
                one.get_or_insert_default();
            }
            '\\' if inside => one.get_or_insert_default().extend(chars.next()),
            c if c.is_whitespace() && !inside => all.extend(one.take()),
            c => one.get_or_insert_default().push(c),
        }
    }
    all.extend(one);
    all
}

// ---- pedirle cosas al servidor ----

/// Un agente del registro oficial de ACP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
}

/// Los que ya tienen su propio lugar.
const OWN_AGENTS: [&str; 3] = ["codex-acp", "claude-acp", "antigravity-acp"];

impl Server {
    fn mutate(&self, mutation: Value) -> Value {
        json!({ "patch": {}, "providerInstanceMutation": mutation })
    }

    /// Guarda uno entero. Devuelve los ajustes como quedaron. Repetirlo no hace nada.
    pub fn save_provider(&self, instance: &str, saved: &Value) -> Result<Value, Failure> {
        let payload = self.mutate(json!({
            "operation": "upsert", "instanceId": instance, "instance": saved }));
        self.read("server.updateSettings", &payload)
    }

    pub fn create_provider(&self, instance: &str, saved: &Value) -> Result<Value, Failure> {
        let payload = self.mutate(json!({
            "operation": "create", "instanceId": instance, "instance": saved }));
        self.once("server.updateSettings", &payload)
    }

    /// Lo borra, o lo vuelve a como viene si es de los que trae T3.
    pub fn remove_provider(&self, instance: &str) -> Result<Value, Failure> {
        let payload = self.mutate(json!({ "operation": "remove", "instanceId": instance }));
        self.read("server.updateSettings", &payload)
    }

    /// Cambia algo de los modelos: `setModelsHidden`, `setModelFavorites` o `setProviderModelOrder`.
    pub fn patch_models(&self, patch: &Value) -> Result<Value, Failure> {
        self.read("server.updateSettings", &json!({ "patch": patch }))
    }

    /// Vuelve a mirar todos, con sus modelos. Lo nuevo llega por [`ConfigFeed`](crate::ConfigFeed).
    pub fn refresh_providers(&self) -> Result<(), Failure> {
        let payload = json!({ "refreshModels": true, "reloadSecrets": true });
        self.read("server.refreshProviders", &payload).map(|_| ())
    }

    pub fn update_provider(&self, driver: &str, instance: &str) -> Result<(), Failure> {
        let payload = json!({ "provider": driver, "instanceId": instance });
        self.once("server.updateProvider", &payload).map(|_| ())
    }

    /// Los agentes del registro que andan en esa computadora. Sin nada escrito, todos.
    pub fn search_agents(&self, query: &str) -> Result<Vec<Agent>, Failure> {
        let query: String = query.trim().chars().take(100).collect();
        let found = self.read("server.searchAcpRegistry", &json!({ "query": query }))?;
        let all = found["agents"].as_array().into_iter().flatten();
        Ok(all
            .map(|one| Agent {
                id: str_of(one, "id").into(),
                name: str_of(one, "name").into(),
                version: str_of(one, "version").into(),
                description: str_of(one, "description").into(),
            })
            .filter(|one| !OWN_AGENTS.contains(&one.id.as_str()))
            .collect())
    }

    /// Lo deja listo para usar: puede bajar un programa.
    pub fn prepare_agent(&self, id: &str) -> Result<String, Failure> {
        let payload = json!({ "agentId": id });
        let done = self.once("server.prepareAcpRegistryAgent", &payload)?;
        Ok(text(&done, "agentId").unwrap_or(id).to_owned())
    }

    /// Sigue cómo va la entrada a la cuenta de un proveedor.
    pub fn watch_sign_in(
        &self,
        instance: &str,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<SignInFeed> {
        let source = Source {
            method: "provider.auth.subscribe",
            input: json!({ "instanceId": instance }),
            apply: |state, event| {
                *state = event.clone();
                true
            },
            read: SignIn::read,
        };
        Feed::open(self.link().clone(), source, wake)
    }

    /// `local`: el servidor corre en esta misma computadora y puede recibir la vuelta del navegador.
    pub fn sign_in(&self, instance: &str, local: bool) -> Result<(), Failure> {
        let mode = if local { "server" } else { "client" };
        let payload = json!({ "instanceId": instance, "callbackMode": mode });
        self.once("provider.auth.start", &payload)
            .map(|_| ())
            .map_err(Failure::sealed)
    }

    /// Lo que se copió del navegador: un código o la dirección donde terminó.
    pub fn finish_sign_in(&self, instance: &str, flow: &str, back: &str) -> Result<(), Failure> {
        let payload = json!({
            "instanceId": instance, "flowId": flow, "callbackUrl": back.trim() });
        self.once("provider.auth.complete", &payload)
            .map(|_| ())
            .map_err(Failure::sealed)
    }

    /// Acepta abrir la página de un agente que lo pregunta antes.
    pub fn accept_sign_in(
        &self,
        instance: &str,
        flow: &str,
        interaction: &str,
    ) -> Result<(), Failure> {
        let payload = json!({
            "instanceId": instance, "flowId": flow, "interactionId": interaction,
            "response": { "type": "browser", "action": "accept" } });
        self.once("provider.auth.respond", &payload).map(|_| ())
    }

    pub fn cancel_sign_in(&self, instance: &str, flow: &str) -> Result<(), Failure> {
        let payload = json!({ "instanceId": instance, "flowId": flow });
        self.once("provider.auth.cancel", &payload).map(|_| ())
    }

    pub fn sign_out(&self, instance: &str) -> Result<(), Failure> {
        let payload = json!({ "instanceId": instance });
        self.once("provider.auth.logout", &payload).map(|_| ())
    }
}

pub type SignInFeed = Feed<SignIn>;

/// Cómo va la entrada a una cuenta. No muestra direcciones: llevan un código adentro.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SignIn {
    /// `idle`, `starting`, `waiting`, `verifying`, `succeeded`, `failed` o `cancelled`.
    pub phase: String,
    pub flow: Option<String>,
    pub message: Option<String>,
    /// La página para entrar.
    pub url: Option<String>,
    pub ask: Ask,
}

/// Qué le falta a la persona.
#[derive(Clone, PartialEq, Eq, Default)]
pub enum Ask {
    #[default]
    Nothing,
    /// Abrir la página. `back`: después se pega acá lo que devuelve. `consent`: hay que avisar antes.
    Browser { back: bool, consent: Option<String> },
    /// Escribir este código en la página.
    Code(String),
    /// Una terminal o un formulario: acá no se puede.
    Elsewhere,
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SignIn({})", self.phase)
    }
}

impl SignIn {
    fn read(value: &Value) -> SignIn {
        let own = |value: &Value, key: &str| text(value, key).map(str::to_owned);
        let asked = &value["interaction"];
        let web = |url: &String| url.starts_with("https://") || url.starts_with("http://");
        let url = own(asked, "url").or(own(value, "authorizationUrl"));
        let url = url.filter(web);
        SignIn {
            phase: str_of(value, "phase").into(),
            flow: own(value, "flowId"),
            message: own(value, "message"),
            ask: match str_of(asked, "type") {
                "browser" => Ask::Browser {
                    back: asked["acceptsCallback"] == true,
                    consent: (asked["requiresConsent"] == true)
                        .then(|| str_of(asked, "id").to_owned()),
                },
                "deviceCode" => Ask::Code(str_of(asked, "userCode").into()),
                "terminal" | "credentials" => Ask::Elsewhere,
                _ if url.is_some() => Ask::Browser {
                    back: true,
                    consent: None,
                },
                _ => Ask::Nothing,
            },
            url,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self.phase.as_str(), "starting" | "waiting" | "verifying")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::raw;

    fn config(settings: Value) -> Config {
        let mut raw = raw();
        for (key, value) in settings.as_object().unwrap() {
            raw["settings"][key] = value.clone();
        }
        Config::read(&raw)
    }

    #[test]
    fn los_que_vienen_y_los_agregados() {
        let c = config(json!({ "providerInstances": {
            "codex_trabajo": { "driver": "codex", "displayName": "Trabajo", "futuro": 1 },
            "antigravity": { "driver": "antigravity" },
            "claudeAgent": { "driver": "claudeAgent", "config": { "enabled": false } },
            "raro": { "driver": "cursor" } } }));
        let rows = c.provider_rows();
        let vistos: Vec<_> = rows
            .iter()
            .map(|r| (r.instance.as_str(), r.name(), r.enabled, r.is_changed))
            .collect();
        assert_eq!(
            vistos,
            [
                ("codex", "Codex", true, false),
                ("codex_trabajo", "Trabajo", true, false),
                ("claudeAgent", "Claude", false, true),
                ("antigravity", "Antigravity", false, true),
            ]
        );
        // Lo que no se conoce se conserva.
        let nuevo = rows[1].with_config("homePath", Some("~/x".into()));
        assert_eq!(
            (&nuevo["futuro"], &nuevo["config"]["homePath"]),
            (&json!(1), &json!("~/x"))
        );
        assert_eq!(rows[1].with("displayName", None).get("displayName"), None);
    }

    #[test]
    fn los_modelos_y_sus_grupos() {
        let c = config(json!({
            "providerInstances": { "codex": { "driver": "codex",
                "config": { "customModels": ["mio"] } } },
            "favorites": [{ "provider": "codex", "model": "perdido" }],
            "providerModelPreferences": { "codex": { "hiddenModels": ["viejo", "mio"],
                "modelOrder": ["mio", "nuevo"] } } }));
        let row = &c.provider_rows()[0];
        let ver = |held: &HashMap<String, bool>| -> Vec<(String, bool, Group)> {
            let all = c.model_rows(row, held).into_iter();
            all.map(|r| (r.model.slug, r.hidden, r.group)).collect()
        };
        let de = |slug: &str, hidden, group| (slug.to_owned(), hidden, group);
        assert_eq!(
            ver(&HashMap::new()),
            [
                de("perdido", false, Group::Favorites),
                de("mio", false, Group::All),
                de("nuevo", false, Group::All),
                de("viejo", true, Group::Hidden),
            ]
        );
        // Recién escondido: se apaga y no se mueve.
        let quieto = ver(&HashMap::from([("viejo".to_owned(), false)]));
        assert_eq!(quieto[3], de("viejo", true, Group::All));
        assert!(row.with_model(" nuevo ").is_err() && row.with_model("mio").is_err());
        assert!(row.with_model("  ").is_err());
        let mas = row.with_model(" otro ").unwrap();
        assert_eq!(mas["config"]["customModels"], json!(["mio", "otro"]));
        assert_eq!(
            row.without_model("mio")["config"]["customModels"],
            json!([])
        );
    }

    #[test]
    fn un_id_libre() {
        let c = config(json!({ "providerInstances": { "codex_mi_casa": { "driver": "codex" } } }));
        assert_eq!(c.free_instance("codex", "Codex"), "codex_2");
        assert_eq!(c.free_instance("codex", " Mi  Casa! "), "codex_mi_casa_2");
        assert_eq!(c.free_instance("antigravity", "Antigravity"), "antigravity");
        assert_eq!(c.free_instance(ACP, "ñ"), "acpRegistry_custom");
        assert!(c.free_instance(ACP, &"x".repeat(200)).len() <= 64);
    }

    #[test]
    fn lo_escrito_en_cada_campo() {
        let args = &AGENT[4];
        let dichos = r#"--acp "con espacio" "" "a\"b""#;
        let lista = args.parse(dichos).unwrap().unwrap();
        assert_eq!(lista, json!(["--acp", "con espacio", "", "a\"b"]));
        assert_eq!(args.shown(&lista), dichos);
        let ventana = &CLAUDE[2];
        assert!(ventana.parse("99").is_err() && ventana.parse("x").is_err());
        assert_eq!(ventana.parse("300000"), Ok(Some("300000".into())));
        assert_eq!(ventana.parse(" "), Ok(None));
        assert_eq!(ANTIGRAVITY[4].parse(""), Ok(Some("".into())));
    }

    #[test]
    fn los_campos_segun_lo_elegido() {
        let c = config(json!({ "providerInstances": {
            "antigravity": { "driver": "antigravity", "config": { "authMethod": "oauth-business" } },
            "a": { "driver": ACP, "config": { "agentId": "x" } },
            "b": { "driver": ACP, "config": { "source": "local" } },
            "codex": { "driver": "codex", "config": { "setupMode": "managed" } } } }));
        let de = |id: &str| -> Vec<&str> {
            let rows = c.provider_rows();
            let row = rows.iter().find(|r| r.instance == id).unwrap();
            row.fields().map(|f| f.key).collect()
        };
        assert_eq!(de("codex"), ["launchArgs"]);
        assert_eq!(de("a"), ["agentId", "commandPath", "authMethodId"]);
        assert_eq!(de("b"), ["commandPath", "commandArgs"]);
        let nube = ["authMethod", "gcpProject", "gcpLocation", "binaryPath"];
        assert_eq!(de("antigravity"), nube);
    }

    #[test]
    fn como_esta_cada_uno() {
        let de = |v: Value| {
            let p = Provider::read(&v).unwrap();
            (summary(Some(&p)).0, p.update)
        };
        let base = json!({ "instanceId": "codex", "driver": "codex", "enabled": true,
            "installed": true, "status": "ready",
            "auth": { "status": "authenticated", "type": "chatgpt", "label": "Pro" } });
        let con = |cambios: Value| {
            let mut v = base.clone();
            for (key, value) in cambios.as_object().unwrap() {
                v[key] = value.clone();
            }
            de(v)
        };
        assert_eq!(con(json!({})), ("Authenticated \u{b7} Pro".into(), None));
        assert_eq!(con(json!({ "enabled": false })).0, "Disabled");
        assert_eq!(con(json!({ "installed": false })).0, "Not found");
        assert_eq!(con(json!({ "status": "error" })).0, "Unavailable");
        let vieja = json!({ "versionAdvisory": { "status": "behind_latest", "canUpdate": true,
            "latestVersion": "2" } });
        assert_eq!(con(vieja).1.unwrap().latest.as_deref(), Some("2"));
        assert_eq!(version_label("1.2"), "v1.2");
        assert_eq!(version_label("agy_acp_server_20261201_3"), "2026-12-01");
    }

    #[test]
    fn la_entrada_a_una_cuenta() {
        let nada = SignIn::read(&json!({ "phase": "idle" }));
        assert!(!nada.is_active() && nada.ask == Ask::Nothing);
        let v = SignIn::read(&json!({ "phase": "waiting", "flowId": "f",
            "authorizationUrl": "https://x.test/?code=1" }));
        assert!(v.is_active() && v.url.is_some());
        assert!(matches!(
            v.ask,
            Ask::Browser {
                back: true,
                consent: None
            }
        ));
        // Una dirección que no es web no se abre, y ninguna aparece en un registro.
        let mala = SignIn::read(&json!({ "phase": "waiting", "interaction":
            { "type": "browser", "id": "i", "url": "javascript:1", "requiresConsent": true } }));
        assert!(mala.url.is_none());
        assert_eq!(format!("{v:?}"), "SignIn(waiting)");
    }
}
