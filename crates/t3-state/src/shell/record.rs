//! La ficha de un hilo en la lista: solo lo que las reglas miran, ya convertido.
//!
//! Sale de `OrchestrationV2ThreadShell` y del formato compacto de
//! `packages/contracts/src/orchestrationV2ShellWire.ts` de T3 Code (MIT).
//!
//! En unos pocos campos "no vino" y "vino vacío" significan cosas distintas (un servidor viejo no los
//! manda). Esos son `Option<Option<T>>`: afuera, si vino.

use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use super::time;

/// `OrchestrationV2ShellThreadStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Run {
    Idle,
    Preparing,
    Queued,
    Starting,
    Running,
    Waiting,
    Completed,
    Interrupted,
    Failed,
    Cancelled,
    RolledBack,
    /// Uno que esta versión no conoce: ni trabaja ni terminó.
    Other,
}

impl Run {
    fn read(text: &str) -> Run {
        match text {
            "idle" => Run::Idle,
            "preparing" => Run::Preparing,
            "queued" => Run::Queued,
            "starting" => Run::Starting,
            "running" => Run::Running,
            "waiting" => Run::Waiting,
            "completed" => Run::Completed,
            "interrupted" => Run::Interrupted,
            "failed" => Run::Failed,
            "cancelled" => Run::Cancelled,
            "rolled_back" => Run::RolledBack,
            _ => Run::Other,
        }
    }

    /// `threadRunStatusIsActive`.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Run::Preparing | Run::Queued | Run::Starting | Run::Running | Run::Waiting
        )
    }

    /// `terminalRunStatus`.
    pub fn is_over(self) -> bool {
        matches!(
            self,
            Run::Completed | Run::Interrupted | Run::Failed | Run::Cancelled | Run::RolledBack
        )
    }
}

/// Un hilo de otro servidor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    pub environment: Arc<str>,
    pub thread: Arc<str>,
}

/// Un pedido del agente que está esperando respuesta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub kind: PendingKind,
    #[serde(default)]
    pub id: Option<String>,
    pub at: Option<i64>,
    /// Solo la persona puede contestarlo, nunca un agente que coordina.
    pub user_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PendingKind {
    Input,
    AuthRefresh,
    /// Todo lo demás es un permiso.
    Approval,
}

/// Trabajo de fondo que sigue después del turno.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// El agente lo espera, así que el hilo no terminó.
    pub holds: bool,
    /// Solo la persona puede terminarlo, por ejemplo entrar a un enlace.
    pub needs_user: bool,
    pub needs_user_at: Option<i64>,
    /// Un monitor, salvo el que espera novedades de un PR.
    #[serde(default)]
    pub monitor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub state: String,
    /// La persona lo desenlazó: no se muestra, y tapa al de la rama.
    pub dismissed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub key: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: Arc<str>,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shell {
    pub id: Arc<str>,
    pub project: Arc<str>,
    pub title: String,
    pub provider: Arc<str>,
    pub model_provider: Arc<str>,
    pub model: String,
    pub plan_mode: bool,
    /// Lo creó el proveedor (un subagente nativo), no T3.
    pub by_provider: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pulls: Option<Vec<Pull>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked_pull: Option<Pull>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_pull: Option<Pull>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<Issue>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Arc<str>>,
    pub subagent: bool,
    pub side_chat: bool,
    pub workflow_step: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delegated_from: Option<Remote>,
    /// A dónde se mudó, si ya se fue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departed_to: Option<Remote>,

    pub status: Option<Run>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_requested: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_started: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub run_completed: Option<Option<i64>>,
    pub run_quiet: bool,
    /// Lo paró la persona.
    pub run_stopped: bool,
    /// Contesta a un aviso de algo que corre de fondo.
    pub run_wake: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_run: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub activity_started: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub activity: Option<Option<Run>>,
    pub blocked_on_wait: bool,
    pub has_error: bool,
    pub usage_limit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    pub guests: u64,
    pub has_plan: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<Task>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Arc<str>>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_message: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub user_authored: Option<Option<i64>>,
    pub created: i64,
    pub updated: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<i64>,
    /// `Some(true)` settled, `Some(false)` activo a la fuerza.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_override: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsettled_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snoozed_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_at: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<Group>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visited: Option<i64>,
    /// El servidor está escribiendo otro título.
    pub retitling: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retitled: Option<Retitled>,
}

