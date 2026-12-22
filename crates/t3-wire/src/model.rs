//! Los 27 tipos de ítem de un hilo (`OrchestrationV2TurnItem`), escritos a mano.
//!
//! Se interpretan desde el `&Value` que guarda la proyección, sin copiarlo: los textos son `&str`
//! prestados. Dos reglas, porque el servidor puede ser más nuevo que T4:
//!
//! - Un tipo que no está acá es [`Kind::Desconocido`]; nunca un error.
//! - Un campo que falta, viene en `null` o con otra forma queda en su valor por defecto, y un
//!   elemento raro de una lista se saltea. El resto del ítem se lee igual.
//!
//! `tests/turn_items.rs` compara estos tipos con el esquema exportado de T3 y avisa si cambió.
//!
//! Origen: `packages/contracts/src/orchestrationV2.ts` de T3 Code.

use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Deserializer, SeqAccess, Visitor};
use serde::{Deserialize, de};
use serde_json::Value;

thread_local! {
    /// Campos descartados por tener otra forma. Lo usa el test del esquema.
    static TOLERADOS: Cell<usize> = const { Cell::new(0) };
}

/// Cuántos campos se descartaron en este hilo de ejecución por no tener la forma esperada.
#[doc(hidden)]
pub fn tolerados() -> usize {
    TOLERADOS.get()
}

fn tolerar() {
    TOLERADOS.set(TOLERADOS.get() + 1);
}

/// Lee un campo; si no tiene la forma esperada, su valor por defecto.
///
/// Vale para `&Value`: al fallar un campo, el mapa sigue en el siguiente. Con un lector de texto
/// no serviría, porque quedaría a mitad del valor.
fn lax<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)
        .unwrap_or_else(|_| {
            tolerar();
            None
        })
        .unwrap_or_default())
}

/// Lista en la que un elemento raro se saltea.
#[derive(Clone, Debug, PartialEq)]
pub struct Lista<T>(pub Vec<T>);

impl<T> Default for Lista<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> std::ops::Deref for Lista<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Lista<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
            type Value = Lista<T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("una lista")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Lista<T>, A::Error> {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                loop {
                    let antes = seq.size_hint();
                    match seq.next_element::<T>() {
                        Ok(Some(x)) => out.push(x),
                        Ok(None) => return Ok(Lista(out)),
                        // Sin avance no hay cómo seguir sin girar para siempre.
                        Err(e) if antes.is_none() || seq.size_hint() == antes => return Err(e),
                        Err(_) => tolerar(),
                    }
                }
            }
        }
        d.deserialize_seq(V(PhantomData))
    }
}

/// Enumeración de texto con un valor para lo que todavía no existía.
macro_rules! textos {
    ($(#[$doc:meta])* $name:ident { $($var:ident = $txt:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            $($var,)+
            /// Un valor que esta versión no conoce, o que faltaba.
            #[default]
            Otro,
        }

        impl $name {
            /// El valor como viaja en el protocolo; vacío para [`Self::Otro`].
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$var => $txt,)+ Self::Otro => "" }
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct V;
                impl Visitor<'_> for V {
                    type Value = $name;
                    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                        f.write_str(stringify!($name))
                    }
                    fn visit_str<E: de::Error>(self, s: &str) -> Result<$name, E> {
                        Ok(match s {
                            $($txt => $name::$var,)+
                            _ => { tolerar(); $name::Otro }
                        })
                    }
                }
                d.deserialize_str(V)
            }
        }
    };
}

