//! Lo que hace falta saber de cada hilo para decidir si avisar que terminó o que pide algo.
//!
//! Portado de `observeThreads` en `apps/web/src/components/ThreadNotificationCoordinator.tsx` y de
//! `isSnoozedForNotification` en su `.logic.ts`, de T3 Code (MIT). La decisión la toma quien avisa.

use std::sync::Arc;

use super::family::{Families, Household};
use super::list::Source;
use super::record::Run;
use super::rules::{Ask, Phase, View};
use crate::sidebar::Status;

/// Un hilo, visto una vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub thread: Arc<str>,
    pub title: String,
    /// Sin mirar la conexión, y con una falla aunque ya se haya visto.
    pub status: Status,
    /// Qué pide, mientras pida algo: el estado con su pedido, o con su turno si no hay pedido.
    pub attention: Option<String>,
    /// `attention` nombra un pedido.
    pub has_request: bool,
    /// Cuándo terminó, si el último turno terminó bien y nada de fondo lo retiene.
    pub completed: Option<i64>,
    /// El último turno contesta a un aviso de algo que corre de fondo.
    pub wake: bool,
    /// Lo pararon, o es un turno que no se anuncia.
    pub quiet: bool,
    pub snoozed: bool,
    pub visited: Option<i64>,
}

/// Los hilos de un servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alerts {
    pub environment: Arc<str>,
    /// Al día. Si no, lo que hay es viejo y no se compara.
    pub live: bool,
    pub threads: Vec<Alert>,
}

fn alert(view: &View<'_>, now: i64) -> Alert {
    let shell = view.shell;
    let run = shell.latest_run();
    let status = match view.plain_status() {
        Status::Ready if matches!(run, Some((Run::Failed, _))) => Status::Failed,
        status => status,
    };
    let needs = matches!(
        status,
        Status::Input
            | Status::Action
            | Status::Request
            | Status::Approval
            | Status::Failed
            | Status::Limited
    );
    // El pedido de un subagente no lleva el id del que tenga el padre.
    let own = view.approvals() || (view.ask != Some(Ask::Approval) && view.user_input());
    let request = shell
        .pending
        .as_ref()
        .filter(|_| needs && own)
        .and_then(|pending| pending.id.as_deref());
    let attention = needs.then(|| match request {
        Some(id) => format!("{status:?}:{id}"),
        None => format!("{}:{status:?}", shell.run.as_deref().unwrap_or("")),
    });
    let completed = match run {
        Some((Run::Completed, at)) if status == Status::Ready => at,
        _ => None,
    };
    // Un monitor despierta al agente una vez por línea: el final es cuando termina el monitor.
    let held = shell.run_wake && shell.tasks.iter().any(|task| task.monitor);
    let completed = completed.filter(|_| !held);
    // Lo que terminó durante la pausa no se avisa aunque llegue después.
    let in_pause = completed.is_some_and(|at| {
        shell.snoozed_at.is_none_or(|snoozed| at >= snoozed) && view.is_snoozed(at)
    });
    Alert {
        thread: shell.id.clone(),
        title: shell.title.clone(),
        status,
        has_request: request.is_some(),
        attention,
        completed,
        wake: shell.run_wake,
        quiet: shell.run_stopped || shell.run_quiet,
        snoozed: view.is_snoozed(now) || in_pause,
        visited: shell.visited,
    }
}

/// Los hilos con fila propia: lo que pide un subagente se avisa en su padre.
pub fn alerts(sources: &[Source<'_>], now: i64) -> Vec<Alerts> {
    let homes = sources.iter().map(|source| {
        let threads = source.state.threads().iter().collect();
        let tags = source.config.hidden_tags.as_deref();
        Household::new(source.id, source.phase, threads, tags)
    });
    let families = Families::new(homes.collect());
    let asks = families.asks();
    let mut found: Vec<Alerts> = sources
        .iter()
        .map(|source| Alerts {
            environment: source.id.clone(),
            live: source.state.is_live(),
            threads: Vec::new(),
        })
        .collect();
    for (home, at) in families.listed(|_| false) {
        let shell = families.homes[home].threads[at];
        let view = View {
            environment: home,
            shell,
            phase: Phase::Connected,
            ask: asks[home].get(&*shell.id).copied(),
            remote_working: false,
            groups: false,
        };
        found[home].threads.push(alert(&view, now));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::record::{Shell, Strings};
    use serde_json::{Value, json};

    fn seen(ask: Option<Ask>, fields: Value) -> Alert {
        let mut row = json!({
            "id": "t", "title": "Uno", "latestRunId": "r", "status": "completed",
            "latestRunCompletedAt": "2026-01-01T00:00:10.000Z",
        });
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
        alert(
            &view,
            crate::shell::time::parse("2026-01-02T00:00:00.000Z").unwrap(),
        )
    }

    #[test]
    fn que_pide_y_cuando_termino() {
        let done = seen(None, json!({}));
        assert!(done.completed.is_some() && done.attention.is_none() && !done.quiet);
        let card = json!({ "id": "q", "kind": "command", "createdAt": "2026-01-01T00:00:00.000Z" });
        let asks = seen(
            None,
            json!({ "pendingRuntimeRequest": card, "status": "waiting" }),
        );
        assert_eq!(asks.attention.as_deref(), Some("Approval:q"));
        assert!(asks.has_request && asks.completed.is_none());
        // Lo que pide un subagente no lleva el id de lo que pida el padre.
        let input = json!({ "id": "q", "kind": "user_input" });
        let child = seen(
            Some(Ask::Approval),
            json!({ "pendingRuntimeRequest": input }),
        );
        assert_eq!(child.attention.as_deref(), Some("r:Approval"));
        assert!(!child.has_request);
        // Una falla se avisa aunque el hilo ya se haya visitado después.
        let failed = seen(
            None,
            json!({ "status": "failed", "lastVisitedAt": "2026-01-03T00:00:00.000Z" }),
        );
        assert_eq!(failed.attention.as_deref(), Some("r:Failed"));
    }

    #[test]
    fn lo_que_no_se_anuncia() {
        assert!(seen(None, json!({ "latestRunStopRequested": true })).quiet);
        assert!(seen(None, json!({ "latestRunQuiet": true })).quiet);
        // Un monitor que sigue retiene el final; el que espera un PR, no.
        let monitor = |id: &str| {
            json!({ "latestRunBackgroundWake": true,
                "pendingBackgroundTasks": [{ "taskId": id, "kind": "monitor" }] })
        };
        assert_eq!(seen(None, monitor("m")).completed, None);
        let watch = seen(None, monitor("pull-request-watch:1"));
        assert!(watch.completed.is_some() && watch.wake);
        // Terminó durante la pausa, que ya venció.
        let snooze = |from: &str, until: &str| json!({ "snoozedAt": from, "snoozedUntil": until });
        let (before, during, after) = (
            "2026-01-01T00:00:00.000Z",
            "2026-01-01T00:00:20.000Z",
            "2026-01-01T00:01:00.000Z",
        );
        assert!(seen(None, snooze(before, after)).snoozed);
        assert!(!seen(None, snooze(during, after)).snoozed);
    }
}
