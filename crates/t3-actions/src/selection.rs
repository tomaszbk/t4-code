//! Qué modelo se usa: el elegido, sus opciones y el valor por defecto.
//!
//! Portado de T3 Code (MIT): `apps/web/src/{modelSelection,providerInstances}.ts`,
//! `apps/web/src/hooks/useHandleNewThread.ts`, `packages/shared/src/{model,usageLimits,
//! projectSettings}.ts` y `packages/contracts/src/{model,settings}.ts`.

use std::sync::Arc;

use serde_json::{Value, json};
use t3_state::record::{millis, str_of, text};

use crate::config::{Config, Model, ModelOption, OptionKind, Provider, RuntimeMode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionValue {
    Text(String),
    Flag(bool),
}

impl OptionValue {
    fn read(value: &Value) -> Option<OptionValue> {
        match value {
            Value::String(text) if !text.trim().is_empty() => {
                Some(OptionValue::Text(text.trim().into()))
            }
            Value::Bool(flag) => Some(OptionValue::Flag(*flag)),
            _ => None,
        }
    }

    fn json(&self) -> Value {
        match self {
            OptionValue::Text(text) => text.as_str().into(),
            OptionValue::Flag(flag) => (*flag).into(),
        }
    }
}

/// Un modelo elegido, como lo guarda y lo recibe el servidor (`ModelSelection`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub instance: String,
    pub model: String,
    /// Solo lo que el usuario eligió: lo demás lo decide el servidor.
    pub options: Vec<(String, OptionValue)>,
}

impl Selection {
    pub fn new(instance: impl Into<String>, model: impl Into<String>) -> Selection {
        Selection {
            instance: instance.into(),
            model: model.into(),
            options: Vec::new(),
        }
    }

    /// De un hilo, un proyecto o los ajustes. Acepta también la forma vieja de `options`, un objeto.
    pub fn read(value: &Value) -> Option<Selection> {
        let options = match &value["options"] {
            Value::Array(all) => all
                .iter()
                .filter_map(|one| {
                    Some((text(one, "id")?.into(), OptionValue::read(&one["value"])?))
                })
                .collect(),
            Value::Object(old) => old
                .iter()
                .filter_map(|(id, one)| Some((id.trim().into(), OptionValue::read(one)?)))
                .collect(),
            _ => Vec::new(),
        };
        Some(Selection {
            instance: text(value, "instanceId")?.into(),
            model: text(value, "model")?.into(),
            options,
        })
    }

    pub fn json(&self) -> Value {
        let mut out = json!({ "instanceId": self.instance, "model": self.model });
        if !self.options.is_empty() {
            out["options"] = self
                .options
                .iter()
                .map(|(id, value)| json!({ "id": id, "value": value.json() }))
                .collect();
        }
        out
    }

    pub fn option(&self, id: &str) -> Option<&OptionValue> {
        self.options
            .iter()
            .find_map(|(one, value)| (one == id).then_some(value))
    }

    /// Cambia una opción y conserva las demás.
    pub fn with(mut self, id: &str, value: OptionValue) -> Selection {
        match self.options.iter_mut().find(|(one, _)| one == id) {
            Some(slot) => slot.1 = value,
            None => self.options.push((id.into(), value)),
        }
        self
    }

    /// `pickModelSelection`: elegir el mismo modelo conserva las opciones; otro empieza sin ninguna.
    pub fn pick(current: Option<&Selection>, instance: &str, model: &str) -> Selection {
        match current {
            Some(now) if now.instance == instance && now.model == model => now.clone(),
            _ => Selection::new(instance, model),
        }
    }

    /// `modelSelectionsEqual`: el orden de las opciones no importa.
    pub fn same(&self, other: &Selection) -> bool {
        let sorted = |one: &Selection| {
            let mut all = one.options.clone();
            all.sort_by(|a, b| a.0.cmp(&b.0));
            all
        };
        self.instance == other.instance
            && self.model == other.model
            && sorted(self) == sorted(other)
    }
}

