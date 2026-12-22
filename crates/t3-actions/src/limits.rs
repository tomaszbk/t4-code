//! Cuánto queda de cada suscripción, juntando las cuentas que se ven desde varias computadoras.
//!
//! Portado de `packages/shared/src/{usageLimits,usageLimitsCopy}.ts` de T3 Code (MIT), para los
//! agentes que T4 usa.

use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::Timestamp;
use serde_json::{Value, json};
use t3_state::record::{flag, str_of, text};

use crate::usage::Agent;
use crate::{Config, Failure, Server};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Con el huso que traiga; `None` si falta o no se entiende.
fn moment(value: &Value, field: &str) -> Option<i64> {
    let at: Timestamp = text(value, field)?.parse().ok()?;
    Some(at.as_millisecond())
}

fn owned(value: &Value, field: &str) -> Option<String> {
    text(value, field).map(str::to_string)
}

fn list<'a>(value: &'a Value, field: &str) -> impl Iterator<Item = &'a Value> {
    value[field].as_array().into_iter().flatten()
}

/// Cada cuánto se repone, en el orden en que se muestran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Session,
    Weekly,
    Monthly,
    Other,
}

/// Un tope de una cuenta: cuánto se usó y cuándo se repone.
#[derive(Debug, Clone, PartialEq)]
pub struct Cap {
    pub id: String,
    pub kind: Kind,
    pub label: String,
    pub used: f64,
    pub resets_at: Option<i64>,
    /// Cuánto dura de punta a punta.
    length: Option<i64>,
}

impl Cap {
    fn read(value: &Value) -> Option<Cap> {
        Some(Cap {
            id: owned(value, "id")?,
            kind: match str_of(value, "kind") {
                "session" => Kind::Session,
                "weekly" => Kind::Weekly,
                "monthly" => Kind::Monthly,
                _ => Kind::Other,
            },
            label: str_of(value, "label").into(),
            used: value["usedPercent"].as_f64().unwrap_or(0.0),
            resets_at: moment(value, "resetsAt"),
            length: value["windowDurationMins"].as_i64().map(|m| m * MINUTE),
        })
    }

    pub fn remaining(&self) -> i64 {
        (100.0 - self.used.clamp(0.0, 100.0)).round() as i64
    }

    fn elapsed(&self, now: i64) -> Option<f64> {
        let length = self.length.filter(|length| *length > 0)?;
        let left = self.resets_at? - now;
        Some(((length - left) as f64 / length as f64).clamp(0.0, 1.0))
    }

    /// Cuánto quedaría si se gastara siempre igual.
    pub fn even(&self, now: i64) -> Option<i64> {
        let elapsed = self.elapsed(now)?;
        Some(((1.0 - elapsed) * 100.0).round() as i64)
    }

    /// `↻ 1h 53m`, en la pastilla de la barra.
    pub fn refill(&self, now: i64) -> Option<String> {
        self.countdown(now, |left| format!("↻ {left}"))
    }

    /// `in 1h 53m`, en el detalle.
    pub fn resets_in(&self, now: i64) -> Option<String> {
        self.countdown(now, |left| format!("in {left}"))
    }

    fn countdown(&self, now: i64, say: impl Fn(String) -> String) -> Option<String> {
        Some(match self.resets_at? - now {
            ..=0 => "resets now".into(),
            1..MINUTE => "Resets momentarily".into(),
            left => say(duration(left)),
        })
    }
}

/// `2d 5h`, `1h 53m`, `5m`.
pub fn duration(ms: i64) -> String {
    let ms = ms.max(0);
    let (days, hours, minutes) = (ms / DAY, ms % DAY / HOUR, ms % HOUR / MINUTE);
    match (days, hours) {
        (1.., _) => format!("{days}d {hours}h"),
        (_, 1..) => format!("{hours}h {minutes}m"),
        _ if ms > 0 => format!("{}m", minutes.max(1)),
        _ => "0m".into(),
    }
}

/// Reposiciones guardadas, que se canjean por empezar de cero.
#[derive(Debug, Clone, PartialEq)]
pub struct Credits {
    pub available: i64,
    expires_at: Option<i64>,
    next: Option<String>,
    options: Vec<CreditOption>,
}

#[derive(Debug, Clone, PartialEq)]
struct CreditOption {
    id: String,
    label: String,
    description: String,
    available: i64,
    expires_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
enum Trouble {
    /// Falta que se le permita leer a T3.
    NoAccess,
    Unsupported(Option<String>),
    Failed(Option<String>),
}

/// Los topes de una cuenta, como los informó el agente.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    checked_at: i64,
    pub caps: Vec<Cap>,
    pub credits: Option<Credits>,
    /// El gasto extra está puesto en cero.
    pub zero_cap: bool,
    fingerprint: Option<String>,
    /// Dónde se ve afuera de T3: qué es y la dirección.
    external: Option<(String, String)>,
    trouble: Option<Trouble>,
}

