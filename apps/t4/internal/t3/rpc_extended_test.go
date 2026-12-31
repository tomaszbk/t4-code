package t3

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"
	"github.com/coder/websocket/wsjson"
)

func TestThreadCommands(t *testing.T) {
	for _, kind := range []string{"thread.unsettle", "thread.unsnooze", "thread.settle", "thread.unarchive", "thread.delete"} {
		cmd := threadCommand(kind, "th", nil)
		if cmd["threadId"] != "th" || cmd["type"] != kind || strField(cmd, "commandId") == "" {
			t.Fatal(cmd)
		}
		needsReason := kind == "thread.unsettle" || kind == "thread.unsnooze"
		if (cmd["reason"] == "user") != needsReason {
			t.Fatal(cmd)
		}
	}
	fork := forkCommand("old", "new", "run", "copy")
	if fork["sourceThreadId"] != "old" || fork["targetThreadId"] != "new" || fork["type"] != "thread.fork" || mapField(fork, "sourcePoint")["runId"] != "run" || fork["threadId"] != nil {
		t.Fatal(fork)
	}
	if got, _ := json.Marshal(mcpPatch("", "local", nil)); string(got) != `{"mcpServers":{"local":null}}` {
		t.Fatal(string(got))
	}
	if got := mcpPatch("project", "local", nil); mapField(got, "removeProjectMcpServer")["projectId"] != "project" {
		t.Fatal(got)
	}
}

func TestSettingsProviderAllowlist(t *testing.T) {
	providers := []any{}
	for _, driver := range []string{"antigravity", "codex", "claudeAgent", "muse", "pi", "kiro", "cursor", "opencode", "githubCopilot", "fx", "other"} {
		providers = append(providers, map[string]any{"instanceId": driver, "driver": driver})
	}
	instances := map[string]any{}
	for _, id := range []string{"local", "registry", "bundled"} {
		providers = append(providers, map[string]any{"instanceId": id, "driver": "acpRegistry"})
		config := map[string]any{"source": "local"}
		if id == "registry" {
			config["source"] = "registry"
		}
		if id == "bundled" {
			config["agentId"] = "agent"
		}
		instances[id] = map[string]any{"driver": "acpRegistry", "config": config}
	}
	settings := map[string]any{"providerInstances": instances, "defaultModelSelection": map[string]any{"instanceId": "cursor", "model": "blocked"}}
	cfg := ParseServerConfig("server", map[string]any{"providers": providers, "sparseSettings": map[string]any{"settings": settings}})
	if len(cfg.Providers) != 5 || cfg.DefaultModel != nil {
		t.Fatal(cfg)
	}
	for i, want := range []string{"antigravity", "codex", "claudeAgent", "muse", "local"} {
		if cfg.Providers[i].InstanceID != want {
			t.Fatal(cfg.Providers)
		}
	}
}

