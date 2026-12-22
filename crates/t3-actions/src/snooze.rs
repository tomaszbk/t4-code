//! Hasta cuándo pausar un hilo: preajustes, fecha propia y textos.
//!
//! Portado de T3 Code (MIT): `packages/client-runtime/src/state/threadSettled.ts` y los valores por
//! defecto de `packages/contracts/src/settings.ts`. La hora local y los cambios de horario salen de la
//! zona horaria de esta PC.

use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Span, Timestamp, Zoned};
use serde_json::{Value, json};
use t3_state::record::{is_nil, millis, str_of};

/// `9999-12-31T23:59:59Z`: hasta que se lo despierte a mano.
pub const INDEFINITE: i64 = 253_402_300_799_000;
const MINUTE: i64 = 60_000;
/// Un mensaje recién mandado puede tardar en tomar su turno.
const START_GRACE: i64 = 2 * MINUTE;

/// Una fila del menú de pausar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub id: String,
    /// `In 3 hours`, `Tomorrow`…
    pub label: String,
    /// Cuándo vuelve: `18:00`, `Mon 09:00`. Vacío si es para siempre.
    pub when: String,
    /// Milisegundos desde 1970, para [`Server::snooze`](crate::Server::snooze).
    pub until: i64,
    /// Las duraciones se cuentan desde que se elige, no desde que se abrió el menú.
    minutes: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Minutes,
    Hours,
    Days,
}

/// El menú, de lo más cercano a lo más lejano. `settings` es
/// [`Config::settings`](crate::Config) y `twelve` pide horas con AM/PM.
pub fn presets(settings: &Value, now: i64, twelve: bool) -> Vec<Preset> {
    presets_in(settings, &zoned(now, TimeZone::system()), twelve)
}

/// Lo elegido, con la duración contada desde ahora. `None`: esa hora ya pasó.
pub fn pick(preset: &Preset, now: i64) -> Option<i64> {
    match preset.minutes {
        Some(minutes) => Some(now + minutes * MINUTE),
        None => (preset.until > now).then_some(preset.until),
    }
}

/// Una fecha (`2026-06-30`) y hora (`09:30`) escritas por el usuario. `None`: no existen o ya pasaron.
pub fn at_date(date: &str, time: &str, now: i64) -> Option<i64> {
    at_date_in(date, time, &zoned(now, TimeZone::system()))
}

/// Una duración escrita por el usuario. Acepta coma decimal.
pub fn after(amount: &str, unit: Unit, now: i64) -> Option<i64> {
    let amount: f64 = amount.trim().replace(',', ".").parse().ok()?;
    let unit = match unit {
        Unit::Minutes => MINUTE,
        Unit::Hours => 60 * MINUTE,
        Unit::Days => 24 * 60 * MINUTE,
    };
    let wait = amount * unit as f64;
    // Más allá de ahí ya es "para siempre".
    (amount > 0.0 && wait >= 1.0 && wait < (INDEFINITE - now) as f64).then(|| now + wait as i64)
}

/// Lo que falta, corto: `5m`, `3h`, `2d`, `∞`.
pub fn left(until: i64, now: i64) -> String {
    if until >= INDEFINITE {
        return "∞".into();
    }
    if until <= now {
        return "now".into();
    }
    let minutes = (until.div_euclid(MINUTE) - now.div_euclid(MINUTE)).max(1);
    match minutes {
        ..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", (minutes + 59) / 60),
        _ => format!("{}d", (minutes + 1439) / 1440),
    }
}

/// Si se puede pausar un hilo de la lista (la fila tal como la manda el servidor): no, si espera una
/// respuesta que no sea una pregunta, ni si está por arrancar. `subagent_asks`: algún subagente suyo
/// espera al usuario ([`crate::requests::asking_children`]).
pub fn can_snooze(shell: &Value, subagent_asks: bool, now: i64) -> bool {
    let request = &shell["pendingRuntimeRequest"];
    let asking = !request.is_null() && str_of(request, "kind") != "user_input";
    let guest = shell["pendingGuestMessageCount"].as_i64().unwrap_or(0) > 0;
    !(asking || subagent_asks || guest || is_starting(shell, now))
}

