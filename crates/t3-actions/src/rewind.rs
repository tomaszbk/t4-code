//! Volver a un pedido anterior ("Edit from here"): a cuáles se puede, y hacerlo.
//!
//! Portado de T3 Code (MIT): `packages/client-runtime/src/state/threadCheckpoints.ts` y
//! `apps/web/src/components/ChatView.tsx`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use t3_state::projection::Record;
use t3_state::record::{flag, id, is_nil, ordinal, str_of, text};
use t3_state::{Effect, Projection};

use crate::failure::Failure;
use crate::server::{DISPATCH, Pending, Server, typed};

/// Cuánto se espera a que el hilo quede como se pidió.
const PATIENCE: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(400);

/// Hasta dónde se vuelve al editar un pedido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewind {
    scope: String,
    checkpoint: String,
    /// Cuántos turnos quedan.
    turns: i64,
    /// Se pueden devolver los archivos a como estaban, y hay algo que devolver.
    pub files: bool,
    /// Después no hay otro mensaje de la persona: ni otro turno, ni uno que haya redirigido este.
    pub last: bool,
}

fn by_id<'a>(all: &'a [Record], wanted: &str) -> Option<&'a Record> {
    all.iter().find(|one| id(one) == wanted)
}

/// `findRevertCheckpoint`.
fn checkpoint(p: &Projection, turns: i64) -> Option<&Record> {
    p.checkpoints.iter().rfind(|one| {
        let scope = by_id(&p.checkpoint_scopes, str_of(one, "scopeId"));
        // Los de los repositorios de una carpeta de tarea no son del hilo.
        let of_repository = scope.is_some_and(|s| text(s, "repositoryPath").is_some());
        let at = one["appRunOrdinal"].as_i64();
        let fits = at == Some(turns)
            || at.is_none()
                && one["ordinalWithinScope"].as_i64() == Some(turns)
                && (turns == 0 || flag(one, "conversationOnly"));
        !of_repository && str_of(one, "status") != "stale" && fits
    })
}

/// Los turnos que se deshacen al volver a `turns`.
fn undone(p: &Projection, turns: i64) -> impl Iterator<Item = &Record> {
    let later = p.runs.iter().filter(move |run| ordinal(run) > turns);
    later.filter(|run| str_of(run, "status") != "rolled_back")
}

/// Si el turno cambió archivos. Sin un punto terminado no se sabe, y cuenta como que sí.
fn changed_files(p: &Projection, run: &Value) -> bool {
    let own = p.checkpoints.iter();
    let own = own.filter(|one| str_of(one, "runId") == id(run) && str_of(one, "status") != "stale");
    let clean = |one: &&Record| {
        str_of(one, "status") == "ready"
            && one["files"].as_array().is_some_and(|all| all.is_empty())
    };
    own.clone().count() == 0 || !own.clone().all(|one| clean(&one))
}

/// `isRevertHandoff`: el turno falló al cambiar de agente y el siguiente siguió con un resumen.
fn handed_off(p: &Projection, run: &Value, provider: &Value) -> bool {
    let from = str_of(run, "providerThreadId");
    let at = ordinal(run);
    provider["firstRunOrdinal"].as_i64() == Some(at + 1)
        && str_of(run, "status") == "failed"
        && is_nil(run, "checkpointId")
        && !from.is_empty()
        && from != id(provider)
        && p.context_handoffs.iter().any(|one| {
            str_of(one, "toProviderThreadId") == id(provider)
                && one["fromProviderThreadIds"]
                    .as_array()
                    .is_some_and(|all| all.iter().any(|f| f == from))
                && one["coveredRunOrdinals"]["to"].as_i64() == Some(at)
                && str_of(one, "strategy") == "full_thread_summary"
                && str_of(one, "status") == "ready"
                && str_of(&one["delivery"], "status") == "inline"
        })
        && checkpoint(p, at).is_some_and(|one| flag(one, "conversationOnly"))
}

