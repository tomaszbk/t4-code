package main

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/tzbk/t4-go/internal/media"
	"github.com/tzbk/t4-go/internal/overlay"
	"github.com/tzbk/t4-go/internal/platform"
	"github.com/tzbk/t4-go/internal/ssh"
	"github.com/tzbk/t4-go/internal/store"
	"github.com/tzbk/t4-go/internal/t3"
	"github.com/wailsapp/wails/v3/pkg/application"
)

// BootstrapPayload gives the frontend everything it needs on mount in one IPC round-trip.
type BootstrapPayload struct {
	Runtime     platform.Info        `json:"runtime"`
	Snapshot    t3.AppSnapshot       `json:"snapshot"`
	Preferences map[string]string    `json:"preferences"`
	SSHHosts    []ssh.HostEntry      `json:"sshHosts"`
	OverlayCaps overlay.Capabilities `json:"overlayCaps"`
	MediaCaps   media.Capabilities   `json:"mediaCaps"`
}

type SendMessageRequest struct {
	ServerID    string             `json:"serverId"`
	ThreadID    string             `json:"threadId"`
	Text        string             `json:"text"`
	Attachments []t3.Attachment    `json:"attachments,omitempty"`
	Model       *t3.ModelSelection `json:"model,omitempty"`
	Delivery    string             `json:"delivery,omitempty"` // auto | steer | queue
}

type LaunchThreadRequest struct {
	ServerID    string            `json:"serverId"`
	ProjectID   string            `json:"projectId"`
	Text        string            `json:"text"`
	Attachments []t3.Attachment   `json:"attachments,omitempty"`
	Model       t3.ModelSelection `json:"model"`
	RuntimeMode string            `json:"runtimeMode,omitempty"`
}

// T4Service is bound to the Wails v3 frontend.
type T4Service struct {
	app     *application.App
	st      *store.Store
	mgr     *t3.Manager
	overlay *overlay.Manager
	voice   *voiceService
	updater *t4Updater
	window  *application.WebviewWindow
	// Closed once the local T3 Server answers or T4 gave up starting it.
	localServer chan struct{}
}

func NewT4Service(st *store.Store, t3Home string) *T4Service {
	svc := &T4Service{
		st:      st,
		overlay: overlay.NewManager(),
	}
	svc.mgr = t3.NewManager(st, t3Home, svc)
	svc.voice = newVoiceService(svc.mgr, svc.emit)
	svc.updater = newT4Updater(svc.emit, func() {
		if svc.app != nil {
			svc.app.Quit()
		}
	})
	return svc
}

func (s *T4Service) AttachApp(app *application.App) {
	s.app = app
}

func (s *T4Service) Start() error {
	go s.voice.annotator.Purge()
	ready := make(chan struct{})
	s.localServer = ready
	go func() {
		defer close(ready)
		if err := s.mgr.EnsureLocalServer(); err != nil {
			log.Printf("local T3 Server: %v", err)
		}
	}()
	// T3's web client in the window connects to the servers itself.
	return s.mgr.StartPassive()
}

func (s *T4Service) Shutdown() {
	s.voice.annotator.Shutdown()
	s.mgr.Stop()
}

func (s *T4Service) emit(name string, data any) {
	if s.app != nil {
		s.app.Event.Emit(name, data)
	}
}

// --- t3.EventSink implementation ---

func (s *T4Service) EmitState(snap t3.AppSnapshot) {
	if s.app != nil {
		s.app.Event.Emit("t4:state", snap)
	}
}

func (s *T4Service) EmitThreadView(view t3.ThreadView) {
	if s.app != nil {
		s.app.Event.Emit("t4:thread-view", view)
	}
}

func (s *T4Service) EmitTextDelta(ev t3.TextDeltaEvent) {
	if s.app != nil {
		s.app.Event.Emit("t4:text-delta", ev)
	}
}

// --- Bound frontend methods ---

func (s *T4Service) GetBootstrap() (BootstrapPayload, error) {
	prefs, err := s.st.AllPrefs()
	if err != nil {
		prefs = map[string]string{}
	}
	hosts, _ := ssh.LoadDefaultConfig()
	return BootstrapPayload{
		Runtime:     platform.RuntimeInfo(),
		Snapshot:    s.mgr.Snapshot(),
		Preferences: prefs,
		SSHHosts:    hosts,
		OverlayCaps: s.overlay.Capabilities(),
		MediaCaps:   media.HostCapabilities(),
	}, nil
}

