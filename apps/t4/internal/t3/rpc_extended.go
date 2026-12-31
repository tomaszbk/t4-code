package t3

import (
	"context"
	"encoding/json"
	"fmt"
	"maps"
	"slices"
	"sort"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/tzbk/t4-go/internal/ssh"
)

// Decode object replies once, including the void Exit used by PTY controls.
func (m *Manager) rpc(ctx context.Context, serverID, method string, payload any) (map[string]any, error) {
	sess, err := m.session(serverID)
	if err != nil {
		return nil, err
	}
	raw, err := sess.Call(ctx, method, payload)
	if err != nil {
		return nil, err
	}
	var result map[string]any
	if len(raw) > 0 {
		if err = json.Unmarshal(raw, &result); err != nil {
			return nil, fmt.Errorf("%s response: %w", method, err)
		}
	}
	return result, nil
}

func threadCommand(kind, threadID string, fields map[string]any) map[string]any {
	body := map[string]any{"commandId": uuid.NewString(), "type": kind, "threadId": threadID}
	if kind == "thread.unsettle" || kind == "thread.unsnooze" {
		body["reason"] = "user"
	}
	maps.Copy(body, fields)
	return body
}

func (m *Manager) dispatch(ctx context.Context, serverID string, body map[string]any) error {
	s, err := m.session(serverID)
	if err != nil {
		return err
	}
	_, err = s.Call(ctx, "orchestration.dispatchCommand", body)
	return err
}

func (m *Manager) SettleThread(ctx context.Context, serverID, threadID string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.settle", threadID, nil))
}

func (m *Manager) UnsettleThread(ctx context.Context, serverID, threadID string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.unsettle", threadID, nil))
}

func (m *Manager) SnoozeThread(ctx context.Context, serverID, threadID, untilISO string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.snooze", threadID, map[string]any{"snoozedUntil": untilISO}))
}

func (m *Manager) UnsnoozeThread(ctx context.Context, serverID, threadID string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.unsnooze", threadID, nil))
}

func (m *Manager) ArchiveThread(ctx context.Context, serverID, threadID string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.archive", threadID, nil))
}

func (m *Manager) UnarchiveThread(ctx context.Context, serverID, threadID string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.unarchive", threadID, nil))
}

func (m *Manager) DeleteThread(ctx context.Context, serverID, threadID string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.delete", threadID, nil))
}

func (m *Manager) RenameThread(ctx context.Context, serverID, threadID, title string) error {
	return m.dispatch(ctx, serverID, threadCommand("thread.metadata.update", threadID, map[string]any{"title": title}))
}

func (m *Manager) CancelQueuedRun(ctx context.Context, serverID, threadID, runID string) error {
	return m.dispatch(ctx, serverID, threadCommand("queued-run.cancel", threadID, map[string]any{"runId": runID}))
}

func (m *Manager) StartQueuedRun(ctx context.Context, serverID, threadID, runID string) error {
	return m.dispatch(ctx, serverID, threadCommand("queued-run.start", threadID, map[string]any{"runId": runID}))
}

func (m *Manager) PromoteQueuedToSteer(ctx context.Context, serverID, threadID, queuedRunID, targetRunID string) error {
	return m.dispatch(ctx, serverID, threadCommand("queued-message.promote-to-steer", threadID, map[string]any{"queuedRunId": queuedRunID, "targetRunId": targetRunID}))
}

func (m *Manager) PinThread(ctx context.Context, serverID, threadID string, pinned bool) error {
	kind := "thread.pin"
	if !pinned {
		kind = "thread.unpin"
	}
	return m.dispatch(ctx, serverID, threadCommand(kind, threadID, nil))
}

func forkCommand(source, target, runID, title string) map[string]any {
	return map[string]any{
		"type": "thread.fork", "commandId": uuid.NewString(), "createdBy": "user", "creationSource": "web", "interactionMode": "default",
		"sourceThreadId": source, "targetThreadId": target, "sourcePoint": map[string]any{"type": "run", "runId": runID}, "title": title,
	}
}