/// `deriveAvailableRevertTurnCounts`: el turno al que se puede volver → cuántos quedan. `None` es el
/// principio del hilo.
fn available(p: &Projection, more_above: bool) -> HashMap<Option<&str>, i64> {
    let mut out = HashMap::new();
    let wanted = str_of(&p.thread, "activeProviderThreadId");
    let Some(provider) = by_id(&p.provider_threads, wanted) else {
        return out;
    };
    if is_nil(provider, "providerSessionId")
        || provider["providerInstanceId"] != p.thread["modelSelection"]["instanceId"]
    {
        return out;
    }
    let forked = p.visible_turn_items.iter().any(|v| {
        v.visibility == "synthetic"
            && str_of(&v.item, "type") == "fork"
            && str_of(&v.item, "targetThreadId") == id(&p.thread)
    });
    if checkpoint(p, 0).is_some() && (!more_above || forked) {
        out.insert(None, 0);
    }
    for run in &p.runs {
        let settled = || {
            let attempt = text(run, "activeAttemptId")?;
            p.checkpoints.iter().find(|one| {
                str_of(one, "runId") == id(run)
                    && !is_nil(one, "appRunOrdinal")
                    && str_of(one, "status") != "stale"
            })?;
            let turns = p.provider_turns.iter();
            let last = turns
                .filter(|turn| str_of(turn, "runAttemptId") == attempt)
                .max_by_key(|turn| ordinal(turn))
                .or_else(|| {
                    let known = by_id(&p.attempts, attempt)?;
                    by_id(&p.provider_turns, str_of(known, "providerTurnId"))
                })?;
            (str_of(last, "providerThreadId") == id(provider)).then_some(())
        };
        if handed_off(p, run, provider) || settled().is_some() {
            out.insert(Some(id(run)), ordinal(run));
        }
    }
    out
}

/// Los pedidos que se pueden editar, por el id de su `user_message`. `more_above`: hay historia más
/// vieja sin traer.
pub fn points(p: &Projection, more_above: bool) -> HashMap<String, Rewind> {
    let available = available(p, more_above);
    let mut out = HashMap::new();
    if available.is_empty() {
        return out;
    }
    let mut sent = p.visible_turn_items.iter().rev();
    let newest = sent
        .find(|v| str_of(&v.item, "type") == "user_message")
        .map(|v| id(&v.item));
    let working = p.runs.iter().rfind(|run| {
        matches!(
            str_of(run, "status"),
            "queued" | "preparing" | "starting" | "running" | "waiting"
        )
    });
    // A una copia propia se le pueden devolver los archivos; a la carpeta del proyecto, no.
    let own_folder = !is_nil(&p.thread, "worktreePath");
    let mut targets: HashMap<&str, Option<i64>> = HashMap::new();
    let mut last: Option<&str> = None;
    for v in p
        .visible_turn_items
        .iter()
        .filter(|v| v.visibility != "inherited")
    {
        let kind = str_of(&v.item, "type");
        let Some(run) = text(&v.item, "runId") else {
            continue;
        };
        if !matches!(kind, "user_message" | "assistant_message" | "notification") {
            continue;
        }
        let target = *targets
            .entry(run)
            .or_insert_with(|| available.get(&last).copied());
        last = Some(run);
        let intent = str_of(&v.item, "inputIntent");
        let asks = kind == "user_message" && matches!(intent, "turn_start" | "queued_turn");
        if !asks || working.is_some_and(|one| id(one) == run) {
            continue;
        }
        let Some((turns, at)) = target.and_then(|n| Some((n, checkpoint(p, n)?))) else {
            continue;
        };
        out.insert(
            id(&v.item).to_owned(),
            Rewind {
                scope: str_of(at, "scopeId").into(),
                checkpoint: id(at).into(),
                turns,
                files: own_folder
                    && str_of(at, "status") == "ready"
                    && !flag(at, "conversationOnly")
                    && undone(p, turns).any(|run| changed_files(p, run)),
                last: newest == Some(id(&v.item)),
            },
        );
    }
    out
}

/// Cómo estaba el hilo antes de volver, para saber cuándo terminó (`waitForThreadRollback`).
struct Before {
    /// El último turno que se va a deshacer.
    last: String,
    turns: i64,
    provider: String,
    instance: Value,
    /// Volver al principio puede empezar una sesión nueva del agente.
    may_restart: bool,
    known: Vec<String>,
}

impl Before {
    fn read(p: &Projection, turns: i64) -> Option<Before> {
        let settled = |run: &&Record| {
            matches!(
                str_of(run, "status"),
                "completed" | "interrupted" | "failed" | "cancelled"
            )
        };
        let undone = p.runs.iter().filter(|run| ordinal(run) > turns);
        let last = undone.filter(settled).max_by_key(|run| ordinal(run))?;
        let provider = str_of(&p.thread, "activeProviderThreadId");
        let now = by_id(&p.provider_threads, provider);
        Some(Before {
            last: id(last).into(),
            turns,
            provider: provider.into(),
            instance: now.map_or(Value::Null, |one| one["providerInstanceId"].clone()),
            may_restart: turns == 0
                || now.and_then(|one| one["firstRunOrdinal"].as_i64()) == Some(turns + 1),
            known: p
                .provider_threads
                .iter()
                .map(|one| id(one).into())
                .collect(),
        })
    }