func (s *T4Service) GetSnapshot() t3.AppSnapshot {
	return s.mgr.Snapshot()
}

func (s *T4Service) RefreshDiscovery(includeTailscale bool) []t3.DiscoveredServer {
	return s.mgr.RefreshDiscovery(includeTailscale)
}

func (s *T4Service) AutoPairLocal() (*t3.ServerInfo, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.AutoPairLocal(ctx)
}

func (s *T4Service) PairWithLink(rawLink string) (*t3.ServerInfo, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	return s.mgr.PairWithLink(ctx, rawLink)
}

func (s *T4Service) RenameServer(serverID, label string) error {
	return s.mgr.RenameServer(serverID, label)
}

func (s *T4Service) ReconnectServer(serverID string) error {
	return s.mgr.ReconnectServer(serverID)
}

func (s *T4Service) ForgetServer(serverID string) error {
	return s.mgr.ForgetServer(serverID)
}

func (s *T4Service) WatchThread(serverID, threadID string) (*t3.ThreadView, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.mgr.WatchThread(ctx, serverID, threadID)
}

func (s *T4Service) LoadMoreHistory(serverID, threadID, cursor string) (*t3.ThreadView, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	return s.mgr.FetchMoreHistory(ctx, serverID, threadID, cursor)
}

func (s *T4Service) SendMessage(req SendMessageRequest) error {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	return s.mgr.SendMessage(ctx, req.ServerID, req.ThreadID, req.Text, req.Attachments, req.Model, req.Delivery)
}

func (s *T4Service) LaunchThread(req LaunchThreadRequest) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	return s.mgr.LaunchThread(ctx, req.ServerID, req.ProjectID, req.Text, req.Attachments, req.Model, req.RuntimeMode)
}

func (s *T4Service) InterruptRun(serverID, threadID, runID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.mgr.InterruptRun(ctx, serverID, threadID, runID)
}

func (s *T4Service) SetThreadModel(serverID, threadID string, sel t3.ModelSelection) error {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.mgr.SetThreadModel(ctx, serverID, threadID, sel)
}

func (s *T4Service) SetThreadRuntimeMode(serverID, threadID, mode string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.mgr.SetThreadRuntimeMode(ctx, serverID, threadID, mode)
}

func (s *T4Service) RespondApproval(serverID, threadID, requestID, decision string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.mgr.RespondApproval(ctx, serverID, threadID, requestID, decision)
}

func (s *T4Service) RespondQuestions(serverID, threadID, requestID string, answers map[string]any) error {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return s.mgr.RespondQuestions(ctx, serverID, threadID, requestID, answers)
}

func (s *T4Service) FetchHTMLPreview(serverID, attachmentID string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	data, _, err := s.mgr.FetchAsset(ctx, serverID, attachmentID)
	if err != nil {
		return "", err
	}
	return string(data), nil
}

