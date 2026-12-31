package t3

// ConnectionState reflects the lifecycle of a T3 server WebSocket connection.
type ConnectionState string

const (
	ConnOffline      ConnectionState = "offline"
	ConnConnecting   ConnectionState = "connecting"
	ConnOnline       ConnectionState = "online"
	ConnDisconnected ConnectionState = "disconnected"
	ConnUnauthorized ConnectionState = "unauthorized"
)

// ThreadStatus matches T3 orchestration v2 thread statuses.
type ThreadStatus string

const (
	StatusIdle       ThreadStatus = "idle"
	StatusWorking    ThreadStatus = "working"
	StatusWaiting    ThreadStatus = "waiting"
	StatusPermission ThreadStatus = "permission"
	StatusQuestion   ThreadStatus = "question"
	StatusFailed     ThreadStatus = "failed"
)

// SyncCursor represents (afterSequence, eventLogId) for resumable T3 streams.
type SyncCursor struct {
	Sequence   uint64 `json:"sequence"`
	EventLogID string `json:"eventLogId,omitempty"`
}

// ServerInfo is the frontend-safe summary of a paired T3 server.
type ServerInfo struct {
	ID            string          `json:"id"`
	Label         string          `json:"label"`
	BaseURL       string          `json:"baseUrl"`
	State         ConnectionState `json:"state"`
	LastError     string          `json:"lastError,omitempty"`
	IsLocal       bool            `json:"isLocal"`
	ServerVersion string          `json:"serverVersion,omitempty"`
	CPUCount      int             `json:"cpuCount,omitempty"`
	TotalMemBytes uint64          `json:"totalMemBytes,omitempty"`
}

// DiscoveredServer describes an unpaired T3 instance found locally, in saved-environments, or on Tailscale.
type DiscoveredServer struct {
	ID          string `json:"id"`
	Label       string `json:"label"`
	BaseURL     string `json:"baseUrl"`
	Source      string `json:"source"` // local | saved | tailscale | peer
	CanAutoPair bool   `json:"canAutoPair"`
	Note        string `json:"note,omitempty"`
}

type ProjectIcon struct {
	Text  string `json:"text,omitempty"`
	Color string `json:"color,omitempty"`
}

type ProjectScript struct {
	ID           string `json:"id"`
	Name         string `json:"name"`
	Command      string `json:"command"`
	StopOnSettle bool   `json:"stopOnSettle,omitempty"`
}

type Project struct {
	ID            string          `json:"id"`
	ServerID      string          `json:"serverId"`
	Title         string          `json:"title"`
	WorkspaceRoot string          `json:"workspaceRoot"`
	FaviconPath   string          `json:"faviconPath,omitempty"`
	Icon          ProjectIcon     `json:"icon,omitempty"`
	Scripts       []ProjectScript `json:"scripts,omitempty"`
	RepoRoot      string          `json:"repoRoot,omitempty"`
	RepoKey       string          `json:"repoKey,omitempty"`
}

type ModelOptionValue struct {
	ID    string `json:"id"`
	Value any    `json:"value"` // string or bool
}

type ModelSelection struct {
	InstanceID string             `json:"instanceId"`
	Model      string             `json:"model"`
	Options    []ModelOptionValue `json:"options,omitempty"`
}

type BackgroundTask struct {
	TaskID          string `json:"taskId"`
	Kind            string `json:"kind"` // subagent | command | monitor | other
	Description     string `json:"description"`
	ChildThreadID   string `json:"childThreadId,omitempty"`
	ChildServerID   string `json:"childServerId,omitempty"`
	Awaited         bool   `json:"awaited"`
	NeedsUserAction bool   `json:"needsUserAction"`
}