/// Los agentes que ofrece T4: Codex, Claude, Antigravity y los que hablan ACP, como los de Eco. Un
/// hilo que ya usaba otro sigue diciendo cuál es, pero no se lo puede elegir.
const DRIVERS: [&str; 4] = ["codex", "claudeAgent", "antigravity", "acpRegistry"];

/// `MODEL_SLUG_ALIASES_BY_PROVIDER`.
fn alias(driver: &str, model: &str) -> Option<&'static str> {
    Some(match (driver, model) {
        ("codex", "gpt-5-codex" | "5.4") => "gpt-5.4",
        ("codex", "5.3" | "gpt-5.3") => "gpt-5.3-codex",
        ("codex", "5.3-spark" | "gpt-5.3-spark") => "gpt-5.3-codex-spark",
        _ => return None,
    })
}

/// `resolveSelectableModel`: por nombre interno, nombre visible, alias, o alias viejo.
fn find_model<'a>(driver: &str, wanted: &str, models: &'a [Model]) -> Option<&'a Model> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    let lower = wanted.to_lowercase();
    models
        .iter()
        .find(|m| m.slug == wanted)
        .or_else(|| models.iter().find(|m| m.name.to_lowercase() == lower))
        .or_else(|| {
            models
                .iter()
                .find(|m| m.aliases.iter().any(|a| a.to_lowercase() == lower))
        })
        .or_else(|| {
            let slug = alias(driver, wanted)?;
            models.iter().find(|m| m.slug == slug)
        })
}

/// Los que descubren sus modelos al andar: pueden dejar de ofrecer uno por un rato.
fn finds_models_at_runtime(driver: &str) -> bool {
    matches!(driver, "codex" | "antigravity" | "acpRegistry")
}

/// Nombres que quieren decir "el que esté puesto", no un modelo.
fn means_current(driver: &str, model: &str) -> bool {
    matches!(
        (driver, model),
        ("antigravity", "antigravity-default") | ("acpRegistry", "default")
    )
}

/// `DEFAULT_MODEL_BY_PROVIDER`.
fn builtin_default(driver: &str) -> Option<&'static str> {
    Some(match driver {
        "codex" => "gpt-6.3-astra",
        "claudeAgent" => "claude-opus-5-6",
        "acpRegistry" => "default",
        "antigravity" => "antigravity-default",
        _ => return None,
    })
}

impl Provider {
    fn default_model(&self) -> Option<String> {
        self.models
            .iter()
            .find(|m| m.is_default && !m.is_custom)
            .or_else(|| self.models.iter().find(|m| !m.is_custom))
            .or(self.models.first())
            .map(|m| m.slug.clone())
            .or_else(|| builtin_default(&self.driver).map(str::to_string))
    }

    fn is_default_instance(&self) -> bool {
        self.instance == self.driver
    }
}

/// `resolveProjectSettings` para un ajuste: el del proyecto, y si no el general.
fn setting<'a>(settings: &'a Value, project: Option<&Value>, key: &str) -> &'a Value {
    let own = project.map_or(&Value::Null, |project| {
        &settings["projectSettingsOverrides"][str_of(project, "id")][key]
    });
    if own.is_null() { &settings[key] } else { own }
}

impl Config {
    /// `resolveProjectProviderInstanceEnabled`: si el usuario lo dejó prendido, contando el proyecto.
    fn is_enabled(&self, project: Option<&Value>, provider: &Provider) -> bool {
        let id = provider.instance.as_str();
        let instance = &self.settings["providerInstances"][id];
        let own = project.and_then(|project| {
            self.settings["projectSettingsOverrides"][str_of(project, "id")]["providerInstances"]
                [id]["enabled"]
                .as_bool()
        });
        if !DRIVERS.contains(&provider.driver.as_str()) {
            return false;
        }
        if let Some(own) = own {
            return own;
        }
        if instance.is_null() {
            return matches!(id, "codex" | "claudeAgent");
        }
        let (outer, inner) = (
            instance["enabled"].as_bool(),
            instance["config"]["enabled"].as_bool(),
        );
        if outer == Some(false) || inner == Some(false) {
            return false;
        }
        let on = str_of(instance, "driver") != "antigravity";
        outer.or(inner).unwrap_or(on)
    }

