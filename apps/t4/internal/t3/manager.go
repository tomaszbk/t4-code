package t3

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/google/uuid"
	"github.com/tzbk/t4-go/internal/ssh"
	"github.com/tzbk/t4-go/internal/store"
)

const MaxServers = 16

// EventSink bridges backend state changes into Wails frontend events.
type EventSink interface {
	EmitState(snap AppSnapshot)
	EmitThreadView(view ThreadView)
	EmitTextDelta(ev TextDeltaEvent)
	EmitCodeExec(ev CodeExecEvent)
	EmitTerminalEvent(ev TerminalEvent)
}

// Manager coordinates multiple T3 servers, local SQLite cache, and the active thread view.
type Manager struct {
	st      *store.Store
	t3Home  string
	sink    EventSink
	tunnels *ssh.TunnelManager
	// passive keeps credentials without live connections, because T3's web client
	// inside the window owns the connection to every server.
	passive bool

	ctx    context.Context
	cancel context.CancelFunc

	mu          sync.RWMutex
	sessions    map[string]*ServerSession
	servers     map[string]ServerInfo
	projects    map[string]map[string]Project // serverID -> projectID -> Project
	threads     map[string]map[string]Thread  // serverID -> threadID -> Thread
	configs     map[string]ServerConfig
	authFlows   map[string]map[string]providerAuthFlow
	discovered  []DiscoveredServer
	activeViews map[string]*ThreadView // serverID:threadID -> view
	activeKey   string
	executions  map[string]context.CancelFunc
	execWG      sync.WaitGroup
	localServer *localServer
}

func NewManager(st *store.Store, t3Home string, sink EventSink) *Manager {
	ctx, cancel := context.WithCancel(context.Background())
	return &Manager{
		tunnels:     ssh.NewTunnelManager(),
		st:          st,
		executions:  make(map[string]context.CancelFunc),
		t3Home:      t3Home,
		sink:        sink,
		ctx:         ctx,
		cancel:      cancel,
		sessions:    make(map[string]*ServerSession),
		servers:     make(map[string]ServerInfo),
		projects:    make(map[string]map[string]Project),
		threads:     make(map[string]map[string]Thread),
		configs:     make(map[string]ServerConfig),
		authFlows:   make(map[string]map[string]providerAuthFlow),
		activeViews: make(map[string]*ThreadView),
	}
}

func threadKey(serverID, threadID string) string {
	return serverID + ":" + threadID
}

// Start restores cached servers/projects/threads from SQLite and initiates live connections.
func (m *Manager) Start() error {
	records, err := m.st.ListServers()
	if err != nil {
		return err
	}
	for _, rec := range records {
		m.loadCachedServerData(rec)
		m.startSession(rec)
	}
	// Run background discovery for local T3 and saved environments
	go func() {
		m.RefreshDiscovery(false)
	}()
	m.emitState()
	return nil
}

// StartPassive makes the paired servers' credentials available without connecting.
func (m *Manager) StartPassive() error {
	records, err := m.st.ListServers()
	if err != nil {
		return err
	}
	m.mu.Lock()
	m.passive = true
	for _, rec := range records {
		m.servers[rec.ID] = ServerInfo{ID: rec.ID, Label: rec.Label, BaseURL: rec.BaseURL, State: ConnOffline}
	}
	m.mu.Unlock()
	for _, rec := range records {
		m.startSession(rec)
	}
	return nil
}

func (m *Manager) Stop() {
	m.cancel()
	m.mu.Lock()
	sessions := make([]*ServerSession, 0, len(m.sessions))
	for _, s := range m.sessions {
		sessions = append(sessions, s)
	}
	m.sessions = make(map[string]*ServerSession)
	m.mu.Unlock()
	for _, s := range sessions {
		s.Stop()
	}
	m.execWG.Wait()
	m.tunnels.CloseAll()
	m.stopLocalServer()
}