impl Limits {
    pub fn read(value: &Value) -> Option<Limits> {
        value.is_object().then(|| {
            let credits = &value["resetCredits"];
            let trouble = &value["unavailable"];
            let external = &value["externalUsage"];
            Limits {
                checked_at: moment(value, "checkedAt").unwrap_or(0),
                caps: list(value, "windows").filter_map(Cap::read).collect(),
                credits: credits.is_object().then(|| Credits {
                    available: credits["availableCount"].as_i64().unwrap_or(0),
                    expires_at: moment(credits, "nextExpiresAt"),
                    next: owned(credits, "nextCreditId"),
                    options: list(credits, "options")
                        .filter_map(|option| {
                            Some(CreditOption {
                                id: owned(option, "creditId")?,
                                label: str_of(option, "label").into(),
                                description: str_of(option, "description").into(),
                                available: option["availableCount"].as_i64().unwrap_or(0),
                                expires_at: moment(option, "expiresAt"),
                            })
                        })
                        .collect(),
                }),
                zero_cap: flag(value, "zeroSpendCap"),
                fingerprint: owned(value, "credentialFingerprint"),
                external: owned(external, "label").zip(owned(external, "url")),
                trouble: match str_of(trouble, "reason") {
                    _ if flag(value, "needsUsageAccess") => Some(Trouble::NoAccess),
                    "unsupported" => Some(Trouble::Unsupported(owned(trouble, "message"))),
                    "probeFailed" => Some(Trouble::Failed(owned(trouble, "message"))),
                    _ => None,
                },
            }
        })
    }

    /// Por qué no hay nada que mostrar. `limitsNotice`.
    fn notice(&self) -> Option<String> {
        let own = |message: &Option<String>, other: &str| message.clone().unwrap_or(other.into());
        match &self.trouble {
            Some(Trouble::NoAccess) => {
                Some("Allow usage access to show this agent's limits.".into())
            }
            Some(Trouble::Unsupported(message)) => {
                Some(own(message, "This account has no subscription limits."))
            }
            Some(Trouble::Failed(message)) => Some(own(message, "Could not read limits.")),
            None => self.caps.is_empty().then(|| "No limits reported.".into()),
        }
    }

    fn is_shown(&self) -> bool {
        // Sin permiso igual puede traer topes ya leídos.
        !self.caps.is_empty() && matches!(self.trouble, None | Some(Trouble::NoAccess))
    }
}

/// Un repartidor de cuentas conectado a un servidor de T3.
#[derive(Debug, Clone, PartialEq)]
pub struct Hub {
    id: String,
    label: String,
    endpoint: Option<String>,
    error: Option<String>,
    /// No informó ninguna cuenta, ni de los agentes que T4 no muestra.
    empty: bool,
    unread: Vec<String>,
    accounts: Vec<HubAccount>,
}

#[derive(Debug, Clone, PartialEq)]
struct HubAccount {
    id: String,
    agent: Agent,
    email: Option<String>,
    plan: Option<String>,
    workspace: Option<String>,
    limits: Limits,
}

impl HubAccount {
    fn name(&self) -> &str {
        let id = &self.id;
        match id.len().checked_sub(5) {
            Some(cut) if id.is_char_boundary(cut) && id[cut..].eq_ignore_ascii_case(".json") => {
                &id[..cut]
            }
            _ => id,
        }
    }
}

impl Hub {
    pub fn read(value: &Value) -> Option<Hub> {
        let own = match str_of(value, "kind") {
            "http" => "quotaAccounts",
            _ => "accounts",
        };
        Some(Hub {
            id: owned(value, "id")?,
            label: str_of(value, "label").into(),
            endpoint: owned(value, "endpoint"),
            error: owned(value, "error"),
            empty: list(value, own).next().is_none(),
            unread: list(value, "unreadProviders")
                .filter_map(|one| one.as_str().map(str::to_string))
                .collect(),
            accounts: list(value, "accounts")
                .filter_map(|account| {
                    Some(HubAccount {
                        id: owned(account, "id")?,
                        agent: Agent::of_driver(str_of(account, "driver"))?,
                        email: owned(account, "email"),
                        plan: owned(account, "plan"),
                        workspace: owned(account, "workspaceId"),
                        limits: Limits::read(&account["usageLimits"])?,
                    })
                })
                .collect(),
        })
    }

    /// El mismo repartidor visto desde dos computadoras, salvo que sea uno local. `hubIdentity`.
    fn identity(&self, environment: &str) -> String {
        let host = self.endpoint.as_deref().and_then(|endpoint| {
            let rest = endpoint.split_once("://")?.1;
            let host = match rest.strip_prefix('[') {
                Some(v6) => v6.split_once(']')?.0,
                None => rest.split(['/', ':', '?', '#']).next()?,
            };
            Some(host.trim_end_matches('.').to_lowercase())
        });
        let local = host.as_deref().is_none_or(|host| {
            let v4 = host.strip_prefix("::ffff:").unwrap_or(host);
            matches!(host, "" | "localhost" | "0.0.0.0" | "::" | "::1")
                || host.ends_with(".localhost")
                || v4.starts_with("127.")
                || v4.starts_with("7f")
        });
        match &self.endpoint {
            Some(endpoint) if !local => endpoint.clone(),
            _ => format!("{environment}:{}", self.id),
        }
    }
}

/// Una computadora y lo que informa.
pub struct Place<'a> {
    pub environment: &'a str,
    pub label: &'a str,
    pub config: &'a Config,
}

/// Cómo se canjea una reposición.
#[derive(Debug, Clone, PartialEq)]
pub struct Redeem {
    pub environment: String,
    input: Value,
}

/// Una suscripción. Si la misma se usa en dos computadoras, es una sola.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub key: String,
    pub agent: Agent,
    pub name: Option<String>,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub accent: Option<String>,
    /// Las computadoras donde está abierta la sesión.
    pub places: Vec<String>,
    /// Si no está en ninguna, el repartidor que la informa.
    pub via: Option<String>,
    pub redeem: Option<Redeem>,
    pub limits: Limits,
    from_hub: bool,
}

