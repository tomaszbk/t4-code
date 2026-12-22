//! Cuánto se usó cada agente: pedirlo, y juntar lo de varias computadoras sin contar dos veces.
//!
//! Portado de T3 Code (MIT): `packages/shared/src/{usageMerge,usageFormat,usageFormatCopy}.ts` y
//! `packages/client-runtime/src/state/{usage,usageAccess}.ts`. Solo cuenta los agentes que T4 usa.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use serde_json::{Value, json};
use t3_state::record::{flag, millis, str_of, text};

use crate::{Config, Failure, Server};
use t3_state::shell::time::iso;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// `USAGE_CONTRACT_VERSION`, y desde cuál se puede sumar.
const CONTRACT: i64 = 6;
const COMPATIBLE_SINCE: i64 = 4;
/// Una lectura de hace menos sirve igual.
const FRESH_FOR: i64 = 60_000;

/// Los agentes cuyo uso se cuenta, en el orden en que se muestran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Agent {
    Codex,
    Claude,
    Antigravity,
}

impl Agent {
    pub const ALL: [Agent; 3] = [Agent::Codex, Agent::Claude, Agent::Antigravity];

    pub fn id(self) -> &'static str {
        match self {
            Agent::Codex => "codex",
            Agent::Claude => "claude",
            Agent::Antigravity => "antigravity",
        }
    }

    /// El tipo de proveedor.
    pub fn driver(self) -> &'static str {
        match self {
            Agent::Codex => "codex",
            Agent::Claude => "claudeAgent",
            Agent::Antigravity => "antigravity",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Agent::Codex => "Codex",
            Agent::Claude => "Claude Code",
            Agent::Antigravity => "Antigravity",
        }
    }

    pub fn parse(id: &str) -> Option<Agent> {
        Self::ALL.into_iter().find(|agent| agent.id() == id)
    }

    pub fn of_driver(driver: &str) -> Option<Agent> {
        Self::ALL.into_iter().find(|agent| agent.driver() == driver)
    }
}

/// De cuándo a cuándo. Un período es un día (la medianoche UTC de esa fecha) o una hora (su comienzo).
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    since_day: i64,
    until_day: i64,
    /// Las últimas 24 horas, de a una.
    hours: Option<(i64, i64)>,
    zone: TimeZone,
    zone_name: String,
}

fn at(ms: i64, zone: &TimeZone) -> Zoned {
    Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(zone.clone())
}

fn day_of(ms: i64, zone: &TimeZone) -> i64 {
    let date = at(ms, zone).date();
    let utc = date.to_zoned(TimeZone::UTC);
    utc.map_or(0, |utc| utc.timestamp().as_millisecond())
}

fn day_text(day: i64) -> String {
    at(day, &TimeZone::UTC).strftime("%Y-%m-%d").to_string()
}

fn read_day(text: &str) -> Option<i64> {
    let date: jiff::civil::Date = text.parse().ok()?;
    let utc = date.to_zoned(TimeZone::UTC).ok()?;
    Some(utc.timestamp().as_millisecond())
}

impl Window {
    /// Los últimos `days` días con hoy, o las últimas 24 horas si es uno. `makeWindow`.
    pub fn last(days: i64, now: i64) -> Window {
        Self::last_in(days, now, TimeZone::system())
    }

    fn last_in(days: i64, now: i64, zone: TimeZone) -> Window {
        // Sin un nombre que el servidor entienda, se cuenta en UTC.
        let (zone, zone_name) = match zone.iana_name() {
            Some(name) => (zone.clone(), name.to_string()),
            None => (TimeZone::UTC, "UTC".to_string()),
        };
        if days == 1 {
            let until = now.div_euclid(MINUTE) * MINUTE;
            let since = until - DAY;
            return Window {
                since_day: day_of(since, &zone),
                until_day: day_of(until, &zone),
                hours: Some((since, until)),
                zone,
                zone_name,
            };
        }
        let until_day = day_of(now, &zone);
        Window {
            since_day: until_day - (days - 1) * DAY,
            until_day,
            hours: None,
            zone,
            zone_name,
        }
    }

    pub fn is_hourly(&self) -> bool {
        self.hours.is_some()
    }

    /// Todos los períodos, haya o no actividad.
    pub fn periods(&self) -> Vec<i64> {
        let (from, to, step) = match self.hours {
            Some((since, until)) => (since, until - 1, HOUR),
            None => (self.since_day, self.until_day, DAY),
        };
        (0..)
            .map(|n| from + n * step)
            .take_while(|p| *p <= to)
            .collect()
    }

    fn input(&self) -> Value {
        let mut input = json!({
            "sinceDay": day_text(self.since_day),
            "untilDay": day_text(self.until_day),
            "timeZone": self.zone_name,
            "resolution": if self.is_hourly() { "hour" } else { "day" },
        });
        if let Some((since, until)) = self.hours {
            input["sinceTime"] = iso(since).into();
            input["untilTime"] = iso(until).into();
        }
        input
    }

    fn dated_hour(&self, ms: i64, twelve: bool) -> String {
        let at = at(ms, &self.zone);
        let form = if twelve {
            "%b %-d, %-I %p"
        } else {
            "%b %-d, %H:00"
        };
        at.strftime(form).to_string()
    }

    /// `formatHourShort`: con el huso, si esa hora se repite por un cambio de horario.
    fn hour(&self, ms: i64, twelve: bool) -> String {
        let wall = |ms: i64| at(ms, &self.zone).strftime("%Y-%m-%d %H").to_string();
        let repeated = [ms - HOUR, ms + HOUR]
            .into_iter()
            .any(|o| wall(o) == wall(ms));
        let form = match (twelve, repeated) {
            (true, false) => "%-I %p",
            (true, true) => "%-I %p %Z",
            (false, false) => "%H:00",
            (false, true) => "%H:00 %Z",
        };
        at(ms, &self.zone).strftime(form).to_string()
    }