    /// Los proveedores en el orden del selector: juntos por tipo, y de cada tipo primero el original.
    /// `project` es la fila del proyecto, como viene en la lista.
    pub fn picker(&self, project: Option<&Value>) -> Vec<Arc<Provider>> {
        let mut kinds: Vec<&str> = Vec::new();
        for provider in &self.providers {
            let kind = provider.driver.as_str();
            if DRIVERS.contains(&kind) && !kinds.contains(&kind) {
                kinds.push(&provider.driver);
            }
        }
        let mut sorted: Vec<Arc<Provider>> = Vec::new();
        for kind in kinds {
            for original in [true, false] {
                sorted.extend(
                    self.providers
                        .iter()
                        .filter(|p| p.driver == kind && p.is_default_instance() == original)
                        .map(|provider| {
                            let enabled = self.is_enabled(project, provider);
                            if enabled == provider.enabled {
                                provider.clone()
                            } else {
                                Arc::new(Provider {
                                    enabled,
                                    ..(**provider).clone()
                                })
                            }
                        }),
                );
            }
        }
        sorted
    }

    /// Los modelos que se muestran de un proveedor: sin los ocultos, en el orden del usuario y con los
    /// que escribió a mano. `selected` se agrega aunque hoy no se ofrezca.
    pub fn models(&self, instance: &str, selected: Option<&str>) -> Vec<Model> {
        let Some(provider) = self.provider(instance) else {
            return Vec::new();
        };
        let mut all: Vec<Model> = provider
            .models
            .iter()
            .filter(|m| !m.is_custom)
            .cloned()
            .collect();
        let typed = &self.settings["providerInstances"][instance]["config"]["customModels"];
        if provider.driver != "antigravity" {
            for model in typed
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Model::custom)
            {
                if model.slug.len() > 256 || all.iter().any(|m| m.slug == model.slug) {
                    continue;
                }
                // El servidor ya sabe sus opciones, si los leyó.
                let known = provider.models.iter().find(|m| m.slug == model.slug);
                all.push(known.cloned().unwrap_or(model));
            }
        }
        let preferences = &self.settings["providerModelPreferences"][instance];
        let listed = |field: &str, slug: &str| {
            preferences[field]
                .as_array()
                .and_then(|all| all.iter().position(|one| one == slug))
        };
        all.retain(|m| m.is_custom || listed("hiddenModels", &m.slug).is_none());
        all.sort_by_key(|m| listed("modelOrder", &m.slug).unwrap_or(usize::MAX));
        if let Some(slug) = selected.map(str::trim).filter(|slug| !slug.is_empty())
            && finds_models_at_runtime(&provider.driver)
            && !means_current(&provider.driver, slug)
            && find_model(&provider.driver, slug, &provider.models).is_none()
            && listed("hiddenModels", slug).is_none()
            && !all.iter().any(|m| m.slug == slug)
        {
            all.push(Model::bare(slug, slug, false));
        }
        all
    }

    /// Las opciones de lo elegido con su valor actual, listas para dibujar.
    pub fn options(&self, selection: &Selection) -> Vec<ModelOption> {
        let Some(provider) = self.provider(&selection.instance) else {
            return Vec::new();
        };
        let Some(model) = find_model(&provider.driver, &selection.model, &provider.models) else {
            return Vec::new();
        };
        let picked = modern_effort(&model.options, &selection.options);
        model
            .options
            .iter()
            .map(|option| with_current(option, &picked))
            .collect()
    }

    /// Lo elegido como hay que mandarlo: el modelo que existe de verdad, y solo las opciones que eligió
    /// el usuario y el modelo acepta.
    pub fn resolve(&self, selection: &Selection) -> Selection {
        let Some(provider) = self.provider(&selection.instance) else {
            return selection.clone();
        };
        let models = self.models(&selection.instance, Some(&selection.model));
        let found = find_model(&provider.driver, &selection.model, &models)
            .or_else(|| models.iter().find(|m| m.is_default))
            .or(models.first());
        let Some(model) = found else {
            return selection.clone();
        };
        if model.is_missing {
            return Selection {
                model: model.slug.clone(),
                ..selection.clone()
            };
        }
        // `withImplicitFastModeDefault`: el modo rápido solo se usa si se pidió.
        let mut picked = modern_effort(&model.options, &selection.options);
        let has_fast = model
            .options
            .iter()
            .any(|o| o.id == "fastMode" && matches!(o.kind, OptionKind::Toggle { .. }));
        if has_fast && !picked.iter().any(|(id, _)| id == "fastMode") {
            picked.push(("fastMode".into(), OptionValue::Flag(false)));
        }
        Selection {
            instance: selection.instance.clone(),
            model: model.slug.clone(),
            options: model
                .options
                .iter()
                .filter(|option| picked.iter().any(|(id, _)| *id == option.id))
                .filter_map(|option| {
                    let value = with_current(option, &picked).current()?;
                    Some((option.id.clone(), value))
                })
                .collect(),
        }
    }

    /// El primer proveedor utilizable y su modelo. `resolveProjectDefaultProviderModelSelection`.
    fn provider_default(&self, project: Option<&Value>) -> Option<Selection> {
        let all = self.picker(project);
        let usable = |of: &[&Arc<Provider>]| {
            of.iter()
                .find(|p| p.is_healthy())
                .or_else(|| {
                    of.iter()
                        .find(|p| p.enabled && p.available && p.status != "error")
                })
                .map(|p| (*p).clone())
        };
        // El primer tipo gana antes de mirar los otros.
        let first = all.first().map(|p| p.driver.clone());
        let same: Vec<_> = all
            .iter()
            .filter(|p| Some(&p.driver) == first.as_ref())
            .collect();
        let provider = usable(&same).or_else(|| usable(&all.iter().collect::<Vec<_>>()))?;
        Some(Selection::new(
            provider.instance.clone(),
            provider.default_model()?,
        ))
    }

    /// El modelo de un hilo nuevo, como lo elige T3:
    ///
    /// 1. el que tenga fijado el proyecto, o el servidor en sus ajustes;
    /// 2. si no, `last`: el del hilo abierto, o el último que usó el usuario;
    /// 3. si no, el del primer proveedor utilizable.
    ///
    /// Si el 1 o el 3 está sin cupo y hay uno de reserva configurado, se usa el de reserva.
    /// `project` es la fila del proyecto y `now` la hora en milisegundos.
    pub fn default_selection(
        &self,
        project: Option<&Value>,
        last: Option<&Selection>,
        now: i64,
    ) -> Option<Selection> {
        let settings = &self.settings;
        // Los proyectos de servidores viejos traen el suyo en la fila.
        let legacy = project
            .filter(|_| settings["projectSettingsFolded"] != Value::Bool(true))
            .and_then(|project| Selection::read(&project["defaultModelSelection"]));
        let own = project.and_then(|project| {
            Selection::read(
                &settings["projectSettingsOverrides"][str_of(project, "id")]["defaultModelSelection"],
            )
        });
        let configured = own
            .or(legacy)
            // Uno apagado para este proyecto no cuenta.
            .filter(|s| {
                self.provider(&s.instance)
                    .is_none_or(|p| self.is_enabled(project, p))
            })
            .or_else(|| Selection::read(&settings["defaultModelSelection"]));
        let base = match (&configured, last) {
            (Some(configured), _) => Some(configured.clone()),
            (None, Some(_)) => None,
            (None, None) => self.provider_default(project),
        };
        let chosen = base
            .as_ref()
            .and_then(|base| self.fallback(project, base, now))
            .or(base)
            .or_else(|| last.cloned())?;
        // Uno que ya no está se cambia por el de siempre de un proveedor que ande.
        let usable = self
            .picker(project)
            .iter()
            .any(|p| p.instance == chosen.instance && p.enabled && p.available);
        let chosen = if usable {
            chosen
        } else {
            self.provider_default(project)?
        };
        Some(self.resolve(&chosen))
    }

    /// `resolveNewThreadModelSelection` de `usageLimits.ts`.
    fn fallback(&self, project: Option<&Value>, base: &Selection, now: i64) -> Option<Selection> {
        let reserve = Selection::read(&self.settings["fallbackModelSelection"])?;
        let provider = self.provider(&base.instance)?;
        let other = self.provider(&reserve.instance)?;
        let fits = is_exhausted(provider, &base.model, now)
            && other.enabled
            && other.installed
            && other.auth != "unauthenticated"
            && other.available
            && !is_exhausted(other, &reserve.model, now)
            && self.is_enabled(project, other);
        fits.then_some(reserve)
    }

    /// El modo de permisos de un hilo nuevo.
    pub fn default_runtime_mode(&self, project: Option<&Value>) -> RuntimeMode {
        setting(&self.settings, project, "defaultRuntimeMode")
            .as_str()
            .and_then(RuntimeMode::parse)
            .unwrap_or(RuntimeMode::FullAccess)
    }

    /// Si los hilos nuevos de ese proyecto trabajan en una copia aparte (`worktree`). `None`: nadie lo
    /// fijó en los ajustes, así que decide el `t3.json` del proyecto.
    pub(crate) fn default_worktree(&self, project: Option<&Value>) -> Option<bool> {
        let value = setting(&self.settings, project, "defaultThreadEnvMode")
            .as_str()
            .or_else(|| project.and_then(|p| text(p, "defaultThreadEnvMode")))?;
        Some(value == "worktree")
    }

    /// Si una copia aparte sale de la rama del remoto y no de la que haya en la carpeta.
    pub fn worktrees_from_origin(&self, project: Option<&Value>) -> bool {
        setting(&self.settings, project, "newWorktreesStartFromOrigin") != &Value::Bool(false)
    }
}