/// Estructura prestada en la que todos los campos son tolerantes.
macro_rules! registro {
    ($(#[$doc:meta])* $name:ident { $($(#[$f:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, Default, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase", default, bound(deserialize = "'de: 'a"))]
        pub struct $name<'a> {
            $($(#[$f])* #[serde(deserialize_with = "lax")] pub $field: $ty,)*
        }
    };
}

/// Igual que [`registro`], para estructuras sin nada prestado.
macro_rules! registro_propio {
    ($(#[$doc:meta])* $name:ident { $($(#[$f:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, Default, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name {
            $($(#[$f])* #[serde(deserialize_with = "lax")] pub $field: $ty,)*
        }
    };
}

textos! {
    /// Estado de un ítem.
    Status {
        Idle = "idle", Pending = "pending", Running = "running", Waiting = "waiting",
        Completed = "completed", Failed = "failed", Cancelled = "cancelled",
        Interrupted = "interrupted",
    }
}

impl Status {
    /// Si ya no va a cambiar por sí solo.
    pub fn settled(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted
        )
    }
}

textos! { ToolSurface { Browser = "browser", Computer = "computer" } }
textos! {
    Outcome {
        Completed = "completed", Failed = "failed", Cancelled = "cancelled", Updated = "updated",
        Unknown = "unknown",
    }
}
textos! { CreatedBy { User = "user", Agent = "agent", System = "system" } }
textos! {
    CreationSource {
        Web = "web", Mobile = "mobile", Mcp = "mcp", Provider = "provider", Server = "server",
    }
}
textos! {
    InputIntent {
        TurnStart = "turn_start", QueuedTurn = "queued_turn", Steer = "steer",
        PromotedQueuedToSteer = "promoted_queued_to_steer",
    }
}
textos! {
    IdleCompaction { BeforeCacheExpires = "beforeCacheExpires", OnReturn = "onReturn" }
}
textos! {
    Phase { Commentary = "commentary", PartialAnswer = "partial_answer", FinalAnswer = "final_answer" }
}
textos! { StepStatus { Pending = "pending", Running = "running", Completed = "completed" } }
textos! { FileOperation { Create = "create", Edit = "edit", Delete = "delete", Move = "move" } }
textos! {
    RequestKind {
        Command = "command", FileRead = "file-read", FileChange = "file-change",
        McpElicitation = "mcp-elicitation", Permission = "permission",
    }
}
textos! {
    Decision {
        Accept = "accept", AcceptForSession = "acceptForSession", AcceptAlways = "acceptAlways",
        Decline = "decline", Cancel = "cancel",
    }
}
textos! { FullAccessOverride { AskRule = "ask_rule", ProviderCheck = "provider_check" } }
textos! { NoticeLevel { Info = "info", Warning = "warning", Error = "error" } }
textos! {
    FailureClass {
        UsageLimit = "usage_limit", ProviderError = "provider_error",
        TransportError = "transport_error", PermissionError = "permission_error",
        ValidationError = "validation_error", Unknown = "unknown",
    }
}
textos! {
    HandoffStrategy {
        DeltaSinceTargetLastSeen = "delta_since_target_last_seen",
        ForkDeltaSummary = "fork_delta_summary", FullThreadSummary = "full_thread_summary",
        CheckpointSummary = "checkpoint_summary", ManualContext = "manual_context",
    }
}
textos! {
    SecretStatus {
        Pending = "pending", Saved = "saved", Declined = "declined", Cancelled = "cancelled",
    }
}
textos! {
    LinkStatus {
        Pending = "pending", Linked = "linked", Declined = "declined", Cancelled = "cancelled",
        Failed = "failed",
    }
}
textos! {
    Access {
        ReadOnly = "read-only", ApprovalRequired = "approval-required",
        AutoAcceptEdits = "auto-accept-edits", Auto = "auto", FullAccess = "full-access",
    }
}
textos! {
    FeedbackStatus {
        Pending = "pending", Sent = "sent", Declined = "declined", Cancelled = "cancelled",
    }
}
textos! {
    FeedbackKind {
        Bug = "bug", Confusing = "confusing", MissingCapability = "missing_capability",
        WrongDocs = "wrong_docs", Other = "other",
    }
}
textos! {
    HandoffStatus {
        Pending = "pending", Accepted = "accepted", Declined = "declined", Cancelled = "cancelled",
    }
}
textos! { SubagentOrigin { ProviderNative = "provider_native", AppOwned = "app_owned" } }

registro! {
    /// Lo que tienen todos los ítems.
    Base {
        id: &'a str,
        thread_id: &'a str,
        run_id: Option<&'a str>,
        node_id: Option<&'a str>,
        provider_thread_id: Option<&'a str>,
        parent_item_id: Option<&'a str>,
        ordinal: u64,
        status: Status,
        title: Option<&'a str>,
        started_at: Option<&'a str>,
        completed_at: Option<&'a str>,
        updated_at: &'a str,
        /// El trabajo de un turno viejo que todavía no se cargó, plegado en este ítem.
        deferred_work: Option<DeferredWork<'a>>,
        tool_source: Option<ToolSource<'a>>,
        tool_surface: Option<ToolSurface>,
    }
}
registro! { DeferredWork { cursor: &'a str, item_count: u64, last_ordinal: u64, deferred_turn: bool } }
registro! { ToolSource { key: &'a str, kind: &'a str, name: &'a str } }

registro! {
    Notification {
        summary: &'a str,
        detail: Option<&'a str>,
        detail_truncated: bool,
        outcome: Outcome,
        source: NotificationSource<'a>,
        source_run_id: Option<&'a str>,
    }
}
registro! {
    NotificationSource {
        /// `delegated_task`, `background_command`, `monitor`, `system`…; texto porque T3 suma
        /// clases seguido.
        kind: Option<&'a str>,
        child_thread_id: Option<&'a str>,
        task_ids: Lista<&'a str>,
        /// En `background_task`: `subagent` cuando el trabajo es de uno.
        work: Option<&'a str>,
        launched_thread_id: Option<&'a str>,
        pull_request: Option<PullRequest<'a>>,
        other_pull_requests: Lista<PullRequest<'a>>,
    }
}
registro! { PullRequest { host: &'a str, repository: &'a str, number: u64 } }

registro! {
    UserMessage {
        message_id: &'a str,
        text: &'a str,
        text_omitted: bool,
        attachments: Lista<Attachment<'a>>,
        created_by: CreatedBy,
        creation_source: CreationSource,
        input_intent: InputIntent,
        model_switch: Option<ModelSwitch<'a>>,
        sender_thread_id: Option<&'a str>,
        linked_sender: Option<LinkedSender<'a>>,
        scheduled_task_id: Option<&'a str>,
        fresh_context: bool,
        idle_compaction: Option<IdleCompaction>,
        workflow_script: bool,
    }
}
registro! {
    Attachment {
        /// `image`, `file` u otra que sume T3.
        r#type: &'a str,
        id: &'a str,
        name: &'a str,
        mime_type: &'a str,
        size_bytes: u64,
    }
}
registro! { ModelSwitch { from: ModelSelection<'a>, to: ModelSelection<'a> } }
registro! { ModelSelection { instance_id: Option<&'a str>, model: &'a str } }
registro! { LinkedSender { environment_id: &'a str, thread_id: &'a str, title: &'a str } }

registro! {
    AssistantMessage {
        message_id: &'a str,
        text: &'a str,
        text_omitted: bool,
        streaming: bool,
        phase: Option<Phase>,
        attachments: Lista<Attachment<'a>>,
    }
}
registro! { Reasoning { text: &'a str, text_omitted: bool, streaming: bool } }
registro! { ProposedPlan { plan_id: &'a str, markdown: &'a str, streaming: bool } }

registro! { TodoList { plan_id: &'a str, explanation: Option<&'a str>, steps: Lista<TodoStep<'a>> } }
registro! {
    TodoStep { id: &'a str, text: &'a str, status: StepStatus, duration_ms: Option<u64> }
}

registro! {
    /// Las respuestas están en [`TurnItem::answers`].
    UserInputRequest { request_id: &'a str, questions: Lista<Question<'a>> }
}
registro! {
    Question {
        id: &'a str,
        header: &'a str,
        question: &'a str,
        options: Lista<QuestionOption<'a>>,
        multi_select: bool,
        allow_custom_answer: Option<bool>,
        initial_answer: Option<&'a str>,
        min_selections: Option<u64>,
        required: Option<bool>,
    }
}
registro! {
    QuestionOption {
        label: &'a str, description: &'a str, value: Option<&'a str>, preview: Option<&'a str>,
    }
}

registro! {
    FileChange {
        file_name: &'a str,
        operation: Option<FileOperation>,
        additions: Option<u64>,
        deletions: Option<u64>,
        diff_str: Option<&'a str>,
        old_str: Option<&'a str>,
        new_str: Option<&'a str>,
        changes: Lista<PathChange<'a>>,
    }
}
registro! { PathChange { path: &'a str, old_path: Option<&'a str>, operation: &'a str } }

registro! {
    CommandExecution {
        input: &'a str,
        output: Option<&'a str>,
        /// La salida existe pero no viajó: se pide con `orchestration.getTurnItem`.
        output_omitted: bool,
        output_indicates_failure: Option<bool>,
        exit_code: Option<i64>,
        description: Option<&'a str>,
        monitor: bool,
    }
}
registro! { FileSearch { pattern: Option<&'a str>, results: Lista<FileMatch<'a>> } }
registro! {
    FileMatch {
        file_name: &'a str, line: Option<u64>, column: Option<u64>, preview: Option<&'a str>,
    }
}
registro! { WebSearch { patterns: Lista<&'a str>, results: Lista<WebResult<'a>> } }
registro! { WebResult { title: Option<&'a str>, url: Option<&'a str>, snippet: Option<&'a str> } }

registro! {
    ApprovalRequest {
        request_id: &'a str,
        request_kind: RequestKind,
        prompt: Option<&'a str>,
        reason: Option<&'a str>,
        options: Lista<ApprovalOption<'a>>,
        app_name: Option<&'a str>,
        push_hooks: Option<PushHooks<'a>>,
        full_access_override: Option<FullAccessOverride>,
    }
}
registro! {
    ApprovalOption { decision: Decision, label: &'a str, warning: Option<&'a str>, scope: Option<&'a str> }
}
registro! { PushHooks { branch: &'a str, commands: Lista<PushHook<'a>>, files: Lista<&'a str> } }
registro! { PushHook { name: &'a str, command: &'a str } }

registro! {
    Checkpoint {
        checkpoint_id: &'a str,
        scope_id: &'a str,
        files: Lista<CheckpointFile<'a>>,
        /// `files` viene recortada; los totales están en `files_total`.
        files_omitted: bool,
        files_total: Option<FilesTotal>,
    }
}
registro! {
    CheckpointFile { path: &'a str, kind: &'a str, additions: u64, deletions: u64 }
}
registro_propio! { FilesTotal { count: u64, additions: u64, deletions: u64 } }

registro! { RunInterruptRequest { message: &'a str, unresponsive_at: Option<&'a str> } }
registro! { RunInterruptResult { message: &'a str } }
registro! {
    SystemNotice {
        message: &'a str, level: Option<NoticeLevel>, mcp_sign_in: Option<McpSignIn<'a>>,
    }
}
registro! { McpSignIn { server: &'a str, requested: bool } }

registro! { RunError { failure: Failure<'a>, retry: Option<Retry> } }
registro! {
    Failure {
        class: FailureClass,
        code: Option<&'a str>,
        message: &'a str,
        retryable: Option<bool>,
        reset_at: Option<&'a str>,
        verification_url: Option<&'a str>,
    }
}
registro_propio! {
    Retry { attempt: u64, max_attempts: Option<u64>, retry_delay_ms: Option<u64> }
}

registro! {
    Compaction {
        driver: Option<&'a str>,
        summary: Option<&'a str>,
        before_token_count: Option<u64>,
        after_token_count: Option<u64>,
    }
}
registro! {
    Handoff {
        context_handoff_id: &'a str,
        strategy: HandoffStrategy,
        from_provider_instance_ids: Lista<&'a str>,
        from_model_selections: Lista<ModelSelection<'a>>,
        to_provider_instance_id: &'a str,
        to_provider_thread_id: &'a str,
        to_model: Option<&'a str>,
        summary: Option<&'a str>,
    }
}
registro! { Fork { source: ForkSource<'a>, target_thread_id: &'a str } }
registro! {
    ForkSource {
        /// `run`, `node` o `provider_thread`.
        r#type: &'a str,
        thread_id: Option<&'a str>,
        run_id: Option<&'a str>,
        node_id: Option<&'a str>,
        provider_thread_id: Option<&'a str>,
    }
}
registro! {
    ThreadCreated {
        target_thread_id: &'a str,
        target_run_id: Option<&'a str>,
        target_model: &'a str,
        target_provider_instance_id: &'a str,
    }
}

registro! {
    SecretRequest {
        label: &'a str,
        reason: &'a str,
        secret_status: SecretStatus,
        fields: Lista<SecretField<'a>>,
        placeholder: Option<&'a str>,
        delivery: Option<&'a str>,
        url: Option<&'a str>,
    }
}
registro! {
    SecretField {
        name: &'a str, label: &'a str, placeholder: Option<&'a str>, optional: bool, secret: Option<bool>,
    }
}
registro! {
    LinkRequest {
        reason: &'a str,
        link_status: LinkStatus,
        requested_access: Option<Access>,
        linked_access: Option<Access>,
        label: Option<&'a str>,
        linked_label: Option<&'a str>,
        hint: Option<&'a str>,
        url: Option<&'a str>,
        failure: Option<&'a str>,
        environment_id: Option<&'a str>,
        linked_environment_id: Option<&'a str>,
    }
}
registro! {
    FeedbackRequest {
        feedback_status: FeedbackStatus,
        preview: FeedbackPreview<'a>,
        conversation_trace: Option<ConversationTrace>,
    }
}
registro! {
    FeedbackPreview {
        kind: FeedbackKind,
        subject: &'a str,
        expected: &'a str,
        actual: &'a str,
        workaround: &'a str,
        trace: Option<ConversationTrace>,
    }
}
registro_propio! { ConversationTrace { turns: u64, text_turns: u64, truncated: bool } }
registro! {
    HandoffRequest {
        handoff_status: HandoffStatus,
        label: Option<&'a str>,
        accepted_label: Option<&'a str>,
        continuation_prompt: Option<&'a str>,
        project_id: Option<&'a str>,
        failure: Option<&'a str>,
        environment_id: Option<&'a str>,
        accepted_environment_id: Option<&'a str>,
        accepted_handoff_id: Option<&'a str>,
    }
}

registro! {
    Subagent {
        subagent_id: &'a str,
        origin: SubagentOrigin,
        driver: &'a str,
        provider_instance_id: &'a str,
        child_thread_id: Option<&'a str>,
        prompt: &'a str,
        prompt_omitted: bool,
        progress: Option<&'a str>,
        result: Option<&'a str>,
        result_omitted: bool,
        remote_child: Option<RemoteChild<'a>>,
    }
}
registro! {
    RemoteChild { environment_id: &'a str, label: &'a str, thread_id: &'a str, title: Option<&'a str> }
}
registro! {
    /// La entrada y la salida son libres: [`TurnItem::input`] y [`TurnItem::output`].
    DynamicTool { tool_name: Option<&'a str>, output_omitted: bool, viewed_image_path: Option<&'a str> }
}

macro_rules! tipos {
    ($($var:ident($ty:ident) = $txt:literal),+ $(,)?) => {
        /// Lo propio de cada tipo de ítem.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Kind<'a> {
            $($var($ty<'a>),)+
            /// Un tipo que T3 agregó después de esta versión.
            Desconocido { tipo: &'a str },
        }

        /// Los tipos que se conocen, con el nombre del protocolo.
        pub const TIPOS: &[&str] = &[$($txt),+];

        impl<'a> Kind<'a> {
            /// Lee lo propio del tipo `tipo`.
            #[doc(hidden)]
            pub fn leer<D: Deserializer<'a>>(tipo: &'a str, d: D) -> Result<Self, D::Error> {
                Ok(match tipo {
                    $($txt => Self::$var($ty::deserialize(d)?),)+
                    tipo => Self::Desconocido { tipo },
                })
            }

            /// El nombre del tipo en el protocolo.
            pub fn tipo(&self) -> &'a str {
                match self { $(Self::$var(_) => $txt,)+ Self::Desconocido { tipo } => tipo }
            }
        }
    };
}

tipos! {
    Notification(Notification) = "notification",
    UserMessage(UserMessage) = "user_message",
    AssistantMessage(AssistantMessage) = "assistant_message",
    Reasoning(Reasoning) = "reasoning",
    ProposedPlan(ProposedPlan) = "proposed_plan",
    TodoList(TodoList) = "todo_list",
    UserInputRequest(UserInputRequest) = "user_input_request",
    FileChange(FileChange) = "file_change",
    CommandExecution(CommandExecution) = "command_execution",
    FileSearch(FileSearch) = "file_search",
    WebSearch(WebSearch) = "web_search",
    ApprovalRequest(ApprovalRequest) = "approval_request",
    Checkpoint(Checkpoint) = "checkpoint",
    RunInterruptRequest(RunInterruptRequest) = "run_interrupt_request",
    RunInterruptResult(RunInterruptResult) = "run_interrupt_result",
    SystemNotice(SystemNotice) = "system_notice",
    Error(RunError) = "error",
    Compaction(Compaction) = "compaction",
    Handoff(Handoff) = "handoff",
    Fork(Fork) = "fork",
    ThreadCreated(ThreadCreated) = "thread_created",
    SecretRequest(SecretRequest) = "secret_request",
    LinkRequest(LinkRequest) = "link_request",
    FeedbackRequest(FeedbackRequest) = "feedback_request",
    HandoffRequest(HandoffRequest) = "handoff_request",
    Subagent(Subagent) = "subagent",
    DynamicTool(DynamicTool) = "dynamic_tool",
}

/// Un ítem de un hilo, prestado del `Value` que lo guarda.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnItem<'a> {
    pub base: Base<'a>,
    pub kind: Kind<'a>,
    /// El ítem como vino, para lo que no tiene tipo.
    pub raw: &'a Value,
}

impl<'a> TurnItem<'a> {
    /// Interpreta `raw`. Nunca falla: algo que ni siquiera es un objeto sale `Desconocido`.
    pub fn parse(raw: &'a Value) -> Self {
        let tipo = raw.get("type").and_then(Value::as_str).unwrap_or_default();
        Self {
            base: Base::deserialize(raw).unwrap_or_default(),
            kind: Kind::leer(tipo, raw).unwrap_or(Kind::Desconocido { tipo }),
            raw,
        }
    }

    /// Un campo tal cual vino; `None` si falta o es `null`.
    pub fn campo(&self, name: &str) -> Option<&'a Value> {
        self.raw.get(name).filter(|v| !v.is_null())
    }

    /// La entrada libre de una herramienta.
    pub fn input(&self) -> Option<&'a Value> {
        self.campo("input")
    }

    /// La salida libre de una herramienta.
    pub fn output(&self) -> Option<&'a Value> {
        self.campo("output")
    }

    /// Las respuestas a una pregunta, por id de pregunta: texto, lista de textos o lo que venga.
    pub fn answers(&self) -> Option<&'a serde_json::Map<String, Value>> {
        self.campo("questionAnswer")?.get("answers")?.as_object()
    }
}