func (m *Manager) ForkThread(ctx context.Context, serverID, threadID, runID, title string) (string, error) {
	target := uuid.NewString()
	if err := m.dispatch(ctx, serverID, forkCommand(threadID, target, runID, title)); err != nil {
		return "", err
	}
	return target, nil
}

func (m *Manager) EditQueuedRun(ctx context.Context, serverID, threadID, runID, text string, attachments []Attachment) error {
	return m.dispatch(ctx, serverID, threadCommand("queued-run.edit", threadID, map[string]any{"runId": runID, "text": text, "attachments": encodeAttachments(attachments)}))
}

func (m *Manager) GetTurnItemOutput(ctx context.Context, serverID, threadID, itemID string) (string, error) {
	result, err := m.rpc(ctx, serverID, "orchestration.getTurnItem", map[string]any{"threadId": threadID, "itemId": itemID})
	if err != nil {
		return "", err
	}
	item := mapField(result, "item")
	if item == nil || boolField(item, "outputExpired") || boolField(item, "outputOmitted") {
		return "", fmt.Errorf("item output unavailable")
	}
	if out := item["output"]; out != nil {
		return fullOutputText(out), nil
	}
	parsed, _ := ParseTurnItem(item)
	return parsed.Output, nil
}

func (m *Manager) ListArchivedThreads(ctx context.Context, serverID string) ([]Thread, error) {
	res, err := m.rpc(ctx, serverID, "orchestration.getArchivedShellSnapshot", map[string]any{})
	if err != nil {
		return nil, err
	}
	threads := []Thread{}
	for _, v := range sliceField(res, "threads") {
		if th, ok := v.(map[string]any); ok {
			threads = append(threads, ParseThread(serverID, th))
		}
	}
	return threads, nil
}

// An ACP registry listing is not a custom local ACP executable.
func allowedProvider(driver string, instance map[string]any) bool {
	if existing := strField(instance, "driver"); existing != "" && existing != driver {
		return false
	}
	switch driver {
	case "codex", "claudeAgent", "antigravity", "muse":
		return true
	case "acpRegistry":
		cfg := mapField(instance, "config")
		return strField(cfg, "source") == "local" && strings.TrimSpace(strField(cfg, "agentId")) == ""
	}
	return false
}

func (m *Manager) reloadProviders(ctx context.Context, serverID string) ([]Provider, error) {
	cfg, err := m.rpc(ctx, serverID, "server.getConfig", map[string]any{})
	if err != nil {
		return nil, err
	}
	parsed := ParseServerConfig(serverID, cfg)
	m.callbacks().OnConfig(serverID, parsed)
	return parsed.Providers, nil
}

func (m *Manager) RefreshProviders(ctx context.Context, serverID string) ([]Provider, error) {
	if _, err := m.rpc(ctx, serverID, "server.refreshProviders", map[string]any{"refreshModels": true, "reloadSecrets": true}); err != nil {
		return nil, err
	}
	// Refresh replies lack instance settings needed to distinguish custom ACP.
	return m.reloadProviders(ctx, serverID)
}

