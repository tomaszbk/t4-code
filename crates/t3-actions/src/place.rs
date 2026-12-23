//! En qué computadora corre el agente de un hilo nuevo. El proyecto no se mueve: con Eco, el agente
//! de otra computadora trabaja sobre la carpeta de esta, y T3 lo ve como un proveedor más.
//!
//! La regla: en la que tenga más recursos, si ahí está la misma cuenta y puede con lo elegido. Uno
//! prestado, de otra cuenta, corre solo si alguien lo elige.

use serde_json::{Value, json};
use t3_state::record::str_of;

use crate::Failure;
use crate::config::{Config, Model, ModelOption, OptionKind, Provider};
use crate::selection::{OptionValue, Selection};
use crate::server::Server;

/// Lo que tiene que sacarle una a otra para que valga la pena ir: dos iguales nunca miden lo mismo.
const MARGIN: f64 = 1.1;

/// Una computadora con T3, vista desde la app.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Machine {
    /// Cómo se llama: en T3 y en la app.
    pub names: Vec<String>,
    pub online: bool,
    cores: u64,
    memory: u64,
    /// El tipo de agente y la cuenta con la que entró.
    accounts: Vec<(String, String)>,
}

impl Machine {
    /// De lo que contesta `server.getHostResources` y la configuración de ese servidor.
    pub fn read(resources: &Value, config: &Config) -> Machine {
        let number = |key: &str| resources[key].as_u64().unwrap_or(0);
        let own = config
            .providers
            .iter()
            .filter(|p| p.instance == p.driver && p.is_healthy());
        Machine {
            names: vec![config.label.clone()],
            online: true,
            cores: number("cpuCount"),
            memory: number("totalMemoryBytes"),
            accounts: own
                .filter_map(|p| Some((p.driver.clone(), p.email.clone()?)))
                .collect(),
        }
    }

    /// Para comparar: los núcleos por la memoria.
    pub fn power(&self) -> f64 {
        self.cores as f64 * self.memory as f64
    }

    /// `asus` es `tzbk-asus`, y `macbookair` es `MacBook Air`.
    fn is(&self, host: &str) -> bool {
        let host = words(host);
        let joined = host.concat();
        !joined.is_empty()
            && self.names.iter().any(|name| {
                let name = words(name);
                name.concat() == joined
                    || joined.len() > 2 && name.windows(host.len()).any(|some| some == host)
            })
    }
}

fn words(name: &str) -> Vec<String> {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// El agente que corre en otra computadora por Eco: cuál es ella y qué agente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Far<'a> {
    pub host: &'a str,
    pub driver: &'static str,
    /// Trabaja en cualquier carpeta, y no en una sola que se le compartió.
    anywhere: bool,
}

/// La que se llama así, si es una sola.
fn named<'a>(machines: &'a [Machine], host: &str) -> Option<&'a Machine> {
    let mut found = machines.iter().filter(|m| m.is(host));
    found.next().filter(|_| found.next().is_none())
}

fn same_model<'a>(model: &Model, others: &'a [Model]) -> Option<&'a Model> {
    let short = |name: &str| {
        let name = name.trim().to_lowercase();
        name.strip_prefix("claude ").unwrap_or(&name).to_owned()
    };
    let mut slugs = others.iter();
    slugs.find(|m| m.slug == model.slug).or_else(|| {
        let mut names = others.iter();
        names.find(|m| short(&m.name) == short(&model.name))
    })
}

fn is_effort_id(id: &str) -> bool {
    matches!(id, "effort" | "reasoningEffort" | "thought_level")
}

fn is_effort(option: &ModelOption) -> bool {
    option.role.as_deref() == Some("reasoning") || is_effort_id(&option.id)
}

/// La misma opción en el modelo de destino, aunque el nombre interno cambie entre un proveedor
/// nativo (`reasoningEffort`, `thought_level`) y ACP (`effort`, `role: "reasoning"`).
fn find_option<'a>(from: &Model, id: &str, to: &'a Model) -> Option<&'a ModelOption> {
    to.options.iter().find(|o| o.id == id).or_else(|| {
        let effort = is_effort_id(id) || from.options.iter().any(|o| o.id == id && is_effort(o));
        effort.then(|| to.options.iter().find(|o| is_effort(o)))?
    })
}