/// Un canje para ofrecer.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub summary: String,
    pub action: &'static str,
    pub warning: String,
    pub available: i64,
    pub redeem: Redeem,
}

impl Account {
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(name_of(self.agent))
    }

    /// `resetCreditChoices`, en su forma corta.
    pub fn choices(&self, now: i64) -> Vec<Choice> {
        let (Some(redeem), Some(credits)) = (&self.redeem, &self.limits.credits) else {
            return Vec::new();
        };
        if credits.available == 0 {
            return Vec::new();
        }
        let expires = |at: Option<i64>| {
            at.map_or_else(String::new, |at| {
                format!(" · expires in {}", duration(at - now))
            })
        };
        if !credits.options.is_empty() && !redeem.input["instanceId"].is_null() {
            let offer = |option: &CreditOption| {
                let mut redeem = redeem.clone();
                redeem.input["creditId"] = option.id.as_str().into();
                Choice {
                    summary: format!(
                        "{} · {} left{}",
                        option.label,
                        option.available,
                        expires(option.expires_at)
                    ),
                    action: "Use",
                    warning: format!(
                        "{}: {} This cannot be undone.",
                        option.label, option.description
                    ),
                    available: option.available,
                    redeem,
                }
            };
            return credits.options.iter().map(offer).collect();
        }
        vec![Choice {
            summary: format!(
                "{} banked{}",
                credits.available,
                expires(credits.expires_at)
            ),
            action: "Use reset",
            warning: "This redeems one credit on your account and clears the current rate-limit \
                      windows. It cannot be undone."
                .into(),
            available: credits.available,
            redeem: redeem.clone(),
        }]
    }

    fn sort_name(&self) -> String {
        let name = self.name.as_ref().or(self.email.as_ref());
        name.unwrap_or(&self.key).to_lowercase()
    }

    /// Cuánto rinde su plan frente a los demás.
    fn capacity(&self, kind: Kind) -> Option<f64> {
        match (self.agent, kind, self.plan.as_deref()?) {
            (Agent::Codex, Kind::Session | Kind::Weekly, plan) => match plan {
                "ChatGPT Plus Subscription" => Some(1.0),
                "ChatGPT Pro 100 Subscription" => Some(5.0),
                "ChatGPT Pro 200 Subscription" => Some(20.0),
                _ => None,
            },
            (Agent::Claude, Kind::Session, plan) => match plan {
                "Pro" => Some(1.0),
                "Max" => Some(5.0),
                "Ultra" => Some(20.0),
                _ => None,
            },
            _ => None,
        }
    }

    /// Con la semana agotada, la sesión tampoco sirve: cuenta como gastada hasta que se pueda usar.
    fn member(&self, cap: &Cap, now: i64) -> Member {
        let spent = self.limits.caps.iter().find(|week| {
            cap.kind == Kind::Session
                && week.used >= 100.0
                && match self.agent {
                    Agent::Claude => week.id == "seven_day",
                    Agent::Codex => week.kind == Kind::Weekly,
                    Agent::Antigravity => false,
                }
        });
        let Some(week) = spent else {
            return Member {
                cap: cap.clone(),
                refill: cap.used,
            };
        };
        let cutoff = now.max(self.limits.checked_at);
        let (at, refill) = match (week.resets_at, cap.resets_at) {
            (Some(weekly), Some(session)) if weekly > cutoff && session > cutoff => {
                if session <= weekly {
                    (Some(weekly), 100.0)
                } else if cap.used >= 100.0 {
                    (Some(session), 100.0)
                } else {
                    (Some(weekly), 100.0 - cap.used.clamp(0.0, 100.0))
                }
            }
            _ => (None, 0.0),
        };
        Member {
            cap: Cap {
                used: 100.0,
                resets_at: at,
                length: None,
                ..cap.clone()
            },
            refill,
        }
    }
}

/// `PROVIDER_DISPLAY_NAMES`.
pub fn name_of(agent: Agent) -> &'static str {
    match agent {
        Agent::Codex => "Codex",
        Agent::Claude => "Claude",
        Agent::Antigravity => "Antigravity",
    }
}

/// A qué cuenta pertenece cada informe. Con varias empresas en el mismo correo, son cuentas distintas.
struct Keys(HashMap<String, BTreeSet<String>>);

impl Keys {
    fn new(places: &[Place]) -> Keys {
        let mut keys = Keys(HashMap::new());
        let mut add = |agent: Agent, email, workspace: &Option<String>, limits| {
            if let (Some(key), Some(workspace)) = (Self::base(agent, email, limits), workspace) {
                keys.0.entry(key).or_default().insert(workspace.clone());
            }
        };
        for place in places {
            for provider in place.config.providers.iter().filter(|p| p.enabled) {
                if let Some(agent) = Agent::of_driver(&provider.driver) {
                    let limits = provider.limits.as_ref();
                    add(agent, &provider.email, &provider.workspace, limits);
                }
            }
            for account in place.config.hubs.iter().flat_map(|hub| &hub.accounts) {
                let limits = Some(&account.limits);
                add(account.agent, &account.email, &account.workspace, limits);
            }
        }
        keys
    }

    fn base(agent: Agent, email: &Option<String>, limits: Option<&Limits>) -> Option<String> {
        let agent = agent.driver();
        let email = email.as_deref().map(|email| email.trim().to_lowercase());
        if let Some(email) = email.filter(|email| !email.is_empty()) {
            return Some(format!("{agent}:{email}"));
        }
        let print = limits?.fingerprint.as_ref()?;
        Some(format!("{agent}:credential:{print}"))
    }