/// `hasQueuedTurnStart`.
fn is_starting(shell: &Value, now: i64) -> bool {
    if matches!(str_of(shell, "status"), "preparing" | "queued" | "starting") {
        return true;
    }
    let message = millis(shell, "latestUserMessageAt");
    message != 0
        && (now - message).abs() <= START_GRACE
        && [
            "latestRunRequestedAt",
            "latestRunStartedAt",
            "latestRunCompletedAt",
        ]
        .iter()
        .all(|field| is_nil(shell, field) || millis(shell, field) < message)
}

/// `2026-06-30T12:00:00.000Z`, como las escribe T3.
pub(crate) fn iso(ms: i64) -> String {
    if ms >= INDEFINITE {
        // Pasa el límite de la biblioteca de fechas.
        return "9999-12-31T23:59:59.000Z".into();
    }
    let at = Timestamp::from_millisecond(ms).unwrap_or(Timestamp::UNIX_EPOCH);
    format!("{at:.3}")
}

fn zoned(ms: i64, zone: TimeZone) -> Zoned {
    Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(zone)
}

/// Una hora local. Si se repite por un cambio de horario y la primera ya pasó, vale la segunda.
fn local(at: DateTime, now: &Zoned) -> Option<Zoned> {
    let found = now.time_zone().to_ambiguous_zoned(at);
    let repeated = matches!(found.offset(), AmbiguousOffset::Fold { .. });
    let first = found.compatible().ok()?;
    if repeated && first <= *now {
        return now.time_zone().to_ambiguous_zoned(at).later().ok();
    }
    Some(first)
}

fn at_date_in(date: &str, time: &str, now: &Zoned) -> Option<i64> {
    let shape = |text: &str, form: &str| {
        text.len() == form.len()
            && text.bytes().zip(form.bytes()).all(|(c, f)| match f {
                b'0' => c.is_ascii_digit(),
                f => c == f,
            })
    };
    if !shape(date, "0000-00-00") || !shape(time, "00:00") {
        return None;
    }
    let at = date.parse::<Date>().ok()?.to_datetime(clock(time)?);
    let wake = local(at, now)?;
    // Una hora que se saltea al adelantar el reloj no existe.
    (wake.datetime() == at && wake > *now).then(|| wake.timestamp().as_millisecond())
}

fn clock(time: &str) -> Option<Time> {
    let (hour, minute) = time.split_once(':')?;
    Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
}

fn weekday(name: &str) -> Option<Weekday> {
    Some(match name {
        "sunday" => Weekday::Sunday,
        "monday" => Weekday::Monday,
        "tuesday" => Weekday::Tuesday,
        "wednesday" => Weekday::Wednesday,
        "thursday" => Weekday::Thursday,
        "friday" => Weekday::Friday,
        "saturday" => Weekday::Saturday,
        _ => return None,
    })
}

fn plural(count: i64, unit: &str) -> String {
    format!("In {count} {unit}{}", if count == 1 { "" } else { "s" })
}

fn resolve(setting: &Value, now: &Zoned, twelve: bool) -> Option<Preset> {
    let hour = |at: &Zoned| {
        at.strftime(if twelve { "%-I:%M %p" } else { "%H:%M" })
            .to_string()
    };
    // Un día que el nombre no aclara se escribe.
    let dated = |at: &Zoned| {
        let near = at.date() < now.date().saturating_add(Span::new().days(7));
        let day = match (at.date() == now.date(), near) {
            (true, _) => return hour(at),
            (_, true) => "%a",
            _ if at.year() == now.year() => "%b %-d",
            _ => "%b %-d, %Y",
        };
        format!("{} {}", at.strftime(day), hour(at))
    };
    if str_of(setting, "kind") == "after" {
        let minutes = setting["minutes"].as_i64().filter(|m| *m > 0)?;
        let until = now.timestamp().as_millisecond() + minutes * MINUTE;
        return Some(Preset {
            id: format!("after:{minutes}"),
            label: match minutes {
                m if m % 1440 == 0 => plural(m / 1440, "day"),
                m if m % 60 == 0 => plural(m / 60, "hour"),
                m => plural(m, "minute"),
            },
            when: dated(&zoned(until, now.time_zone().clone())),
            until,
            minutes: Some(minutes),
        });
    }
    let (day, time) = (str_of(setting, "day"), str_of(setting, "time"));
    let ahead = match day {
        "today" => 0,
        "tomorrow" => 1,
        name => match weekday(name)?.since(now.weekday()) {
            0 => 7,
            days => i64::from(days),
        },
    };
    let date = now.date().checked_add(Span::new().days(ahead)).ok()?;
    let at = clock(time)?;
    let wake = local(date.to_datetime(at), now).filter(|wake| wake > now)?;
    let mut name = day.to_string();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let label = match (ahead, day) {
        (0, _) if at.hour() < 12 => "This morning".into(),
        (0, _) if at.hour() < 17 => "This afternoon".into(),
        (0, _) => "This evening".into(),
        (1, _) => "Tomorrow".into(),
        (_, "monday") => "Next week".into(),
        (7, _) => format!("Next {name}"),
        _ => name,
    };
    Some(Preset {
        id: format!("at:{day}:{time}"),
        when: if label == "Next week" {
            dated(&wake)
        } else {
            hour(&wake)
        },
        label,
        until: wake.timestamp().as_millisecond(),
        minutes: None,
    })
}