impl ModelOption {
    /// El valor que se usa. `None`: lo decide el servidor.
    pub fn current(&self) -> Option<OptionValue> {
        match &self.kind {
            OptionKind::Toggle { current } => current.map(OptionValue::Flag),
            OptionKind::Select {
                choices, current, ..
            } => current
                .clone()
                .or_else(|| {
                    let default = choices.iter().find(|c| c.is_default)?;
                    Some(default.id.clone())
                })
                .map(OptionValue::Text),
        }
    }
}

/// `withDescriptorCurrentValue` y `resolveDescriptorChoiceValue`.
fn with_current(option: &ModelOption, picked: &[(String, OptionValue)]) -> ModelOption {
    let value = picked
        .iter()
        .find_map(|(id, value)| (*id == option.id).then_some(value));
    let mut next = option.clone();
    match (&mut next.kind, value) {
        (OptionKind::Toggle { current }, Some(OptionValue::Flag(flag))) => *current = Some(*flag),
        (OptionKind::Toggle { .. }, _) => {}
        (
            OptionKind::Select {
                choices,
                current,
                in_prompt,
            },
            value,
        ) => {
            let default = choices.iter().find(|c| c.is_default).map(|c| c.id.clone());
            let known = |id: &str| choices.iter().any(|c| c.id == id);
            let wanted = match value {
                Some(OptionValue::Text(text)) => Some(text.trim()),
                _ => current.as_deref(),
            };
            let resolved = match wanted.filter(|w| !w.is_empty()) {
                Some(wanted) if choices.is_empty() => Some(wanted.to_string()),
                Some(wanted) if in_prompt.iter().any(|p| p == wanted) && known(wanted) => default,
                Some(wanted) if known(wanted) => Some(wanted.to_string()),
                _ => current.clone().or(default),
            };
            *current = resolved;
        }
    }
    next
}