    fn of(
        &self,
        agent: Agent,
        email: &Option<String>,
        workspace: &Option<String>,
        limits: &Limits,
    ) -> Option<String> {
        let key = Self::base(agent, email, Some(limits))?;
        let known = self.0.get(&key);
        match (workspace, known) {
            (Some(workspace), _) => Some(format!("{key}:{workspace}")),
            (None, None) => Some(key),
            (None, Some(known)) if known.len() == 1 => {
                known.first().map(|only| format!("{key}:{only}"))
            }
            _ => None,
        }
    }

    fn of_hub(&self, place: &Place, hub: &Hub, account: &HubAccount) -> String {
        let (email, workspace) = (&account.email, &account.workspace);
        self.of(account.agent, email, workspace, &account.limits)
            .unwrap_or_else(|| {
                let part = workspace
                    .as_ref()
                    .map_or(String::new(), |w| format!(":{w}"));
                format!("{}:{}{part}", hub.identity(place.environment), account.id)
            })
    }
}

/// Los que informan topes, con su clave.
fn native<'a>(
    keys: &Keys,
    place: &'a Place,
) -> Vec<(Agent, &'a crate::config::Provider, &'a Limits, String)> {
    let on = |p: &&std::sync::Arc<crate::config::Provider>| p.enabled && p.installed && p.available;
    place
        .config
        .providers
        .iter()
        .filter(on)
        .filter_map(|p| {
            let agent = Agent::of_driver(&p.driver)?;
            let limits = p.limits.as_ref()?;
            let key = keys
                .of(agent, &p.email, &p.workspace, limits)
                .unwrap_or_else(|| format!("{}:{}", place.environment, p.instance));
            Some((agent, &**p, limits, key))
        })
        .collect()
}

/// Las cuentas de todas las computadoras, sin repetir. `collectLimitAccounts`.
pub fn accounts(places: &[Place]) -> Vec<Account> {
    #[derive(Default)]
    struct Best {
        slot: usize,
        /// La lectura más nueva que trae cada cosa.
        hub: Option<(i64, Redeem)>,
        credits: Option<(i64, Credits, Option<Redeem>)>,
        plan: Option<(i64, String)>,
    }
    let mut all: Vec<Account> = Vec::new();
    let mut best: HashMap<String, Best> = HashMap::new();
    let mut merge = |key: String, next: Account| {
        let at = next.limits.checked_at;
        let first = !best.contains_key(&key);
        let best = best.entry(key).or_insert_with(|| Best {
            slot: all.len(),
            ..Best::default()
        });
        fn newer<T>(known: &Option<T>, when: impl Fn(&T) -> i64, at: i64) -> bool {
            known.as_ref().is_none_or(|known| at > when(known))
        }
        if let Some(redeem) = &next.redeem
            && next.from_hub
            && newer(&best.hub, |k| k.0, at)
        {
            best.hub = Some((at, redeem.clone()));
        }
        if let Some(credits) = &next.limits.credits
            && newer(&best.credits, |k| k.0, at)
        {
            best.credits = Some((at, credits.clone(), next.redeem.clone()));
        }
        if let Some(plan) = &next.plan
            && newer(&best.plan, |k| k.0, at)
        {
            best.plan = Some((at, plan.clone()));
        }
        if first {
            all.push(next);
            return;
        }
        let known = &mut all[best.slot];
        let own = name_of(known.agent);
        let of_agent =
            |name: &Option<String>| name.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(own));
        // El correo que da un repartidor dice más que el nombre de fábrica del agente.
        let mails = |one: &Account| one.places.is_empty() && one.email.is_some();
        let mailed = mails(known) || mails(&next);
        let named = |one: &Account| one.name.is_some() && !of_agent(&one.name);
        let name = match (named(known), named(&next)) {
            (true, _) => known.name.clone(),
            (_, true) => next.name.clone(),
            _ => known.name.clone().or_else(|| next.name.clone()),
        };
        let name = if mailed && of_agent(&name) {
            None
        } else {
            name
        };
        let fresher = at > known.limits.checked_at;
        let redeem = match (&best.hub, &best.credits, fresher) {
            (Some((_, redeem)), ..) => Some(redeem.clone()),
            (_, Some((.., redeem)), _) => redeem.clone(),
            (.., true) => next.redeem.clone().or_else(|| known.redeem.clone()),
            (.., false) => known.redeem.clone().or_else(|| next.redeem.clone()),
        };
        known.name = name;
        known.redeem = redeem;
        known.plan = best.plan.as_ref().map(|plan| plan.1.clone());
        known.accent = known.accent.take().or(next.accent);
        for place in next.places {
            if !known.places.contains(&place) {
                known.places.push(place);
            }
        }
        known.via = match known.places.is_empty() {
            true => known.via.take().or(next.via),
            false => None,
        };
        if fresher {
            known.limits = next.limits;
        }
        known.limits.credits = best.credits.as_ref().map(|credits| credits.1.clone());
    };

    let keys = Keys::new(places);
    for place in places {
        for (agent, provider, limits, key) in native(&keys, place) {
            if !limits.is_shown() {
                continue;
            }
            merge(
                key,
                Account {
                    key: format!("{}:{}", place.environment, provider.instance),
                    agent,
                    name: Some(provider.name.trim().to_string()).filter(|name| !name.is_empty()),
                    email: provider.email.clone(),
                    plan: provider.plan.clone(),
                    accent: provider.accent.clone(),
                    places: vec![place.label.into()],
                    via: None,
                    redeem: Some(Redeem {
                        environment: place.environment.into(),
                        input: json!({ "instanceId": provider.instance }),
                    }),
                    limits: limits.clone(),
                    from_hub: false,
                },
            );
        }
    }
    for place in places {
        for hub in place.config.hubs.iter() {
            let via = match places.len() > 1 {
                true => format!("{} · {}", place.label, hub.label),
                false => hub.label.clone(),
            };
            for account in hub.accounts.iter().filter(|a| a.limits.is_shown()) {
                let next = account.limits.credits.as_ref().and_then(|c| c.next.clone());
                merge(
                    keys.of_hub(place, hub, account),
                    Account {
                        key: format!("{}:{}:{}", place.environment, hub.id, account.id),
                        agent: account.agent,
                        name: match account.email {
                            Some(_) => None,
                            None => Some(account.name().into()),
                        },
                        email: account.email.clone(),
                        plan: account.plan.clone(),
                        accent: None,
                        places: Vec::new(),
                        via: Some(via.clone()),
                        redeem: next.map(|credit| Redeem {
                            environment: place.environment.into(),
                            input: json!({
                                "sourceId": hub.id,
                                "accountId": account.id,
                                "creditId": credit,
                            }),
                        }),
                        limits: account.limits.clone(),
                        from_hub: true,
                    },
                );
            }
        }
    }
    all
}

