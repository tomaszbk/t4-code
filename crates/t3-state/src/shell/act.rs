//! Qué se puede hacer con un hilo desde la lista, y hasta dónde se lo vio.
//!
//! Portado de T3 Code (MIT): `canSnooze` y `hasQueuedTurnStart` de
//! `packages/client-runtime/src/state/threadSettled.ts`, `threadRuntimeCanArchive` de
//! `threadStatus.ts` y `canMarkLatestRunUnread` de
//! `apps/web/src/components/threadActionMenu.logic.ts`. `t3_actions::snooze::can_snooze` es la misma
//! regla sobre la fila del servidor, que acá no se guarda.

use super::family::{Families, Household};
use super::list::Source;
use super::record::{PendingKind, Run, Shell};
use super::rules::{Phase, View};
use crate::sidebar::{Can, Seen, ThreadKey};

/// Un mensaje recién mandado puede tardar en tomar su turno.
const START_GRACE: i64 = 2 * 60_000;

/// El último mensaje todavía no tiene turno.
fn is_unanswered(shell: &Shell) -> Option<i64> {
    let message = shell.user_message?;
    let run = shell.latest_run();
    let of_run = |at: Option<i64>| at.filter(|_| run.is_some());
    [
        of_run(shell.run_requested),
        of_run(shell.run_started),
        run.and_then(|(_, completed)| completed),
    ]
    .into_iter()
    .flatten()
    .all(|at| at < message)
    .then_some(message)
}

/// `hasQueuedTurnStart`.
fn is_starting(shell: &Shell, now: i64) -> bool {
    matches!(
        shell.runtime(),
        Some(Run::Preparing | Run::Queued | Run::Starting)
    ) || is_unanswered(shell).is_some_and(|message| (now - message).abs() <= START_GRACE)
}

/// Cuándo deja de contar como recién mandado: ahí se vuelve a poder pausar.
pub fn grace_ends(shell: &Shell, now: i64) -> Option<i64> {
    is_unanswered(shell)
        .filter(|message| (now - message).abs() <= START_GRACE)
        .map(|message| message + START_GRACE + 1)
}

impl View<'_> {
    pub fn can(&self, now: i64) -> Can {
        let shell = self.shell;
        let runtime = shell.runtime();
        let asks = matches!(&shell.pending, Some(p) if p.kind != PendingKind::Input);
        let archive = match runtime {
            Some(Run::Queued) => shell.active_run.is_none(),
            runtime => !matches!(runtime, Some(Run::Preparing | Run::Starting | Run::Running)),
        };
        let finished = matches!(shell.latest_run(), Some((status, Some(_)))
            if !matches!(status, Run::Interrupted | Run::Cancelled));
        Can {
            snooze: !(asks || self.ask.is_some() || shell.guests > 0 || is_starting(shell, now)),
            archive,
            unread: finished && !shell.run_quiet && archive,
        }
    }

    fn seen(&self, now: i64) -> Seen {
        let shell = self.shell;
        Seen {
            updated: shell.updated,
            visited: shell.visited,
            completed: shell.latest_run().and_then(|(_, at)| at),
            woke: self.woke_at(now),
        }
    }
}

/// Lo que hace falta para saber si hay que avisarle al servidor que se está mirando un hilo.
pub fn seen(sources: &[Source<'_>], key: &ThreadKey, now: i64) -> Option<Seen> {
    let home = sources
        .iter()
        .position(|source| *source.id == key.environment)?;
    let source = &sources[home];
    if !source.state.is_live() {
        return None;
    }
    let shell = source
        .state
        .with_pages(source.pages)
        .into_iter()
        .find(|shell| shell.id == key.thread)?;
    // Lo que piden sus subagentes solo cambia cuándo despertó de una pausa.
    let ask = shell.snoozed_until.and_then(|_| {
        let homes = sources.iter().map(|source| {
            let threads = source.state.threads().iter().collect();
            let tags = source.config.hidden_tags.as_deref();
            Household::new(source.id, source.phase, threads, tags)
        });
        let asks = Families::new(homes.collect()).asks();
        asks[home].get(&*shell.id).copied()
    });
    let view = View {
        environment: home,
        shell,
        phase: Phase::Connected,
        ask,
        remote_working: false,
        groups: false,
    };
    Some(view.seen(now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::record::Strings;
    use crate::shell::rules::Ask;
    use crate::shell::time::parse;
    use serde_json::{Value, json};

    const NOW: &str = "2026-06-17T10:00:00.000Z";

    fn can(ask: Option<Ask>, fields: Value) -> Can {
        let mut row = json!({ "id": "t", "title": "Uno" });
        for (name, value) in fields.as_object().unwrap() {
            row[name] = value.clone();
        }
        let shell = Shell::read(&row, true, &Strings::default()).unwrap();
        let view = View {
            environment: 0,
            shell: &shell,
            phase: Phase::Connected,
            ask,
            remote_working: false,
            groups: false,
        };
        view.can(parse(NOW).unwrap())
    }

    #[test]
    fn que_se_ofrece_segun_el_turno() {
        let run = |status: &str| json!({ "latestRunId": "r", "status": status });
        // Nunca corrió: no hay nada que marcar como no leído.
        let fresh = can(None, json!({}));
        assert!(fresh.snooze && fresh.archive && !fresh.unread);
        let working = can(None, run("running"));
        assert!(working.snooze && !working.archive && !working.unread);
        for status in ["preparing", "starting", "queued"] {
            assert!(!can(None, run(status)).snooze, "{status}");
        }
        // En la cola se archiva solo si ningún turno está en marcha.
        assert!(can(None, run("queued")).archive);
        let queued = json!({ "latestRunId": "r", "status": "queued", "activeRunId": "otro" });
        assert!(!can(None, queued).archive);
        let ended = |status: &str, quiet: bool| {
            json!({ "latestRunId": "r", "status": status, "latestRunQuiet": quiet,
                "latestRunCompletedAt": "2026-06-17T09:00:00.000Z" })
        };
        assert!(can(None, ended("completed", false)).unread);
        assert!(can(None, ended("failed", false)).unread);
        assert!(!can(None, ended("interrupted", false)).unread);
        assert!(!can(None, ended("completed", true)).unread);
    }

    #[test]
    fn no_se_pausa_lo_que_espera_una_respuesta() {
        let asks = |kind: &str| json!({ "pendingRuntimeRequest": { "kind": kind } });
        assert!(can(None, asks("user_input")).snooze);
        assert!(!can(None, asks("command")).snooze);
        assert!(!can(None, asks("auth_refresh")).snooze);
        assert!(!can(Some(Ask::Input), json!({})).snooze);
        assert!(!can(None, json!({ "pendingGuestMessageCount": 1 })).snooze);
    }

    #[test]
    fn un_mensaje_recien_mandado_espera_su_turno() {
        let sent = "2026-06-17T09:59:00.000Z";
        let row = json!({ "id": "t", "latestUserMessageAt": sent });
        assert!(!can(None, row.clone()).snooze);
        let shell = Shell::read(&row, true, &Strings::default()).unwrap();
        let ends = grace_ends(&shell, parse(NOW).unwrap()).unwrap();
        assert_eq!(ends, parse("2026-06-17T10:01:00.001Z").unwrap());
        let answered = json!({ "latestUserMessageAt": sent, "latestRunId": "r",
            "status": "completed", "latestRunCompletedAt": "2026-06-17T09:59:30.000Z" });
        assert!(can(None, answered).snooze);
        assert!(
            can(
                None,
                json!({ "latestUserMessageAt": "2026-06-17T09:00:00.000Z" })
            )
            .snooze
        );
    }
}