func (s *T4Service) UploadAttachmentBase64(serverID, name, mimeType, base64Data string, isImage bool) (*t3.Attachment, error) {
	cleaned := base64Data
	if idx := strings.Index(cleaned, ","); idx != -1 && strings.HasPrefix(cleaned, "data:") {
		cleaned = cleaned[idx+1:]
	}
	raw, err := base64.StdEncoding.DecodeString(cleaned)
	if err != nil {
		return nil, fmt.Errorf("decode attachment: %w", err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()
	return s.mgr.UploadAttachment(ctx, serverID, name, mimeType, raw, isImage)
}

func (s *T4Service) SetPreference(key, value string) error {
	return s.st.SetPref(key, value)
}

func (s *T4Service) RevealInFileManager(path string) error {
	return platform.RevealInFileManager(path)
}

func (s *T4Service) GetOverlayCapabilities() overlay.Capabilities {
	return s.overlay.Capabilities()
}

func (s *T4Service) StartNativeAnnotate() (overlay.SessionState, error) {
	dir, err := platform.DataDir()
	if err != nil {
		return overlay.SessionState{}, err
	}
	id := uuid.NewString()
	outDir := filepath.Join(dir, "annotate", id)
	return s.overlay.StartNativeAnnotate(id, outDir), nil
}

func (s *T4Service) StopOverlaySession() overlay.SessionState {
	return s.overlay.StopSession()
}

func (s *T4Service) PlatformOverlayInfo() overlay.Capabilities {
	return s.overlay.Capabilities()
}

func (s *T4Service) SaveAnnotatedPNG(sessionID, base64PNG string) (string, error) {
	return overlay.SaveAnnotatedPNG(sessionID, base64PNG)
}

func (s *T4Service) CaptureScreenPNG() (string, error) {
	data, err := overlay.CaptureScreenPNG()
	if err != nil {
		return "", err
	}
	return base64.StdEncoding.EncodeToString(data), nil
}

func (s *T4Service) AppendStroke(stroke overlay.StrokeEvent) error {
	return s.overlay.AppendStroke(stroke)
}

func (s *T4Service) ListSSHHosts() ([]ssh.HostEntry, error) {
	return ssh.LoadDefaultConfig()
}

func (s *T4Service) EmitCodeExec(ev t3.CodeExecEvent) {
	if s.app != nil {
		s.app.Event.Emit("t4:code-exec", ev)
	}
}

func (s *T4Service) EmitTerminalEvent(ev t3.TerminalEvent) {
	if s.app != nil {
		s.app.Event.Emit("t4:terminal-event", ev)
	}
}

func (s *T4Service) StartCodeExec(req t3.CodeExecRequest) error {
	return s.mgr.StartCodeExec(req)
}

func (s *T4Service) StopCodeExec(execID string) error {
	return s.mgr.StopCodeExec(execID)
}

func (s *T4Service) GetVCSState(serverID, cwd string, limit, offset int) (t3.CommitGraphPage, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	page, err := s.mgr.GetVCSState(ctx, serverID, cwd, limit, offset)
	if err != nil && page.VCSKind == "kai" {
		// The page must still learn that this is not a folder waiting for git init.
		log.Printf("kai history of %s: %v", cwd, err)
		return page, nil
	}
	return page, err
}

func (s *T4Service) GetCommitGraph(repoPath string, limit, offset int) (t3.CommitGraphPage, error) {
	return t3.GetCommitGraph(repoPath, limit, offset)
}

func (s *T4Service) ConnectSSHTunnel(host string, remotePort int) (*ssh.Tunnel, error) {
	return s.mgr.ConnectSSHTunnel(host, remotePort)
}

func (s *T4Service) VCSRevertFiles(serverID, cwd string, paths []string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	return s.mgr.VCSRevertFiles(ctx, serverID, cwd, paths)
}

func (s *T4Service) VCSRefreshStatus(serverID, cwd string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.VCSRefreshStatus(ctx, serverID, cwd)
}

func (s *T4Service) VCSListRefs(serverID, cwd string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.VCSListRefs(ctx, serverID, cwd)
}

func (s *T4Service) VCSCreateRef(serverID, cwd, refName string, switchRef bool) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.VCSCreateRef(ctx, serverID, cwd, refName, switchRef)
}

func (s *T4Service) VCSSwitchRef(serverID, cwd, refName string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.VCSSwitchRef(ctx, serverID, cwd, refName)
}

func (s *T4Service) VCSPull(serverID, cwd string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	return s.mgr.VCSPull(ctx, serverID, cwd)
}

func (s *T4Service) GitRunStackedAction(serverID, cwd, action, commitMessage string, filePaths []string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	return s.mgr.GitRunStackedAction(ctx, serverID, cwd, action, commitMessage, filePaths)
}

func (s *T4Service) ListDirectory(serverID, path string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ListDirectory(ctx, serverID, path)
}

func (s *T4Service) CreateProject(serverID, title, workspaceRoot string, createWorkspaceRootIfMissing bool) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.CreateProject(ctx, serverID, title, workspaceRoot, createWorkspaceRootIfMissing)
}

func (s *T4Service) TerminalOpen(serverID, threadID, terminalID, cwd string, cols, rows int) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.TerminalOpen(ctx, serverID, threadID, terminalID, cwd, cols, rows)
}