// UpdateProvider accepts an instance settings patch. A targetVersion alone
// requests the distinct T3 binary update operation.
func (m *Manager) UpdateProvider(ctx context.Context, serverID, instanceID string, patch map[string]any) ([]Provider, error) {
	if strings.TrimSpace(instanceID) == "" {
		return nil, fmt.Errorf("missing provider instance ID")
	}
	cfg, err := m.rpc(ctx, serverID, "server.getConfig", map[string]any{})
	if err != nil {
		return nil, err
	}
	instance := mapField(mapField(configSettings(cfg), "providerInstances"), instanceID)
	driver := strField(instance, "driver")
	for _, raw := range sliceField(cfg, "providers") {
		pm, _ := raw.(map[string]any)
		if strField(pm, "instanceId") == instanceID {
			driver = strField(pm, "driver")
			break
		}
	}
	if driver != "" && !allowedProvider(driver, instance) {
		return nil, fmt.Errorf("provider instance is unavailable")
	}
	if version, ok := patch["targetVersion"].(string); ok {
		if driver == "" || len(patch) != 1 {
			return nil, fmt.Errorf("invalid provider update")
		}
		payload := map[string]any{"provider": driver, "instanceId": instanceID}
		if version != "" {
			payload["targetVersion"] = version
		}
		_, err = m.rpc(ctx, serverID, "server.updateProvider", payload)
	} else {
		op := "upsert"
		if driver == "" {
			op = "create"
			driver = strField(patch, "driver")
		}
		if instance == nil {
			instance = map[string]any{}
		}
		instance["driver"] = driver
		// Merge driver settings by key. The environment is a sibling array:
		// omit it to preserve variables or supply the full list (including []).
		if config := mapField(patch, "config"); config != nil {
			if prev := mapField(instance, "config"); prev != nil {
				maps.Copy(prev, config)
				patch = maps.Clone(patch)
				patch["config"] = prev
			}
		}
		maps.Copy(instance, patch)
		if !allowedProvider(driver, instance) || strField(instance, "driver") != driver {
			return nil, fmt.Errorf("invalid or unsupported provider")
		}
		mutation := map[string]any{"operation": op, "instanceId": instanceID, "instance": instance}
		_, err = m.rpc(ctx, serverID, "server.updateSettings", map[string]any{"patch": map[string]any{}, "providerInstanceMutation": mutation})
	}
	if err != nil {
		return nil, err
	}
	return m.reloadProviders(ctx, serverID)
}

func mcpScope(projectID string) map[string]any {
	payload := map[string]any{}
	if projectID != "" {
		payload["projectId"] = projectID
	}
	return payload
}

func (m *Manager) ListMCPServers(ctx context.Context, serverID, projectID string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "mcpGateway.servers", mcpScope(projectID))
}

func mcpPatch(projectID, name string, server map[string]any) map[string]any {
	if projectID == "" {
		return map[string]any{"mcpServers": map[string]any{name: server}}
	}
	entry := map[string]any{"projectId": projectID, "name": name}
	if server == nil {
		return map[string]any{"removeProjectMcpServer": entry}
	}
	entry["server"] = server
	return map[string]any{"setProjectMcpServer": entry}
}

func (m *Manager) UpsertMCPServer(ctx context.Context, serverID, projectID, name string, server map[string]any) error {
	if len(server) == 0 {
		return fmt.Errorf("missing MCP configuration")
	}
	_, err := m.rpc(ctx, serverID, "server.updateSettings", map[string]any{"patch": mcpPatch(projectID, name, server)})
	return err
}
func (m *Manager) DeleteMCPServer(ctx context.Context, serverID, projectID, name string) error {
	_, err := m.rpc(ctx, serverID, "server.updateSettings", map[string]any{"patch": mcpPatch(projectID, name, nil)})
	return err
}
func (m *Manager) StartMCPOAuth(ctx context.Context, serverID, projectID, name string) (map[string]any, error) {
	payload := mcpScope(projectID)
	payload["server"] = name
	return m.rpc(ctx, serverID, "mcpGateway.signIn.start", payload)
}

func (m *Manager) GetUsageSummary(ctx context.Context, serverID, sinceDay, untilDay, timeZone string) (map[string]any, error) {
	result, err := m.rpc(ctx, serverID, "server.getUsageSummary", map[string]any{"sinceDay": sinceDay, "untilDay": untilDay, "timeZone": timeZone})
	if err != nil {
		return nil, err
	}
	for _, key := range []string{"buckets", "sources", "accessRequests"} {
		if _, ok := result[key]; !ok {
			continue
		}
		keep := []any{}
		for _, v := range sliceField(result, key) {
			row, _ := v.(map[string]any)
			if key == "sources" {
				row = mapField(row, "fingerprint")
			}
			driver := strField(row, "provider")
			if driver == "claude" {
				driver = "claudeAgent"
			}
			if allowedProvider(driver, row) {
				keep = append(keep, v)
			}
		}
		result[key] = keep
	}
	return result, nil
}