    /// El nombre de un período en el eje.
    pub fn period(&self, period: i64, twelve: bool) -> String {
        match self.is_hourly() {
            true => self.hour(period, twelve),
            false => day_short(period),
        }
    }

    /// El mismo en la tabla: si el primero y el último caen a la misma hora, llevan la fecha.
    pub fn row(&self, period: i64, twelve: bool) -> String {
        if let (true, Some(first), Some(last)) = (
            self.is_hourly(),
            self.periods().first().copied(),
            self.periods().last().copied(),
        ) && first != last
            && (period == first || period == last)
            && self.hour(first, twelve) == self.hour(last, twelve)
        {
            return self.dated_hour(period, twelve);
        }
        self.period(period, twelve)
    }

    /// El mismo al pasar por el gráfico: `5 PM yesterday`.
    pub fn pointed(&self, period: i64, twelve: bool) -> String {
        let Some((_, until)) = self.hours else {
            return day_short(period);
        };
        let ago = (day_of(until, &self.zone) - day_of(period, &self.zone)) / DAY;
        match ago {
            0 => format!("{} today", self.hour(period, twelve)),
            1 => format!("{} yesterday", self.hour(period, twelve)),
            _ => self.dated_hour(period, twelve),
        }
    }
}

fn day_short(day: i64) -> String {
    at(day, &TimeZone::UTC).strftime("%b %-d").to_string()
}

/// Cuándo se repone algo: `6:40 PM`, `tomorrow at 6:40 PM` o `12/25 6:40 PM`.
/// `formatUpcomingTimestamp` de `apps/web/src/timestampFormat.ts`.
pub fn upcoming(when: i64, now: i64, twelve: bool) -> String {
    upcoming_in(when, now, twelve, &TimeZone::system())
}

fn upcoming_in(when: i64, now: i64, twelve: bool, zone: &TimeZone) -> String {
    let at_ = at(when, zone);
    let time = at_
        .strftime(if twelve { "%-I:%M %p" } else { "%H:%M" })
        .to_string();
    let day = |ms| day_of(ms, zone) / DAY;
    match day(when) - day(now) {
        0 => time,
        1 => format!("tomorrow at {time}"),
        _ if at_.year() == at(now, zone).year() => format!("{} {time}", at_.strftime("%-m/%-d")),
        _ => format!("{} {time}", at_.strftime("%-m/%-d/%Y")),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tokens {
    pub input: f64,
    pub cached: f64,
    pub written: f64,
    pub output: f64,
    /// Ya está contado en `output`.
    pub reasoning: f64,
}

impl Tokens {
    fn read(value: &Value) -> Tokens {
        let n = |field: &str| value[field].as_f64().unwrap_or(0.0);
        Tokens {
            input: n("uncachedInputTokens"),
            cached: n("cachedInputTokens"),
            written: n("cacheCreationTokens"),
            output: n("outputTokens"),
            reasoning: n("reasoningTokens"),
        }
    }

    pub fn total(&self) -> f64 {
        self.input + self.cached + self.written + self.output
    }

    fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.cached += other.cached;
        self.written += other.written;
        self.output += other.output;
        self.reasoning += other.reasoning;
    }
}

/// Lo gastado en cada clase de texto. `other`: lo que el agente informó sin repartir.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ByType {
    pub input: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub output: f64,
    pub other: f64,
}