func (m *Manager) loadCachedServerData(rec store.ServerRecord) {
	m.mu.Lock()
	defer m.mu.Unlock()

	m.servers[rec.ID] = ServerInfo{
		ID:      rec.ID,
		Label:   rec.Label,
		BaseURL: rec.BaseURL,
		State:   ConnOffline,
	}
	pmap := make(map[string]Project)
	if rawProjs, err := m.st.LoadProjectsJSON(rec.ID); err == nil {
		for _, raw := range rawProjs {
			var p Project
			if json.Unmarshal(raw, &p) == nil && p.ID != "" {
				pmap[p.ID] = p
			}
		}
	}
	m.projects[rec.ID] = pmap

	tmap := make(map[string]Thread)
	if rawThreads, err := m.st.LoadThreadsJSON(rec.ID); err == nil {
		for _, raw := range rawThreads {
			var th Thread
			if json.Unmarshal(raw, &th) == nil && th.ID != "" {
				tmap[th.ID] = th
			}
		}
	}
	m.threads[rec.ID] = tmap
}

func (m *Manager) startSession(rec store.ServerRecord) {
	m.mu.Lock()
	if prev, ok := m.sessions[rec.ID]; ok {
		delete(m.sessions, rec.ID)
		go prev.Stop()
	}
	sess := NewServerSession(
		rec.ID,
		rec.Label,
		rec.BaseURL,
		rec.Token,
		SyncCursor{Sequence: rec.LastShellSeq, EventLogID: rec.LastEventLogID},
		m.callbacks(),
	)
	m.sessions[rec.ID] = sess
	if !m.passive {
		sess.Start(m.ctx)
	}
	m.mu.Unlock()
}