func TestRPCCommandsAndStreams(t *testing.T) {
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	requests := make(chan map[string]any, 32)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		c, err := websocket.Accept(w, r, nil)
		if err != nil {
			return
		}
		defer c.CloseNow()
		rolledBack := false
		for {
			var msg map[string]any
			if wsjson.Read(ctx, c, &msg) != nil {
				return
			}
			requests <- msg
			if msg["_tag"] != "Request" {
				continue
			}
			var result any
			chunk := func(values ...any) {
				_ = wsjson.Write(ctx, c, map[string]any{"_tag": "Chunk", "requestId": msg["id"], "values": values})
			}
			switch msg["tag"] {
			case "scheduledTasks.subscribe":
				chunk(map[string]any{"tasks": []any{map[string]any{"id": "job"}}})
				continue
			case "git.runStackedAction":
				chunk(map[string]any{"kind": "action_started"}, map[string]any{"kind": "action_finished", "result": map[string]any{"ok": true}})
			case "terminal.attach":
				chunk(map[string]any{"type": "snapshot", "snapshot": map[string]any{"history": "prior"}}, map[string]any{"type": "output", "data": "next"})
				continue
			case "server.getConfig":
				result = map[string]any{
					"providers": []any{map[string]any{"instanceId": "bad", "driver": "cursor"}},
					"settings":  map[string]any{"providerInstances": map[string]any{"codex": map[string]any{"driver": "codex", "config": map[string]any{"binaryPath": "cli", "args": []any{"old"}}}}},
				}
			case "vcs.refreshStatus":
				result = map[string]any{"isRepo": true, "refName": "main", "aheadCount": 3, "behindCount": 1, "workingTree": map[string]any{"insertions": 9, "deletions": 4, "files": []any{map[string]any{"path": "a.go"}}}}
			case "vcs.listRefs":
				result = map[string]any{"refs": []any{map[string]any{"name": "main"}, "next"}}
			case "vcs.revert":
				_ = wsjson.Write(ctx, c, map[string]any{"_tag": "Exit", "requestId": msg["id"], "exit": map[string]any{"_tag": "Failure", "cause": map[string]any{"error": map[string]any{"message": "unknown method"}}}})
				continue
			case "orchestration.getThreadProjection":
				status := "completed"
				if rolledBack {
					status = "rolled_back"
				}
				result = map[string]any{
					"subagents":        []any{map[string]any{"id": "node", "runId": "r", "nativeTaskRef": map[string]any{"nativeId": "task"}}},
					"runs":             []any{map[string]any{"id": "r", "ordinal": 2, "status": status}},
					"checkpointScopes": []any{map[string]any{"id": "repo", "repositoryPath": "nested"}},
					"checkpoints": []any{
						map[string]any{"scopeId": "root", "id": "prior", "appRunOrdinal": 1},
						map[string]any{"scopeId": "root", "id": "current", "appRunOrdinal": 2},
						map[string]any{"scopeId": "repo", "id": "skip", "appRunOrdinal": 1},
					},
				}
			case "orchestration.dispatchCommand":
				if mapField(msg, "payload")["type"] == "checkpoint.rollback" {
					rolledBack = true
				}
			case "provider.auth.start":
				result = map[string]any{"flowId": "flow", "interaction": map[string]any{"id": "prompt", "type": "terminal"}}
			case "filesystem.browse":
				result = map[string]any{"parentPath": "/home/dev", "entries": []any{map[string]any{"name": "src", "fullPath": "/home/dev/src"}}}
			}
			if wsjson.Write(ctx, c, map[string]any{"_tag": "Exit", "requestId": msg["id"], "exit": map[string]any{"_tag": "Success", "value": result}}) != nil {
				return
			}
		}
	}))
	defer srv.Close()
	events := &testEvents{terminals: make(chan TerminalEvent, 8)}
	m := NewManager(nil, "", events)
	defer m.Stop()
	s := NewServerSession("server", "", "", "", SyncCursor{}, m.callbacks())
	conn, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(srv.URL, "http"), nil)
	if err != nil {
		t.Fatal(err)
	}
	s.conn = conn
	m.sessions["server"] = s
	s.wg.Go(func() {
		for {
			_, data, err := conn.Read(ctx)
			if err != nil || s.handleFrameBytes(ctx, data) != nil {
				return
			}
		}
	})
	expect := func(tag string) map[string]any {
		t.Helper()
		select {
		case req := <-requests:
			if req["_tag"] != tag && req["tag"] != tag {
				t.Fatalf("expected %q, got %v", tag, req)
			}
			return mapField(req, "payload")
		case <-ctx.Done():
			t.Fatalf("timed out waiting for %s", tag)
			return nil
		}
	}
	m.servers["server"] = ServerInfo{ID: "server"}
	const remoteDir = "/only/on/the/remote/host"
	page, err := m.GetVCSState(ctx, "server", remoteDir, 10, 0)
	if err != nil || !page.IsRemote || page.VCSKind != "git" || page.Branch != "main" || page.Ahead != 3 || page.Behind != 1 || page.Additions != 9 || page.Deletions != 4 || len(page.ChangedFiles) != 1 || page.ChangedFiles[0].Path != "a.go" || len(page.Branches) != 2 || len(page.Commits) != 0 {
		t.Fatal(page, err)
	}
	expect("vcs.refreshStatus")
	expect("vcs.listRefs")
	if err := m.VCSRevertFiles(ctx, "server", remoteDir, []string{"a.go"}); err == nil {
		t.Fatal("expected error reverting files on remote server")
	}
	if err := m.CancelBackgroundTask(ctx, "server", "th", "task"); err != nil {
		t.Fatal(err)
	}
	expect("orchestration.getThreadProjection")
	if body := expect("orchestration.dispatchCommand"); body["type"] != "subagent.stop" || body["subagentId"] != "node" || body["runId"] != "r" {
		t.Fatal(body)
	}
	if err := m.EditUserMessage(ctx, "server", "th", "r", "replacement", nil); err != nil {
		t.Fatal(err)
	}
	expect("orchestration.getThreadProjection")
	if body := expect("orchestration.dispatchCommand"); body["type"] != "checkpoint.rollback" || body["checkpointId"] != "prior" || body["scopeId"] != "root" || body["restoreFiles"] != false {
		t.Fatal(body)
	}
	expect("orchestration.getThreadProjection")
	if body := expect("orchestration.dispatchCommand"); body["type"] != "message.dispatch" || body["text"] != "replacement" {
		t.Fatal(body)
	}
	if _, err := m.StartProviderInstall(ctx, "server", "test", "codex"); err != nil {
		t.Fatal(err)
	}
	if body := expect("provider.install.start"); body["instanceId"] != "test" || body["provider"] != "codex" {
		t.Fatal(body)
	}
	state, err := m.StartProviderAuth(ctx, "server", "test", "codex", "")
	if err != nil || state["sessionId"] != "flow" {
		t.Fatal(state, err)
	}
	if body := expect("provider.auth.start"); body["method"] != nil {
		t.Fatal(body)
	}
	if _, err := m.RespondProviderAuth(ctx, "server", "flow", "answer"); err != nil {
		t.Fatal(err)
	}
	if body := expect("provider.auth.respond"); body["interactionId"] != "prompt" || mapField(body, "response")["data"] != "answer" {
		t.Fatal(body)
	}
	patch := map[string]any{"config": map[string]any{"args": []any{"new"}, "hiddenModels": []any{"hidden"}}, "environment": []any{map[string]any{"name": "FLAG", "value": "on", "sensitive": false}}}
	if _, err := m.UpdateProvider(ctx, "server", "codex", patch); err != nil {
		t.Fatal(err)
	}
	expect("server.getConfig")
	instance := mapField(mapField(expect("server.updateSettings"), "providerInstanceMutation"), "instance")
	config := mapField(instance, "config")
	if config["binaryPath"] != "cli" || sliceField(config, "args")[0] != "new" || len(sliceField(config, "hiddenModels")) != 1 || len(sliceField(instance, "environment")) != 1 {
		t.Fatal(instance)
	}
	expect("server.getConfig")
	if err := m.PromoteQueuedToSteer(ctx, "server", "th", "q", "r"); err != nil {
		t.Fatal(err)
	}
	if body := expect("orchestration.dispatchCommand"); body["type"] != "queued-message.promote-to-steer" || body["targetRunId"] != "r" || body["queuedRunId"] != "q" {
		t.Fatal(body)
	}
	if err := m.EditQueuedRun(ctx, "server", "th", "q", "hello", nil); err != nil {
		t.Fatal(err)
	}
	if body := expect("orchestration.dispatchCommand"); body["type"] != "queued-run.edit" || body["attachments"] == nil {
		t.Fatal(body)
	}
	if _, err := m.UpdateProvider(ctx, "server", "bad", map[string]any{"driver": "codex"}); err == nil {
		t.Fatal("updated disallowed instance")
	}
	expect("server.getConfig")
	if result, err := m.ListDirectory(ctx, "server", ""); err != nil || result["parentPath"] != "/home/dev" {
		t.Fatal(result, err)
	}
	if body := expect("filesystem.browse"); body["partialPath"] != "~/" {
		t.Fatal(body)
	}
	if id, err := m.CreateProject(ctx, "server", "Project", "/repo", true); err != nil || id == "" {
		t.Fatal(id, err)
	}
	if body := expect("projects.mutate"); body["type"] != "project.create" || body["workspaceRoot"] != "/repo" || body["createWorkspaceRootIfMissing"] != true {
		t.Fatal(body)
	}
	if res, err := m.ListScheduledTasks(ctx, "server"); err != nil || len(sliceField(res, "tasks")) != 1 {
		t.Fatal(res, err)
	}
	expect("scheduledTasks.subscribe")
	expect("Ack")
	expect("Interrupt")
	if res, err := m.GitRunStackedAction(ctx, "server", "/repo", "commit", "title", []string{"file"}); err != nil || !boolField(res, "ok") {
		t.Fatal(res, err)
	}
	if body := expect("git.runStackedAction"); body["commitMessage"] != "title" || strField(body, "actionId") == "" {
		t.Fatal(body)
	}
	expect("Ack")
	if err := m.TerminalAttach(ctx, "server", "th", "term"); err != nil {
		t.Fatal(err)
	}
	expect("terminal.attach")
	expect("Ack")
	for _, kind := range []string{"snapshot", "output"} {
		select {
		case ev := <-events.terminals:
			if ev.Type != kind || ev.ServerID != "server" || ev.ThreadID != "th" || ev.TerminalID != "term" || (kind == "output" && ev.Data != "next") {
				t.Fatal(ev)
			}
		case <-ctx.Done():
			t.Fatal("no terminal event")
		}
	}
	if err := m.TerminalClose(ctx, "server", "th", "term"); err != nil {
		t.Fatal(err)
	}
	expect("terminal.close")
	expect("Interrupt")
}

func TestQueuedRunUpdates(t *testing.T) {
	s := NewServerSession("s", "", "", "", SyncCursor{}, SessionCallbacks{})
	view := s.parseThreadProjection("t", map[string]any{"projection": map[string]any{
		"runs":     []any{map[string]any{"id": "r1", "userMessageId": "m1", "status": "queued"}, map[string]any{"id": "r2", "userMessageId": "m2", "status": "queued"}},
		"messages": []any{map[string]any{"id": "m1", "text": "first"}, map[string]any{"id": "m2", "text": "second"}},
	}})
	if len(view.Queued) != 2 || view.Queued[0].Text != "first" || view.Queued[1].Text != "second" {
		t.Fatal(view.Queued)
	}
	initial := view.Queued
	view.updateQueue("message.updated", map[string]any{"id": "m1", "text": "edited"})
	view.updateQueue("run.updated", map[string]any{"id": "r2", "status": "running"})
	if len(view.Queued) != 1 || view.Queued[0].Text != "edited" || initial[0].Text != "first" {
		t.Fatal(view.Queued)
	}
}