/// Si se gasta más rápido que el tiempo que pasa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    Ahead,
    On,
    Under,
}

impl Pace {
    fn of(used: f64, elapsed: f64) -> Pace {
        match used - elapsed * 100.0 {
            gap if gap > 5.0 => Pace::Ahead,
            gap if gap < -5.0 => Pace::Under,
            _ => Pace::On,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Pace::Ahead => "Ahead of pace: spending faster than the window elapses",
            Pace::On => "On pace with the window",
            Pace::Under => "Under pace: headroom left for the rest of the window",
        }
    }
}

/// Lo de una cuenta en un tope.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub cap: Cap,
    /// Cuánto le vuelve cuando se repone.
    pub refill: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reset {
    /// Cuál de las cuentas del grupo.
    pub account: usize,
    pub at: i64,
    /// Cuánto le suma al total del grupo.
    pub restores: i64,
}

/// El mismo tope en todas las cuentas de un agente.
#[derive(Debug, Clone, PartialEq)]
pub struct PoolCap {
    pub id: String,
    pub kind: Kind,
    pub label: String,
    /// Uno por cuenta, en el orden del grupo.
    pub members: Vec<Option<Member>>,
    pub remaining: i64,
    pub pace: Option<Pace>,
    pub resets: Vec<Reset>,
}

impl PoolCap {
    /// La próxima vez que algo se repone.
    pub fn next(&self, now: i64) -> Option<&Reset> {
        self.resets.iter().find(|r| r.at > now && r.restores > 0)
    }
}

/// Las cuentas de un agente.
#[derive(Debug, Clone, PartialEq)]
pub struct Pool {
    pub agent: Agent,
    pub accounts: Vec<Account>,
    pub caps: Vec<PoolCap>,
}

/// Con qué se comparan dos topes. Los de Codex se llaman por su lugar y no por lo que duran.
fn pool_key(agent: Agent, cap: &Cap) -> (Kind, String) {
    match agent == Agent::Codex && cap.id != "individual" {
        true => (cap.kind, String::new()),
        false => (cap.kind, cap.id.clone()),
    }
}

/// En qué orden van. Antigravity mide aparte los modelos de Gemini y los de los demás.
fn order(agent: Agent, id: &str, label: &str, kind: Kind) -> (u8, String, Kind, String) {
    if agent != Agent::Antigravity {
        return (0, String::new(), kind, String::new());
    }
    let label = label.trim().to_lowercase();
    let group = label
        .split_once(" · ")
        .map(|(group, _)| group)
        .or_else(|| label.strip_suffix(" session"))
        .or_else(|| label.strip_suffix(" weekly"))
        .map(str::trim);
    let prefix = id.rsplit_once('-').map(|(prefix, _)| prefix.to_lowercase());
    let starts = |with: &str| {
        let whole = |p: &str| p == with || p.starts_with(&format!("{with}-"));
        prefix.as_deref().is_some_and(whole)
    };
    let named = |name: &str| group.is_some_and(|group| group.contains(name));
    let (rank, key) = if starts("gemini")
        || label == "session"
        || label == "weekly"
        || label.starts_with("gemini ")
        || group.is_some_and(|group| group.starts_with("gemini"))
    {
        (0, prefix.unwrap_or("gemini".into()))
    } else if starts("3p") || named("claude") || named("gpt") {
        (1, prefix.unwrap_or("3p".into()))
    } else {
        let group = group.filter(|group| *group != "antigravity");
        let key = prefix.or(group.map(str::to_string));
        (2, key.unwrap_or(id.to_lowercase()))
    };
    (rank, key, kind, id.to_string())
}