type Thread struct {
	ID                     string           `json:"id"`
	ServerID               string           `json:"serverId"`
	ProjectID              string           `json:"projectId"`
	Title                  string           `json:"title"`
	Status                 ThreadStatus     `json:"status"`
	ActiveRunID            string           `json:"activeRunId,omitempty"`
	LatestRunID            string           `json:"latestRunId,omitempty"`
	LatestRunStatus        string           `json:"latestRunStatus,omitempty"`
	RunningSubagentCount   int              `json:"runningSubagentCount"`
	UpdatedAt              string           `json:"updatedAt,omitempty"`
	CreatedAt              string           `json:"createdAt,omitempty"`
	LatestRunCompletedAt   string           `json:"latestRunCompletedAt,omitempty"`
	LastVisitedAt          string           `json:"lastVisitedAt,omitempty"`
	Hidden                 bool             `json:"hidden"`
	Archived               bool             `json:"archived"`
	Settled                bool             `json:"settled"`
	PinnedAt               string           `json:"pinnedAt,omitempty"`
	PinOrderKey            string           `json:"pinOrderKey,omitempty"`
	SnoozedUntil           string           `json:"snoozedUntil,omitempty"`
	SnoozedAt              string           `json:"snoozedAt,omitempty"`
	ParentThreadID         string           `json:"parentThreadId,omitempty"`
	ParentServerID         string           `json:"parentServerId,omitempty"`
	IsSubagent             bool             `json:"isSubagent"`
	IsSideChat             bool             `json:"isSideChat"`
	RuntimeMode            string           `json:"runtimeMode,omitempty"`
	WorktreePath           string           `json:"worktreePath,omitempty"`
	Branch                 string           `json:"branch,omitempty"`
	ModelSelection         *ModelSelection  `json:"modelSelection,omitempty"`
	PendingRequestID       string           `json:"pendingRequestId,omitempty"`
	PendingBackgroundTasks []BackgroundTask `json:"pendingBackgroundTasks,omitempty"`
}

type Subagent struct {
	ID               string `json:"id"`
	ChildThreadID    string `json:"childThreadId,omitempty"`
	ChildServerID    string `json:"childServerId,omitempty"`
	ChildServerLabel string `json:"childServerLabel,omitempty"`
	Title            string `json:"title"`
	Provider         string `json:"provider"`
	Status           string `json:"status"` // pending | running | waiting | completed | failed | cancelled
	Progress         string `json:"progress,omitempty"`
	Result           string `json:"result,omitempty"`
	StartedAt        string `json:"startedAt,omitempty"`
	CompletedAt      string `json:"completedAt,omitempty"`
	RunID            string `json:"runId,omitempty"`
	AppOwned         bool   `json:"appOwned"`
}

type Attachment struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	MimeType  string `json:"mimeType"`
	SizeBytes uint64 `json:"sizeBytes"`
	IsImage   bool   `json:"isImage"`
}

type HtmlHeight struct {
	Width  int `json:"width"`
	Height int `json:"height"`
}

type HtmlRender struct {
	AttachmentID string       `json:"attachmentId"`
	Title        string       `json:"title"`
	Height       int          `json:"height"`
	Heights      []HtmlHeight `json:"heights,omitempty"`
}

type RuntimeOption struct {
	Value       string `json:"value"`
	Label       string `json:"label"`
	Description string `json:"description,omitempty"`
}

type RuntimeQuestion struct {
	ID          string          `json:"id"`
	Header      string          `json:"header,omitempty"`
	Question    string          `json:"question"`
	Options     []RuntimeOption `json:"options,omitempty"`
	MultiSelect bool            `json:"multiSelect"`
	AllowCustom bool            `json:"allowCustom"`
	Answer      string          `json:"answer,omitempty"`
}

// TurnItemKind normalizes T3 turn item types for UI rendering.
type TurnItemKind string

const (
	ItemUser           TurnItemKind = "user"
	ItemAssistant      TurnItemKind = "assistant"
	ItemReasoning      TurnItemKind = "reasoning"
	ItemTool           TurnItemKind = "tool"
	ItemCommand        TurnItemKind = "command"
	ItemFileChange     TurnItemKind = "file_change"
	ItemSubagent       TurnItemKind = "subagent"
	ItemSubagentNotice TurnItemKind = "subagent_notice"
	ItemNotice         TurnItemKind = "notice"
	ItemHtml           TurnItemKind = "html"
	ItemPlan           TurnItemKind = "plan"
	ItemApproval       TurnItemKind = "approval"
	ItemQuestion       TurnItemKind = "question"
	ItemError          TurnItemKind = "error"
)

type TurnItem struct {
	ID               string            `json:"id"`
	Ordinal          uint64            `json:"ordinal"`
	Kind             TurnItemKind      `json:"kind"`
	RunID            string            `json:"runId,omitempty"`
	MessageID        string            `json:"messageId,omitempty"`
	Text             string            `json:"text,omitempty"`
	Detail           string            `json:"detail,omitempty"`
	Output           string            `json:"output,omitempty"`
	OutputState      string            `json:"outputState,omitempty"` // none | full | omitted | expired
	ToolName         string            `json:"toolName,omitempty"`
	Provider         string            `json:"provider,omitempty"`
	ChildThreadID    string            `json:"childThreadId,omitempty"`
	ChildServerID    string            `json:"childServerId,omitempty"`
	ChildServerLabel string            `json:"childServerLabel,omitempty"`
	Active           bool              `json:"active"`
	Failed           bool              `json:"failed"`
	IsSteer          bool              `json:"isSteer,omitempty"`
	PendingSteer     bool              `json:"pendingSteer,omitempty"`
	StartedAt        string            `json:"startedAt,omitempty"`
	CompletedAt      string            `json:"completedAt,omitempty"`
	FilePaths        []string          `json:"filePaths,omitempty"`
	Attachments      []Attachment      `json:"attachments,omitempty"`
	Html             *HtmlRender       `json:"html,omitempty"`
	RequestID        string            `json:"requestId,omitempty"`
	Options          []RuntimeOption   `json:"options,omitempty"`
	Questions        []RuntimeQuestion `json:"questions,omitempty"`
	Answered         bool              `json:"answered,omitempty"`
}

