package t3

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"
)

func TestParsePairingLink(t *testing.T) {
	l1, err := ParsePairingLink("http://192.168.1.5:3773/pair#token=abc123")
	if err != nil || l1.BaseURL != "http://192.168.1.5:3773" || l1.Token != "abc123" {
		t.Fatalf("unexpected l1: %+v err=%v", l1, err)
	}
	l2, err := ParsePairingLink("https://app.t3.codes/pair?host=https%3A%2F%2Fmac.tail.ts.net&token=xyz")
	if err != nil || l2.BaseURL != "https://mac.tail.ts.net" || l2.Token != "xyz" {
		t.Fatalf("unexpected l2: %+v err=%v", l2, err)
	}
	if _, err := ParsePairingLink("http://localhost:3773/pair"); err == nil {
		t.Fatal("expected error for missing token")
	}
}

func TestApplyTextDeltaUTF16(t *testing.T) {
	// 😀 is 2 UTF-16 code units (surrogate pair)
	got, ok := ApplyTextDeltaUTF16("Hi 😀 ", 6, "world")
	if !ok || got != "Hi 😀 world" {
		t.Fatalf("unexpected delta result: got=%q ok=%v", got, ok)
	}
	// Rewrite from offset 3 (right before emoji)
	got, ok = ApplyTextDeltaUTF16("Hi 😀 ", 3, "T4")
	if !ok || got != "Hi T4" {
		t.Fatalf("unexpected rewrite result: got=%q ok=%v", got, ok)
	}
}

func TestParseHtmlRenderNested(t *testing.T) {
	raw := map[string]any{
		"content": []any{
			map[string]any{
				"text": `{"htmlRender":{"attachmentId":"att-html-1","title":"Benchmark Chart","height":420,"heights":[[400,500],[728,420]]}}`,
			},
		},
	}
	hr := ParseHtmlRender(raw, 0)
	if hr == nil || hr.AttachmentID != "att-html-1" || hr.Title != "Benchmark Chart" || len(hr.Heights) != 2 {
		t.Fatalf("unexpected html render: %+v", hr)
	}
}