impl ByType {
    fn known(&self) -> f64 {
        self.input + self.cache_read + self.cache_write + self.output
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BySpeed {
    pub standard: f64,
    pub fast: f64,
    pub ultrafast: f64,
    /// Cuánto de eso es por ir más rápido.
    pub premium: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct Bucket {
    day: i64,
    hour: Option<i64>,
    agent: Agent,
    model: String,
    path: Option<String>,
    tokens: Tokens,
    cost: f64,
    savings: f64,
    priced_cached: Option<f64>,
    by_type: Option<ByType>,
    fast: f64,
    ultrafast: f64,
    premium: f64,
    /// Con precios del modelo; si no, lo informó el agente o no hay precio.
    priced: bool,
    records: f64,
    unpriced: f64,
}

impl Bucket {
    fn read(value: &Value) -> Option<Bucket> {
        let n = |field: &str| value[field].as_f64().unwrap_or(0.0);
        let types = &value["categoryCostUsd"];
        let t = |field: &str| types[field].as_f64().unwrap_or(0.0);
        Some(Bucket {
            day: read_day(str_of(value, "day"))?,
            hour: text(value, "hourStart").map(|_| millis(value, "hourStart")),
            agent: Agent::parse(str_of(value, "provider"))?,
            model: text(value, "model")?.to_string(),
            path: text(value, "sourcePath").map(str::to_string),
            tokens: Tokens::read(&value["totals"]),
            cost: n("costUsd"),
            savings: n("cacheSavingsUsd"),
            priced_cached: value["pricedCachedInputTokens"].as_f64(),
            by_type: types.is_object().then(|| ByType {
                input: t("input"),
                cache_read: t("cacheRead"),
                cache_write: t("cacheWrite"),
                output: t("output"),
                other: 0.0,
            }),
            fast: n("fastCostUsd"),
            ultrafast: n("ultrafastCostUsd"),
            premium: n("speedPremiumUsd"),
            priced: str_of(value, "costSource") == "modelPriced",
            records: n("records"),
            unpriced: n("unpricedRecords"),
        })
    }

    fn cell(&self) -> (i64, Option<i64>, Agent, &str) {
        (self.day, self.hour, self.agent, &self.model)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Ok,
    Partial,
    Failed,
    Missing,
}

#[derive(Debug, Clone, PartialEq)]
struct Source {
    agent: Agent,
    path: String,
    /// La misma carpeta leída desde dos lados tiene la misma clave.
    key: String,
    physical: Option<String>,
    status: Status,
    malformed: f64,
    sessions: f64,
    message: Option<String>,
    refreshing: bool,
}

impl Source {
    fn read(value: &Value) -> Option<Source> {
        let print = &value["fingerprint"];
        let agent = str_of(print, "provider");
        let path = str_of(print, "resolvedHomePath");
        let key = [
            str_of(print, "hostId"),
            agent,
            path,
            str_of(print, "volumeId"),
        ]
        .join("\0");
        Some(Source {
            agent: Agent::parse(agent)?,
            path: path.into(),
            key,
            physical: text(print, "physicalSourceId").map(|id| format!("\0{agent}\0{id}")),
            status: match str_of(value, "status") {
                "ok" => Status::Ok,
                "partial" => Status::Partial,
                "missing" => Status::Missing,
                _ => Status::Failed,
            },
            malformed: value["malformedRecords"].as_f64().unwrap_or(0.0),
            sessions: value["distinctSessions"].as_f64().unwrap_or(0.0),
            message: text(value, "message").map(str::to_string),
            refreshing: flag(value, "refreshing"),
        })
    }
}

/// Un agente cuyo historial el servidor no lee hasta que se lo permitan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub instance: String,
    pub driver: String,
}

/// Lo que contesta una computadora.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    contract: i64,
    read_at: i64,
    buckets: Vec<Bucket>,
    sources: Vec<Source>,
    filter: Value,
    asks: Vec<Ask>,
}

impl Summary {
    pub fn read(value: &Value) -> Summary {
        fn all<'a>(value: &'a Value, field: &str) -> impl Iterator<Item = &'a Value> {
            value[field].as_array().into_iter().flatten()
        }
        Summary {
            contract: value["contractVersion"].as_i64().unwrap_or(0),
            read_at: millis(value, "readAt"),
            buckets: all(value, "buckets").filter_map(Bucket::read).collect(),
            sources: all(value, "sources").filter_map(Source::read).collect(),
            filter: value["modelFilter"].clone(),
            asks: all(value, "accessRequests")
                .map(|ask| Ask {
                    instance: str_of(ask, "instanceId").into(),
                    driver: str_of(ask, "driver").into(),
                })
                .filter(|ask| Agent::of_driver(&ask.driver).is_some())
                .collect(),
        }
    }

    /// Se entiende lo que cuenta: ni muy viejo ni más nuevo que esta app.
    pub fn is_compatible(&self) -> bool {
        (COMPATIBLE_SINCE..=CONTRACT).contains(&self.contract)
    }

    /// Todavía hay carpetas leyéndose: estos números son los de la vez anterior.
    pub fn refreshing(&self) -> Vec<Agent> {
        let all = self.sources.iter().filter(|source| source.refreshing);
        all.map(|source| source.agent)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Los agentes por los que hay que preguntar. Se mira contra los ajustes de ahora: la respuesta
    /// pudo haberse guardado mientras se leía. `unansweredUsageAccessRequests`.
    pub fn unanswered(&self, config: &Config) -> Vec<Ask> {
        let pending = |ask: &&Ask| {
            config.settings["providerInstances"][&ask.instance]["usageAccess"].is_null()
                && config.provider(&ask.instance).is_some_and(|p| p.enabled)
        };
        self.asks.iter().filter(pending).cloned().collect()
    }

    fn of_source<'a>(&'a self, source: &'a Source) -> impl Iterator<Item = &'a Bucket> {
        let alone = self
            .sources
            .iter()
            .filter(|s| s.agent == source.agent)
            .count()
            == 1;
        self.buckets.iter().filter(move |bucket| {
            bucket.agent == source.agent
                && match &bucket.path {
                    Some(path) => *path == source.path,
                    None => alone,
                }
        })
    }
}

/// Lo que contestó una computadora, con su nombre.
pub struct Reading<'a> {
    pub environment: &'a str,
    pub label: &'a str,
    pub summary: &'a Summary,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Amount {
    pub cost: f64,
    pub tokens: f64,
}