type QueuedRun struct {
	RunID       string       `json:"runId"`
	MessageID   string       `json:"messageId"`
	Position    uint64       `json:"position"`
	Text        string       `json:"text"`
	Attachments []Attachment `json:"attachments,omitempty"`
	Held        bool         `json:"held"`
	Automatic   bool         `json:"automatic"`
}

type ContextUsage struct {
	UsedTokens uint64 `json:"usedTokens"`
	MaxTokens  uint64 `json:"maxTokens"`
}

type ThreadView struct {
	ServerID       string       `json:"serverId"`
	ThreadID       string       `json:"threadId"`
	Items          []TurnItem   `json:"items"`
	Subagents      []Subagent   `json:"subagents"`
	Queued         []QueuedRun  `json:"queued"`
	HasMoreHistory bool         `json:"hasMoreHistory"`
	HistoryCursor  string       `json:"historyCursor,omitempty"`
	Context        ContextUsage `json:"context"`
	CanSteer       bool         `json:"canSteer"`
}

type ModelOptionDescriptor struct {
	ID         string   `json:"id"`
	Label      string   `json:"label"`
	Role       string   `json:"role,omitempty"`
	IsBoolean  bool     `json:"isBoolean"`
	Values     []string `json:"values,omitempty"`
	Labels     []string `json:"labels,omitempty"`
	DefaultVal any      `json:"defaultVal,omitempty"`
}

type ProviderModel struct {
	Slug      string                  `json:"slug"`
	Name      string                  `json:"name"`
	ShortName string                  `json:"shortName,omitempty"`
	SubGroup  string                  `json:"subGroup,omitempty"`
	IsDefault bool                    `json:"isDefault"`
	IsLegacy  bool                    `json:"isLegacy"`
	Options   []ModelOptionDescriptor `json:"options,omitempty"`
}

type Provider struct {
	Config                map[string]any   `json:"config,omitempty"`
	Environment           []map[string]any `json:"environment,omitempty"`
	Installed             bool             `json:"installed"`
	InstanceID            string           `json:"instanceId"`
	Driver                string           `json:"driver"`
	DisplayName           string           `json:"displayName"`
	Enabled               bool             `json:"enabled"`
	Available             bool             `json:"available"`
	Status                string           `json:"status"`
	AuthStatus            string           `json:"authStatus,omitempty"`
	Email                 string           `json:"email,omitempty"`
	SupportedRuntimeModes []string         `json:"supportedRuntimeModes,omitempty"`
	Models                []ProviderModel  `json:"models"`
}

type ServerConfig struct {
	ServerID       string          `json:"serverId"`
	Label          string          `json:"label"`
	Version        string          `json:"version,omitempty"`
	DefaultModel   *ModelSelection `json:"defaultModel,omitempty"`
	DefaultMode    string          `json:"defaultMode,omitempty"`
	Providers      []Provider      `json:"providers"`
	ScratchRoot    string          `json:"scratchRoot,omitempty"`
	SupportsUpload bool            `json:"supportsUpload"`
	MaxUploadBytes uint64          `json:"maxUploadBytes"`
}

// AppSnapshot is pushed to the frontend whenever global multi-server state updates.
type AppSnapshot struct {
	Servers    []ServerInfo            `json:"servers"`
	Projects   []Project               `json:"projects"`
	Threads    []Thread                `json:"threads"`
	Configs    map[string]ServerConfig `json:"configs"`
	Discovered []DiscoveredServer      `json:"discovered"`
}

// TextDeltaEvent streams token-by-token assistant/reasoning chunks to the UI.
type TextDeltaEvent struct {
	ServerID    string `json:"serverId"`
	ThreadID    string `json:"threadId"`
	ItemID      string `json:"itemId"`
	UTF16Offset int    `json:"utf16Offset"`
	Chunk       string `json:"chunk"`
	FullText    string `json:"fullText"`
}