/// Cómo terminó el último pedido de otro título.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retitled {
    /// Qué pedido fue.
    pub request: Arc<str>,
    /// `renamed`, `unchanged` o `failed`.
    pub status: String,
    #[serde(default)]
    pub message: Option<String>,
}

/// Un `null` guardado vuelve como `Some(None)`, no como si faltara.
fn present<'de, D, T>(from: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(from).map(Some)
}

/// Los textos que un estado inicial compacto manda una sola vez, por posición.
#[derive(Debug, Clone, Default)]
pub struct Strings(Vec<Arc<str>>);

impl Strings {
    pub fn read(ids: Option<&Value>) -> Strings {
        let ids = ids.and_then(Value::as_array).into_iter().flatten();
        Strings(ids.map(|id| id.as_str().unwrap_or("").into()).collect())
    }

    pub fn get(&self, value: &Value) -> Option<Arc<str>> {
        match value {
            Value::String(text) => Some(text.as_str().into()),
            Value::Number(at) => self.0.get(usize::try_from(at.as_u64()?).ok()?).cloned(),
            _ => None,
        }
    }
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn date(value: &Value) -> Option<i64> {
    time::parse(value.as_str()?)
}

fn list<T>(value: &Value, read: impl Fn(&Value) -> T) -> Vec<T> {
    value.as_array().into_iter().flatten().map(read).collect()
}

fn remote(value: &Value) -> Option<Remote> {
    Some(Remote {
        environment: value["environmentId"].as_str()?.into(),
        thread: value["threadId"].as_str()?.into(),
    })
}

fn pull(value: &Value) -> Option<Pull> {
    let snapshot = &value["snapshot"];
    let state = match snapshot["state"].as_str() {
        Some("open") if snapshot["isDraft"] == true => "draft",
        Some(state) => state,
        None => "",
    };
    Some(Pull {
        number: value["number"].as_u64()?,
        url: text(&value["url"])?,
        title: text(&snapshot["title"]).unwrap_or_default(),
        state: state.to_string(),
        dismissed: value["source"] == "stack-dismissed",
    })
}

fn issue(value: &Value) -> Option<Issue> {
    Some(Issue {
        key: text(&value["displayKey"]).or_else(|| text(&value["key"]))?,
        url: text(&value["url"])?,
        title: text(&value["title"]).unwrap_or_default(),
    })
}

fn task(value: &Value) -> Task {
    let known = matches!(
        value["kind"].as_str(),
        Some("subagent" | "command" | "monitor" | "background_task")
    );
    // Una clase desconocida se lee como `background_task` y pierde sus otros campos.
    let holds = !known || matches!(value["kind"].as_str(), Some("subagent" | "background_task"));
    Task {
        holds: holds || value["awaited"] == true,
        needs_user: known && value["needsUserAction"] == true,
        needs_user_at: date(&value["needsUserActionAt"]).filter(|_| known),
        monitor: value["kind"] == "monitor"
            && !value["taskId"]
                .as_str()
                .is_some_and(|id| id.starts_with("pull-request-watch:")),
    }
}

fn pending(value: &Value) -> Option<Pending> {
    Some(Pending {
        kind: match value["kind"].as_str()? {
            "user_input" => PendingKind::Input,
            "auth_refresh" => PendingKind::AuthRefresh,
            _ => PendingKind::Approval,
        },
        id: text(&value["id"]),
        at: date(&value["createdAt"]),
        user_only: value["userOnly"] == true,
    })
}

impl Shell {
    /// Lee una ficha. `None` si le falta la identidad.
    pub fn read(value: &Value, compact: bool, strings: &Strings) -> Option<Shell> {
        let fields = value.as_object()?;
        let mut shell = Shell {
            id: strings.get(fields.get("id")?)?,
            ..Shell::default()
        };
        shell.patch(fields, strings);
        if compact {
            // Lo que falta en el formato compacto vale `null`, no "no vino".
            shell.run_completed.get_or_insert(None);
            shell.activity_started.get_or_insert(None);
            shell.activity.get_or_insert(None);
            shell.user_authored.get_or_insert(None);
        }
        if !fields.contains_key("providerInstanceId") {
            shell.provider = shell.model_provider.clone();
        }
        if !fields.contains_key("updatedAt") {
            shell.updated = shell.settled_at.unwrap_or(shell.created);
        }
        Some(shell)
    }