/// Agrupa las cuentas por agente, y primero la que antes se repone. `collectLimitPools`.
pub fn pools(accounts: Vec<Account>, now: i64) -> Vec<Pool> {
    let mut groups: Vec<(Agent, Vec<Account>)> = Vec::new();
    for account in accounts {
        match groups.iter_mut().find(|group| group.0 == account.agent) {
            Some(group) => group.1.push(account),
            None => groups.push((account.agent, vec![account])),
        }
    }
    let pool = |(agent, mut accounts): (Agent, Vec<Account>)| {
        let rank = |cap: &&Cap| order(agent, &cap.id, &cap.label, cap.kind);
        let first = accounts
            .iter()
            .flat_map(|a| &a.limits.caps)
            .min_by_key(rank);
        let first = first.map(|cap| pool_key(agent, cap));
        accounts.sort_by_cached_key(|account| {
            let mut caps = account.limits.caps.iter();
            let cap = caps.find(|cap| Some(pool_key(agent, cap)) == first);
            let reset = cap.and_then(|cap| account.member(cap, now).cap.resets_at);
            (
                reset.unwrap_or(i64::MAX),
                account.sort_name(),
                account.key.clone(),
            )
        });
        Pool {
            agent,
            caps: pool_caps(agent, &accounts, now),
            accounts,
        }
    };
    groups.into_iter().map(pool).collect()
}

fn pool_caps(agent: Agent, accounts: &[Account], now: i64) -> Vec<PoolCap> {
    // De cada tope, quiénes lo tienen: qué cuenta y cuánto le queda.
    type Group = ((Kind, String), Vec<(usize, Member)>);
    let mut groups: Vec<Group> = Vec::new();
    for (n, account) in accounts.iter().enumerate() {
        for cap in &account.limits.caps {
            let mut key = pool_key(agent, cap);
            let taken = |key: &(Kind, String)| {
                let mut all = groups.iter();
                all.any(|(k, members)| k == key && members.iter().any(|m| m.0 == n))
            };
            if taken(&key) {
                key = (cap.kind, cap.id.clone());
            }
            let member = (n, account.member(cap, now));
            match groups.iter_mut().find(|group| group.0 == key) {
                Some(group) => group.1.push(member),
                None => groups.push((key, vec![member])),
            }
        }
    }
    let mut caps: Vec<PoolCap> = groups
        .into_iter()
        .map(|(_, members)| {
            let first = members[0].1.cap.clone();
            // Si de una no se sabe el plan, todas valen lo mismo.
            let known: Option<Vec<f64>> = members
                .iter()
                .map(|(n, _)| accounts[*n].capacity(first.kind))
                .collect();
            let weights = known.unwrap_or_else(|| vec![1.0; members.len()]);
            let whole: f64 = weights.iter().sum();
            let all = || members.iter().map(|(n, m)| (*n, m)).zip(&weights);
            // De menor a mayor: el orden de las cuentas no puede cambiar el redondeo.
            let mut parts: Vec<f64> = all().map(|((_, m), w)| m.cap.used * w).collect();
            parts.sort_by(f64::total_cmp);
            let used = (parts.iter().sum::<f64>() / whole).clamp(0.0, 100.0);
            let timed: Vec<_> = all()
                .filter_map(|((_, m), w)| Some((m.cap.used * w, m.cap.elapsed(now)? * w, *w)))
                .collect();
            let time: f64 = timed.iter().map(|t| t.2).sum();
            let mean =
                |part: fn(&(f64, f64, f64)) -> f64| timed.iter().map(part).sum::<f64>() / time;
            let mut resets: Vec<Reset> = all()
                .filter_map(|((account, m), w)| {
                    Some(Reset {
                        account,
                        at: m.cap.resets_at?,
                        restores: (m.refill * w / whole).round() as i64,
                    })
                })
                .collect();
            resets.sort_by_key(|reset| reset.at);
            let mut columns = vec![None; accounts.len()];
            let pace = (!timed.is_empty()).then(|| Pace::of(mean(|t| t.0), mean(|t| t.1)));
            for (n, member) in members {
                columns[n] = Some(member);
            }
            PoolCap {
                id: first.id,
                kind: first.kind,
                label: first.label,
                members: columns,
                remaining: (100.0 - used).round() as i64,
                pace,
                resets,
            }
        })
        .collect();
    caps.sort_by_cached_key(|cap| order(agent, &cap.id, &cap.label, cap.kind));
    caps
}

/// Qué cuentas no se pudieron leer, y por qué. `collectLimitNotices`.
pub fn notices(places: &[Place]) -> Vec<String> {
    let keys = Keys::new(places);
    let mut shown: HashSet<String> = HashSet::new();
    for place in places {
        let own = native(&keys, place).into_iter();
        shown.extend(own.filter(|one| one.2.is_shown()).map(|one| one.3));
        for hub in place.config.hubs.iter() {
            let read = hub.accounts.iter().filter(|a| a.limits.is_shown());
            shown.extend(read.map(|account| keys.of_hub(place, hub, account)));
        }
    }
    let mut notices: Vec<String> = Vec::new();
    let mut say = |notice: String| {
        if !notices.contains(&notice) {
            notices.push(notice);
        }
    };
    for place in places {
        let label = |subject: &str| match places.len() > 1 {
            true => format!("{} · {subject}", place.label),
            false => subject.to_string(),
        };
        for (_, provider, limits, _) in native(&keys, place) {
            // Una cuenta que simplemente no tiene topes no es un problema.
            let quiet = match &limits.trouble {
                Some(Trouble::Unsupported(why)) => why.is_none() || limits.external.is_some(),
                _ => false,
            };
            if let (false, Some(notice)) = (quiet, limits.notice()) {
                say(format!("{}: {notice}", label(provider.name.trim())));
            }
        }
        for hub in place.config.hubs.iter() {
            let label = label(&hub.label);
            if let Some(error) = &hub.error {
                say(format!("{label}: {error}"));
            } else if hub.empty && !hub.unread.is_empty() {
                let skipped = hub.unread.join(", ");
                say(format!(
                    "{label}: No Codex, Claude, or Grok accounts. Skipped {skipped}."
                ));
            } else if hub.empty {
                say(format!("{label}: No accounts reported."));
            }
            for account in &hub.accounts {
                let key = keys.of_hub(place, hub, account);
                let failed = matches!(account.limits.trouble, Some(Trouble::Failed(_)));
                if let (true, true, Some(notice)) =
                    (failed, shown.insert(key), account.limits.notice())
                {
                    let name = account.email.as_deref().unwrap_or(account.name());
                    say(format!("{label} · {name}: {notice}"));
                }
            }
        }
    }
    notices
}