func (m *Manager) callbacks() SessionCallbacks {
	return SessionCallbacks{
		OnQueueEvent: m.applyQueueEvent,
		OnTerminalEvent: func(ev TerminalEvent) {
			if m.sink != nil {
				m.sink.EmitTerminalEvent(ev)
			}
		},
		OnStateChange: func(serverID string, state ConnectionState, errMsg string) {
			m.mu.Lock()
			if s, ok := m.servers[serverID]; ok {
				s.State = state
				s.LastError = errMsg
				m.servers[serverID] = s
			}
			m.mu.Unlock()
			m.emitState()
		},
		OnShellSnapshot: func(serverID string, projects []Project, threads []Thread, cursor SyncCursor) {
			pmap := make(map[string]Project, len(projects))
			storeProjs := make(map[string]any, len(projects))
			for _, p := range projects {
				pmap[p.ID] = p
				storeProjs[p.ID] = p
			}
			tmap := make(map[string]Thread, len(threads))
			storeThreads := make(map[string]struct {
				ProjectID string
				UpdatedAt string
				Value     any
			}, len(threads))
			for _, th := range threads {
				tmap[th.ID] = th
				storeThreads[th.ID] = struct {
					ProjectID string
					UpdatedAt string
					Value     any
				}{ProjectID: th.ProjectID, UpdatedAt: th.UpdatedAt, Value: th}
			}

			m.mu.Lock()
			m.projects[serverID] = pmap
			m.threads[serverID] = tmap
			m.mu.Unlock()

			_ = m.st.ReplaceProjects(serverID, storeProjs)
			_ = m.st.ReplaceThreads(serverID, storeThreads)
			_ = m.st.UpdateServerCursor(serverID, cursor.Sequence, cursor.EventLogID)
			m.emitState()
		},
		OnShellCursor: func(serverID string, cursor SyncCursor) {
			_ = m.st.UpdateServerCursor(serverID, cursor.Sequence, cursor.EventLogID)
		},
		OnThreadUpsert: func(serverID string, thread Thread) {
			m.mu.Lock()
			if m.threads[serverID] == nil {
				m.threads[serverID] = make(map[string]Thread)
			}
			m.threads[serverID][thread.ID] = thread
			m.mu.Unlock()
			_ = m.st.UpsertThread(serverID, thread.ID, thread.ProjectID, thread.UpdatedAt, thread)
			m.emitState()
		},
		OnThreadRemove: func(serverID, threadID string) {
			m.mu.Lock()
			if m.threads[serverID] != nil {
				delete(m.threads[serverID], threadID)
			}
			m.mu.Unlock()
			_ = m.st.DeleteThread(serverID, threadID)
			m.emitState()
		},
		OnProjectUpsert: func(serverID string, project Project) {
			m.mu.Lock()
			if m.projects[serverID] == nil {
				m.projects[serverID] = make(map[string]Project)
			}
			m.projects[serverID][project.ID] = project
			m.mu.Unlock()
			_ = m.st.UpsertProject(serverID, project.ID, project)
			m.emitState()
		},
		OnProjectRemove: func(serverID, projectID string) {
			m.mu.Lock()
			if m.projects[serverID] != nil {
				delete(m.projects[serverID], projectID)
			}
			m.mu.Unlock()
			_ = m.st.DeleteProject(serverID, projectID)
			m.emitState()
		},
		OnConfig: func(serverID string, cfg ServerConfig) {
			m.mu.Lock()
			m.configs[serverID] = cfg
			if s, ok := m.servers[serverID]; ok {
				// A saved local alias takes precedence over the host name.
				if s.Label == "" && cfg.Label != "" {
					s.Label = cfg.Label
				}
				if cfg.Version != "" {
					s.ServerVersion = cfg.Version
				}
				m.servers[serverID] = s
			}
			m.mu.Unlock()
			m.emitState()
		},
		OnHostResources: func(serverID string, cpu int, memBytes uint64) {
			m.mu.Lock()
			if s, ok := m.servers[serverID]; ok {
				s.CPUCount = cpu
				s.TotalMemBytes = memBytes
				m.servers[serverID] = s
			}
			m.mu.Unlock()
			m.emitState()
		},
		OnThreadSnapshot: func(serverID string, view ThreadView, cursor SyncCursor) {
			key := threadKey(serverID, view.ThreadID)
			m.mu.Lock()
			cp := view
			m.activeViews[key] = &cp
			m.mu.Unlock()
			_ = m.st.SaveThreadSnapshot(serverID, view.ThreadID, cursor.Sequence, cursor.EventLogID, view)
			if m.sink != nil {
				m.sink.EmitThreadView(view)
			}
		},
		OnThreadItem: func(serverID, threadID string, item TurnItem) {
			key := threadKey(serverID, threadID)
			m.mu.Lock()
			v := m.activeViews[key]
			if v == nil {
				v = &ThreadView{ServerID: serverID, ThreadID: threadID, CanSteer: true}
				m.activeViews[key] = v
			}
			replaced := false
			for i := range v.Items {
				if v.Items[i].ID == item.ID {
					v.Items[i] = item
					replaced = true
					break
				}
			}
			if !replaced {
				v.Items = append(v.Items, item)
			}
			out := *v
			out.Items = append([]TurnItem(nil), v.Items...)
			out.Subagents = append([]Subagent(nil), v.Subagents...)
			out.Queued = append([]QueuedRun(nil), v.Queued...)
			m.mu.Unlock()
			if m.sink != nil {
				m.sink.EmitThreadView(out)
			}
		},
		OnThreadSubagent: func(serverID, threadID string, sub Subagent) {
			key := threadKey(serverID, threadID)
			m.mu.Lock()
			v := m.activeViews[key]
			if v == nil {
				v = &ThreadView{ServerID: serverID, ThreadID: threadID, CanSteer: true}
				m.activeViews[key] = v
			}
			replaced := false
			for i := range v.Subagents {
				if v.Subagents[i].ID == sub.ID {
					v.Subagents[i] = sub
					replaced = true
					break
				}
			}
			if !replaced {
				v.Subagents = append(v.Subagents, sub)
			}
			out := *v
			out.Items = append([]TurnItem(nil), v.Items...)
			out.Subagents = append([]Subagent(nil), v.Subagents...)
			out.Queued = append([]QueuedRun(nil), v.Queued...)
			m.mu.Unlock()
			if m.sink != nil {
				m.sink.EmitThreadView(out)
			}
		},
		OnThreadTextDelta: func(serverID, threadID, itemID string, utf16Offset int, chunk string) {
			key := threadKey(serverID, threadID)
			var fullText string
			m.mu.Lock()
			if v := m.activeViews[key]; v != nil {
				for i := range v.Items {
					if v.Items[i].ID == itemID {
						if updated, ok := ApplyTextDeltaUTF16(v.Items[i].Text, utf16Offset, chunk); ok {
							v.Items[i].Text = updated
							fullText = updated
						}
						break
					}
				}
			}
			m.mu.Unlock()
			if m.sink != nil {
				m.sink.EmitTextDelta(TextDeltaEvent{
					ServerID:    serverID,
					ThreadID:    threadID,
					ItemID:      itemID,
					UTF16Offset: utf16Offset,
					Chunk:       chunk,
					FullText:    fullText,
				})
			}
		},
		OnThreadContext: func(serverID, threadID string, usage ContextUsage) {
			key := threadKey(serverID, threadID)
			m.mu.Lock()
			if v := m.activeViews[key]; v != nil {
				v.Context = usage
				out := *v
				m.mu.Unlock()
				if m.sink != nil {
					m.sink.EmitThreadView(out)
				}
				return
			}
			m.mu.Unlock()
		},
	}
}