func TestMockServerSessionEndToEnd(t *testing.T) {
	var ackMu sync.Mutex
	acks := 0

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/.well-known/t3/environment":
			_ = json.NewEncoder(w).Encode(map[string]any{"environmentId": "env-test", "label": "Test Host"})
		case "/api/auth/websocket-ticket":
			_ = json.NewEncoder(w).Encode(map[string]any{"ticket": "tk-1"})
		case "/api/orchestration/shell":
			_ = json.NewEncoder(w).Encode(map[string]any{
				"snapshotSequence": 5,
				"eventLogId":       "log-1",
				"projects":         []any{map[string]any{"id": "p1", "title": "t4-go", "workspaceRoot": "/code/t4-go"}},
				"threads":          []any{map[string]any{"id": "t1", "projectId": "p1", "title": "Hello T4", "status": "idle", "updatedAt": "2026-12-30T10:00:00Z"}},
			})
		case "/ws":
			c, err := websocket.Accept(w, r, nil)
			if err != nil {
				return
			}
			defer c.Close(websocket.StatusNormalClosure, "")
			ctx := r.Context()
			for {
				_, data, err := c.Read(ctx)
				if err != nil {
					return
				}
				var msg map[string]any
				if json.Unmarshal(data, &msg) != nil {
					continue
				}
				switch strField(msg, "_tag") {
				case "Ack":
					ackMu.Lock()
					acks++
					ackMu.Unlock()
				case "Request":
					reqID := strField(msg, "id")
					switch strField(msg, "tag") {
					case "orchestration.subscribeShell":
						frame, _ := json.Marshal(map[string]any{
							"_tag":      "Chunk",
							"requestId": reqID,
							"values": []any{
								map[string]any{"kind": "synchronized", "throughSequence": 5, "eventLogId": "log-1"},
							},
						})
						_ = c.Write(ctx, websocket.MessageText, frame)
					case "server.getConfig":
						frame, _ := json.Marshal(map[string]any{
							"_tag":      "Exit",
							"requestId": reqID,
							"exit": map[string]any{
								"_tag": "Success",
								"value": map[string]any{
									"environment": map[string]any{"label": "Test Host", "serverVersion": "0.99.0"},
									"providers": []any{
										map[string]any{
											"instanceId":  "antigravity",
											"driver":      "antigravity",
											"displayName": "Antigravity",
											"enabled":     true,
											"status":      "ready",
											"models":      []any{map[string]any{"slug": "gemini-4-neon", "name": "Gemini Neon", "isDefault": true}},
										},
									},
								},
							},
						})
						_ = c.Write(ctx, websocket.MessageText, frame)
					case "server.getHostResources":
						frame, _ := json.Marshal(map[string]any{
							"_tag":      "Exit",
							"requestId": reqID,
							"exit":      map[string]any{"_tag": "Success", "value": map[string]any{"cpuCount": 16, "totalMemoryBytes": 34359738368}},
						})
						_ = c.Write(ctx, websocket.MessageText, frame)
					case "orchestration.subscribeThread":
						frame, _ := json.Marshal(map[string]any{
							"_tag":      "Chunk",
							"requestId": reqID,
							"values": []any{
								map[string]any{
									"kind":             "snapshot",
									"snapshotSequence": 10,
									"eventLogId":       "log-1",
									"projection": map[string]any{
										"turnItems": []any{
											map[string]any{"id": "i1", "ordinal": 1, "type": "assistant_message", "text": "Hi "},
										},
									},
								},
								map[string]any{"kind": "text-delta", "mirrorItemId": "i1", "offset": 3, "chunk": "T4!"},
							},
						})
						_ = c.Write(ctx, websocket.MessageText, frame)
					case "orchestration.dispatchCommand":
						frame, _ := json.Marshal(map[string]any{
							"_tag":      "Exit",
							"requestId": reqID,
							"exit":      map[string]any{"_tag": "Success", "value": map[string]any{"ok": true}},
						})
						_ = c.Write(ctx, websocket.MessageText, frame)
					}
				}
			}
		default:
			http.NotFound(w, r)
		}
	}))
	defer srv.Close()

	onlineCh := make(chan struct{}, 1)
	deltaCh := make(chan string, 1)
	snapCh := make(chan ThreadView, 1)

	sess := NewServerSession("env-test", "Test Host", srv.URL, "tok", SyncCursor{}, SessionCallbacks{
		OnStateChange: func(_ string, st ConnectionState, _ string) {
			if st == ConnOnline {
				select {
				case onlineCh <- struct{}{}:
				default:
				}
			}
		},
		OnThreadSnapshot: func(_ string, view ThreadView, _ SyncCursor) {
			select {
			case snapCh <- view:
			default:
			}
		},
		OnThreadTextDelta: func(_, _, _ string, offset int, chunk string) {
			if offset == 3 && chunk == "T4!" {
				select {
				case deltaCh <- chunk:
				default:
				}
			}
		},
	})

	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	sess.Start(ctx)
	defer sess.Stop()

	select {
	case <-onlineCh:
	case <-ctx.Done():
		t.Fatal("timed out waiting for session online")
	}

	if err := sess.WatchThread(ctx, "t1", SyncCursor{}); err != nil {
		t.Fatalf("WatchThread: %v", err)
	}
	select {
	case tv := <-snapCh:
		if len(tv.Items) != 1 || tv.Items[0].Text != "Hi " {
			t.Fatalf("unexpected thread snapshot: %+v", tv)
		}
	case <-ctx.Done():
		t.Fatal("timed out waiting for thread snapshot")
	}
	select {
	case <-deltaCh:
	case <-ctx.Done():
		t.Fatal("timed out waiting for text-delta")
	}

	if _, err := sess.Call(ctx, "orchestration.dispatchCommand", BuildMessageDispatch(DispatchMessageInput{
		CommandID: "c1", ThreadID: "t1", MessageID: "m1", Text: "ping",
	})); err != nil {
		t.Fatalf("dispatchCommand failed: %v", err)
	}

	ackMu.Lock()
	gotAcks := acks
	ackMu.Unlock()
	if gotAcks < 2 {
		t.Fatalf("expected at least 2 Effect-RPC Acks, got %d", gotAcks)
	}
}