/// Un agente cuyo uso se mira en su propia página.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub agent: Agent,
    pub label: String,
    pub url: String,
    pub message: Option<String>,
    /// `Codex on MacBook`.
    pub accounts: Vec<String>,
}

/// `collectExternalUsageLinks`.
pub fn links(places: &[Place]) -> Vec<Link> {
    let keys = Keys::new(places);
    let mut links: Vec<Link> = Vec::new();
    for place in places {
        for (agent, provider, limits, _) in native(&keys, place) {
            let Some((label, url)) = &limits.external else {
                continue;
            };
            if provider.auth != "authenticated" {
                continue;
            }
            let message = match &limits.trouble {
                Some(Trouble::Unsupported(why) | Trouble::Failed(why)) => why.clone(),
                _ => None,
            };
            let account = format!("{} on {}", provider.name, place.label);
            let known = links.iter_mut().find(|l| l.agent == agent && l.url == *url);
            match known {
                Some(link) => {
                    link.message = link.message.take().or(message);
                    if !link.accounts.contains(&account) {
                        link.accounts.push(account);
                    }
                }
                None => links.push(Link {
                    agent,
                    label: label.clone(),
                    url: url.clone(),
                    message,
                    accounts: vec![account],
                }),
            }
        }
    }
    links
}

impl Server {
    /// Hace que los agentes digan de nuevo cuánto queda. Lo leído llega por la configuración. `again`:
    /// aunque se haya leído recién.
    pub fn refresh_limits(&self, again: bool) -> Result<(), Failure> {
        self.read(
            "server.refreshProviders",
            &json!({ "limitsOnly": true, "fresh": again }),
        )?;
        Ok(())
    }

