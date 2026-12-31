package t3

import (
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"testing"

	"github.com/coder/websocket"
	"github.com/coder/websocket/wsjson"
	"github.com/tzbk/t4-go/internal/store"
)

type serverEvents struct {
	testEvents
	last AppSnapshot
}

func (s *serverEvents) EmitState(snapshot AppSnapshot) { s.last = snapshot }

func TestRenameServer(t *testing.T) {
	st, err := store.Open(filepath.Join(t.TempDir(), "test.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer st.Close()
	rec := store.ServerRecord{ID: "s", Label: "initial", BaseURL: "http://host", Token: "test", LastShellSeq: 12, LastEventLogID: "log"}
	if err := st.UpsertServer(rec); err != nil {
		t.Fatal(err)
	}
	events := &serverEvents{}
	m := NewManager(st, "", events)
	defer m.Stop()
	m.loadCachedServerData(rec)
	if m.RenameServer("s", "  ") == nil || m.RenameServer("other", "abc") == nil {
		t.Fatal("accepted invalid rename")
	}
	if err := m.RenameServer("s", "  alias  "); err != nil {
		t.Fatal(err)
	}
	if len(events.last.Servers) != 1 || events.last.Servers[0].Label != "alias" {
		t.Fatal(events.last)
	}
	m.callbacks().OnConfig("s", ServerConfig{Label: "host"})
	if m.Snapshot().Servers[0].Label != "alias" {
		t.Fatal("refresh overwrote alias")
	}
	rows, err := st.ListServers()
	if err != nil || len(rows) != 1 || rows[0].Label != "alias" || rows[0].Token != rec.Token || rows[0].LastShellSeq != 12 || rows[0].LastEventLogID != "log" || rows[0].BaseURL != rec.BaseURL {
		t.Fatal("rename failed to preserve server settings", err)
	}
}

func TestReconnectServer(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/api/orchestration/shell":
			_, _ = w.Write([]byte(`{"resumable":true}`))
		case "/api/auth/websocket-ticket":
			_, _ = w.Write([]byte(`{"ticket":"ticket"}`))
		case "/ws":
			c, err := websocket.Accept(w, r, nil)
			if err != nil {
				return
			}
			defer c.CloseNow()
			for {
				var msg map[string]any
				if wsjson.Read(t.Context(), c, &msg) != nil {
					return
				}
				if msg["_tag"] != "Request" {
					continue
				}
				if msg["tag"] == "orchestration.subscribeShell" {
					_ = wsjson.Write(t.Context(), c, map[string]any{"_tag": "Chunk", "requestId": msg["id"], "values": []any{map[string]any{"kind": "synchronized"}}})
					continue
				}
				_ = wsjson.Write(t.Context(), c, map[string]any{"_tag": "Exit", "requestId": msg["id"], "exit": map[string]any{"_tag": "Success", "value": map[string]any{"environment": map[string]any{"serverVersion": "v2"}}}})
			}
		}
	}))
	defer srv.Close()
	m := NewManager(nil, "", nil)
	defer m.Stop()
	m.servers["s"] = ServerInfo{ID: "s", Label: "alias"}
	m.sessions["s"] = NewServerSession("s", "alias", srv.URL, "", SyncCursor{}, m.callbacks())
	for range 2 {
		if err := m.ReconnectServer("s"); err != nil {
			t.Fatal(err)
		}
		snap := m.Snapshot()
		if snap.Servers[0].State != ConnOnline || snap.Configs["s"].Version != "v2" {
			t.Fatal(snap)
		}
	}
	srv.Close()
	if err := m.ReconnectServer("s"); err == nil {
		t.Fatal("reported unreachable host as connected")
	}
}