impl Amount {
    fn add(&mut self, bucket: &Bucket) {
        self.cost += bucket.cost;
        self.tokens += bucket.tokens.total();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentTotals {
    pub agent: Agent,
    pub amount: Amount,
    pub sessions: f64,
    /// Qué parte del total es, de 0 a 1.
    pub cost_share: f64,
    pub token_share: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelTotals {
    pub agent: Agent,
    pub model: String,
    pub amount: Amount,
    pub cost_share: f64,
    pub token_share: f64,
    records: f64,
    unpriced: f64,
}

impl ModelTotals {
    /// Nada de lo suyo tiene precio: no se muestra una cifra en dólares.
    pub fn is_unpriced(&self) -> bool {
        self.records > 0.0 && self.unpriced >= self.records
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Period {
    pub total: Amount,
    pub by_agent: BTreeMap<Agent, Amount>,
}

/// Cuánto se ahorró por no volver a leer lo mismo, y si se sabe entero.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Savings {
    All(f64),
    Some(f64),
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Merged {
    pub total: Amount,
    pub tokens: Tokens,
    pub sessions: f64,
    pub agents: Vec<AgentTotals>,
    /// De más a menos costo.
    pub models: Vec<ModelTotals>,
    /// Por día o por hora, según lo que se haya pedido.
    pub periods: BTreeMap<i64, Period>,
    /// Qué parte de los registros no tiene precio.
    pub unpriced_share: f64,
    pub savings: Savings,
    pub by_type: ByType,
    pub by_speed: BySpeed,
    /// Carpetas que vieron dos computadoras: se contaron una vez.
    pub duplicates: Vec<String>,
    /// Computadoras que no se pudieron sumar, con el motivo.
    pub excluded: Vec<(String, String)>,
    /// Lo que conviene avisar sobre lo leído.
    pub messages: Vec<String>,
}

/// Las claves que son la misma carpeta: por las tres señas de siempre, o porque el servidor dice que
/// es la misma (`sourceIdentity`).
struct Identity(HashMap<String, String>);

impl Identity {
    fn new<'a>(sources: impl Iterator<Item = &'a Source>) -> Identity {
        let mut identity = Identity(HashMap::new());
        for source in sources {
            if let Some(physical) = &source.physical {
                let (a, b) = (identity.root(&source.key), identity.root(physical));
                if a != b {
                    identity.0.insert(a, b);
                }
            }
        }
        identity
    }

    fn root(&self, key: &str) -> String {
        let mut key = key;
        while let Some(next) = self.0.get(key) {
            key = next;
        }
        key.to_string()
    }
}

/// `CacheSavings`.
#[derive(Default)]
struct Saving {
    amount: f64,
    records: bool,
    priced: bool,
    unknown: bool,
}

impl Saving {
    fn add(&mut self, bucket: &Bucket) {
        self.records |= bucket.records > 0.0;
        let cached = bucket.tokens.cached;
        if cached == 0.0 {
            return;
        }
        self.amount += bucket.savings;
        if let Some(priced) = bucket.priced_cached {
            self.priced |= priced > 0.0;
            self.unknown |= priced < cached;
            return;
        }
        // Los servidores viejos no lo dicen: se deduce de si está todo repartido.
        let known = bucket.unpriced == 0.0
            && match &bucket.by_type {
                None => bucket.priced,
                Some(types) => bucket.cost - types.known() < 1e-5,
            };
        self.priced |= known || bucket.savings != 0.0;
        self.unknown |= !known;
    }

    fn result(&self) -> Savings {
        match (self.records, self.unknown, self.priced) {
            (false, ..) => Savings::Unknown,
            (_, false, _) => Savings::All(self.amount),
            (.., true) => Savings::Some(self.amount),
            _ => Savings::Unknown,
        }
    }
}

/// Junta lo de varias computadoras. Una carpeta que leyeron dos se cuenta una vez, con la lectura más
/// completa y más nueva. `mergeUsage`.
pub fn merge(readings: &[Reading], hidden: &BTreeSet<Agent>) -> Merged {
    let mut merged = Merged::default();
    let mut all: Vec<&Reading> = Vec::new();
    for reading in readings {
        match reading.summary.is_compatible() {
            true => all.push(reading),
            false => merged.excluded.push((
                reading.label.to_string(),
                match reading.summary.contract < CONTRACT {
                    true => format!(
                        "{} runs an older server version and is excluded from totals.",
                        reading.label
                    ),
                    false => format!(
                        "This client is older than the server on {}; its usage is excluded from totals.",
                        reading.label
                    ),
                },
            )),
        }
    }
    all.sort_by_key(|r| {
        (
            std::cmp::Reverse(r.summary.read_at),
            r.environment.to_string(),
        )
    });
    let visible = |source: &&Source| !hidden.contains(&source.agent);
    let sources = || {
        let each = |(n, r): (usize, &&Reading)| {
            let summary = r.summary;
            (0..summary.sources.len()).map(move |i| (n, i))
        };
        all.iter().enumerate().flat_map(each).collect::<Vec<_>>()
    };
    let source = |(n, i): (usize, usize)| &all[n].summary.sources[i];
    let identity = Identity::new(all.iter().flat_map(|r| r.summary.sources.iter()));

    // Quién cuenta cada carpeta.
    let mut owner: HashMap<String, (usize, usize)> = HashMap::new();
    let mut sessions: HashMap<String, f64> = HashMap::new();
    for status in [Status::Ok, Status::Partial, Status::Failed] {
        for at in sources() {
            let one = source(at);
            if one.status != status || !visible(&one) {
                continue;
            }
            let key = identity.root(&one.key);
            if owner.contains_key(&key) {
                let label = all[at.0].label;
                merged.duplicates.push(format!("{label}: {}", one.path));
                continue;
            }
            sessions.insert(key.clone(), one.sessions);
            owner.insert(key, at);
        }
    }

    // Una lectura incompleta pero más nueva puede tener días que la completa no tiene.
    let mut extra: HashSet<*const Bucket> = HashSet::new();
    // Día, hora, agente y modelo.
    type Cell<'a> = (i64, Option<i64>, Agent, &'a str);
    let mut seen: HashMap<String, HashSet<Cell>> = HashMap::new();
    for at in sources() {
        let one = source(at);
        if one.status != Status::Partial || !visible(&one) {
            continue;
        }
        let key = identity.root(&one.key);
        let Some(&first) = owner.get(&key) else {
            continue;
        };
        let (mine, theirs) = (all[at.0].summary, all[first.0].summary);
        if source(first).status != Status::Ok
            || mine.read_at <= theirs.read_at
            || mine.filter != theirs.filter
        {
            continue;
        }
        let cells = seen
            .entry(key.clone())
            .or_insert_with(|| theirs.of_source(source(first)).map(Bucket::cell).collect());
        let mut added = false;
        for bucket in mine.of_source(one) {
            if cells.insert(bucket.cell()) {
                extra.insert(bucket);
                added = true;
            }
        }
        if added {
            let known = sessions.entry(key).or_default();
            *known = known.max(one.sessions);
        }
    }

    let mut agents: BTreeMap<Agent, (Amount, f64)> = BTreeMap::new();
    let mut models: Vec<ModelTotals> = Vec::new();
    let mut place: HashMap<(Agent, &str), usize> = HashMap::new();
    let mut saving = Saving::default();
    let (mut records, mut unpriced) = (0.0, 0.0);
    for (n, reading) in all.iter().enumerate() {
        let mut owned: HashSet<(Agent, Option<&str>)> = HashSet::new();
        for (i, one) in reading.summary.sources.iter().enumerate() {
            let key = identity.root(&one.key);
            if one.status == Status::Missing || owner.get(&key) != Some(&(n, i)) {
                continue;
            }
            owned.insert((one.agent, None));
            owned.insert((one.agent, Some(&one.path)));
            let own = sessions.get(&key).copied().unwrap_or(one.sessions);
            merged.sessions += own;
            if own > 0.0 {
                agents.entry(one.agent).or_default().1 += own;
            }
        }
        for bucket in &reading.summary.buckets {
            let mine = owned.contains(&(bucket.agent, bucket.path.as_deref()));
            if hidden.contains(&bucket.agent)
                || !(mine || extra.contains(&std::ptr::from_ref(bucket)))
            {
                continue;
            }
            merged.total.add(bucket);
            merged.tokens.add(&bucket.tokens);
            saving.add(bucket);
            records += bucket.records;
            unpriced += bucket.unpriced;
            if let Some(types) = &bucket.by_type {
                merged.by_type.input += types.input;
                merged.by_type.cache_read += types.cache_read;
                merged.by_type.cache_write += types.cache_write;
                merged.by_type.output += types.output;
            }
            merged.by_speed.fast += bucket.fast;
            merged.by_speed.ultrafast += bucket.ultrafast;
            merged.by_speed.premium += bucket.premium;
            agents.entry(bucket.agent).or_default().0.add(bucket);
            let slot = *place
                .entry((bucket.agent, &bucket.model))
                .or_insert_with(|| {
                    models.push(ModelTotals {
                        agent: bucket.agent,
                        model: bucket.model.clone(),
                        amount: Amount::default(),
                        cost_share: 0.0,
                        token_share: 0.0,
                        records: 0.0,
                        unpriced: 0.0,
                    });
                    models.len() - 1
                });
            let model = &mut models[slot];
            model.amount.add(bucket);
            model.records += bucket.records;
            model.unpriced += bucket.unpriced;
            let period = merged
                .periods
                .entry(bucket.hour.unwrap_or(bucket.day))
                .or_default();
            period.total.add(bucket);
            period.by_agent.entry(bucket.agent).or_default().add(bucket);
        }
    }

    let total = merged.total;
    let share = |part: f64, whole: f64| if whole == 0.0 { 0.0 } else { part / whole };
    merged.agents = agents
        .into_iter()
        .map(|(agent, (amount, sessions))| AgentTotals {
            agent,
            amount,
            sessions,
            cost_share: share(amount.cost, total.cost),
            token_share: share(amount.tokens, total.tokens),
        })
        .collect();
    for model in &mut models {
        model.cost_share = share(model.amount.cost, total.cost);
        model.token_share = share(model.amount.tokens, total.tokens);
    }
    models.sort_by(|a, b| {
        let cost = b.amount.cost.total_cmp(&a.amount.cost);
        cost.then(b.amount.tokens.total_cmp(&a.amount.tokens))
    });
    merged.models = models;
    merged.unpriced_share = share(unpriced, records);
    merged.savings = saving.result();
    merged.by_type.other = (total.cost - merged.by_type.known()).max(0.0);
    merged.by_speed.standard =
        (total.cost - merged.by_speed.fast - merged.by_speed.ultrafast).max(0.0);
    let shown = all.iter().flat_map(|r| r.summary.sources.iter());
    merged.messages = messages(shown.filter(visible), &identity);
    merged
}

/// `usageSourceMessages`.
fn messages<'a>(sources: impl Iterator<Item = &'a Source>, identity: &Identity) -> Vec<String> {
    let mut messages: Vec<String> = Vec::new();
    let mut malformed: HashMap<String, f64> = HashMap::new();
    for source in sources {
        let bad = source.malformed > 0.0;
        let speaks = match source.status {
            Status::Partial | Status::Failed => true,
            Status::Missing => bad,
            Status::Ok => false,
        };
        if !speaks {
            continue;
        }
        let mut message = source.message.as_deref().unwrap_or("");
        if bad {
            let known = malformed.entry(identity.root(&source.key)).or_default();
            *known = known.max(source.malformed);
            // El servidor lo agrega también a su mensaje: se dice una sola vez, sumado.
            let own = format!(
                "{} malformed or inconsistent usage record(s) were skipped; usage may be incomplete.",
                source.malformed
            );
            message = message.strip_suffix(&own).unwrap_or(message).trim();
        }
        if !message.is_empty() && !messages.iter().any(|m| m == message) {
            messages.push(message.to_string());
        }
    }
    let total: f64 = malformed.values().sum();
    if total > 0.0 {
        let (noun, verb) = match total == 1.0 {
            true => ("record", "was"),
            false => ("records", "were"),
        };
        messages.push(format!(
            "{total} malformed or inconsistent usage {noun} {verb} skipped; usage may be incomplete."
        ));
    }
    messages
}

fn thousands(digits: &str) -> String {
    let mut out = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Redondea un número ya escrito, sin signo, a `places` decimales: la mitad va para arriba.
fn half_up(number: &str, places: usize) -> String {
    let (whole, rest) = number.split_once('.').unwrap_or((number, ""));
    let mut digits: Vec<u8> = whole.bytes().collect();
    digits.extend(rest.bytes().chain(std::iter::repeat(b'0')).take(places));
    if rest.as_bytes().get(places).is_some_and(|d| *d >= b'5') {
        let nines = digits.iter().rev().take_while(|d| **d == b'9').count();
        let last = digits.len() - nines;
        digits[last..].fill(b'0');
        match last {
            0 => digits.insert(0, b'1'),
            _ => digits[last - 1] += 1,
        }
    }
    let mut text = String::from_utf8_lossy(&digits).into_owned();
    if places > 0 {
        text.insert(text.len() - places, '.');
    }
    text
}

/// `$1,234.50`. Como `Intl.NumberFormat`, redondea el número tal como se escribe: 1.005 es 1.01.
pub fn usd(value: f64) -> String {
    let text = half_up(&value.abs().to_string(), 2);
    let (whole, cents) = text.split_once('.').unwrap_or((&text, "00"));
    let zero = text.bytes().all(|b| matches!(b, b'0' | b'.'));
    let sign = if value < 0.0 && !zero { "-" } else { "" };
    format!("{sign}${}.{cents}", thousands(whole))
}

pub fn count(value: f64) -> String {
    thousands(&(value.max(0.0).round() as u64).to_string())
}

/// Tres cifras y la unidad: `531M`, `13.2M`, `7.73M`. `formatTokens`.
pub fn tokens(value: f64) -> String {
    let value = value.max(0.0);
    if value.round() < 1e3 {
        return format!("{}", value.round());
    }
    let units = ["K", "M", "B", "T"];
    let mut unit = 0;
    let scale = |unit: usize| 1e3f64.powi(unit as i32 + 1);
    // Se elige ya redondeado: 999.999 es 1M y no 1000K.
    while value / scale(unit) >= 999.5 && unit < units.len() - 1 {
        unit += 1;
    }
    let digits = match value / scale(unit) {
        100.0.. => 0,
        10.0..100.0 => 1,
        _ => 2,
    };
    let step = 10f64.powi(digits);
    let rounded = (value / (scale(unit) / step)).round() / step;
    let fixed = format!("{rounded:.0$}", digits as usize);
    let fixed = match fixed.split_once('.') {
        Some((whole, rest)) if rest.bytes().all(|b| b == b'0') => whole,
        _ => &fixed,
    };
    format!("{fixed}{}", units[unit])
}

/// Un decimal. Lo que no llega al total no dice 100 %, y lo que no es nada no dice 0 %.
pub fn percent(share: f64) -> String {
    let percent = share * 100.0;
    if percent > 0.0 && percent < 0.1 {
        return "<0.1%".into();
    }
    if percent < 100.0 && percent > 99.9 {
        return ">99.9%".into();
    }
    // Como `toFixed`, que mira el número exacto: 1.45 es 1.4 y 12.25 es 12.3.
    format!("{}%", half_up(&format!("{:.60}", percent.max(0.0)), 1))
}

/// Qué parte de una lectura llegó.
pub enum Progress {
    /// Los números de la vez anterior; siguen viniendo otros.
    Partial(Summary),
    Done(Summary),
}

impl Server {
    /// Si la sesión puede ver el uso, y si puede cambiar los agentes.
    pub fn usage_rights(&self) -> Result<(bool, bool), Failure> {
        let session = self.get("/api/auth/session")?;
        let can = |scope: &str, before: &str| {
            crate::server::granted(&session, scope)
                // Un servidor viejo no separa los permisos.
                || (session["permissions"].is_null()
                    && session["auth"]["serverUpdateScope"].is_null()
                    && crate::server::granted(&session, before))
        };
        Ok((
            can("diagnostics:read", "orchestration:read"),
            can("providers:manage", "orchestration:operate"),
        ))
    }

    /// Lo que se usó en ese tiempo. Llama a `each` con lo que ya se sabe y al final con lo leído de
    /// nuevo: la primera vez puede tardar. `filter` son los modelos elegidos en los ajustes del
    /// servidor; `again` relee todo, con precios nuevos.
    pub fn usage(
        &self,
        window: &Window,
        filter: &Value,
        again: bool,
        mut each: impl FnMut(Progress),
    ) -> Result<(), Failure> {
        let ask = |extra: Value| {
            let mut input = window.input();
            if !filter.is_null() {
                input["modelFilter"] = filter.clone();
            }
            for (field, value) in extra.as_object().into_iter().flatten() {
                input[field] = value.clone();
            }
            let answer = self.read("server.getUsageSummary", &input)?;
            Ok::<_, Failure>(Summary::read(&answer))
        };
        let mut done = |summary: Summary| match summary.refreshing().is_empty() {
            true => {
                each(Progress::Done(summary));
                true
            }
            false => {
                each(Progress::Partial(summary));
                false
            }
        };
        let first = if again {
            // Si no puede traer precios, se lee igual con los que haya.
            let _ = self.read("server.refreshUsageRates", &json!({}));
            ask(json!({}))?
        } else {
            // Un servidor que no lo sabe hacer contesta que no: se sigue con la lectura común.
            if let Ok(known) = ask(json!({ "provisional": true }))
                && done(known)
            {
                return Ok(());
            }
            ask(json!({ "maxStaleMs": FRESH_FOR }))?
        };
        if done(first.clone()) {
            return Ok(());
        }
        let last = match again {
            true => ask(json!({ "awaitRefresh": true })),
            false => ask(json!({ "awaitRefresh": true, "maxStaleMs": FRESH_FOR })),
        };
        each(Progress::Done(last.unwrap_or(first)));
        Ok(())
    }

    /// Guarda si T3 puede leer el historial y la sesión de un agente. `instance` es su entrada en los
    /// ajustes tal como está, o `Null` si no tiene.
    pub fn allow_usage(&self, ask: &Ask, instance: &Value, allow: bool) -> Result<(), Failure> {
        let mut instance = match instance.is_object() {
            true => instance.clone(),
            false => json!({ "driver": ask.driver }),
        };
        instance["usageAccess"] = if allow { "allowed" } else { "denied" }.into();
        self.once(
            "server.updateSettings",
            &json!({
                "patch": {},
                "providerInstanceMutation": {
                    "operation": "upsert",
                    "instanceId": ask.instance,
                    "instance": instance,
                },
            }),
        )?;
        Ok(())
    }
}

/// Lo que se le permite a T3 leer de un agente. `usageAccessReadsLabel`.
pub fn reads(driver: &str) -> &'static str {
    match driver {
        "claudeAgent" | "antigravity" => "Session history and sign-in",
        _ => "Session history",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(day: &str, agent: &str, model: &str, cost: f64, tokens: u64) -> Value {
        json!({
            "day": day, "provider": agent, "model": model, "costUsd": cost,
            "totals": { "uncachedInputTokens": tokens, "cachedInputTokens": 0,
                        "cacheCreationTokens": 0, "outputTokens": 0, "reasoningTokens": 0 },
            "cacheSavingsUsd": 0, "costSource": "modelPriced", "records": 1,
            "unpricedRecords": 0, "sessions": 1,
        })
    }

    fn source(host: &str, agent: &str, status: &str, sessions: u64) -> Value {
        json!({
            "fingerprint": { "hostId": host, "provider": agent, "resolvedHomePath": "/h",
                             "volumeId": "1:2" },
            "status": status, "scannedFiles": 1, "skippedFiles": 0, "malformedRecords": 0,
            "distinctSessions": sessions, "message": null,
        })
    }

    fn summary(read_at: &str, buckets: Value, sources: Value) -> Summary {
        Summary::read(&json!({
            "contractVersion": 6, "readAt": read_at, "buckets": buckets, "sources": sources,
        }))
    }

    fn join(all: &[(&str, &Summary)]) -> Merged {
        let readings: Vec<_> = all
            .iter()
            .map(|(id, summary)| Reading {
                environment: id,
                label: id,
                summary,
            })
            .collect();
        merge(&readings, &BTreeSet::new())
    }

    #[test]
    fn dos_computadoras_se_suman_y_una_carpeta_compartida_no() {
        let one = |at: &str, host: &str, cost: f64| {
            summary(
                at,
                json!([bucket("2026-12-01", "claude", "opus", cost, 100)]),
                json!([source(host, "claude", "ok", 3)]),
            )
        };
        let (a, b) = (
            one("2026-12-01T10:00:00Z", "a", 2.0),
            one("2026-12-01T11:00:00Z", "b", 3.0),
        );
        let all = join(&[("a", &a), ("b", &b)]);
        assert_eq!((all.total.cost, all.sessions), (5.0, 6.0));
        assert!(all.duplicates.is_empty());
        // La misma carpeta: vale la lectura más nueva.
        let same = one("2026-12-01T11:00:00Z", "a", 3.0);
        let all = join(&[("a", &a), ("b", &same)]);
        assert_eq!((all.total.cost, all.sessions), (3.0, 3.0));
        assert_eq!(all.duplicates, ["a: /h"]);
    }

    #[test]
    fn la_misma_carpeta_vista_de_dos_formas_se_cuenta_una_vez() {
        let with = |host: &str| {
            let mut from = source(host, "codex", "ok", 1);
            from["fingerprint"]["physicalSourceId"] = "disco".into();
            summary(
                "2026-12-01T10:00:00Z",
                json!([bucket("2026-12-01", "codex", "gpt", 1.0, 10)]),
                json!([from]),
            )
        };
        let (a, b) = (with("windows"), with("wsl"));
        assert_eq!(join(&[("a", &a), ("b", &b)]).total.cost, 1.0);
    }

    #[test]
    fn una_lectura_a_medias_suma_los_dias_que_faltaban() {
        let whole = summary(
            "2026-12-01T10:00:00Z",
            json!([bucket("2026-12-01", "claude", "opus", 2.0, 10)]),
            json!([source("a", "claude", "ok", 1)]),
        );
        let part = summary(
            "2026-12-02T10:00:00Z",
            json!([
                bucket("2026-12-01", "claude", "opus", 9.0, 10),
                bucket("2026-12-02", "claude", "opus", 4.0, 10)
            ]),
            json!([source("a", "claude", "partial", 2)]),
        );
        let all = join(&[("a", &whole), ("b", &part)]);
        assert_eq!(
            (all.total.cost, all.sessions, all.periods.len()),
            (6.0, 2.0, 2)
        );
    }

    #[test]
    fn lo_escondido_lo_ajeno_y_lo_viejo_no_se_suman() {
        let one = summary(
            "2026-12-01T10:00:00Z",
            json!([
                bucket("2026-12-01", "claude", "opus", 2.0, 10),
                bucket("2026-12-01", "codex", "gpt", 1.0, 30),
                bucket("2026-12-01", "cursor", "auto", 50.0, 10)
            ]),
            json!([
                source("a", "claude", "ok", 1),
                source("a", "codex", "ok", 1),
                source("a", "cursor", "ok", 1)
            ]),
        );
        let reading = [Reading {
            environment: "a",
            label: "a",
            summary: &one,
        }];
        let all = merge(&reading, &BTreeSet::new());
        assert_eq!((all.total.cost, all.agents.len()), (3.0, 2));
        assert_eq!(all.models[0].model, "opus");
        assert_eq!(all.agents[0].token_share, 0.75);
        let all = merge(&reading, &BTreeSet::from([Agent::Claude]));
        assert_eq!((all.total.cost, all.sessions), (1.0, 1.0));
        let old = Summary { contract: 3, ..one };
        let all = join(&[("Vieja", &old)]);
        assert_eq!(all.total.cost, 0.0);
        assert!(all.excluded[0].1.contains("older server"));
    }

    #[test]
    fn avisa_de_lo_que_no_se_pudo_leer_una_sola_vez() {
        let mut bad = source("a", "claude", "partial", 1);
        bad["malformedRecords"] = 2.into();
        bad["message"] = "Too big. 2 malformed or inconsistent usage record(s) were skipped; usage may be incomplete.".into();
        let one = summary("2026-12-01T10:00:00Z", json!([]), json!([bad]));
        assert_eq!(
            join(&[("a", &one)]).messages,
            [
                "Too big.",
                "2 malformed or inconsistent usage records were skipped; usage may be incomplete."
            ]
        );
    }

    #[test]
    fn el_ahorro_dice_si_se_sabe_entero() {
        let with = |priced: Option<u64>, records: u64| {
            let mut one = bucket("2026-12-01", "claude", "opus", 2.0, 10);
            one["totals"]["cachedInputTokens"] = 100.into();
            one["cacheSavingsUsd"] = 5.into();
            one["records"] = records.into();
            if let Some(priced) = priced {
                one["pricedCachedInputTokens"] = priced.into();
            }
            let one = summary(
                "2026-12-01T10:00:00Z",
                json!([one]),
                json!([source("a", "claude", "ok", 1)]),
            );
            join(&[("a", &one)]).savings
        };
        assert_eq!(with(Some(100), 1), Savings::All(5.0));
        assert_eq!(with(Some(40), 1), Savings::Some(5.0));
        assert_eq!(with(Some(0), 1), Savings::Unknown);
        assert_eq!(with(None, 1), Savings::All(5.0));
        assert_eq!(with(Some(100), 0), Savings::Unknown);
    }

    #[test]
    fn numeros() {
        let casos = [
            (0.0, "0"),
            (999.0, "999"),
            (1_000.0, "1K"),
            (6_100_000.0, "6.10M"),
            (13_240_000.0, "13.2M"),
            (999_999.0, "1M"),
            (531_400_000.0, "531M"),
        ];
        for (n, dice) in casos {
            assert_eq!(tokens(n), dice);
        }
        assert_eq!(
            [usd(0.0), usd(1234.5), usd(-3.0), usd(1e6)],
            ["$0.00", "$1,234.50", "-$3.00", "$1,000,000.00"]
        );
        // Los mismos que da `Intl.NumberFormat`.
        assert_eq!(
            [1.005, 10.075, 0.004, 0.995, 99.999, -0.001, 999.995].map(usd),
            [
                "$1.01",
                "$10.08",
                "$0.00",
                "$1.00",
                "$100.00",
                "$0.00",
                "$1,000.00"
            ]
        );
        assert_eq!([0.0145, 0.1225].map(percent), ["1.5%", "12.3%"]);
        assert_eq!(
            [
                percent(0.0),
                percent(0.0001),
                percent(0.699),
                percent(0.9999),
                percent(1.0)
            ],
            ["0.0%", "<0.1%", "69.9%", ">99.9%", "100.0%"]
        );
        assert_eq!(count(12_345.0), "12,345");
    }

    #[test]
    fn ventanas() {
        let zone = TimeZone::get("America/Argentina/Buenos_Aires").unwrap();
        // 21:30 de acá, ya el 23 en UTC.
        let now = "2026-12-23T00:30:40Z".parse::<Timestamp>().unwrap();
        let now = now.as_millisecond();
        let month = Window::last_in(30, now, zone.clone());
        assert_eq!(month.input()["sinceDay"], "2026-11-23");
        assert_eq!(month.input()["untilDay"], "2026-12-22");
        assert_eq!(month.periods().len(), 30);
        let day = Window::last_in(1, now, zone.clone());
        assert_eq!(day.input()["untilTime"], "2026-12-23T00:30:00.000Z");
        let hours = day.periods();
        assert_eq!(hours.len(), 24);
        assert_eq!(day.period(hours[0], true), "9 PM");
        assert_eq!(day.period(hours[0], false), "21:00");
        assert_eq!(day.pointed(hours[0], true), "9 PM yesterday");
        assert_eq!(day.pointed(hours[23], true), "8 PM today");
        let in_ = |hours: i64| upcoming_in(now + hours * HOUR, now, true, &zone);
        assert_eq!(
            [in_(1), in_(5), in_(72), in_(24 * 20)],
            [
                "10:30 PM",
                "tomorrow at 2:30 AM",
                "12/25 9:30 PM",
                "1/11/2027 9:30 PM"
            ]
        );
    }

    #[test]
    fn una_hora_que_se_repite_dice_el_huso() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let at = |s: &str| s.parse::<Timestamp>().unwrap().as_millisecond();
        let day = Window::last_in(1, at("2026-11-01T12:00:00Z"), zone);
        assert_eq!(day.period(at("2026-11-01T05:00:00Z"), true), "1 AM EDT");
        assert_eq!(day.period(at("2026-11-01T06:00:00Z"), true), "1 AM EST");
        assert_eq!(day.period(at("2026-11-01T07:00:00Z"), true), "2 AM");
    }

    #[test]
    fn se_pregunta_solo_por_lo_que_sigue_sin_respuesta() {
        let mut raw = crate::config::tests::raw();
        let one = Summary::read(&json!({ "accessRequests": [
            { "instanceId": "codex", "driver": "codex" },
            { "instanceId": "claudeAgent", "driver": "claudeAgent" },
            { "instanceId": "cursor", "driver": "cursor" } ] }));
        // Claude está apagado en la configuración de prueba.
        assert_eq!(one.unanswered(&Config::read(&raw)).len(), 1);
        raw["settings"]["providerInstances"]["codex"] = json!({ "usageAccess": "denied" });
        assert!(one.unanswered(&Config::read(&raw)).is_empty());
    }
}