    /// Canjea una reposición y devuelve qué pasó, para mostrar. Se manda una sola vez.
    pub fn redeem(&self, redeem: &Redeem) -> Result<String, Failure> {
        let done = self.once("provider.consumeResetCredit", &redeem.input)?;
        if let Some(warning) = owned(&done, "warning") {
            return Ok(warning);
        }
        Ok(match str_of(&done, "outcome") {
            "reset" => "Reset applied. Your windows have cleared.",
            "nothingToReset" => "Nothing to reset right now.",
            "noCredit" => "No reset credit left.",
            "alreadyRedeemed" => "That credit was already redeemed.",
            _ => "Could not use the reset credit.",
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_000_000_000;

    fn when(ms: i64) -> String {
        t3_state::shell::time::iso(NOW + ms)
    }

    fn cap(id: &str, kind: &str, used: f64, resets: i64, length: i64) -> Value {
        json!({ "id": id, "kind": kind, "label": kind, "usedPercent": used,
                "resetsAt": when(resets), "windowDurationMins": length / MINUTE })
    }

    fn config(providers: Value, hubs: Value) -> Config {
        Config::read(&json!({ "providers": providers, "usageLimitSources": hubs }))
    }

    fn provider(id: &str, driver: &str, email: &str, checked: i64, caps: Value) -> Value {
        json!({
            "instanceId": id, "driver": driver, "displayName": id, "enabled": true,
            "installed": true, "auth": { "status": "authenticated", "email": email },
            "usageLimits": { "checkedAt": when(checked), "windows": caps },
        })
    }

    fn hub(caps: Value) -> Value {
        json!([{ "id": "h", "kind": "cliproxy", "label": "Hub", "accounts": [{
            "id": "codex-ana.json", "driver": "codex", "email": "Ana@example.com",
            "plan": "ChatGPT Plus Subscription",
            "usageLimits": { "checkedAt": when(-1000), "windows": caps,
                "resetCredits": { "availableCount": 1, "nextCreditId": "c1",
                                  "nextExpiresAt": when(2 * DAY) } } }] }])
    }

    fn place<'a>(label: &'a str, config: &'a Config) -> Place<'a> {
        Place {
            environment: label,
            label,
            config,
        }
    }

    #[test]
    fn la_misma_cuenta_en_dos_lados_es_una() {
        let old = json!([cap("primary", "session", 10.0, HOUR, 5 * HOUR)]);
        let new = json!([cap("primary", "session", 40.0, HOUR, 5 * HOUR)]);
        let a = config(
            json!([provider("Codex", "codex", "ana@example.com", -9000, old)]),
            json!([]),
        );
        let b = config(json!([]), hub(new));
        let all = accounts(&[place("A", &a), place("B", &b)]);
        assert_eq!(all.len(), 1);
        // Vale lo más nuevo, el canje del repartidor y su correo en lugar del nombre de fábrica.
        assert_eq!(all[0].limits.caps[0].used, 40.0);
        assert_eq!(all[0].name, None);
        assert_eq!(all[0].places, ["A"]);
        assert_eq!(all[0].via, None);
        let choice = &all[0].choices(NOW)[0];
        assert_eq!(choice.summary, "1 banked · expires in 2d 0h");
        assert_eq!(choice.redeem.input["creditId"], "c1");
        assert_eq!(choice.redeem.environment, "B");
    }

    #[test]
    fn el_grupo_promedia_y_dice_cuanto_vuelve() {
        let one = |id: &str, mail: &str, used: f64, resets: i64| {
            let caps = json!([cap("primary", "session", used, resets, 5 * HOUR)]);
            provider(id, "codex", mail, 0, caps)
        };
        let config = config(
            json!([
                one("tarde", "a@x.com", 60.0, 4 * HOUR),
                one("pronto", "b@x.com", 18.0, HOUR)
            ]),
            json!([]),
        );
        let pools = pools(accounts(&[place("A", &config)]), NOW);
        assert_eq!(pools.len(), 1);
        let names: Vec<_> = pools[0].accounts.iter().map(Account::title).collect();
        assert_eq!(names, ["pronto", "tarde"]);
        let cap = &pools[0].caps[0];
        assert_eq!(cap.remaining, 61);
        let next = cap.next(NOW).unwrap();
        assert_eq!((next.account, next.restores), (0, 9));
        // Usado 39 %, pasó la mitad del tiempo.
        assert_eq!(cap.pace, Some(Pace::Under));
        let first = cap.members[0].as_ref().unwrap();
        assert_eq!(first.cap.even(NOW), Some(20));
        assert_eq!(first.cap.refill(NOW).as_deref(), Some("↻ 1h 0m"));
    }

    #[test]
    fn los_planes_pesan_solo_si_se_saben_todos() {
        let one = |id: &str, plan: &str, used: f64| {
            let caps = json!([cap("five_hour", "session", used, HOUR, 5 * HOUR)]);
            let mut one = provider(id, "claudeAgent", id, 0, caps);
            one["auth"]["label"] = plan.into();
            one
        };
        let left = |plan: &str| {
            let config = config(
                json!([one("a", "Pro", 100.0), one("b", plan, 0.0)]),
                json!([]),
            );
            pools(accounts(&[place("A", &config)]), NOW)[0].caps[0].remaining
        };
        assert_eq!((left("Max"), left("Otro")), (83, 50));
    }

    #[test]
    fn con_la_semana_agotada_la_sesion_no_sirve() {
        let caps = json!([
            cap("five_hour", "session", 20.0, HOUR, 5 * HOUR),
            cap("seven_day", "weekly", 100.0, 2 * DAY, 7 * DAY)
        ]);
        let config = config(
            json!([provider("c", "claudeAgent", "a@x.com", 0, caps)]),
            json!([]),
        );
        let pools = pools(accounts(&[place("A", &config)]), NOW);
        let session = &pools[0].caps[0];
        assert_eq!((session.kind, session.remaining), (Kind::Session, 0));
        assert_eq!(session.pace, None);
        assert_eq!(session.next(NOW).unwrap().at, NOW + 2 * DAY);
    }

    #[test]
    fn antigravity_muestra_primero_los_de_gemini() {
        let mut caps = json!([
            cap("3p-weekly", "weekly", 1.0, DAY, 7 * DAY),
            cap("3p-session", "session", 1.0, HOUR, 5 * HOUR),
            cap("gemini-weekly", "weekly", 1.0, DAY, 7 * DAY)
        ]);
        caps[0]["label"] = "Claude and GPT Weekly".into();
        caps[1]["label"] = "Claude and GPT Session".into();
        let config = config(
            json!([provider("agy", "antigravity", "a@x.com", 0, caps)]),
            json!([]),
        );
        let pools = pools(accounts(&[place("A", &config)]), NOW);
        let ids: Vec<_> = pools[0].caps.iter().map(|cap| cap.id.as_str()).collect();
        assert_eq!(ids, ["gemini-weekly", "3p-session", "3p-weekly"]);
    }

    #[test]
    fn avisa_lo_que_no_se_pudo_leer() {
        let mut denied = provider("Claude", "claudeAgent", "a@x.com", 0, json!([]));
        denied["usageLimits"]["needsUsageAccess"] = true.into();
        let mut none = provider("Codex", "codex", "a@x.com", 0, json!([]));
        none["usageLimits"]["unavailable"] = json!({ "reason": "unsupported" });
        let ajeno = provider("Cursor", "cursor", "a@x.com", 0, json!([]));
        let hubs = json!([
            { "id": "1", "kind": "cliproxy", "label": "Vacío", "accounts": [] },
            { "id": "2", "kind": "cliproxy", "label": "Roto", "accounts": [], "error": "No contesta" }
        ]);
        let config = config(json!([denied, none, ajeno]), hubs);
        assert_eq!(
            notices(&[place("A", &config)]),
            [
                "Claude: Allow usage access to show this agent's limits.",
                "Vacío: No accounts reported.",
                "Roto: No contesta"
            ]
        );
        assert!(accounts(&[place("A", &config)]).is_empty());
    }

    #[test]
    fn duraciones() {
        let all = [0, 1, 5 * MINUTE, 113 * MINUTE, 53 * HOUR].map(duration);
        assert_eq!(all, ["0m", "1m", "5m", "1h 53m", "2d 5h"]);
    }
}
