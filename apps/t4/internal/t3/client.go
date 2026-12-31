package t3

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/coder/websocket"
)

var ErrUnauthorized = errors.New("unauthorized")

const maxHTTPResponseBytes = 64 * 1024 * 1024

// EnvironmentProbe is returned by GET /.well-known/t3/environment.
type EnvironmentProbe struct {
	EnvironmentID string `json:"environmentId"`
	Label         string `json:"label"`
	ServerVersion string `json:"serverVersion,omitempty"`
}

// ProbeEnvironment checks who is listening at baseURL.
func ProbeEnvironment(ctx context.Context, httpClient *http.Client, baseURL string) (*EnvironmentProbe, error) {
	base, err := NormalizeBaseURL(baseURL)
	if err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, base+"/.well-known/t3/environment", nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("x-t3-orchestration-protocol", "2")
	resp, err := httpClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("probe status %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return nil, err
	}
	var out EnvironmentProbe
	if err := json.Unmarshal(body, &out); err != nil {
		return nil, err
	}
	if out.EnvironmentID == "" {
		return nil, fmt.Errorf("missing environmentId")
	}
	return &out, nil
}

// ExchangePairingToken exchanges a single-use T3 pairing token for a durable access token.
func ExchangePairingToken(ctx context.Context, httpClient *http.Client, link PairingLink) (*EnvironmentProbe, string, error) {
	env, err := ProbeEnvironment(ctx, httpClient, link.BaseURL)
	if err != nil {
		return nil, "", fmt.Errorf("probe server: %w", err)
	}
	form := url.Values{}
	form.Set("grant_type", "urn:ietf:params:oauth:grant-type:token-exchange")
	form.Set("subject_token", link.Token)
	form.Set("subject_token_type", "urn:t3:params:oauth:token-type:environment-bootstrap")
	form.Set("requested_token_type", "urn:ietf:params:oauth:token-type:access_token")
	form.Set("client_label", "T4")

	req, err := http.NewRequestWithContext(ctx, http.MethodPost, link.BaseURL+"/oauth/token", strings.NewReader(form.Encode()))
	if err != nil {
		return nil, "", err
	}
	req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	req.Header.Set("x-t3-orchestration-protocol", "2")

	resp, err := httpClient.Do(req)
	if err != nil {
		return nil, "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusBadRequest || resp.StatusCode == http.StatusUnauthorized || resp.StatusCode == http.StatusForbidden {
		return nil, "", ErrUnauthorized
	}
	if resp.StatusCode != http.StatusOK {
		return nil, "", fmt.Errorf("token exchange status %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return nil, "", err
	}
	var payload struct {
		AccessToken string `json:"access_token"`
	}
	if err := json.Unmarshal(body, &payload); err != nil || payload.AccessToken == "" {
		return nil, "", fmt.Errorf("invalid token exchange response")
	}
	return env, payload.AccessToken, nil
}

// FetchWebSocketTicket obtains a short-lived wsTicket via POST /api/auth/websocket-ticket.
func FetchWebSocketTicket(ctx context.Context, httpClient *http.Client, baseURL, token string) (string, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, baseURL+"/api/auth/websocket-ticket", strings.NewReader("{}"))
	if err != nil {
		return "", err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("x-t3-orchestration-protocol", "2")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := httpClient.Do(req)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusUnauthorized {
		return "", ErrUnauthorized
	}
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("ws ticket status %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if err != nil {
		return "", err
	}
	var out struct {
		Ticket string `json:"ticket"`
	}
	if err := json.Unmarshal(body, &out); err != nil || out.Ticket == "" {
		return "", fmt.Errorf("missing ws ticket")
	}
	return out.Ticket, nil
}

// SessionCallbacks receives live events from a ServerSession.
type SessionCallbacks struct {
	OnTerminalEvent   func(TerminalEvent)
	OnQueueEvent      func(serverID, threadID, kind string, payload map[string]any)
	OnStateChange     func(serverID string, state ConnectionState, errMsg string)
	OnShellSnapshot   func(serverID string, projects []Project, threads []Thread, cursor SyncCursor)
	OnShellCursor     func(serverID string, cursor SyncCursor)
	OnThreadUpsert    func(serverID string, thread Thread)
	OnThreadRemove    func(serverID string, threadID string)
	OnProjectUpsert   func(serverID string, project Project)
	OnProjectRemove   func(serverID string, projectID string)
	OnConfig          func(serverID string, cfg ServerConfig)
	OnHostResources   func(serverID string, cpu int, memBytes uint64)
	OnThreadSnapshot  func(serverID string, view ThreadView, cursor SyncCursor)
	OnThreadItem      func(serverID, threadID string, item TurnItem)
	OnThreadSubagent  func(serverID, threadID string, sub Subagent)
	OnThreadTextDelta func(serverID, threadID, itemID string, utf16Offset int, chunk string)
	OnThreadContext   func(serverID, threadID string, usage ContextUsage)
}

type pendingRPC struct {
	ch        chan rpcResult
	firstOnly bool
	last      json.RawMessage
}

type rpcResult struct {
	value json.RawMessage
	err   error
}

// ServerSession manages a resilient Effect-RPC WebSocket + HTTP connection to one T3 server.
type ServerSession struct {
	ID      string
	Label   string
	BaseURL string
	Token   string

	httpClient *http.Client
	cb         SessionCallbacks

	cancel context.CancelFunc
	wg     sync.WaitGroup

	mu            sync.Mutex
	conn          *websocket.Conn
	state         ConnectionState
	shellCursor   SyncCursor
	watchedThread string
	threadCursor  SyncCursor
	subShellID    string
	subThreadID   string
	subConfigID   string
	pending       map[string]*pendingRPC
	terminals     map[string]terminalKey
	reqCounter    atomic.Uint64
}

func NewServerSession(id, label, baseURL, token string, initialCursor SyncCursor, cb SessionCallbacks) *ServerSession {
	return &ServerSession{
		ID:          id,
		Label:       label,
		BaseURL:     strings.TrimRight(baseURL, "/"),
		Token:       token,
		httpClient:  &http.Client{Timeout: 30 * time.Second},
		cb:          cb,
		state:       ConnOffline,
		shellCursor: initialCursor,
		pending:     make(map[string]*pendingRPC),
		terminals:   make(map[string]terminalKey),
	}
}

func (s *ServerSession) Start(parent context.Context) {
	ctx, cancel := context.WithCancel(parent)
	s.cancel = cancel
	s.wg.Add(1)
	go func() {
		defer s.wg.Done()
		s.runLoop(ctx)
	}()
}

func (s *ServerSession) Stop() {
	if s.cancel != nil {
		s.cancel()
	}
	s.closeActiveConn()
	s.wg.Wait()
}

func (s *ServerSession) closeActiveConn() {
	s.mu.Lock()
	c := s.conn
	s.conn = nil
	terminals := s.terminals
	s.terminals = make(map[string]terminalKey)
	pending := s.pending
	s.pending = make(map[string]*pendingRPC)
	s.mu.Unlock()
	if c != nil {
		_ = c.Close(websocket.StatusNormalClosure, "closing")
	}
	for _, key := range terminals {
		s.emitTerminal(key, TerminalEvent{Type: "error", Message: "connection closed"})
	}
	for _, p := range pending {
		select {
		case p.ch <- rpcResult{err: errors.New("connection closed")}:
		default:
		}
	}
}

func (s *ServerSession) setState(st ConnectionState, errMsg string) {
	s.mu.Lock()
	s.state = st
	s.mu.Unlock()
	if s.cb.OnStateChange != nil {
		s.cb.OnStateChange(s.ID, st, errMsg)
	}
}

func (s *ServerSession) runLoop(ctx context.Context) {
	backoff := time.Second
	for {
		if ctx.Err() != nil {
			s.setState(ConnOffline, "")
			return
		}
		s.setState(ConnConnecting, "")
		err := s.connectAndServe(ctx)
		if ctx.Err() != nil {
			s.setState(ConnOffline, "")
			return
		}
		if errors.Is(err, ErrUnauthorized) {
			s.setState(ConnUnauthorized, "Authentication expired or revoked")
			return
		}
		msg := ""
		if err != nil {
			msg = err.Error()
		}
		s.setState(ConnDisconnected, msg)

		select {
		case <-ctx.Done():
			return
		case <-time.After(backoff):
			if backoff < 15*time.Second {
				backoff *= 2
			}
		}
	}
}

func (s *ServerSession) connectAndServe(ctx context.Context) error {
	// 1. Optional HTTP shell bootstrap for faster initial snapshot
	_ = s.bootstrapShellHTTP(ctx)

	// 2. Get WS ticket & dial
	ticket, err := FetchWebSocketTicket(ctx, s.httpClient, s.BaseURL, s.Token)
	if err != nil {
		return err
	}
	wsURL := "ws" + s.BaseURL[4:] + "/ws?orchestrationProtocol=2&clientCapabilities=httpUsageLimitSources&wsTicket=" + url.QueryEscape(ticket)
	conn, _, err := websocket.Dial(ctx, wsURL, nil)
	if err != nil {
		return err
	}
	conn.SetReadLimit(maxHTTPResponseBytes)

	s.mu.Lock()
	s.conn = conn
	s.subShellID = ""
	s.subThreadID = ""
	s.subConfigID = ""
	watched := s.watchedThread
	tCursor := s.threadCursor
	sCursor := s.shellCursor
	s.mu.Unlock()

	defer s.closeActiveConn()

	// 3. Subscribe to shell, fetch config & host resources, and re-subscribe active thread if any
	if err := s.subscribeShell(ctx, sCursor); err != nil {
		return err
	}
	go s.refreshMetadata(ctx)
	if watched != "" {
		_ = s.subscribeThread(ctx, watched, tCursor)
	}

	// 4. Read loop
	for {
		_, data, err := conn.Read(ctx)
		if err != nil {
			return err
		}
		if err := s.handleFrameBytes(ctx, data); err != nil {
			return err
		}
	}
}

func (s *ServerSession) bootstrapShellHTTP(ctx context.Context) error {
	s.mu.Lock()
	cur := s.shellCursor
	s.mu.Unlock()

	endpoint := s.BaseURL + "/api/orchestration/shell"
	if cur.Sequence > 0 {
		endpoint += fmt.Sprintf("?resumeFrom=%d", cur.Sequence)
		if cur.EventLogID != "" {
			endpoint += "&eventLogId=" + url.QueryEscape(cur.EventLogID)
		}
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return err
	}
	req.Header.Set("x-t3-orchestration-protocol", "2")
	if s.Token != "" {
		req.Header.Set("Authorization", "Bearer "+s.Token)
	}
	resp, err := s.httpClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("shell http %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxHTTPResponseBytes))
	if err != nil {
		return err
	}
	var m map[string]any
	if err := json.Unmarshal(body, &m); err != nil {
		return err
	}
	if boolField(m, "resumable") {
		return nil
	}
	projects, threads, nextCur := s.parseShellSnapshot(m)
	s.mu.Lock()
	s.shellCursor = nextCur
	s.mu.Unlock()
	if s.cb.OnShellSnapshot != nil {
		s.cb.OnShellSnapshot(s.ID, projects, threads, nextCur)
	}
	return nil
}

func (s *ServerSession) nextID() string {
	return strconv.FormatUint(s.reqCounter.Add(1), 10)
}

func (s *ServerSession) writeRaw(ctx context.Context, payload []byte) error {
	s.mu.Lock()
	c := s.conn
	s.mu.Unlock()
	if c == nil {
		return errors.New("not connected")
	}
	wctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	return c.Write(wctx, websocket.MessageText, payload)
}

func (s *ServerSession) sendRequest(ctx context.Context, tag string, payload any) (string, error) {
	id := s.nextID()
	raw, err := BuildRPCRequest(id, tag, payload)
	if err != nil {
		return "", err
	}
	if err := s.writeRaw(ctx, raw); err != nil {
		return "", err
	}
	return id, nil
}

// Call returns a unary Exit, the final Git action event, or the first task snapshot.
func (s *ServerSession) Call(ctx context.Context, tag string, payload any) (json.RawMessage, error) {
	id := s.nextID()
	raw, err := BuildRPCRequest(id, tag, payload)
	if err != nil {
		return nil, err
	}
	p := &pendingRPC{ch: make(chan rpcResult, 1), firstOnly: tag == "scheduledTasks.subscribe"}
	s.mu.Lock()
	c := s.conn
	if c == nil {
		s.mu.Unlock()
		return nil, errors.New("server not connected")
	}
	s.pending[id] = p
	s.mu.Unlock()

	if err := s.writeRaw(ctx, raw); err != nil {
		s.mu.Lock()
		delete(s.pending, id)
		s.mu.Unlock()
		return nil, err
	}

	select {
	case <-ctx.Done():
		s.mu.Lock()
		delete(s.pending, id)
		s.mu.Unlock()
		_ = s.writeRaw(context.WithoutCancel(ctx), BuildRPCInterrupt(id))
		return nil, ctx.Err()
	case res := <-p.ch:
		return res.value, res.err
	}
}

func (s *ServerSession) subscribeShell(ctx context.Context, cur SyncCursor) error {
	payload := map[string]any{"requestCompletionMarker": true}
	if cur.Sequence > 0 {
		payload["afterSequence"] = cur.Sequence
		if cur.EventLogID != "" {
			payload["eventLogId"] = cur.EventLogID
		}
	}
	id, err := s.sendRequest(ctx, "orchestration.subscribeShell", payload)
	if err != nil {
		return err
	}
	s.mu.Lock()
	s.subShellID = id
	s.mu.Unlock()
	return nil
}

// WatchThread switches the active thread subscription on this server.
func (s *ServerSession) WatchThread(ctx context.Context, threadID string, cur SyncCursor) error {
	s.mu.Lock()
	prevSub := s.subThreadID
	s.watchedThread = threadID
	s.threadCursor = cur
	s.subThreadID = ""
	connected := s.conn != nil
	s.mu.Unlock()

	if connected && prevSub != "" {
		_ = s.writeRaw(ctx, BuildRPCInterrupt(prevSub))
	}
	if !connected || threadID == "" {
		return nil
	}
	return s.subscribeThread(ctx, threadID, cur)
}

func (s *ServerSession) subscribeThread(ctx context.Context, threadID string, cur SyncCursor) error {
	payload := map[string]any{
		"threadId":                      threadID,
		"requestCompletionMarker":       true,
		"acceptTextDeltas":              true,
		"acceptBoundedSnapshot":         true,
		"acceptCompactTurnItems":        true,
		"acceptPrunedOffWindowMessages": true,
	}
	if cur.Sequence > 0 {
		payload["afterSequence"] = cur.Sequence
		if cur.EventLogID != "" {
			payload["eventLogId"] = cur.EventLogID
		}
	}
	id, err := s.sendRequest(ctx, "orchestration.subscribeThread", payload)
	if err != nil {
		return err
	}
	s.mu.Lock()
	s.subThreadID = id
	s.mu.Unlock()
	return nil
}

func (s *ServerSession) refreshMetadata(ctx context.Context) {
	if raw, err := s.Call(ctx, "server.getConfig", map[string]any{}); err == nil {
		var m map[string]any
		if json.Unmarshal(raw, &m) == nil {
			cfg := ParseServerConfig(s.ID, m)
			if s.cb.OnConfig != nil {
				s.cb.OnConfig(s.ID, cfg)
			}
		}
	}
	if raw, err := s.Call(ctx, "server.getHostResources", map[string]any{}); err == nil {
		var m map[string]any
		if json.Unmarshal(raw, &m) == nil && s.cb.OnHostResources != nil {
			s.cb.OnHostResources(s.ID, intField(m, "cpuCount"), u64Field(m, "totalMemoryBytes"))
		}
	}
}

func (s *ServerSession) handleFrameBytes(ctx context.Context, data []byte) error {
	trimmed := bytes.TrimSpace(data)
	if len(trimmed) == 0 {
		return nil
	}
	if trimmed[0] == '[' {
		var frames []json.RawMessage
		if err := json.Unmarshal(trimmed, &frames); err != nil {
			return nil
		}
		for _, f := range frames {
			if err := s.handleSingleFrame(ctx, f); err != nil {
				return err
			}
		}
		return nil
	}
	return s.handleSingleFrame(ctx, trimmed)
}

func (s *ServerSession) handleSingleFrame(ctx context.Context, raw json.RawMessage) error {
	var env struct {
		Tag       string            `json:"_tag"`
		RequestID string            `json:"requestId"`
		Values    []json.RawMessage `json:"values"`
		Exit      struct {
			Tag   string          `json:"_tag"`
			Value json.RawMessage `json:"value"`
			Cause json.RawMessage `json:"cause"`
		} `json:"exit"`
	}
	if err := json.Unmarshal(raw, &env); err != nil {
		return nil
	}
	if env.Tag != "Chunk" && env.Tag != "Exit" {
		return nil
	}

	s.mu.Lock()
	subShell := s.subShellID
	subThread := s.subThreadID
	watched := s.watchedThread
	key, terminal := s.terminals[env.RequestID]
	if terminal && env.Tag == "Exit" {
		delete(s.terminals, env.RequestID)
	}
	s.mu.Unlock()

	if env.Tag == "Chunk" {
		// Mandatory Ack so T3 server keeps streaming chunks
		_ = s.writeRaw(ctx, BuildRPCAck(env.RequestID))
		if terminal {
			for _, raw := range env.Values {
				var ev TerminalEvent
				if json.Unmarshal(raw, &ev) == nil {
					s.emitTerminal(key, ev)
				}
			}
			return nil
		}
		if len(env.Values) > 0 {
			s.mu.Lock()
			p := s.pending[env.RequestID]
			if p != nil {
				p.last = env.Values[len(env.Values)-1]
				if p.firstOnly {
					delete(s.pending, env.RequestID)
				}
			}
			s.mu.Unlock()
			if p != nil && p.firstOnly {
				_ = s.writeRaw(ctx, BuildRPCInterrupt(env.RequestID))
				p.ch <- rpcResult{value: env.Values[0]}
			}
		}
		switch env.RequestID {
		case subShell:
			return s.handleShellChunks(env.Values)
		case subThread:
			if subThread != "" {
				s.handleThreadChunks(watched, env.Values)
			}
		}
		return nil
	}

	// Exit frame
	ok := env.Exit.Tag == "Success"
	if terminal {
		if !ok {
			s.emitTerminal(key, TerminalEvent{Type: "error", Message: extractCauseMessage(env.Exit.Cause)})
		}
		return nil
	}
	if env.RequestID == subShell {
		return fmt.Errorf("shell stream ended: %s", extractCauseMessage(env.Exit.Cause))
	}
	if env.RequestID == subThread {
		s.mu.Lock()
		if s.subThreadID == env.RequestID {
			s.subThreadID = ""
		}
		s.mu.Unlock()
		return nil
	}

	s.mu.Lock()
	p, found := s.pending[env.RequestID]
	delete(s.pending, env.RequestID)
	s.mu.Unlock()
	if found {
		if ok {
			if p.last != nil {
				env.Exit.Value = p.last
			}
			p.ch <- rpcResult{value: env.Exit.Value}
		} else {
			p.ch <- rpcResult{err: errors.New(extractCauseMessage(env.Exit.Cause))}
		}
	}
	return nil
}

func extractCauseMessage(raw json.RawMessage) string {
	var arr []map[string]any
	if json.Unmarshal(raw, &arr) == nil {
		for _, item := range arr {
			if em := mapField(item, "error"); em != nil {
				for _, k := range []string{"message", "detail", "reason"} {
					if v := strField(em, k); v != "" {
						return v
					}
				}
			}
		}
	}
	var obj map[string]any
	if json.Unmarshal(raw, &obj) == nil {
		if em := mapField(obj, "error"); em != nil {
			if v := strField(em, "message"); v != "" {
				return v
			}
		}
	}
	return "server refused request"
}

func (s *ServerSession) parseShellSnapshot(snap map[string]any) ([]Project, []Thread, SyncCursor) {
	var projects []Project
	for _, raw := range sliceField(snap, "projects") {
		if pm, ok := raw.(map[string]any); ok {
			projects = append(projects, ParseProject(s.ID, pm))
		}
	}
	var threads []Thread
	for _, raw := range sliceField(snap, "threads") {
		if tm, ok := raw.(map[string]any); ok {
			threads = append(threads, ParseThread(s.ID, tm))
		}
	}
	cur := SyncCursor{
		Sequence:   u64Field(snap, "snapshotSequence"),
		EventLogID: strField(snap, "eventLogId"),
	}
	return projects, threads, cur
}

func (s *ServerSession) handleShellChunks(values []json.RawMessage) error {
	s.mu.Lock()
	cur := s.shellCursor
	s.mu.Unlock()
	orig := cur
	synced := false

	for _, raw := range values {
		var m map[string]any
		if json.Unmarshal(raw, &m) != nil {
			continue
		}
		switch strField(m, "kind") {
		case "snapshot-required":
			s.mu.Lock()
			s.shellCursor = SyncCursor{}
			s.mu.Unlock()
			return errors.New("server requested fresh snapshot")
		case "snapshot":
			if m["resolvedRepositoryIdentityRoots"] != nil {
				continue
			}
			if snap := mapField(m, "snapshot"); snap != nil {
				projects, threads, nextCur := s.parseShellSnapshot(snap)
				cur = nextCur
				synced = true
				if s.cb.OnShellSnapshot != nil {
					s.cb.OnShellSnapshot(s.ID, projects, threads, cur)
				}
			}
		case "synchronized":
			synced = true
			if seq := u64Field(m, "throughSequence"); seq > cur.Sequence {
				cur.Sequence = seq
			}
			if lid := strField(m, "eventLogId"); lid != "" {
				cur.EventLogID = lid
			}
		case "cursor":
			if seq := u64Field(m, "sequence"); seq > cur.Sequence {
				cur.Sequence = seq
			}
		default:
			seq := u64Field(m, "sequence")
			if seq > 0 && seq <= cur.Sequence {
				continue
			}
			switch strField(m, "kind") {
			case "thread.updated":
				if tm := mapField(m, "thread"); tm != nil {
					th := ParseThread(s.ID, tm)
					loc := strField(m, "location")
					if loc == "" || loc == "active" {
						if s.cb.OnThreadUpsert != nil {
							s.cb.OnThreadUpsert(s.ID, th)
						}
					} else if s.cb.OnThreadRemove != nil {
						s.cb.OnThreadRemove(s.ID, th.ID)
					}
				}
			case "thread.removed":
				if tid := strField(m, "threadId"); tid != "" && s.cb.OnThreadRemove != nil {
					s.cb.OnThreadRemove(s.ID, tid)
				}
			case "project.updated":
				if pm := mapField(m, "project"); pm != nil && s.cb.OnProjectUpsert != nil {
					s.cb.OnProjectUpsert(s.ID, ParseProject(s.ID, pm))
				}
			case "project.removed":
				if pid := strField(m, "projectId"); pid != "" && s.cb.OnProjectRemove != nil {
					s.cb.OnProjectRemove(s.ID, pid)
				}
			}
			if seq > cur.Sequence {
				cur.Sequence = seq
			}
		}
	}

	if cur != orig {
		s.mu.Lock()
		s.shellCursor = cur
		s.mu.Unlock()
		if s.cb.OnShellCursor != nil {
			s.cb.OnShellCursor(s.ID, cur)
		}
	}
	if synced {
		s.setState(ConnOnline, "")
	}
	return nil
}

func (s *ServerSession) handleThreadChunks(threadID string, values []json.RawMessage) {
	s.mu.Lock()
	cur := s.threadCursor
	s.mu.Unlock()

	for _, raw := range values {
		var m map[string]any
		if json.Unmarshal(raw, &m) != nil {
			continue
		}
		switch strField(m, "kind") {
		case "snapshot":
			view := s.parseThreadProjection(threadID, m)
			cur = SyncCursor{
				Sequence:   u64Field(m, "snapshotSequence"),
				EventLogID: strField(m, "eventLogId"),
			}
			s.mu.Lock()
			s.threadCursor = cur
			s.mu.Unlock()
			if s.cb.OnThreadSnapshot != nil {
				s.cb.OnThreadSnapshot(s.ID, view, cur)
			}
		case "synchronized":
			if lid := strField(m, "eventLogId"); lid != "" {
				cur.EventLogID = lid
				s.mu.Lock()
				s.threadCursor = cur
				s.mu.Unlock()
			}
		case "text-delta":
			itemID := strField(m, "mirrorItemId")
			if itemID == "" {
				itemID = strField(m, "id")
			}
			offset := intField(m, "offset")
			chunk := strField(m, "chunk")
			if itemID != "" && s.cb.OnThreadTextDelta != nil {
				s.cb.OnThreadTextDelta(s.ID, threadID, itemID, offset, chunk)
			}
		case "event":
			seq := u64Field(m, "sequence")
			if seq > 0 && seq <= cur.Sequence {
				continue
			}
			if ev := mapField(m, "event"); ev != nil {
				s.handleThreadEvent(threadID, ev)
			}
			if seq > cur.Sequence {
				cur.Sequence = seq
				s.mu.Lock()
				s.threadCursor = cur
				s.mu.Unlock()
			}
		}
	}
}

func (s *ServerSession) parseThreadProjection(threadID string, m map[string]any) ThreadView {
	view := ThreadView{
		ServerID:       s.ID,
		ThreadID:       threadID,
		HasMoreHistory: boolField(m, "hasMoreHistory"),
		HistoryCursor:  strField(m, "historyCursor"),
		CanSteer:       true,
	}
	proj := mapField(m, "projection")
	if proj == nil {
		return view
	}

	rolledBack := map[string]bool{}
	queuedByMsg := map[string]int{}
	for _, raw := range sliceField(proj, "runs") {
		rm, ok := raw.(map[string]any)
		if !ok {
			continue
		}
		st := strField(rm, "status")
		if st == "rolled_back" {
			rolledBack[strField(rm, "id")] = true
			continue
		}
		if st == "queued" {
			qr := queuedRun(rm)
			view.Queued = append(view.Queued, qr)
			queuedByMsg[qr.MessageID] = len(view.Queued) - 1
		}
	}
	if len(queuedByMsg) > 0 {
		for _, raw := range sliceField(proj, "messages") {
			if mm, ok := raw.(map[string]any); ok {
				if index, ok := queuedByMsg[strField(mm, "id")]; ok {
					view.Queued[index].setMessage(mm)
				}
			}
		}
	}

	if boolField(m, "turnItemsOmitLocalVisible") {
		for _, raw := range sliceField(proj, "visibleTurnItems") {
			if vm, ok := raw.(map[string]any); ok {
				vis := strField(vm, "visibility")
				src := strField(vm, "sourceThreadId")
				if vis == "local" || src == threadID {
					if im := mapField(vm, "item"); im != nil {
						if it, keep := ParseTurnItem(im); keep && !rolledBack[it.RunID] {
							view.Items = append(view.Items, it)
						}
					}
				}
			}
		}
	}
	for _, raw := range sliceField(proj, "turnItems") {
		if im, ok := raw.(map[string]any); ok {
			if it, keep := ParseTurnItem(im); keep && !rolledBack[it.RunID] {
				view.Items = append(view.Items, it)
			}
		}
	}
	for _, raw := range sliceField(proj, "subagents") {
		if sm, ok := raw.(map[string]any); ok {
			sub := ParseSubagent(sm)
			if !rolledBack[sub.RunID] {
				view.Subagents = append(view.Subagents, sub)
			}
		}
	}
	for _, raw := range sliceField(proj, "providerTurns") {
		if pm, ok := raw.(map[string]any); ok {
			if tu := mapField(pm, "tokenUsage"); tu != nil {
				view.Context.UsedTokens = u64Field(tu, "usedTokens")
				if mx := u64Field(tu, "maxTokens"); mx > 0 {
					view.Context.MaxTokens = mx
				}
			}
		}
	}
	return view
}

func (s *ServerSession) handleThreadEvent(threadID string, ev map[string]any) {
	payload := mapField(ev, "payload")
	if payload == nil {
		return
	}
	switch kind := strField(ev, "type"); kind {
	case "run.created", "run.updated", "message.updated":
		if s.cb.OnQueueEvent != nil && (kind != "message.updated" || strField(payload, "role") == "user") {
			s.cb.OnQueueEvent(s.ID, threadID, kind, payload)
		}
	case "turn-item.updated":
		if it, keep := ParseTurnItem(payload); keep && s.cb.OnThreadItem != nil {
			s.cb.OnThreadItem(s.ID, threadID, it)
		}
	case "subagent.updated":
		if s.cb.OnThreadSubagent != nil {
			s.cb.OnThreadSubagent(s.ID, threadID, ParseSubagent(payload))
		}
	case "provider-turn.updated":
		if tu := mapField(payload, "tokenUsage"); tu != nil && s.cb.OnThreadContext != nil {
			s.cb.OnThreadContext(s.ID, threadID, ContextUsage{
				UsedTokens: u64Field(tu, "usedTokens"),
				MaxTokens:  u64Field(tu, "maxTokens"),
			})
		}
	}
}

// FetchAsset retrieves raw bytes of an attachment or html_render asset using assets.createUrl + HTTP GET.
func (s *ServerSession) FetchAsset(ctx context.Context, attachmentID string) ([]byte, string, error) {
	raw, err := s.Call(ctx, "assets.createUrl", map[string]any{
		"resource": map[string]any{
			"_tag":         "attachment",
			"attachmentId": attachmentID,
			"disposition":  "inline",
		},
	})
	if err != nil {
		return nil, "", err
	}
	var res struct {
		RelativeURL string `json:"relativeUrl"`
	}
	if err := json.Unmarshal(raw, &res); err != nil || res.RelativeURL == "" {
		return nil, "", fmt.Errorf("missing relativeUrl in assets.createUrl")
	}
	target := res.RelativeURL
	if strings.HasPrefix(target, "/") {
		target = s.BaseURL + target
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, target, nil)
	if err != nil {
		return nil, "", err
	}
	if s.Token != "" {
		req.Header.Set("Authorization", "Bearer "+s.Token)
	}
	resp, err := s.httpClient.Do(req)
	if err != nil {
		return nil, "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, "", fmt.Errorf("asset fetch status %d", resp.StatusCode)
	}
	data, err := io.ReadAll(io.LimitReader(resp.Body, maxHTTPResponseBytes))
	if err != nil {
		return nil, "", err
	}
	return data, resp.Header.Get("Content-Type"), nil
}

// UploadAttachment requests an upload URL via attachments.createUploadUrl and uploads bytes via HTTP POST.
func (s *ServerSession) UploadAttachment(ctx context.Context, name, mimeType string, data []byte, isImage bool) (*Attachment, error) {
	typ := "file"
	if isImage {
		typ = "image"
	}
	raw, err := s.Call(ctx, "attachments.createUploadUrl", map[string]any{
		"type":      typ,
		"name":      name,
		"mimeType":  mimeType,
		"sizeBytes": len(data),
	})
	if err != nil {
		return nil, err
	}
	var res struct {
		AttachmentID string `json:"attachmentId"`
		ID           string `json:"id"`
		UploadURL    string `json:"uploadUrl"`
		RelativeURL  string `json:"relativeUrl"`
	}
	if err := json.Unmarshal(raw, &res); err != nil {
		return nil, err
	}
	attID := res.AttachmentID
	if attID == "" {
		attID = res.ID
	}
	uploadURL := res.UploadURL
	if uploadURL == "" {
		uploadURL = res.RelativeURL
	}
	if strings.HasPrefix(uploadURL, "/") {
		uploadURL = s.BaseURL + uploadURL
	}
	if uploadURL == "" {
		return nil, fmt.Errorf("server returned empty upload URL")
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, uploadURL, bytes.NewReader(data))
	if err != nil {
		return nil, err
	}
	if mimeType != "" {
		req.Header.Set("Content-Type", mimeType)
	}
	if s.Token != "" {
		req.Header.Set("Authorization", "Bearer "+s.Token)
	}
	// A 50 MB clip can take longer than the timeout of the other requests. ctx bounds it.
	resp, err := (&http.Client{Transport: s.httpClient.Transport}).Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return nil, fmt.Errorf("upload failed with status %d", resp.StatusCode)
	}
	return &Attachment{
		ID:        attID,
		Name:      name,
		MimeType:  mimeType,
		SizeBytes: uint64(len(data)),
		IsImage:   isImage,
	}, nil
}

// FetchThreadHistory retrieves older paginated turn items via HTTP.
func (s *ServerSession) FetchThreadHistory(ctx context.Context, threadID, cursor string) ([]TurnItem, []Subagent, string, bool, error) {
	endpoint := fmt.Sprintf("%s/api/orchestration/threads/%s/history?cursor=%s",
		s.BaseURL, url.PathEscape(threadID), url.QueryEscape(cursor))
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return nil, nil, "", false, err
	}
	req.Header.Set("x-t3-orchestration-protocol", "2")
	if s.Token != "" {
		req.Header.Set("Authorization", "Bearer "+s.Token)
	}
	resp, err := s.httpClient.Do(req)
	if err != nil {
		return nil, nil, "", false, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, nil, "", false, fmt.Errorf("history status %d", resp.StatusCode)
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxHTTPResponseBytes))
	if err != nil {
		return nil, nil, "", false, err
	}
	var m map[string]any
	if err := json.Unmarshal(body, &m); err != nil {
		return nil, nil, "", false, err
	}
	var items []TurnItem
	for _, raw := range sliceField(m, "items") {
		if vm, ok := raw.(map[string]any); ok {
			if im := mapField(vm, "item"); im != nil {
				if it, keep := ParseTurnItem(im); keep {
					items = append(items, it)
				}
			}
		}
	}
	var subs []Subagent
	for _, raw := range sliceField(m, "subagents") {
		if sm, ok := raw.(map[string]any); ok {
			subs = append(subs, ParseSubagent(sm))
		}
	}
	return items, subs, strField(m, "nextCursor"), boolField(m, "hasMoreHistory"), nil
}