func (m *Manager) ListScheduledTasks(ctx context.Context, serverID string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "scheduledTasks.subscribe", map[string]any{})
}
func (m *Manager) UpsertScheduledTask(ctx context.Context, serverID string, task map[string]any) (map[string]any, error) {
	return m.rpc(ctx, serverID, "scheduledTasks.upsert", task)
}
func (m *Manager) ToggleScheduledTask(ctx context.Context, serverID, taskID string, enabled bool) (map[string]any, error) {
	return m.rpc(ctx, serverID, "scheduledTasks.setEnabled", map[string]any{"id": taskID, "enabled": enabled})
}
func (m *Manager) RunScheduledTaskNow(ctx context.Context, serverID, taskID string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "scheduledTasks.runNow", map[string]any{"id": taskID})
}
func (m *Manager) DeleteScheduledTask(ctx context.Context, serverID, taskID string) error {
	_, err := m.rpc(ctx, serverID, "scheduledTasks.delete", map[string]any{"id": taskID})
	return err
}
func (m *Manager) ListPeerLinks(ctx context.Context, serverID string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "peerLinks.list", map[string]any{})
}
func (m *Manager) PairPeerLink(ctx context.Context, serverID, environmentID string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "peerLinks.pairClient", map[string]any{"environmentId": environmentID})
}

func (m *Manager) ConnectSSHTunnel(host string, remotePort int) (*ssh.Tunnel, error) {
	return m.tunnels.Open(host, remotePort)
}

func queuedRun(run map[string]any) QueuedRun {
	position := u64Field(run, "queuePosition")
	if position == 0 {
		position = u64Field(run, "ordinal")
	}
	return QueuedRun{RunID: strField(run, "id"), MessageID: strField(run, "userMessageId"), Position: position, Held: boolField(run, "queueHeld")}
}

func (q *QueuedRun) setMessage(msg map[string]any) {
	q.Text = strField(msg, "text")
	q.Attachments = ParseAttachments(msg["attachments"])
	q.Automatic = msg["delegatedCompletion"] != nil || msg["notification"] != nil
}

// A run and its message are separate T3 events. Preserve the message on
// position changes and remove the row when a run leaves the queue.
func (m *Manager) applyQueueEvent(serverID, threadID, kind string, payload map[string]any) {
	m.mu.Lock()
	v := m.activeViews[threadKey(serverID, threadID)]
	if v == nil || !v.updateQueue(kind, payload) {
		m.mu.Unlock()
		return
	}
	out := *v
	out.Items = slices.Clone(v.Items)
	out.Subagents = slices.Clone(v.Subagents)
	m.mu.Unlock()
	if m.sink != nil {
		m.sink.EmitThreadView(out)
	}
}

func (v *ThreadView) updateQueue(kind string, payload map[string]any) bool {
	id := strField(payload, "id")
	if id == "" {
		return false
	}
	index := slices.IndexFunc(v.Queued, func(q QueuedRun) bool {
		if kind == "message.updated" {
			return q.MessageID == id
		}
		return q.RunID == id
	})
	if kind == "message.updated" {
		if index < 0 {
			return false
		}
		v.Queued = slices.Clone(v.Queued)
		v.Queued[index].setMessage(payload)
		return true
	}
	if strField(payload, "status") != "queued" {
		if index < 0 {
			return false
		}
		v.Queued = slices.Delete(slices.Clone(v.Queued), index, index+1)
		return true
	}
	q := queuedRun(payload)
	v.Queued = slices.Clone(v.Queued)
	if index < 0 {
		v.Queued = append(v.Queued, q)
	} else {
		old := v.Queued[index]
		if q.MessageID == old.MessageID {
			q.Text, q.Attachments, q.Automatic = old.Text, old.Attachments, old.Automatic
		}
		v.Queued[index] = q
	}
	sort.SliceStable(v.Queued, func(i, j int) bool { return v.Queued[i].Position < v.Queued[j].Position })
	return true
}