func (m *Manager) emitState() {
	if m.sink != nil {
		m.sink.EmitState(m.Snapshot())
	}
}

// Snapshot returns a deterministic point-in-time snapshot of all servers, projects, threads, and configs.
func (m *Manager) Snapshot() AppSnapshot {
	m.mu.RLock()
	defer m.mu.RUnlock()

	snap := AppSnapshot{
		Servers:    make([]ServerInfo, 0, len(m.servers)),
		Projects:   make([]Project, 0),
		Threads:    make([]Thread, 0),
		Configs:    make(map[string]ServerConfig, len(m.configs)),
		Discovered: append([]DiscoveredServer(nil), m.discovered...),
	}
	for _, s := range m.servers {
		snap.Servers = append(snap.Servers, s)
	}
	sort.Slice(snap.Servers, func(i, j int) bool {
		if snap.Servers[i].Label == snap.Servers[j].Label {
			return snap.Servers[i].ID < snap.Servers[j].ID
		}
		return snap.Servers[i].Label < snap.Servers[j].Label
	})
	for _, pmap := range m.projects {
		for _, p := range pmap {
			snap.Projects = append(snap.Projects, p)
		}
	}
	sort.Slice(snap.Projects, func(i, j int) bool {
		if snap.Projects[i].Title == snap.Projects[j].Title {
			return snap.Projects[i].ID < snap.Projects[j].ID
		}
		return snap.Projects[i].Title < snap.Projects[j].Title
	})
	for _, tmap := range m.threads {
		for _, th := range tmap {
			snap.Threads = append(snap.Threads, th)
		}
	}
	sort.Slice(snap.Threads, func(i, j int) bool {
		if snap.Threads[i].UpdatedAt != snap.Threads[j].UpdatedAt {
			return snap.Threads[i].UpdatedAt > snap.Threads[j].UpdatedAt
		}
		return snap.Threads[i].ID < snap.Threads[j].ID
	})
	for k, v := range m.configs {
		snap.Configs[k] = v
	}
	return snap
}

func (m *Manager) RefreshDiscovery(includeTailscale bool) []DiscoveredServer {
	found := DiscoverServers(m.ctx, m.t3Home, includeTailscale)
	m.mu.Lock()
	var filtered []DiscoveredServer
	for _, d := range found {
		if _, exists := m.servers[d.ID]; !exists {
			filtered = append(filtered, d)
		} else if d.Source == "local" {
			s := m.servers[d.ID]
			s.IsLocal = true
			m.servers[d.ID] = s
		}
	}
	m.discovered = filtered
	m.mu.Unlock()
	m.emitState()
	return filtered
}

// PairWithLink exchanges a pairing URL (`http://host:3773/pair#token=...`) and connects immediately.
func (m *Manager) PairWithLink(ctx context.Context, rawLink string) (*ServerInfo, error) {
	link, err := ParsePairingLink(rawLink)
	if err != nil {
		return nil, err
	}
	return m.pairWithToken(ctx, *link, false)
}