fn presets_in(settings: &Value, now: &Zoned, twelve: bool) -> Vec<Preset> {
    let usual = json!([
        { "kind": "after", "minutes": 60 },
        { "kind": "after", "minutes": 180 },
        { "kind": "at", "day": "today", "time": "18:00" },
        { "kind": "at", "day": "tomorrow", "time": "09:00" },
        { "kind": "at", "day": "monday", "time": "09:00" },
    ]);
    let wanted = settings["snoozePresets"].as_array();
    let mut all: Vec<Preset> = wanted
        .unwrap_or(usual.as_array().expect("es una lista"))
        .iter()
        .filter_map(|setting| resolve(setting, now, twelve))
        .collect();
    let minute = |preset: &Preset| preset.until.div_euclid(MINUTE);
    all.sort_by_key(minute);
    all.dedup_by_key(|preset| minute(preset));
    all.push(Preset {
        id: "indefinite".into(),
        label: "Indefinitely".into(),
        when: String::new(),
        until: INDEFINITE,
        minutes: None,
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Zoned {
        text.parse().unwrap()
    }

    fn rows(settings: Value, now: &str) -> Vec<(String, String)> {
        presets_in(&settings, &at(now), false)
            .into_iter()
            .map(|p| (p.label, p.when))
            .collect()
    }

    fn pair(label: &str, when: &str) -> (String, String) {
        (label.into(), when.into())
    }

    #[test]
    fn menu_de_siempre() {
        // Un miércoles a la mañana.
        assert_eq!(
            rows(json!({}), "2026-06-17T10:00:30-03:00[America/Sao_Paulo]"),
            [
                pair("In 1 hour", "11:00"),
                pair("In 3 hours", "13:00"),
                pair("This evening", "18:00"),
                pair("Tomorrow", "09:00"),
                pair("Next week", "Mon 09:00"),
                pair("Indefinitely", ""),
            ]
        );
        // Domingo a la noche: ya pasaron las 18, y el lunes es mañana (dos filas iguales, queda una).
        assert_eq!(
            rows(json!({}), "2026-06-21T22:30:00-03:00[America/Sao_Paulo]"),
            [
                pair("In 1 hour", "23:30"),
                pair("In 3 hours", "Mon 01:30"),
                pair("Tomorrow", "09:00"),
                pair("Indefinitely", ""),
            ]
        );
    }

    #[test]
    fn preajustes_propios() {
        let settings = json!({ "snoozePresets": [
            { "kind": "at", "day": "wednesday", "time": "08:05" },
            { "kind": "at", "day": "friday", "time": "08:05" },
            { "kind": "after", "minutes": 90 },
            { "kind": "after", "minutes": 20160 },
            { "kind": "luna" },
        ]});
        assert_eq!(
            rows(settings, "2026-06-17T10:00:00+00:00[UTC]"),
            [
                pair("In 90 minutes", "11:30"),
                pair("Friday", "08:05"),
                pair("Next Wednesday", "08:05"),
                pair("In 14 days", "Jul 1 10:00"),
                pair("Indefinitely", ""),
            ]
        );
        let noon = presets_in(&json!({}), &at("2026-06-17T12:00:00+00:00[UTC]"), true);
        assert_eq!(noon[0].when, "1:00 PM");
    }

    #[test]
    fn lo_elegido_se_cuenta_desde_ahora() {
        let menu = presets_in(&json!({}), &at("2026-06-17T17:00:00+00:00[UTC]"), false);
        let later = menu[0].until + 5 * MINUTE;
        assert_eq!(pick(&menu[0], later), Some(later + 60 * MINUTE));
        // Las 18:00 ya pasaron mientras el menú estaba abierto.
        let six = menu.iter().find(|p| p.id == "at:today:18:00");
        assert_eq!(
            six, None,
            "la hora justa la gana la duración, que está antes"
        );
        assert_eq!(pick(menu.last().unwrap(), later), Some(INDEFINITE));
        assert_eq!(pick(&menu[2], menu[2].until), None);
    }

    #[test]
    fn cambios_de_horario() {
        let zone = "[America/New_York]";
        let ms = |text: &str| at(text).timestamp().as_millisecond();
        // El 8 de marzo de 2026 no hay 02:30.
        let before = at(&format!("2026-03-07T12:00:00-05:00{zone}"));
        assert_eq!(at_date_in("2026-03-08", "02:30", &before), None);
        // El 1 de noviembre la 01:30 pasa dos veces.
        let first = ms(&format!("2026-11-01T01:30:00-04:00{zone}"));
        let day = at(&format!("2026-10-31T12:00:00-04:00{zone}"));
        assert_eq!(at_date_in("2026-11-01", "01:30", &day), Some(first));
        let between = at(&format!("2026-11-01T01:45:00-04:00{zone}"));
        assert_eq!(
            at_date_in("2026-11-01", "01:30", &between),
            Some(first + 60 * MINUTE)
        );
    }

    #[test]
    fn fecha_y_duracion_escritas() {
        let now = at("2026-06-17T10:00:00+00:00[UTC]");
        let ms = now.timestamp().as_millisecond();
        assert_eq!(at_date_in("2026-06-17", "10:01", &now), Some(ms + MINUTE));
        for (date, time) in [
            ("2026-06-17", "10:00"),
            ("2026-02-30", "10:00"),
            ("2026-06-18", "24:00"),
            ("26-06-18", "10:00"),
            ("2026-06-18", "9:00"),
        ] {
            assert_eq!(at_date_in(date, time, &now), None, "{date} {time}");
        }
        assert_eq!(after("1,5", Unit::Hours, ms), Some(ms + 90 * MINUTE));
        assert_eq!(after(" 2 ", Unit::Days, ms), Some(ms + 2880 * MINUTE));
        for bad in ["", "0", "-1", "mucho", "inf", "NaN", "1e300"] {
            assert_eq!(after(bad, Unit::Minutes, ms), None, "{bad}");
        }
        assert_eq!(iso(ms), "2026-06-17T10:00:00.000Z");
        assert_eq!(iso(INDEFINITE), "9999-12-31T23:59:59.000Z");
    }

    #[test]
    fn lo_que_falta() {
        let now = 30_000;
        assert_eq!(left(INDEFINITE, now), "∞");
        assert_eq!(left(now, now), "now");
        assert_eq!(left(now + 1, now), "1m");
        assert_eq!(left(now + 59 * MINUTE, now), "59m");
        assert_eq!(left(now + 61 * MINUTE, now), "2h");
        assert_eq!(left(now + 1441 * MINUTE, now), "2d");
    }

    #[test]
    fn cuando_se_puede() {
        let now = millis(&json!({ "t": "2026-06-17T10:00:00Z" }), "t");
        let can = |shell: Value| can_snooze(&shell, false, now);
        assert!(can(
            json!({ "status": "running", "pendingRuntimeRequest": null })
        ));
        assert!(can(
            json!({ "pendingRuntimeRequest": { "kind": "user_input" } })
        ));
        assert!(!can(
            json!({ "pendingRuntimeRequest": { "kind": "command" } })
        ));
        assert!(!can(json!({ "status": "starting" })));
        assert!(!can(json!({ "pendingGuestMessageCount": 1 })));
        assert!(!can_snooze(&json!({}), true, now));
        let fresh = "2026-06-17T09:59:00Z";
        assert!(!can(json!({ "latestUserMessageAt": fresh })));
        assert!(can(
            json!({ "latestUserMessageAt": fresh, "latestRunRequestedAt": fresh })
        ));
        assert!(can(
            json!({ "latestUserMessageAt": "2026-06-17T09:00:00Z" })
        ));
    }
}