// checkpoint.rollback requests an asynchronous rewind. Only send the new
// message once the server confirms the edited run has been rolled back.
func (m *Manager) EditUserMessage(ctx context.Context, serverID, threadID, runID, text string, attachments []Attachment) error {
	if strings.TrimSpace(runID) == "" || (strings.TrimSpace(text) == "" && len(attachments) == 0) {
		return fmt.Errorf("a run and replacement message are required")
	}
	ctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	projection, err := m.rpc(ctx, serverID, "orchestration.getThreadProjection", map[string]any{
		"threadId": threadID, "fields": []string{"runs", "checkpoints", "checkpointScopes"}, "omitCheckpointFiles": true,
	})
	if err != nil {
		return err
	}
	checkpoint := checkpointBeforeRun(projection, runID)
	if checkpoint == nil {
		return fmt.Errorf("no rewind checkpoint available before run %q", runID)
	}
	command := threadCommand("checkpoint.rollback", threadID, map[string]any{
		"scopeId": checkpoint["scopeId"], "checkpointId": checkpoint["id"], "restoreFiles": false,
	})
	if err := m.dispatch(ctx, serverID, command); err != nil {
		return err
	}
	ticker := time.NewTicker(300 * time.Millisecond)
	defer ticker.Stop()
	for {
		current, err := m.rpc(ctx, serverID, "orchestration.getThreadProjection", map[string]any{
			"threadId": threadID, "fields": []string{"runs"},
		})
		if err != nil {
			return fmt.Errorf("checking rewind: %w", err)
		}
		thread := mapField(current, "thread")
		if failure := mapField(thread, "rollbackFailure"); failure["requestId"] == command["commandId"] {
			return fmt.Errorf("rewind failed: %s", strField(failure, "message"))
		}
		for _, raw := range sliceField(current, "runs") {
			run, _ := raw.(map[string]any)
			if run["id"] == runID && run["status"] == "rolled_back" {
				if err := m.SendMessage(ctx, serverID, threadID, text, attachments, nil, "auto"); err != nil {
					return fmt.Errorf("thread rewound but replacement failed: %w", err)
				}
				// Rolled-back items disappear from a fresh thread snapshot.
				if sess, err := m.session(serverID); err == nil {
					sess.mu.Lock()
					watched := sess.watchedThread == threadID
					sess.mu.Unlock()
					if watched {
						_ = sess.WatchThread(ctx, threadID, SyncCursor{})
					}
				}
				return nil
			}
		}
		select {
		case <-ctx.Done():
			return fmt.Errorf("waiting for rewind: %w", ctx.Err())
		case <-ticker.C:
		}
	}
}

func checkpointBeforeRun(projection map[string]any, runID string) map[string]any {
	target := -1
	for _, raw := range sliceField(projection, "runs") {
		run, _ := raw.(map[string]any)
		if run["id"] == runID {
			switch run["status"] {
			case "completed", "interrupted", "failed", "cancelled":
				target = intField(run, "ordinal") - 1
			}
			break
		}
	}
	if target < 0 {
		return nil
	}
	repos := map[string]bool{}
	for _, raw := range sliceField(projection, "checkpointScopes") {
		scope, _ := raw.(map[string]any)
		if scope["repositoryPath"] != nil {
			repos[strField(scope, "id")] = true
		}
	}
	for _, raw := range slices.Backward(sliceField(projection, "checkpoints")) {
		cp, _ := raw.(map[string]any)
		scope := strField(cp, "scopeId")
		if scope == "" || repos[scope] || cp["status"] == "stale" || strField(cp, "id") == "" {
			continue
		}
		if cp["appRunOrdinal"] != nil {
			if intField(cp, "appRunOrdinal") == target {
				return cp
			}
		} else if cp["ordinalWithinScope"] != nil && intField(cp, "ordinalWithinScope") == target && (target == 0 || boolField(cp, "conversationOnly")) {
			return cp
		}
	}
	return nil
}