func (s *T4Service) TerminalWrite(serverID, threadID, terminalID, data string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.TerminalWrite(ctx, serverID, threadID, terminalID, data)
}

func (s *T4Service) TerminalResize(serverID, threadID, terminalID string, cols, rows int) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.TerminalResize(ctx, serverID, threadID, terminalID, cols, rows)
}

func (s *T4Service) TerminalClose(serverID, threadID, terminalID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.TerminalClose(ctx, serverID, threadID, terminalID)
}

func (s *T4Service) TerminalAttach(serverID, threadID, terminalID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.TerminalAttach(ctx, serverID, threadID, terminalID)
}

func (s *T4Service) SettleThread(serverID, threadID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.SettleThread(ctx, serverID, threadID)
}

func (s *T4Service) UnsettleThread(serverID, threadID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.UnsettleThread(ctx, serverID, threadID)
}

func (s *T4Service) SnoozeThread(serverID, threadID, untilISO string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.SnoozeThread(ctx, serverID, threadID, untilISO)
}

func (s *T4Service) UnsnoozeThread(serverID, threadID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.UnsnoozeThread(ctx, serverID, threadID)
}

func (s *T4Service) ArchiveThread(serverID, threadID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ArchiveThread(ctx, serverID, threadID)
}

func (s *T4Service) UnarchiveThread(serverID, threadID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.UnarchiveThread(ctx, serverID, threadID)
}

func (s *T4Service) DeleteThread(serverID, threadID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.DeleteThread(ctx, serverID, threadID)
}

func (s *T4Service) RenameThread(serverID, threadID, title string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.RenameThread(ctx, serverID, threadID, title)
}

func (s *T4Service) CancelBackgroundTask(serverID, threadID, taskID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.CancelBackgroundTask(ctx, serverID, threadID, taskID)
}

func (s *T4Service) CancelQueuedRun(serverID, threadID, runID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.CancelQueuedRun(ctx, serverID, threadID, runID)
}

func (s *T4Service) StartQueuedRun(serverID, threadID, runID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.StartQueuedRun(ctx, serverID, threadID, runID)
}

func (s *T4Service) PromoteQueuedToSteer(serverID, threadID, queuedRunID, targetRunID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.PromoteQueuedToSteer(ctx, serverID, threadID, queuedRunID, targetRunID)
}

func (s *T4Service) PinThread(serverID, threadID string, pinned bool) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.PinThread(ctx, serverID, threadID, pinned)
}

func (s *T4Service) ForkThread(serverID, threadID, runID, title string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ForkThread(ctx, serverID, threadID, runID, title)
}

func (s *T4Service) EditUserMessage(serverID, threadID, runID, text string, attachments []t3.Attachment) error {
	ctx, cancel := context.WithTimeout(context.Background(), 130*time.Second)
	defer cancel()
	return s.mgr.EditUserMessage(ctx, serverID, threadID, runID, text, attachments)
}

func (s *T4Service) EditQueuedRun(serverID, threadID, runID, text string, attachments []t3.Attachment) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.EditQueuedRun(ctx, serverID, threadID, runID, text, attachments)
}

func (s *T4Service) GetTurnItemOutput(serverID, threadID, itemID string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.GetTurnItemOutput(ctx, serverID, threadID, itemID)
}

func (s *T4Service) ListArchivedThreads(serverID string) ([]t3.Thread, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ListArchivedThreads(ctx, serverID)
}

func (s *T4Service) RefreshProviders(serverID string) ([]t3.Provider, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	return s.mgr.RefreshProviders(ctx, serverID)
}

func (s *T4Service) StartProviderInstall(serverID, instanceID, driver string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	return s.mgr.StartProviderInstall(ctx, serverID, instanceID, driver)
}

func (s *T4Service) StartProviderAuth(serverID, instanceID, driver, method string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	return s.mgr.StartProviderAuth(ctx, serverID, instanceID, driver, method)
}

func (s *T4Service) RespondProviderAuth(serverID, sessionID, value string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	return s.mgr.RespondProviderAuth(ctx, serverID, sessionID, value)
}

func (s *T4Service) UpdateProvider(serverID, instanceID string, patch map[string]any) ([]t3.Provider, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	return s.mgr.UpdateProvider(ctx, serverID, instanceID, patch)
}