// AutoPairLocal discovers the local running T3 server, mints a pairing code via `t3 auth pairing create`, and connects.
func (m *Manager) AutoPairLocal(ctx context.Context) (*ServerInfo, error) {
	found := DiscoverServers(ctx, m.t3Home, false)
	var local *DiscoveredServer
	for i := range found {
		if found[i].Source == "local" {
			local = &found[i]
			break
		}
	}
	if local == nil {
		return nil, fmt.Errorf("no local T3 Server detected in %s", m.t3Home)
	}
	token, err := CreateLocalPairingToken(ctx, m.t3Home)
	if err != nil {
		return nil, err
	}
	return m.pairWithToken(ctx, PairingLink{BaseURL: local.BaseURL, Token: token}, true)
}

func (m *Manager) pairWithToken(ctx context.Context, link PairingLink, isLocal bool) (*ServerInfo, error) {
	m.mu.RLock()
	count := len(m.servers)
	m.mu.RUnlock()
	if count >= MaxServers {
		return nil, fmt.Errorf("maximum of %d paired servers reached", MaxServers)
	}

	httpClient := &http.Client{Timeout: 15 * time.Second}
	env, accessToken, err := ExchangePairingToken(ctx, httpClient, link)
	if err != nil {
		return nil, err
	}
	rec := store.ServerRecord{
		ID:      env.EnvironmentID,
		Label:   env.Label,
		BaseURL: link.BaseURL,
		Token:   accessToken,
	}
	if err := m.st.UpsertServer(rec); err != nil {
		return nil, err
	}
	info := ServerInfo{
		ID:            rec.ID,
		Label:         rec.Label,
		BaseURL:       rec.BaseURL,
		State:         ConnConnecting,
		IsLocal:       isLocal,
		ServerVersion: env.ServerVersion,
	}
	m.mu.Lock()
	m.servers[rec.ID] = info
	if m.projects[rec.ID] == nil {
		m.projects[rec.ID] = make(map[string]Project)
	}
	if m.threads[rec.ID] == nil {
		m.threads[rec.ID] = make(map[string]Thread)
	}
	m.mu.Unlock()

	m.startSession(rec)
	m.RefreshDiscovery(false)
	m.emitState()
	return &info, nil
}

// ForgetServer disconnects and deletes a paired server from SQLite cache.
func (m *Manager) ForgetServer(serverID string) error {
	m.mu.Lock()
	sess := m.sessions[serverID]
	delete(m.sessions, serverID)
	delete(m.servers, serverID)
	delete(m.projects, serverID)
	delete(m.threads, serverID)
	delete(m.configs, serverID)
	delete(m.authFlows, serverID)
	m.mu.Unlock()

	if sess != nil {
		sess.Stop()
	}
	if err := m.st.DeleteServer(serverID); err != nil {
		return err
	}
	m.emitState()
	return nil
}

// WatchThread opens a thread (returning cached snapshot immediately if available) and subscribes live.
func (m *Manager) WatchThread(ctx context.Context, serverID, threadID string) (*ThreadView, error) {
	key := threadKey(serverID, threadID)
	var cached *ThreadView
	var cursor SyncCursor

	if raw, seq, logID, err := m.st.LoadThreadSnapshotJSON(serverID, threadID); err == nil && len(raw) > 0 {
		var tv ThreadView
		if json.Unmarshal(raw, &tv) == nil {
			cached = &tv
			cursor = SyncCursor{Sequence: seq, EventLogID: logID}
		}
	}

	m.mu.Lock()
	m.activeKey = key
	if cached != nil && m.activeViews[key] == nil {
		m.activeViews[key] = cached
	}
	sess := m.sessions[serverID]
	existing := m.activeViews[key]
	m.mu.Unlock()

	if sess != nil {
		if err := sess.WatchThread(ctx, threadID, cursor); err != nil {
			return existing, err
		}
	}
	return existing, nil
}

func (m *Manager) session(serverID string) (*ServerSession, error) {
	m.mu.RLock()
	s := m.sessions[serverID]
	m.mu.RUnlock()
	if s == nil {
		return nil, fmt.Errorf("server %q not found", serverID)
	}
	return s, nil
}