fn option_takes(option: &ModelOption, value: &OptionValue) -> bool {
    match (&option.kind, value) {
        (OptionKind::Select { choices, .. }, OptionValue::Text(wanted)) => {
            choices.iter().any(|c| c.id == *wanted)
        }
        (OptionKind::Toggle { .. }, OptionValue::Flag(_)) => true,
        _ => false,
    }
}

/// Si la opción no pide nada distinto de lo normal: un interruptor apagado o el valor por defecto
/// de una opción que no es el esfuerzo.
fn is_default_option(from: &Model, id: &str, value: &OptionValue) -> bool {
    *value == OptionValue::Flag(false)
        || from
            .options
            .iter()
            .find(|o| o.id == id && !is_effort(o))
            .is_some_and(|o| o.current().as_ref() == Some(value))
}

impl Provider {
    fn can_work(&self) -> bool {
        self.is_healthy() && self.auth != "unauthenticated"
    }
}

impl Config {
    /// Si ese proveedor es un agente de otra computadora, por Eco.
    pub fn far(&self, instance: &str) -> Option<Far<'_>> {
        let saved = &self.settings["providerInstances"][instance];
        if str_of(saved, "driver") != "acpRegistry" {
            return None;
        }
        let args: Option<Vec<&str>> = saved["config"]["commandArgs"]
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect();
        let (host, anywhere, agent) = match args?[..] {
            ["--host", host, "acp", agent] => (host, true, agent),
            ["--host", host, "--share", _, "acp", agent] => (host, false, agent),
            _ => return None,
        };
        let driver = match agent {
            "codex" => "codex",
            "claude" => "claudeAgent",
            "agy" => "antigravity",
            _ => return None,
        };
        Some(Far {
            host,
            driver,
            anywhere,
        })
    }

    /// El mismo modelo en otro proveedor. Con `whole`, solo si además acepta las opciones elegidas.
    fn moved(&self, from: &Selection, to: &Provider, whole: bool) -> Option<Selection> {
        let model = self
            .provider(&from.instance)?
            .models
            .iter()
            .find(|m| m.slug == from.model)?;
        let there = same_model(model, &to.models)?;
        let mut options = Vec::new();
        for (id, value) in &from.options {
            match find_option(model, id, there) {
                Some(target) if option_takes(target, value) => {
                    if !options.iter().any(|(seen, _)| *seen == target.id) {
                        options.push((target.id.clone(), value.clone()));
                    }
                }
                _ if whole && !is_default_option(model, id, value) => return None,
                _ => {}
            }
        }
        let mut moved = Selection::new(to.instance.clone(), there.slug.clone());
        moved.options = options;
        Some(moved)
    }

    /// Lo elegido, pero en la computadora donde conviene que corra. `here` es la del proyecto y
    /// `others` las demás que conoce la app.
    pub fn place(
        &self,
        project: Option<&Value>,
        chosen: Selection,
        here: Option<&Machine>,
        others: &[Machine],
    ) -> Selection {
        let offered = self.picker(project);
        if let Some(far) = self.far(&chosen.instance) {
            // Uno de una computadora que la app no conoce es prestado: se eligió a mano.
            let Some(machine) = named(others, far.host) else {
                return chosen;
            };
            let works = offered
                .iter()
                .any(|p| p.instance == chosen.instance && p.can_work());
            if machine.online && works {
                return chosen;
            }
            return self.home(project, &chosen).unwrap_or(chosen);
        }
        let Some(own) = offered.iter().find(|p| p.instance == chosen.instance) else {
            return chosen;
        };
        let works = own.can_work();
        let base = match (works, here) {
            (true, Some(here)) => here.power() * MARGIN,
            // Sin saber cuánto tiene esta no se puede comparar.
            (true, None) => return chosen,
            (false, _) => 0.0,
        };
        let mut best = (base, None);
        for other in offered.iter().filter(|p| p.can_work()) {
            let Some(far) = self.far(&other.instance) else {
                continue;
            };
            if far.driver != own.driver || !far.anywhere {
                continue;
            }
            let Some(machine) = named(others, far.host).filter(|m| m.online) else {
                continue;
            };
            let same = || {
                own.email.as_ref().is_some_and(|email| {
                    let mut all = machine.accounts.iter();
                    all.any(|(d, e)| *d == own.driver && e.eq_ignore_ascii_case(email))
                })
            };
            if machine.power() <= best.0 || works && !same() {
                continue;
            }
            if let Some(moved) = self.moved(&chosen, other, works) {
                best = (machine.power(), Some(moved));
            }
        }
        best.1.unwrap_or(chosen)
    }

    /// El mismo agente, en la computadora del proyecto.
    fn home(&self, project: Option<&Value>, chosen: &Selection) -> Option<Selection> {
        let far = self.far(&chosen.instance)?;
        let offered = self.picker(project);
        let mut own = offered
            .iter()
            .filter(|p| p.driver == far.driver && p.can_work());
        own.find_map(|p| self.moved(chosen, p, false))
    }

    /// Lo que hay que recordar para el próximo hilo: sin la computadora, si la puso la regla. El
    /// próximo puede ser de un proyecto que está en otra.
    pub fn without_place(
        &self,
        project: Option<&Value>,
        chosen: &Selection,
        here: Option<&Machine>,
        others: &[Machine],
    ) -> Selection {
        self.home(project, chosen)
            .filter(|home| self.place(project, home.clone(), here, others).same(chosen))
            .unwrap_or_else(|| chosen.clone())
    }
}

