//! Qué se dice de un hilo en la lista: si trabaja, si pide algo, si está en pausa, si hay algo nuevo.
//!
//! Portado de `packages/client-runtime/src/state/{models,threadStatus,threadSettled,threadInbox,
//! threadSort}.ts` de T3 Code (MIT).

use std::sync::Arc;

use super::record::{PendingKind, Pull, Run, Shell};
use crate::sidebar::Status;

/// Cómo está la conexión con el servidor del hilo (`EnvironmentConnectionPhase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Connected,
    Reconnecting,
    Offline,
}

/// Lo que le pide a la persona un subagente u otro hilo hijo, visto desde el padre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ask {
    Input,
    /// Como `Input`, pero ningún agente puede contestarlo por la persona.
    UserInput,
    Approval,
}

/// Un hilo con lo que depende de los demás.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub environment: usize,
    pub shell: &'a Shell,
    pub phase: Phase,
    pub ask: Option<Ask>,
    /// Trabaja una tarea que delegó en otro servidor.
    pub remote_working: bool,
    /// El servidor tiene prendidos los grupos. Apagados, sus hilos se leen como sueltos.
    pub groups: bool,
}

impl<'a> View<'a> {
    pub fn group(&self) -> Option<&'a Arc<str>> {
        self.shell
            .group
            .as_ref()
            .filter(|_| self.groups)
            .map(|group| &group.id)
    }

    pub fn approvals(&self) -> bool {
        matches!(&self.shell.pending, Some(p) if p.kind == PendingKind::Approval)
    }

    fn asks_question(&self) -> bool {
        matches!(&self.shell.pending, Some(p) if p.kind == PendingKind::Input)
    }

    /// `hasPendingUserInput`.
    pub fn user_input(&self) -> bool {
        self.asks_question() || self.shell.waits_on_user()
    }

    /// `pendingUserInputAt`: lo más nuevo que se le preguntó.
    fn question_at(&self) -> Option<i64> {
        let card = self.shell.pending.as_ref().filter(|_| self.asks_question());
        let tasks = self.shell.tasks.iter().filter(|task| task.needs_user);
        tasks
            .filter_map(|task| task.needs_user_at)
            .chain(card.and_then(|card| card.at))
            .max()
    }

    /// `threadFollowsConnection`: sin conexión no se sabe si sigue trabajando.
    fn follows_connection(&self) -> bool {
        self.shell.is_active() || (self.shell.runtime() == Some(Run::Idle) && self.shell.is_held())
    }

    /// `resolveThreadListStatus`.
    pub fn plain_status(&self) -> Status {
        if self.approvals() || self.ask == Some(Ask::Approval) {
            return Status::Approval;
        }
        let asked = self.ask.is_some();
        if self.user_input() || asked {
            // Sin pregunta que contestar: espera algo que solo la persona puede hacer.
            let only_action = !asked && !self.asks_question() && self.shell.waits_on_user();
            return if only_action {
                Status::Action
            } else {
                Status::Input
            };
        }
        if self.shell.guests > 0 {
            return Status::Request;
        }
        if self.follows_connection() {
            match self.phase {
                Phase::Connected => {}
                Phase::Connecting => return Status::Connecting,
                Phase::Reconnecting => return Status::Reconnecting,
                Phase::Offline => return Status::Offline,
            }
        }
        match self.shell.runtime() {
            Some(Run::Running) if self.shell.blocked_on_wait => Status::Waiting,
            Some(Run::Preparing) => Status::Preparing,
            Some(Run::Queued | Run::Starting | Run::Running | Run::Waiting) => Status::Working,
            Some(Run::Idle) => Status::Waiting,
            _ if self.remote_working => Status::Working,
            Some(Run::Failed) if self.shell.usage_limit => Status::Limited,
            Some(Run::Failed) => Status::Failed,
            _ => Status::Ready,
        }
    }

    /// `resolveThreadListRowStatus`: una falla que ya se vio deja de mostrarse.
    pub fn status(&self) -> Status {
        let status = self.plain_status();
        let run_failed = matches!(self.shell.latest_run(), Some((Run::Failed, _)));
        if status == Status::Failed && run_failed && !self.has_unseen_failure() {
            return Status::Ready;
        }
        status
    }

    /// `hasUnseenRunFailure`, con un último turno que falló.
    fn has_unseen_failure(&self) -> bool {
        let completed = self.shell.latest_run().and_then(|(_, at)| at);
        let failed = completed
            .or(self.shell.run_started)
            .or(self.shell.run_requested);
        match (failed, self.shell.visited) {
            (Some(failed), Some(visited)) => failed > visited,
            _ => true,
        }
    }

    /// `hasUnseenCompletion`.
    pub fn unread(&self) -> bool {
        let Some((status, Some(completed))) = self.shell.latest_run() else {
            return false;
        };
        !matches!(status, Run::Interrupted | Run::Cancelled)
            && !self.shell.run_quiet
            && self
                .shell
                .visited
                .is_some_and(|visited| completed > visited)
    }

    /// `failureEdgeAt`. Afuera, si falló; adentro, cuándo.
    fn failure(&self) -> Option<Option<i64>> {
        if self.shell.runtime() != Some(Run::Failed) {
            return None;
        }
        match self.shell.latest_run() {
            Some((Run::Failed, completed)) => Some(completed),
            _ => Some(Some(self.shell.updated)),
        }
    }

    /// `threadRaisedHandWhileSnoozed`: solo un pedido nuevo o una falla nueva cortan la pausa.
    fn raised_hand(&self) -> bool {
        if matches!(&self.shell.pending, Some(p) if p.kind != PendingKind::Input) {
            return true;
        }
        let snoozed = self.shell.snoozed_at;
        let known = matches!((self.question_at(), snoozed), (Some(asked), Some(at)) if asked <= at);
        if self.user_input() && !known {
            return true;
        }
        if self.ask.is_some() || self.shell.guests > 0 {
            return true;
        }
        self.failure()
            .is_some_and(|failed| match (failed, snoozed) {
                (_, None) => true,
                (Some(failed), Some(at)) => failed > at,
                (None, Some(_)) => false,
            })
    }

    /// `effectiveSnoozed`.
    pub fn is_snoozed(&self, now: i64) -> bool {
        self.shell.snoozed_until.is_some_and(|until| until > now) && !self.raised_hand()
    }

    /// `threadWokeAt`: cuándo volvió de la pausa, si volvió.
    pub fn woke_at(&self, now: i64) -> Option<i64> {
        let until = self.shell.snoozed_until?;
        if !self.raised_hand() {
            return (until <= now).then_some(until);
        }
        let snoozed = self.shell.snoozed_at;
        let failed = self.failure().flatten();
        let failed = failed.filter(|at| snoozed.is_none_or(|snoozed| *at > snoozed));
        let asked = self.question_at();
        let asked = asked.filter(|at| snoozed.is_some_and(|snoozed| *at > snoozed));
        match (failed, asked) {
            (Some(failed), Some(asked)) => Some(failed.max(asked)),
            (Some(at), None) | (None, Some(at)) => Some(at),
            (None, None) if self.shell.runtime().is_some() => Some(self.shell.updated),
            (None, None) => snoozed,
        }
    }

    /// Volvió de una pausa y no se abrió desde entonces. Regla de la web
    /// (`resolveSidebarThreadStatus`): un turno terminado después no cuenta como visita.
    pub fn woke(&self, now: i64) -> bool {
        let Some(woke) = self.woke_at(now) else {
            return false;
        };
        self.shell.visited.is_none_or(|visited| visited < woke) && !self.shell.is_settled()
    }

    /// `isThreadWorking`: si va en la sección Working.
    pub fn is_working(&self) -> bool {
        let shell = self.shell;
        if shell.guests > 0 || self.approvals() || self.user_input() || self.ask.is_some() {
            return false;
        }
        if self.remote_working {
            return true;
        }
        let runtime = shell.runtime();
        if !(shell.is_active() || runtime == Some(Run::Idle)) {
            return false;
        }
        let settled = shell
            .latest_run()
            .is_some_and(|(status, _)| !status.is_active() && shell.active_run != shell.run);
        !(shell.plan_mode && shell.has_plan && settled)
    }

    /// `resolveThreadActivityTimestamp`.
    pub fn activity_at(&self) -> i64 {
        let shell = self.shell;
        let run = shell.latest_run();
        let of_run = |at: Option<i64>| at.filter(|_| run.is_some());
        [
            shell.user_message,
            of_run(shell.run_requested),
            of_run(shell.run_started),
            run.and_then(|(_, completed)| completed),
        ]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(shell.updated)
    }

    /// `resolveSettledThreadTimestamp`.
    pub fn settled_at(&self) -> i64 {
        self.shell.settled_at.unwrap_or_else(|| self.activity_at())
    }

    /// Desde cuándo corre el reloj de la fila (`ThreadTopStatusLabel` de la web).
    pub fn working_since(&self, status: Status) -> Option<i64> {
        let shell = self.shell;
        let (run, completed) = (shell.latest_run(), shell.latest_run().and_then(|r| r.1));
        match status {
            Status::Waiting => completed,
            Status::Preparing | Status::Working => {
                if let (Some(_), Some(started)) = (shell.runtime(), shell.activity_started) {
                    return started;
                }
                let owns = run.is_some() && completed.is_none() && shell.active_run == shell.run;
                if !(owns && shell.runtime().is_some()) {
                    return None;
                }
                shell.run_started.or(shell.run_requested)
            }
            _ => None,
        }
    }

    /// `resolveThreadProviderStack`: los dos anteriores y el actual.
    pub fn providers(&self) -> impl Iterator<Item = &'a str> {
        let shell = self.shell;
        let current = match shell.runtime() {
            Some(_) => &shell.provider,
            None => &shell.model_provider,
        };
        let before: Vec<_> = shell.history.iter().filter(|id| *id != current).collect();
        let skip = before.len().saturating_sub(2);
        let before = before.into_iter().skip(skip).map(|id| &**id);
        before.chain(std::iter::once(&**current))
    }

    /// Los PR que se muestran: los enlazados, o el de la rama si no hay (`presentThreadShell`).
    pub fn pulls(&self) -> Vec<&'a Pull> {
        let shell = self.shell;
        let linked: Vec<&'a Pull> = match &shell.pulls {
            Some(pulls) => pulls.iter().collect(),
            None => shell.linked_pull.iter().collect(),
        };
        let shown: Vec<_> = linked.iter().copied().filter(|p| !p.dismissed).collect();
        if !shown.is_empty() {
            return shown;
        }
        let of_branch = shell.branch_pull.iter().filter(|of_branch| {
            !linked
                .iter()
                .any(|p| p.dismissed && p.url.eq_ignore_ascii_case(&of_branch.url))
        });
        of_branch.collect()
    }
}

/// `shouldRecedeThreadListRow`, sin contar si la fila está abierta o seleccionada.
pub fn recedes(status: Status, unread: bool, woke: bool) -> bool {
    match status {
        Status::Preparing | Status::Working | Status::Waiting => true,
        Status::Ready | Status::Approval => !unread && !woke,
        _ => false,
    }
}