// SendMessage dispatches a user message (auto, steer, or queue) to an existing thread.
func (m *Manager) SendMessage(ctx context.Context, serverID, threadID, text string, attachments []Attachment, model *ModelSelection, delivery string) error {
	sess, err := m.session(serverID)
	if err != nil {
		return err
	}
	payload := BuildMessageDispatch(DispatchMessageInput{
		CommandID:   uuid.NewString(),
		ThreadID:    threadID,
		MessageID:   uuid.NewString(),
		Text:        text,
		Attachments: attachments,
		Model:       model,
		Delivery:    delivery,
	})
	_, err = sess.Call(ctx, "orchestration.dispatchCommand", payload)
	return err
}

// LaunchThread creates and launches a brand-new thread in a project with its initial message.
func (m *Manager) LaunchThread(ctx context.Context, serverID, projectID, text string, attachments []Attachment, model ModelSelection, runtimeMode string) (string, error) {
	sess, err := m.session(serverID)
	if err != nil {
		return "", err
	}
	threadID := uuid.NewString()
	payload := BuildLaunchThread(LaunchThreadInput{
		CommandID:   uuid.NewString(),
		ThreadID:    threadID,
		ProjectID:   projectID,
		MessageID:   uuid.NewString(),
		Text:        text,
		Attachments: attachments,
		Model:       model,
		RuntimeMode: runtimeMode,
	})
	if _, err := sess.Call(ctx, "orchestration.launchThread", payload); err != nil {
		return "", err
	}
	return threadID, nil
}

func (m *Manager) InterruptRun(ctx context.Context, serverID, threadID, runID string) error {
	sess, err := m.session(serverID)
	if err != nil {
		return err
	}
	var payload map[string]any
	if runID != "" {
		payload = BuildRunInterrupt(uuid.NewString(), threadID, runID)
	} else {
		payload = BuildThreadStop(uuid.NewString(), threadID)
	}
	_, err = sess.Call(ctx, "orchestration.dispatchCommand", payload)
	return err
}

func (m *Manager) SetThreadModel(ctx context.Context, serverID, threadID string, sel ModelSelection) error {
	sess, err := m.session(serverID)
	if err != nil {
		return err
	}
	_, err = sess.Call(ctx, "orchestration.dispatchCommand", BuildSetModelSelection(uuid.NewString(), threadID, sel))
	return err
}

func (m *Manager) SetThreadRuntimeMode(ctx context.Context, serverID, threadID, mode string) error {
	sess, err := m.session(serverID)
	if err != nil {
		return err
	}
	_, err = sess.Call(ctx, "orchestration.dispatchCommand", BuildSetRuntimeMode(uuid.NewString(), threadID, mode))
	return err
}

func (m *Manager) RespondApproval(ctx context.Context, serverID, threadID, requestID, decision string) error {
	sess, err := m.session(serverID)
	if err != nil {
		return err
	}
	_, err = sess.Call(ctx, "orchestration.dispatchCommand", BuildRespondApproval(uuid.NewString(), threadID, requestID, decision))
	return err
}

func (m *Manager) RespondQuestions(ctx context.Context, serverID, threadID, requestID string, answers map[string]any) error {
	sess, err := m.session(serverID)
	if err != nil {
		return err
	}
	_, err = sess.Call(ctx, "orchestration.dispatchCommand", BuildRespondQuestions(uuid.NewString(), threadID, requestID, answers))
	return err
}

func (m *Manager) FetchAsset(ctx context.Context, serverID, attachmentID string) ([]byte, string, error) {
	sess, err := m.session(serverID)
	if err != nil {
		return nil, "", err
	}
	return sess.FetchAsset(ctx, attachmentID)
}

func (m *Manager) UploadAttachment(ctx context.Context, serverID, name, mimeType string, data []byte, isImage bool) (*Attachment, error) {
	sess, err := m.session(serverID)
	if err != nil {
		return nil, err
	}
	return sess.UploadAttachment(ctx, name, mimeType, data, isImage)
}