impl Server {
    /// Cuánto tiene esa computadora y con qué cuentas. Los T3 viejos no lo dicen.
    pub fn machine(&self) -> Result<Machine, Failure> {
        let resources = self.read("server.getHostResources", &json!({}))?;
        Ok(Machine::read(&resources, &self.config()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn machine(name: &str, cores: u64, gb: u64, email: &str) -> Machine {
        Machine {
            names: vec![name.into()],
            online: true,
            cores,
            memory: gb * GB,
            accounts: vec![
                ("claudeAgent".into(), email.into()),
                ("codex".into(), email.into()),
            ],
        }
    }

    fn config(change: impl FnOnce(&mut Value)) -> Config {
        let effort = json!({ "optionDescriptors": [{ "id": "effort", "label": "Reasoning",
            "type": "select", "options": [{ "id": "low", "label": "Low" }, { "id": "high", "label": "High" }] }] });
        let provider = |id: &str, driver: &str, models: Value| {
            json!({ "instanceId": id, "driver": driver, "displayName": id, "enabled": true,
                "installed": true, "status": "ready", "auth": { "status": "unknown", "email": "yo@casa" },
                "models": models })
        };
        let eco = |agent: &str| {
            json!({ "driver": "acpRegistry", "enabled": true,
                "config": { "source": "local", "commandArgs": ["--host", "asus", "acp", agent] } })
        };
        let own = json!([
            { "slug": "claude-opus-5-6", "name": "Claude Opus 5.6", "isDefault": true, "capabilities": effort },
            { "slug": "claude-viejo", "name": "Claude Viejo" }
        ]);
        let far = json!([{ "slug": "default", "name": "Default (recommended)" },
                         { "slug": "opus", "name": "Opus 5.6" }]);
        let mut value = json!({
            "environment": { "environmentId": "mac", "label": "MacBook Pro" },
            "providers": [
                provider("codex", "codex", json!([{ "slug": "gpt", "name": "GPT" }])),
                provider("claudeAgent", "claudeAgent", own),
                provider("eco-asus-claude", "acpRegistry", far),
                provider("eco-asus-codex", "acpRegistry", json!([{ "slug": "gpt", "name": "GPT" }])),
            ],
            "settings": { "providerInstances": {
                "eco-asus-claude": eco("claude"), "eco-asus-codex": eco("codex") } }
        });
        change(&mut value);
        Config::read(&value)
    }

    fn claude() -> Selection {
        Selection::new("claudeAgent", "claude-opus-5-6")
    }

    fn place(c: &Config, s: Selection, others: &[Machine]) -> String {
        let here = machine("MacBook Pro", 12, 32, "yo@casa");
        let s = c.place(None, s, Some(&here), others);
        format!("{} {}", s.instance, s.model)
    }

    const HERE: &str = "claudeAgent claude-opus-5-6";
    const THERE: &str = "eco-asus-claude opus";

    #[test]
    fn va_a_la_que_tiene_mas() {
        let c = config(|_| {});
        let asus = |cores, gb| [machine("tzbk-asus", cores, gb, "yo@casa")];
        assert_eq!(place(&c, claude(), &asus(24, 64)), THERE);
        let gpt = Selection::new("codex", "gpt");
        assert_eq!(place(&c, gpt, &asus(24, 64)), "eco-asus-codex gpt");
        // Una más chica, o casi igual, no.
        assert_eq!(place(&c, claude(), &asus(8, 16)), HERE);
        assert_eq!(place(&c, claude(), &asus(12, 33)), HERE);
        // Sin saber cuánto tiene la de acá, tampoco.
        let s = c.place(None, claude(), None, &asus(24, 64));
        assert_eq!(s, claude());
    }

    #[test]
    fn lo_prestado_no_se_usa_solo() {
        let c = config(|_| {});
        let ajena = [machine("asus", 24, 64, "otra@persona")];
        assert_eq!(place(&c, claude(), &ajena), HERE);
        // La app no la conoce, o no se sabe de quién es la cuenta.
        assert_eq!(place(&c, claude(), &[]), HERE);
        let sin = config(|v| v["providers"][1]["auth"]["email"] = Value::Null);
        let asus = [machine("asus", 24, 64, "yo@casa")];
        assert_eq!(place(&sin, claude(), &asus), HERE);
        // Elegido a mano, se respeta.
        let far = Selection::new("eco-asus-claude", "opus");
        assert_eq!(place(&c, far.clone(), &ajena), THERE);
        assert_eq!(place(&c, far, &[]), THERE);
    }

    #[test]
    fn no_pierde_lo_elegido() {
        let c = config(|_| {});
        let asus = [machine("asus", 24, 64, "yo@casa")];
        // Allá no se puede elegir el esfuerzo, y ese modelo no está.
        let high = claude().with("effort", OptionValue::Text("high".into()));
        assert_eq!(place(&c, high.clone(), &asus), HERE);
        let old = Selection::new("claudeAgent", "claude-viejo");
        assert_eq!(place(&c, old, &asus), "claudeAgent claude-viejo");
        // El modo rápido apagado es lo de siempre.
        let slow = claude().with("fastMode", OptionValue::Flag(false));
        assert_eq!(place(&c, slow, &asus), THERE);
        // Cuando Eco lo ofrezca, va con todo.
        let c = config(|v| {
            let option = v["providers"][1]["models"][0]["capabilities"].clone();
            v["providers"][2]["models"][1]["capabilities"] = option;
        });
        let here = machine("Mac", 12, 32, "yo@casa");
        let s = c.place(None, high.clone(), Some(&here), &asus);
        assert_eq!((&*s.model, s.options), ("opus", high.options));
    }

    #[test]
    fn si_alla_no_se_puede_corre_aca() {
        let c = config(|_| {});
        let mut asus = [machine("asus", 24, 64, "yo@casa")];
        asus[0].online = false;
        assert_eq!(place(&c, claude(), &asus), HERE);
        // El último hilo corrió allá y ahora está apagada.
        let far = Selection::new("eco-asus-claude", "opus");
        assert_eq!(place(&c, far.clone(), &asus), HERE);
        asus[0].online = true;
        assert_eq!(place(&c, far, &asus), THERE);
        let caida = config(|v| v["providers"][2]["status"] = "warning".into());
        assert_eq!(place(&caida, claude(), &asus), HERE);
        // Con una sola carpeta compartida no sirve para cualquier proyecto.
        let una = config(|v| {
            v["settings"]["providerInstances"]["eco-asus-claude"]["config"]["commandArgs"] =
                json!(["--host", "asus", "--share", "atlas", "acp", "claude"]);
        });
        assert_eq!(place(&una, claude(), &asus), HERE);
        // Dos que se llaman igual: no se sabe cuál es.
        let dos = [asus[0].clone(), machine("asus nueva", 32, 64, "yo@casa")];
        assert_eq!(place(&c, claude(), &dos), HERE);
    }

    #[test]
    fn la_unica_con_la_sesion_iniciada() {
        let c = config(|v| v["providers"][1]["auth"]["status"] = "unauthenticated".into());
        // Aunque tenga menos, y sin el esfuerzo elegido.
        let chica = [machine("asus", 4, 8, "yo@casa")];
        let high = claude().with("effort", OptionValue::Text("high".into()));
        assert_eq!(place(&c, high, &chica), THERE);
    }

    #[test]
    fn se_recuerda_el_agente_y_no_la_computadora() {
        let c = config(|_| {});
        let here = machine("Mac", 12, 32, "yo@casa");
        let far = Selection::new("eco-asus-claude", "opus");
        let big = [machine("asus", 24, 64, "yo@casa")];
        let keep = |others: &[Machine]| c.without_place(None, &far, Some(&here), others);
        assert_eq!(keep(&big), claude());
        // La regla no lo hubiera mandado: lo eligió alguien.
        assert_eq!(keep(&[machine("asus", 4, 8, "yo@casa")]), far);
        assert_eq!(keep(&[]), far);
        assert_eq!(
            c.without_place(None, &claude(), Some(&here), &big),
            claude()
        );
    }

    #[test]
    fn reconoce_los_nombres() {
        let is = |name: &str, host: &str| machine(name, 1, 1, "").is(host);
        assert!(is("tzbk-asus", "asus") && is("MacBook Air", "macbookair"));
        assert!(is("Linux Origins", "linux-origins") && is("casa", "casa"));
        assert!(!is("asustado", "asus") && !is("MacBook Pro", "macbookair"));
        assert!(!is("mi pc", "pc") && !is("", ""));
    }

    #[test]
    fn traduce_el_esfuerzo_entre_nativo_y_eco() {
        let eco_effort = json!({ "optionDescriptors": [{ "id": "effort", "label": "Effort",
            "role": "reasoning", "type": "select", "currentValue": "default",
            "options": [{ "id": "default", "label": "CLI default" },
                        { "id": "low", "label": "Low" },
                        { "id": "medium", "label": "Medium" },
                        { "id": "high", "label": "High" }] }] });
        let c = config(|v| {
            v["providers"][0]["models"][0]["capabilities"] = json!({ "optionDescriptors": [
                { "id": "reasoningEffort", "label": "Reasoning", "type": "select",
                  "currentValue": "medium",
                  "options": [{ "id": "low", "label": "Low" },
                              { "id": "medium", "label": "Medium", "isDefault": true },
                              { "id": "high", "label": "High" },
                              { "id": "ultra", "label": "Ultra" }] },
                { "id": "serviceTier", "label": "Service Tier", "type": "select",
                  "currentValue": "default",
                  "options": [{ "id": "default", "label": "Standard", "isDefault": true },
                              { "id": "priority", "label": "Priority" }] }
            ] });
            v["providers"][3]["models"][0]["capabilities"] = eco_effort.clone();
            v["providers"].as_array_mut().unwrap().push(json!({
                "instanceId": "antigravity", "driver": "antigravity", "displayName": "Antigravity",
                "enabled": true, "installed": true, "status": "ready",
                "auth": { "status": "authenticated", "email": "yo@casa" },
                "models": [{ "slug": "gemini-4-neon", "name": "Gemini Neon", "isDefault": true,
                    "capabilities": { "optionDescriptors": [{ "id": "thought_level", "label": "Thinking",
                        "role": "reasoning", "type": "select", "currentValue": "high",
                        "options": [{ "id": "low", "label": "Low" },
                                    { "id": "medium", "label": "Medium" },
                                    { "id": "high", "label": "High", "isDefault": true }] }] } }]
            }));
            v["providers"].as_array_mut().unwrap().push(json!({
                "instanceId": "eco-asus-agy", "driver": "acpRegistry", "displayName": "eco-asus-agy",
                "enabled": true, "installed": true, "status": "ready",
                "auth": { "status": "unknown", "email": "yo@casa" },
                "models": [{ "slug": "gemini-4-neon", "name": "Gemini Neon", "capabilities": eco_effort }]
            }));
            v["settings"]["providerInstances"]["antigravity"] =
                json!({ "driver": "antigravity", "enabled": true });
            v["settings"]["providerInstances"]["eco-asus-agy"] = json!({
                "driver": "acpRegistry", "enabled": true,
                "config": { "source": "local", "commandArgs": ["--host", "asus", "acp", "agy"] }
            });
        });
        let here = machine("MacBook Pro", 12, 32, "yo@casa");
        let mut asus = machine("tzbk-asus", 24, 64, "yo@casa");
        asus.accounts.push(("antigravity".into(), "yo@casa".into()));
        let others = [asus.clone()];

        // Codex: reasoningEffort -> effort, y serviceTier por defecto no traba.
        let gpt = Selection::new("codex", "gpt")
            .with("reasoningEffort", OptionValue::Text("high".into()))
            .with("serviceTier", OptionValue::Text("default".into()));
        let moved = c.place(None, gpt, Some(&here), &others);
        assert_eq!(
            moved,
            Selection::new("eco-asus-codex", "gpt")
                .with("effort", OptionValue::Text("high".into()))
        );
        // Al recordar o al volver por apagado, traduce effort -> reasoningEffort.
        let back = Selection::new("codex", "gpt")
            .with("reasoningEffort", OptionValue::Text("high".into()));
        assert_eq!(c.without_place(None, &moved, Some(&here), &others), back);
        let mut off = asus.clone();
        off.online = false;
        assert_eq!(c.place(None, moved, Some(&here), &[off.clone()]), back);

        // Si pide un esfuerzo o un tier que Eco no tiene, se queda acá.
        let ultra = Selection::new("codex", "gpt")
            .with("reasoningEffort", OptionValue::Text("ultra".into()));
        assert_eq!(c.place(None, ultra.clone(), Some(&here), &others), ultra);
        let prio = Selection::new("codex", "gpt")
            .with("serviceTier", OptionValue::Text("priority".into()));
        assert_eq!(c.place(None, prio.clone(), Some(&here), &others), prio);

        // Antigravity: ahora viaja por Eco y traduce thought_level <-> effort.
        let agy = Selection::new("antigravity", "gemini-4-neon")
            .with("thought_level", OptionValue::Text("medium".into()));
        let agy_moved = c.place(None, agy.clone(), Some(&here), &others);
        assert_eq!(
            agy_moved,
            Selection::new("eco-asus-agy", "gemini-4-neon")
                .with("effort", OptionValue::Text("medium".into()))
        );
        assert_eq!(c.without_place(None, &agy_moved, Some(&here), &others), agy);
        assert_eq!(c.place(None, agy_moved, Some(&here), &[off]), agy);
    }

    #[test]
    fn lee_lo_que_dice_el_servidor() {
        let c = config(|_| {});
        let m = Machine::read(&json!({ "cpuCount": 12, "totalMemoryBytes": 32 * GB }), &c);
        assert_eq!(m, machine("MacBook Pro", 12, 32, "yo@casa").sorted());
        let far = c.far("eco-asus-claude").unwrap();
        assert_eq!((far.host, far.driver), ("asus", "claudeAgent"));
        assert_eq!(c.far("claudeAgent"), None);
    }

    impl Machine {
        fn sorted(mut self) -> Self {
            self.accounts.sort_by(|a, b| b.cmp(a));
            self
        }
    }
}