    /// Si al ocupar el lugar de `held` se ve algo distinto. Mientras trabaja, la fecha de
    /// modificación cambia con cada letra y no mueve nada (`sameQuietThread`).
    pub fn differs(&mut self, held: &Shell) -> bool {
        let updated = std::mem::replace(&mut self.updated, held.updated);
        let same = self == held;
        self.updated = updated;
        !same || (updated != held.updated && !self.is_active())
    }

    /// Cambia los campos que vinieron, y ninguno más.
    pub fn patch(&mut self, fields: &Map<String, Value>, strings: &Strings) {
        for (name, value) in fields {
            self.set(name, value, strings);
        }
    }

    fn set(&mut self, name: &str, value: &Value, strings: &Strings) {
        let id = || strings.get(value);
        match name {
            "projectId" => self.project = id().unwrap_or_default(),
            "title" => self.title = text(value).unwrap_or_default(),
            "providerInstanceId" => self.provider = id().unwrap_or_default(),
            "modelSelection" => {
                self.model_provider = strings.get(&value["instanceId"]).unwrap_or_default();
                self.model = strings
                    .get(&value["model"])
                    .map(|model| model.to_string())
                    .unwrap_or_default();
            }
            "interactionMode" => self.plan_mode = value == "plan",
            "creationSource" => self.by_provider = value == "provider",
            "branch" => self.branch = id().map(|branch| branch.to_string()),
            "worktreePath" => self.worktree = id().map(|path| path.to_string()),
            "pullRequests" => {
                let links = value.as_array();
                self.pulls = links.map(|links| links.iter().filter_map(pull).collect());
            }
            "linkedPullRequest" => self.linked_pull = pull(value),
            "branchPullRequest" => self.branch_pull = pull(value),
            "issues" => self.issues = list(value, issue).into_iter().flatten().collect(),
            "lineage" => {
                self.parent = strings.get(&value["parentThreadId"]);
                self.subagent = value["relationshipToParent"] == "subagent";
                self.side_chat = value["sideChat"] == true;
                self.workflow_step = value["workflowStep"] == true;
            }
            "delegatedFrom" => self.delegated_from = remote(value),
            "handoff" => {
                self.departed_to = remote(value).filter(|_| value["state"] == "departed");
            }
            "status" => self.status = value.as_str().map(Run::read),
            "latestRunId" => self.run = id(),
            "latestRunRequestedAt" => self.run_requested = date(value),
            "latestRunStartedAt" => self.run_started = date(value),
            "latestRunCompletedAt" => self.run_completed = Some(date(value)),
            "latestRunQuiet" => self.run_quiet = value == true,
            "latestRunStopRequested" => self.run_stopped = value == true,
            "latestRunBackgroundWake" => self.run_wake = value == true,
            "activeRunId" => self.active_run = id(),
            "activityRunStartedAt" => self.activity_started = Some(date(value)),
            "activityRunStatus" => self.activity = Some(value.as_str().map(Run::read)),
            "blockedOnThreadWait" => self.blocked_on_wait = value == true,
            "lastError" => self.has_error = value.is_string(),
            "lastErrorClass" => self.usage_limit = value == "usage_limit",
            "pendingRuntimeRequest" => self.pending = pending(value),
            "pendingGuestMessageCount" => self.guests = value.as_u64().unwrap_or(0),
            "hasActionableProposedPlan" => self.has_plan = value == true,
            "pendingBackgroundTasks" => self.tasks = list(value, task),
            "providerInstanceHistory" => {
                self.history = list(value, |id| strings.get(id))
                    .into_iter()
                    .flatten()
                    .collect();
            }
            "latestUserMessageAt" => self.user_message = date(value),
            "latestUserAuthoredMessageAt" => self.user_authored = Some(date(value)),
            "createdAt" => self.created = date(value).unwrap_or(0),
            "updatedAt" => self.updated = date(value).unwrap_or(0),
            "archivedAt" => self.archived = date(value),
            "deletedAt" => self.deleted = date(value),
            "settledOverride" => {
                self.settled_override = value.as_str().map(|text| text == "settled");
            }
            "settledAt" => self.settled_at = date(value),
            "unsettledAt" => self.unsettled_at = date(value),
            "snoozedUntil" => self.snoozed_until = date(value),
            "snoozedAt" => self.snoozed_at = date(value),
            "pinnedAt" => self.pinned_at = date(value),
            "pinOrderKey" => self.pin_key = text(value),
            "activeOrderKey" => self.order_key = text(value),
            "activeOrderAt" => self.order_at = date(value),
            "tags" => self.tags = list(value, text).into_iter().flatten().collect(),
            "group" => {
                self.group = value["id"].as_str().map(|id| Group {
                    id: id.into(),
                    name: text(&value["name"]).unwrap_or_default(),
                });
            }
            "lastVisitedAt" => self.visited = date(value),
            "titleRegeneration" => self.retitling = value.is_object(),
            "lastTitleRegeneration" => {
                self.retitled = value["requestId"].as_str().map(|request| Retitled {
                    request: request.into(),
                    status: text(&value["status"]).unwrap_or_default(),
                    message: text(&value["message"]),
                });
            }
            // Los demás campos no cambian la lista.
            _ => {}
        }
    }