func (m *Manager) FetchMoreHistory(ctx context.Context, serverID, threadID, cursor string) (*ThreadView, error) {
	sess, err := m.session(serverID)
	if err != nil {
		return nil, err
	}
	items, subs, nextCur, hasMore, err := sess.FetchThreadHistory(ctx, threadID, cursor)
	if err != nil {
		return nil, err
	}
	key := threadKey(serverID, threadID)
	m.mu.Lock()
	v := m.activeViews[key]
	if v == nil {
		v = &ThreadView{ServerID: serverID, ThreadID: threadID, CanSteer: true}
		m.activeViews[key] = v
	}
	v.Items = append(items, v.Items...)
	v.Subagents = append(subs, v.Subagents...)
	v.HistoryCursor = nextCur
	v.HasMoreHistory = hasMore
	out := *v
	m.mu.Unlock()
	if m.sink != nil {
		m.sink.EmitThreadView(out)
	}
	return &out, nil
}

// ServerCredentials returns (baseURL, token) for Parakeet voice calls.
func (m *Manager) ServerCredentials(serverID string) (string, string, error) {
	sess, err := m.session(serverID)
	if err != nil {
		return "", "", err
	}
	return sess.BaseURL, sess.Token, nil
}

func (m *Manager) RenameServer(serverID, label string) error {
	label = strings.TrimSpace(label)
	if label == "" {
		return fmt.Errorf("server label is required")
	}
	m.mu.Lock()
	info, ok := m.servers[serverID]
	if !ok {
		m.mu.Unlock()
		return fmt.Errorf("server %q not found", serverID)
	}
	// Upsert preserves the current token and sync cursor when omitted.
	err := m.st.UpsertServer(store.ServerRecord{ID: serverID, Label: label, BaseURL: info.BaseURL})
	if err == nil {
		info.Label = label
		m.servers[serverID] = info
		if sess := m.sessions[serverID]; sess != nil {
			sess.Label = label
		}
	}
	m.mu.Unlock()
	if err == nil {
		m.emitState()
	}
	return err
}

// ReconnectServer bypasses reconnect backoff and restarts even an expired
// session. Wait for both fresh metadata and shell synchronization.
func (m *Manager) ReconnectServer(serverID string) error {
	old, err := m.session(serverID)
	if err != nil {
		return err
	}
	old.Stop()
	old.mu.Lock()
	watched := old.watchedThread
	old.mu.Unlock()

	online, configured := make(chan struct{}, 1), make(chan struct{}, 1)
	failed := make(chan error, 1)
	cb := m.callbacks()
	onState, onConfig := cb.OnStateChange, cb.OnConfig
	cb.OnStateChange = func(id string, state ConnectionState, msg string) {
		onState(id, state, msg)
		switch state {
		case ConnOnline:
			select {
			case online <- struct{}{}:
			default:
			}
		case ConnDisconnected, ConnUnauthorized, ConnOffline:
			select {
			case failed <- fmt.Errorf("reconnect %s: %s %s", id, state, msg):
			default:
			}
		}
	}
	cb.OnConfig = func(id string, cfg ServerConfig) {
		onConfig(id, cfg)
		select {
		case configured <- struct{}{}:
		default:
		}
	}
	m.mu.Lock()
	if m.sessions[serverID] != old || m.ctx.Err() != nil {
		m.mu.Unlock()
		return fmt.Errorf("server session changed during reconnect")
	}
	next := NewServerSession(serverID, m.servers[serverID].Label, old.BaseURL, old.Token, SyncCursor{}, cb)
	next.watchedThread = watched
	m.sessions[serverID] = next
	next.Start(m.ctx)
	m.mu.Unlock()

	ctx, cancel := context.WithTimeout(m.ctx, 25*time.Second)
	defer cancel()
	ready, metadata := online, configured
	for ready != nil || metadata != nil {
		select {
		case <-ready:
			ready = nil
		case <-metadata:
			metadata = nil
		case err := <-failed:
			return err
		case <-ctx.Done():
			return fmt.Errorf("waiting for server synchronization: %w", ctx.Err())
		}
	}
	return nil
}