func (s *T4Service) ListMCPServers(serverID, projectID string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ListMCPServers(ctx, serverID, projectID)
}

func (s *T4Service) UpsertMCPServer(serverID, projectID, name string, server map[string]any) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.UpsertMCPServer(ctx, serverID, projectID, name, server)
}

func (s *T4Service) DeleteMCPServer(serverID, projectID, name string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.DeleteMCPServer(ctx, serverID, projectID, name)
}

func (s *T4Service) StartMCPOAuth(serverID, projectID, name string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.StartMCPOAuth(ctx, serverID, projectID, name)
}

func (s *T4Service) GetUsageSummary(serverID, sinceDay, untilDay, timeZone string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	return s.mgr.GetUsageSummary(ctx, serverID, sinceDay, untilDay, timeZone)
}

func (s *T4Service) ListScheduledTasks(serverID string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ListScheduledTasks(ctx, serverID)
}

func (s *T4Service) UpsertScheduledTask(serverID string, task map[string]any) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.UpsertScheduledTask(ctx, serverID, task)
}

func (s *T4Service) ToggleScheduledTask(serverID, taskID string, enabled bool) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ToggleScheduledTask(ctx, serverID, taskID, enabled)
}

func (s *T4Service) RunScheduledTaskNow(serverID, taskID string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.RunScheduledTaskNow(ctx, serverID, taskID)
}

func (s *T4Service) DeleteScheduledTask(serverID, taskID string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.DeleteScheduledTask(ctx, serverID, taskID)
}

func (s *T4Service) ListPeerLinks(serverID string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.ListPeerLinks(ctx, serverID)
}

func (s *T4Service) PairPeerLink(serverID, environmentID string) (map[string]any, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	return s.mgr.PairPeerLink(ctx, serverID, environmentID)
}

const AppVersion = "0.5.17"

func (s *T4Service) GetUpdateState() DesktopUpdateState {
	return s.updater.State()
}

func (s *T4Service) CheckForUpdate() DesktopUpdateCheckResult {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	return s.updater.Check(ctx)
}

func (s *T4Service) DownloadUpdate() DesktopUpdateActionResult {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	defer cancel()
	return s.updater.Download(ctx)
}

func (s *T4Service) InstallUpdate(expectedVersion string) DesktopUpdateActionResult {
	return s.updater.Install(expectedVersion)
}

type UpdateCheckResult struct {
	CurrentVersion  string `json:"currentVersion"`
	LatestVersion   string `json:"latestVersion"`
	UpdateAvailable bool   `json:"updateAvailable"`
	ReleaseURL      string `json:"releaseUrl"`
	CheckedAt       string `json:"checkedAt"`
	Error           string `json:"error,omitempty"`
}

func (s *T4Service) CheckForUpdates() UpdateCheckResult {
	result := UpdateCheckResult{CurrentVersion: AppVersion, CheckedAt: time.Now().UTC().Format(time.RFC3339)}
	feedURL := strings.TrimSpace(os.Getenv("T4_GO_UPDATE_URL"))
	if feedURL == "" {
		// T4 Go does not have a dedicated release channel yet; never query T4 Blood's releases.
		result.LatestVersion = AppVersion
		result.UpdateAvailable = false
		return result
	}
	client := &http.Client{Timeout: 6 * time.Second}
	req, err := http.NewRequest(http.MethodGet, feedURL, nil)
	if err != nil {
		result.Error = err.Error()
		return result
	}
	req.Header.Set("Accept", "application/vnd.github+json")
	req.Header.Set("User-Agent", "t4-go")
	resp, err := client.Do(req)
	if err != nil {
		result.Error = err.Error()
		return result
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		result.Error = "update feed: " + resp.Status
		return result
	}
	var release struct {
		Tag string `json:"tag_name"`
		URL string `json:"html_url"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 2<<20)).Decode(&release); err != nil {
		result.Error = fmt.Sprintf("invalid release metadata: %v", err)
		return result
	}
	result.LatestVersion = strings.TrimPrefix(release.Tag, "v")
	result.ReleaseURL = release.URL
	result.UpdateAvailable, err = t3.NewerRelease(AppVersion, release.Tag)
	if err != nil {
		result.Error = err.Error()
	}
	return result
}