    /// `None`: todavía no terminó.
    fn outcome(&self, p: &Projection, command: &str) -> Option<Result<(), String>> {
        let failed = &p.thread["rollbackFailure"];
        if str_of(failed, "requestId") == command {
            let why = text(failed, "message").unwrap_or("Failed to rewind the thread.");
            return Some(Err(why.into()));
        }
        let fits = |one: &Record| {
            let same = id(one) == self.provider;
            let fresh = self.may_restart
                && is_nil(one, "ownerNodeId")
                && str_of(one, "appThreadId") == id(&p.thread)
                && one["providerInstanceId"] == self.instance
                && !self.known.iter().any(|known| known == id(one));
            let at = one["lastRunOrdinal"].as_i64();
            (same || fresh) && at == (self.turns != 0).then_some(self.turns)
        };
        let undone =
            by_id(&p.runs, &self.last).is_some_and(|run| str_of(run, "status") == "rolled_back");
        (undone && p.provider_threads.iter().any(fits)).then_some(Ok(()))
    }
}

impl Server {
    /// Vuelve el hilo a antes de un pedido. Termina cuando el hilo ya quedó así, no cuando el servidor lo
    /// aceptó. `files`: también los archivos.
    pub fn rewind(&self, thread: &str, to: &Rewind, files: bool) -> Result<(), Failure> {
        let Some(before) = Before::read(&self.thread(thread)?, to.turns) else {
            return Err(Failure::not_allowed(
                "The thread has changed. Select a message to rewind again.",
            ));
        };
        let mut payload = typed("checkpoint.rollback");
        payload["threadId"] = thread.into();
        payload["scopeId"] = to.scope.as_str().into();
        payload["checkpointId"] = to.checkpoint.as_str().into();
        payload["restoreFiles"] = files.into();
        let pending = Pending::new(DISPATCH, payload, Effect::Unknown);
        let command = pending.id().to_owned();
        let mut doubt = match self.run(pending) {
            Ok(_) => None,
            Err(Failure::Uncertain(pending)) => Some(pending),
            Err(why) => return Err(why),
        };
        // Desde acá el servidor puede haber empezado: que se corte la red no dice que no se hizo.
        let until = Instant::now() + PATIENCE;
        while Instant::now() < until {
            if let Some(pending) = doubt.take() {
                match self.finish(pending) {
                    Ok(_) => {}
                    Err(Failure::Uncertain(pending)) => doubt = Some(pending),
                    Err(why) => return Err(why),
                }
            }
            match self.thread(thread) {
                Ok(now) => match before.outcome(&now, &command) {
                    Some(Ok(())) => return Ok(()),
                    Some(Err(why)) => return Err(Failure::NotAllowed(why)),
                    None => {}
                },
                Err(Failure::Offline | Failure::Wire(_) | Failure::Cut) => {}
                Err(why) => return Err(why),
            }
            std::thread::sleep(LOOK);
        }
        Err(Failure::not_allowed(
            "Timed out waiting for the thread to rewind.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Tres turnos terminados, con su punto cada uno, y uno al empezar.
    fn thread(more: impl FnOnce(&mut Value)) -> Projection {
        let mut all = json!({
            "thread": { "id": "h", "activeProviderThreadId": "pt", "worktreePath": "/w",
                "modelSelection": { "instanceId": "codex" } },
            "providerThreads": [{ "id": "pt", "providerSessionId": "s", "appThreadId": "h",
                "providerInstanceId": "codex", "firstRunOrdinal": 1, "lastRunOrdinal": 3 }],
            "checkpointScopes": [{ "id": "sc" }, { "id": "repo", "repositoryPath": "/r" }],
            "checkpoints": [{ "id": "c0", "scopeId": "sc", "appRunOrdinal": null,
                "ordinalWithinScope": 0, "status": "ready" }],
            "updatedAt": "",
        });
        for list in [
            "runs",
            "attempts",
            "nodes",
            "subagents",
            "providerSessions",
            "providerTurns",
            "runtimeRequests",
            "messages",
            "plans",
            "turnItems",
            "contextHandoffs",
            "contextTransfers",
            "visibleTurnItems",
        ] {
            all[list] = json!([]);
        }
        let push = |all: &mut Value, list: &str, one: Value| {
            all[list].as_array_mut().unwrap().push(one);
        };
        for n in 1..=3 {
            let run = format!("r{n}");
            push(
                &mut all,
                "runs",
                json!({ "id": run, "ordinal": n, "status": "completed",
                "activeAttemptId": format!("a{n}"), "providerThreadId": "pt" }),
            );
            push(
                &mut all,
                "providerTurns",
                json!({ "id": format!("t{n}"), "ordinal": n,
                "runAttemptId": format!("a{n}"), "providerThreadId": "pt" }),
            );
            push(
                &mut all,
                "checkpoints",
                json!({ "id": format!("c{n}"), "scopeId": "sc",
                "runId": run, "appRunOrdinal": n, "status": "ready" }),
            );
            // El del repositorio nunca es del hilo.
            push(
                &mut all,
                "checkpoints",
                json!({ "id": format!("x{n}"), "scopeId": "repo",
                "runId": run, "appRunOrdinal": n, "status": "ready" }),
            );
            push(
                &mut all,
                "visibleTurnItems",
                json!({ "position": n, "visibility": "local",
                "sourceThreadId": "h", "sourceItemId": format!("u{n}"), "item": {
                "id": format!("u{n}"), "type": "user_message", "runId": run,
                "inputIntent": "turn_start" } }),
            );
        }
        more(&mut all);
        serde_json::from_value(all).unwrap()
    }

    fn turns(p: &Projection, more_above: bool) -> Vec<(String, i64, bool)> {
        let mut all: Vec<_> = points(p, more_above)
            .into_iter()
            .map(|(item, to)| (item, to.turns, to.files))
            .collect();
        all.sort();
        all
    }

    #[test]
    fn a_que_pedidos_se_puede_volver() {
        let p = thread(|_| {});
        let one = |n: i64| (format!("u{n}"), n - 1, true);
        assert_eq!(turns(&p, false), [one(1), one(2), one(3)]);
        assert_eq!(points(&p, false)["u2"].checkpoint, "c1");
        // Con historia sin traer no se sabe si el primero que se ve es el primero.
        assert_eq!(turns(&p, true), [one(2), one(3)]);

        // Si el agente no cambió nada, no hay archivos que devolver.
        let last = |p: &Projection, item: &str| points(p, false)[item].last;
        assert!(last(&p, "u3") && !last(&p, "u2"));
        // Lo que se dijo en el medio del último turno también se va.
        let steered = thread(|all| {
            all["visibleTurnItems"].as_array_mut().unwrap().push(
                json!({ "position": 9, "visibility": "local", "sourceThreadId": "h",
                    "sourceItemId": "s3", "item": { "id": "s3", "type": "user_message",
                    "runId": "r3", "inputIntent": "steer" } }),
            );
        });
        assert!(!last(&steered, "u3"));
        let p = thread(|all| all["checkpoints"][5]["files"] = json!([]));
        assert_eq!(id(&p.checkpoints[5]), "c3");
        assert!(turns(&p, false).iter().all(|(.., files)| *files));
        let p = thread(|all| {
            for one in all["checkpoints"].as_array_mut().unwrap() {
                one["files"] = json!([]);
            }
            all["checkpoints"][3]["files"] = json!([{ "path": "a" }]);
        });
        assert_eq!(id(&p.checkpoints[3]), "c2");
        let files = |item: &str| points(&p, false)[item].files;
        assert!(files("u1") && files("u2") && !files("u3"));

        // En la carpeta del proyecto no se tocan los archivos.
        let p = thread(|all| all["thread"]["worktreePath"] = Value::Null);
        assert!(turns(&p, false).iter().all(|(.., files)| !files));

        // Se cambió de agente y todavía no contestó nada: no hay adónde volver.
        let p = thread(|all| all["thread"]["modelSelection"]["instanceId"] = "claude".into());
        assert!(points(&p, false).is_empty());

        // El que está trabajando no se edita, ni el que sigue a uno sin punto.
        let p = thread(|all| {
            all["runs"][2]["status"] = "running".into();
            all["checkpoints"][1]["status"] = "stale".into();
        });
        assert_eq!(turns(&p, false), [one(1)]);
    }

    #[test]
    fn cuando_termino_de_volver() {
        let p = thread(|_| {});
        let before = Before::read(&p, 1).unwrap();
        assert_eq!(before.last, "r3");
        assert_eq!(before.outcome(&p, "k"), None);
        let p = thread(|all| {
            all["runs"][2]["status"] = "rolled_back".into();
            all["providerThreads"][0]["lastRunOrdinal"] = 1.into();
        });
        assert_eq!(before.outcome(&p, "k"), Some(Ok(())));
        let p = thread(|all| {
            all["thread"]["rollbackFailure"] = json!({ "requestId": "k", "message": "no" });
        });
        assert_eq!(before.outcome(&p, "k"), Some(Err("no".into())));
        assert_eq!(before.outcome(&p, "otro"), None);
        assert!(Before::read(&p, 3).is_none());
    }
}