/// `withLegacyUltracodeEffort`: "ultracode" era un nivel de esfuerzo y ahora es un interruptor.
fn modern_effort(
    options: &[ModelOption],
    picked: &[(String, OptionValue)],
) -> Vec<(String, OptionValue)> {
    let mut picked = picked.to_vec();
    let has_toggle = options
        .iter()
        .any(|o| o.id == "ultracode" && matches!(o.kind, OptionKind::Toggle { .. }));
    let old = OptionValue::Text("ultracode".into());
    if has_toggle
        && let Some(slot) = picked
            .iter_mut()
            .find(|(id, value)| id == "effort" && *value == old)
    {
        slot.1 = OptionValue::Text("xhigh".into());
        if !picked.iter().any(|(id, _)| id == "ultracode") {
            picked.push(("ultracode".into(), OptionValue::Flag(true)));
        }
    }
    picked
}

/// `exhaustedUsageWindow` con un modelo dado: si hoy no tiene cupo.
fn is_exhausted(provider: &Provider, model: &str, now: i64) -> bool {
    let id_of = |window: &Value| str_of(window, "id").to_string();
    let has = |id: &str| provider.usage.iter().any(|w| str_of(w, "id") == id);
    let lists = |window: &Value, field: &str, wanted: &str| {
        window[field]
            .as_array()
            .is_none_or(|all| all.iter().any(|one| one == wanted))
    };
    let codex_plan = provider.driver == "codex" && (has("primary") || has("secondary"));
    let claude_plan = provider.driver == "claudeAgent" && (has("five_hour") || has("seven_day"));
    let vendor = model.split('/').next().unwrap_or("");
    let full: Vec<String> = provider
        .usage
        .iter()
        .filter(|w| !(codex_plan && str_of(w, "id") == "individual"))
        .filter(|w| !(claude_plan && str_of(w, "id") == "monthly_spend"))
        .filter(|w| w["usedPercent"].as_f64().unwrap_or(0.0) >= 100.0)
        .filter(|w| lists(w, "modelIds", model) && lists(w, "providerIds", vendor))
        .filter(|w| match millis(w, "resetsAt") {
            0 => true,
            resets => resets > now,
        })
        .map(id_of)
        .collect();
    match provider.driver.as_str() {
        "claudeAgent" => full.iter().any(|id| {
            id.strip_prefix("seven_day_")
                .is_none_or(|scope| scope_token(model).contains(scope))
        }),
        "antigravity" => {
            let slug = provider
                .models
                .iter()
                .find(|m| m.aliases.iter().any(|a| a == model))
                .map_or(model, |m| m.slug.as_str());
            let family = ["gemini-", "claude-", "gpt-"]
                .into_iter()
                .find(|family| slug.starts_with(family));
            full.iter().any(|id| {
                let gemini = id.starts_with("gemini-");
                (!gemini && !id.starts_with("3p-"))
                    || family.is_none_or(|family| gemini == (family == "gemini-"))
            })
        }
        _ => !full.is_empty(),
    }
}