    pub fn status(&self) -> Run {
        self.status.unwrap_or(Run::Idle)
    }

    /// `isListedThreadLineage`.
    pub fn is_listed(&self) -> bool {
        !self.subagent && !self.side_chat && !self.workflow_step
    }

    pub fn is_settled(&self) -> bool {
        self.settled_override == Some(true)
    }

    /// `isOlderSettledThreadShell`: el servidor la cuenta entre las que no manda.
    pub fn is_older_settled(&self, before: i64) -> bool {
        self.is_listed()
            && self.delegated_from.is_none()
            && self.is_settled()
            && self.settled_at.is_some_and(|at| at < before)
    }

    /// `backgroundWorkHoldsCompletion`.
    pub fn is_held(&self) -> bool {
        self.tasks.iter().any(|task| task.holds)
    }

    /// `backgroundWorkNeedsUserAction`.
    pub fn waits_on_user(&self) -> bool {
        self.tasks.iter().any(|task| task.needs_user)
    }

    /// El estado que muestra el hilo, o `None` si nunca corrió (`shellRuntime`).
    pub fn runtime(&self) -> Option<Run> {
        let parked = self.is_held() && self.status() != Run::Failed;
        if parked {
            return Some(Run::Idle);
        }
        let activity = self.activity.flatten();
        if self.run.is_none() && activity.is_none() {
            return None;
        }
        Some(activity.unwrap_or(self.status()))
    }

    pub fn is_active(&self) -> bool {
        self.runtime().is_some_and(Run::is_active)
    }

    /// El último turno: su estado y cuándo terminó (`presentThreadShell`).
    pub fn latest_run(&self) -> Option<(Run, Option<i64>)> {
        self.run.as_ref()?;
        let status = self.status();
        let completed = match self.run_completed {
            Some(at) => at,
            None => (status == Run::Idle || status.is_over()).then_some(self.updated),
        };
        let status = if status == Run::Idle {
            Run::Completed
        } else {
            status
        };
        Some((status, completed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formato_compacto() {
        let strings = Strings::read(Some(&json!(["t-uno", "p-uno", "claude"])));
        let row = json!({
            "id": 0, "projectId": 1, "title": "Hola", "createdAt": "2026-01-01T00:00:00.000Z",
            "settledAt": "2026-01-02T00:00:00.000Z", "settledOverride": "settled",
            "modelSelection": { "instanceId": 2, "model": "opus" },
        });
        let shell = Shell::read(&row, true, &strings).unwrap();
        assert_eq!((&*shell.id, &*shell.project), ("t-uno", "p-uno"));
        assert_eq!((&*shell.provider, &*shell.model), ("claude", "opus"));
        assert_eq!(Some(shell.updated), shell.settled_at);
        assert_eq!(shell.run_completed, Some(None));
        assert!(shell.is_listed() && shell.runtime().is_none());
        // Sin el formato compacto, lo que falta no vino.
        let plain = Shell::read(&row, false, &strings).unwrap();
        assert_eq!(plain.run_completed, None);
        for shell in [shell, plain] {
            let saved = serde_json::to_string(&shell).unwrap();
            assert_eq!(serde_json::from_str::<Shell>(&saved).unwrap(), shell);
        }
    }

    #[test]
    fn parche() {
        let none = Strings::default();
        let row = json!({ "id": "t", "title": "a", "pinnedAt": "2026-01-01T00:00:00.000Z" });
        let mut shell = Shell::read(&row, false, &none).unwrap();
        let patch = json!({ "pinnedAt": null, "status": "de-otra-version", "nuevo": 1 });
        shell.patch(patch.as_object().unwrap(), &none);
        assert_eq!((shell.pinned_at, &*shell.title), (None, "a"));
        assert_eq!(shell.status(), Run::Other);
    }
}