func TestNormalizeBaseURL(t *testing.T) {
	u, err := NormalizeBaseURL("https://example.com:8443/some/path?x=1")
	if err != nil || !strings.EqualFold(u, "https://example.com:8443") {
		t.Fatalf("unexpected base url: %q err=%v", u, err)
	}
}

func TestCheckForUpdatesSemver(t *testing.T) {
	for _, tc := range []struct {
		current, latest string
		newer           bool
	}{
		{"0.1.0", "v0.1.1", true},
		{"0.1.0", "0.1.0+build.3", false},
		{"0.1.0", "v0.1.0-rc.1", false},
		{"0.1.0", "0.0.99", false},
		{"1.9.0", "v1.10.0", true},
		{"1.0.0-rc.2", "1.0.0-rc.10", true},
		{"1.0.0-rc", "1.0.0", true},
		{"1.0.0-1", "1.0.0-beta", true},
		{"1.0.0-beta", "1.0.0-beta.1", true},
	} {
		if got, err := NewerRelease(tc.current, tc.latest); err != nil || got != tc.newer {
			t.Errorf("%v: got %v, %v", tc, got, err)
		}
	}
	for _, invalid := range []string{"", "latest", "1.0", "01.2.3", "1.0.0-01"} {
		if _, err := NewerRelease("0.1.0", invalid); err == nil {
			t.Errorf("accepted %q", invalid)
		}
	}
}

func TestProviderConfiguration(t *testing.T) {
	instance := map[string]any{"driver": "codex", "config": map[string]any{"binaryPath": "/opt/codex", "args": []any{"--foo"}}, "environment": []any{map[string]any{"name": "EXAMPLE", "value": "x", "sensitive": true}}}
	cfg := ParseServerConfig("s", map[string]any{
		"settings": map[string]any{"providerInstances": map[string]any{"test": instance}},
		"providers": []any{
			map[string]any{"instanceId": "test", "driver": "codex", "status": "ready", "auth": map[string]any{"status": "authenticated"}},
			map[string]any{"instanceId": "missing", "driver": "claudeAgent", "status": "not_installed"},
			map[string]any{"instanceId": "absent", "driver": "muse", "installed": false},
		},
	})
	if len(cfg.Providers) != 3 || cfg.Providers[1].Installed || cfg.Providers[2].Installed {
		t.Fatal(cfg.Providers)
	}
	p := cfg.Providers[0]
	if !p.Installed || p.AuthStatus != "authenticated" || p.Config["binaryPath"] != "/opt/codex" || len(p.Environment) != 1 || p.Environment[0]["name"] != "EXAMPLE" || p.Environment[0]["sensitive"] != true {
		t.Fatal(p)
	}
}

func TestParseThreadShellSubagentFiltering(t *testing.T) {
	cases := []struct {
		name string
		raw  map[string]any
		want bool
	}{
		{
			name: "normal thread",
			raw:  map[string]any{"id": "t-1", "projectId": "p1", "title": "Normal"},
			want: false,
		},
		{
			name: "delegatedFrom object",
			raw: map[string]any{
				"id":            "t-2",
				"projectId":     "p1",
				"title":         "Opus Reviewer",
				"delegatedFrom": map[string]any{"threadId": "t-1"},
			},
			want: true,
		},
		{
			name: "delegated-task id prefix",
			raw:  map[string]any{"id": "thread:delegated-task:abc123", "projectId": "p1", "title": "Child"},
			want: true,
		},
		{
			name: "creationSource subagent",
			raw:  map[string]any{"id": "t-3", "projectId": "p1", "title": "Helper", "creationSource": "subagent"},
			want: true,
		},
		{
			name: "departed handoff",
			raw: map[string]any{
				"id":        "t-4",
				"projectId": "p1",
				"title":     "Moved",
				"handoff":   map[string]any{"state": "departed"},
			},
			want: true,
		},
	}
	for _, tc := range cases {
		th := ParseThread("srv-1", tc.raw)
		if th.Hidden != tc.want {
			t.Errorf("%s: Hidden=%v, want %v", tc.name, th.Hidden, tc.want)
		}
		if tc.name != "departed handoff" && th.IsSubagent != tc.want {
			t.Errorf("%s: IsSubagent=%v, want %v", tc.name, th.IsSubagent, tc.want)
		}
	}
}