fn scope_token(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::raw;

    fn text(value: &str) -> OptionValue {
        OptionValue::Text(value.into())
    }

    /// Config con cambios en los ajustes.
    fn with(change: impl FnOnce(&mut Value)) -> Config {
        let mut value = raw();
        change(&mut value);
        Config::read(&value)
    }

    #[test]
    fn por_defecto_el_primer_proveedor_que_anda() {
        let config = with(|_| {});
        let found = config.default_selection(None, None, 0).unwrap();
        assert_eq!(found, Selection::new("codex", "nuevo"));
        // Con el primero caído, el siguiente de otro tipo.
        let config = with(|v| {
            v["providers"][0]["status"] = "error".into();
            v["providers"][1]["enabled"] = true.into();
            v["providers"][1]["status"] = "ready".into();
        });
        let found = config.default_selection(None, None, 0).unwrap();
        assert_eq!(
            (found.instance.as_str(), found.model.as_str()),
            ("claudeAgent", "opus")
        );
        let none = with(|v| v["providers"] = json!([]));
        assert_eq!(none.default_selection(None, None, 0), None);
    }

    #[test]
    fn orden_de_prioridades() {
        let project = json!({ "id": "p1" });
        let last = Selection::new("codex", "viejo");
        let config = with(|_| {});
        assert_eq!(
            config
                .default_selection(Some(&project), Some(&last), 0)
                .unwrap()
                .model,
            "viejo"
        );
        let config = with(|v| {
            v["settings"]["defaultModelSelection"] = json!({ "instanceId": "codex", "model": "n" });
        });
        // El de los ajustes gana al último usado, y un alias se resuelve.
        assert_eq!(
            config
                .default_selection(Some(&project), Some(&last), 0)
                .unwrap()
                .model,
            "nuevo"
        );
        let config = with(|v| {
            v["settings"]["defaultModelSelection"] =
                json!({ "instanceId": "codex", "model": "nuevo" });
            v["settings"]["projectSettingsOverrides"]["p1"]["defaultModelSelection"] =
                json!({ "instanceId": "codex", "model": "viejo" });
        });
        assert_eq!(
            config
                .default_selection(Some(&project), None, 0)
                .unwrap()
                .model,
            "viejo"
        );
        assert_eq!(
            config.default_selection(None, None, 0).unwrap().model,
            "nuevo"
        );
    }

    #[test]
    fn sin_cupo_usa_el_de_reserva() {
        let config = with(|v| {
            v["providers"][0]["usageLimits"] = json!({ "windows": [
                { "id": "primary", "usedPercent": 100, "resetsAt": "2026-06-20T00:00:00.000Z" }] });
            v["providers"][1]["enabled"] = true.into();
            v["providers"][1]["status"] = "ready".into();
            v["settings"]["fallbackModelSelection"] =
                json!({ "instanceId": "claudeAgent", "model": "opus" });
        });
        let reset = 1_781_913_600_000;
        assert_eq!(
            config
                .default_selection(None, None, reset - 1)
                .unwrap()
                .instance,
            "claudeAgent"
        );
        assert_eq!(
            config
                .default_selection(None, None, reset + 1)
                .unwrap()
                .instance,
            "codex"
        );
    }

    #[test]
    fn solo_viajan_las_opciones_elegidas() {
        let config = with(|_| {});
        let base = Selection::new("codex", "nuevo");
        assert!(config.resolve(&base).options.is_empty());
        let picked = base
            .clone()
            .with("reasoningEffort", text("low"))
            .with("inventada", text("x"));
        assert_eq!(
            config.resolve(&picked).options,
            [("reasoningEffort".to_string(), text("low"))]
        );
        // Un valor que no existe vuelve al actual.
        let odd = base.with("reasoningEffort", text("infinito"));
        assert_eq!(
            config.resolve(&odd).options,
            [("reasoningEffort".to_string(), text("medium"))]
        );
    }

    #[test]
    fn opciones_de_claude() {
        let config = with(|_| {});
        let base = Selection::new("claudeAgent", "opus");
        let sent = |s: &Selection| config.resolve(s).json()["options"].clone();
        // El modo rápido va apagado si nadie lo pidió.
        assert_eq!(sent(&base), json!([{ "id": "fastMode", "value": false }]));
        // "ultrathink" se escribe en el mensaje, no viaja como opción.
        let think = base.clone().with("effort", text("ultrathink"));
        assert_eq!(
            sent(&think)[0],
            json!({ "id": "effort", "value": "medium" })
        );
        let old = base.with("effort", text("ultracode"));
        assert_eq!(
            sent(&old),
            json!([{ "id": "effort", "value": "xhigh" }, { "id": "ultracode", "value": true },
                   { "id": "fastMode", "value": false }])
        );
    }

    #[test]
    fn solo_se_ofrecen_los_agentes_elegidos() {
        let config = with(|v| {
            let otro = |id: &str, driver: &str| {
                json!({ "instanceId": id, "driver": driver, "displayName": id, "enabled": true,
                    "installed": true, "status": "ready", "auth": { "status": "authenticated" },
                    "models": [{ "slug": "uno", "name": "Uno", "isCustom": false }] })
            };
            let agrega = [
                ("opencode", "opencode"),
                ("grok", "grok"),
                ("antigravity", "antigravity"),
                ("eco_casa", "acpRegistry"),
            ];
            for (id, driver) in agrega {
                v["settings"]["providerInstances"][id] =
                    json!({ "driver": driver, "enabled": true });
                v["providers"]
                    .as_array_mut()
                    .unwrap()
                    .push(otro(id, driver));
            }
        });
        let hay = config.picker(None);
        let hay: Vec<_> = hay.iter().map(|p| (&*p.instance, p.enabled)).collect();
        let van = ["codex", "claudeAgent", "antigravity", "eco_casa"];
        assert_eq!(hay, van.map(|i| (i, true)));
        // Uno que ya no se ofrece no pasa al hilo nuevo, pero su hilo sigue diciendo cuál es.
        let ultimo = Selection::new("opencode", "uno");
        let nuevo = config.default_selection(None, Some(&ultimo), 0).unwrap();
        assert_eq!(nuevo.instance, "codex");
        assert_eq!(config.provider("opencode").unwrap().name, "opencode");
        assert_eq!(config.resolve(&ultimo), ultimo);
        let eco = Selection::new("eco_casa", "uno");
        assert_eq!(config.default_selection(None, Some(&eco), 0), Some(eco));
    }

    #[test]
    fn lista_de_modelos() {
        let config = with(|v| {
            v["settings"]["providerModelPreferences"] =
                json!({ "codex": { "hiddenModels": ["viejo"], "modelOrder": ["mio"] } });
            v["settings"]["providerInstances"]["codex"] = json!({ "driver": "codex", "config": { "customModels": ["mio", " mio ", "nuevo"] } });
        });
        let slugs = |selected| {
            let all = config.models("codex", selected);
            all.into_iter().map(|m| m.slug).collect::<Vec<_>>()
        };
        assert_eq!(slugs(None), ["mio", "nuevo"]);
        assert_eq!(slugs(Some("retirado")), ["mio", "nuevo", "retirado"]);
        assert_eq!(slugs(Some("viejo")), ["mio", "nuevo"]);
        // Uno que se fue se conserva; uno escondido pasa al de siempre.
        assert_eq!(
            config.resolve(&Selection::new("codex", "retirado")).model,
            "retirado"
        );
        assert_eq!(
            config.resolve(&Selection::new("codex", "viejo")).model,
            "nuevo"
        );
    }

    #[test]
    fn ida_y_vuelta() {
        let value =
            json!({ "instanceId": "a", "model": "m", "options": [{ "id": "x", "value": true }] });
        let selection = Selection::read(&value).unwrap();
        assert_eq!(selection.json(), value);
        let old =
            json!({ "instanceId": "a", "model": "m", "options": { "x": true, "vacio": " " } });
        assert!(Selection::read(&old).unwrap().same(&selection));
        assert_eq!(Selection::pick(Some(&selection), "a", "m"), selection);
        assert!(
            Selection::pick(Some(&selection), "a", "otro")
                .options
                .is_empty()
        );
    }

    #[test]
    fn permisos_y_carpeta_por_proyecto() {
        let config = with(|v| {
            v["settings"]["projectSettingsOverrides"]["p1"] =
                json!({ "defaultRuntimeMode": "auto", "defaultThreadEnvMode": "worktree" });
        });
        let project = json!({ "id": "p1" });
        assert_eq!(
            config.default_runtime_mode(Some(&project)),
            RuntimeMode::Auto
        );
        assert_eq!(config.default_runtime_mode(None), RuntimeMode::FullAccess);
        assert_eq!(config.default_worktree(Some(&project)), Some(true));
        assert_eq!(config.default_worktree(None), None);
    }
}