func (m *Manager) CancelBackgroundTask(ctx context.Context, serverID, threadID, taskID string) error {
	if strings.TrimSpace(taskID) == "" {
		return fmt.Errorf("missing task ID")
	}
	projection, err := m.rpc(ctx, serverID, "orchestration.getThreadProjection", map[string]any{
		"threadId": threadID, "fields": []string{"subagents", "providerThreads"},
	})
	if err != nil {
		return err
	}
	for _, raw := range sliceField(projection, "subagents") {
		agent, _ := raw.(map[string]any)
		if agent["id"] != taskID && strField(mapField(agent, "nativeTaskRef"), "nativeId") != taskID {
			continue
		}
		if agent["workflow"] != nil {
			_, err := m.rpc(ctx, serverID, "orchestration.stopWorkflow", map[string]any{"threadId": threadID, "subagentId": agent["id"]})
			return err
		}
		if strField(agent, "runId") == "" || strField(agent, "id") == "" {
			return fmt.Errorf("task %q has no associated run", taskID)
		}
		return m.dispatch(ctx, serverID, threadCommand("subagent.stop", threadID, map[string]any{"runId": agent["runId"], "subagentId": agent["id"]}))
	}
	return fmt.Errorf("cancelling task %q individually is not supported by T3 server", taskID)
}

func (m *Manager) StartProviderInstall(ctx context.Context, serverID, instanceID, driver string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "provider.install.start", map[string]any{"provider": driver, "instanceId": instanceID})
}

func (m *Manager) StartProviderAuth(ctx context.Context, serverID, instanceID, driver, method string) (map[string]any, error) {
	body := map[string]any{"provider": driver, "instanceId": instanceID}
	if method != "" {
		body["method"], body["methodId"] = method, method
	}
	state, err := m.rpc(ctx, serverID, "provider.auth.start", body)
	if err == nil {
		m.rememberAuthFlow(serverID, instanceID, state)
	}
	return state, err
}

// Current T3 identifies an auth interaction by instance, flow and interaction
// IDs. Retain only routing metadata, never the user's response.
type providerAuthFlow struct {
	instance, id, interaction, kind string
	fields                          []string
}

func (m *Manager) rememberAuthFlow(serverID, instanceID string, state map[string]any) {
	interaction := mapField(state, "interaction")
	flow := providerAuthFlow{instance: instanceID, id: strField(state, "flowId"), interaction: strField(interaction, "id"), kind: strField(interaction, "type")}
	for _, raw := range sliceField(interaction, "fields") {
		field, _ := raw.(map[string]any)
		flow.fields = append(flow.fields, strField(field, "name"))
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.authFlows[serverID] == nil {
		m.authFlows[serverID] = map[string]providerAuthFlow{}
	}
	for id, prev := range m.authFlows[serverID] {
		if prev.instance == instanceID {
			delete(m.authFlows[serverID], id)
		}
	}
	if flow.kind == "" && strField(state, "authorizationUrl") != "" {
		flow.kind = "browser"
	}
	if flow.id != "" && (flow.interaction != "" || flow.kind == "browser") {
		state["sessionId"] = flow.id
		m.authFlows[serverID][flow.id] = flow
	}
}

func (m *Manager) RespondProviderAuth(ctx context.Context, serverID, sessionID, value string) (map[string]any, error) {
	m.mu.RLock()
	flow, ok := m.authFlows[serverID][sessionID]
	m.mu.RUnlock()
	if !ok {
		return m.rpc(ctx, serverID, "provider.auth.respond", map[string]any{"sessionId": sessionID, "value": value})
	}
	method := "provider.auth.respond"
	body := map[string]any{"instanceId": flow.instance, "flowId": flow.id, "interactionId": flow.interaction}
	switch flow.kind {
	case "terminal":
		body["response"] = map[string]any{"type": "terminal", "data": value}
	case "credentials":
		values := map[string]string{}
		if len(flow.fields) == 1 {
			values[flow.fields[0]] = value
		} else if err := json.Unmarshal([]byte(value), &values); err != nil {
			return nil, fmt.Errorf("provide credentials as a JSON object with fields %s", strings.Join(flow.fields, ", "))
		}
		body["response"] = map[string]any{"type": "credentials", "values": values}
	case "browser":
		if value == "accept" || value == "decline" {
			body["response"] = map[string]any{"type": "browser", "action": value}
		} else {
			method = "provider.auth.complete"
			delete(body, "interactionId")
			body["callbackUrl"] = value
		}
	default:
		return nil, fmt.Errorf("provider interaction %q does not accept a text response", flow.kind)
	}
	state, err := m.rpc(ctx, serverID, method, body)
	if err == nil {
		m.rememberAuthFlow(serverID, flow.instance, state)
	}
	return state, err
}
