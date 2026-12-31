package store

import (
	"path/filepath"
	"testing"
)

func TestStoreRoundTrip(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "t4.db")
	st, err := Open(dbPath)
	if err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer st.Close()

	if err := st.UpsertServer(ServerRecord{
		ID:      "env-1",
		Label:   "MacBook Pro",
		BaseURL: "http://127.0.0.1:3773",
		Token:   "secret-tok",
	}); err != nil {
		t.Fatalf("UpsertServer: %v", err)
	}

	servers, err := st.ListServers()
	if err != nil || len(servers) != 1 {
		t.Fatalf("ListServers: got %d err=%v", len(servers), err)
	}
	if servers[0].Token != "secret-tok" {
		t.Fatalf("expected token preserved, got %q", servers[0].Token)
	}

	if err := st.UpdateServerCursor("env-1", 42, "log-abc"); err != nil {
		t.Fatalf("UpdateServerCursor: %v", err)
	}
	servers, _ = st.ListServers()
	if servers[0].LastShellSeq != 42 || servers[0].LastEventLogID != "log-abc" {
		t.Fatalf("unexpected cursor: %+v", servers[0])
	}

	if err := st.UpsertProject("env-1", "p1", map[string]string{"id": "p1", "title": "t4-go"}); err != nil {
		t.Fatalf("UpsertProject: %v", err)
	}
	projs, err := st.LoadProjectsJSON("env-1")
	if err != nil || len(projs) != 1 {
		t.Fatalf("LoadProjectsJSON: %d err=%v", len(projs), err)
	}

	if err := st.SaveThreadSnapshot("env-1", "t1", 99, "log-abc", map[string]any{"id": "t1"}); err != nil {
		t.Fatalf("SaveThreadSnapshot: %v", err)
	}
	raw, seq, logID, err := st.LoadThreadSnapshotJSON("env-1", "t1")
	if err != nil || seq != 99 || logID != "log-abc" || len(raw) == 0 {
		t.Fatalf("LoadThreadSnapshotJSON: raw=%s seq=%d log=%s err=%v", string(raw), seq, logID, err)
	}

	if err := st.SetPref("theme", "dark"); err != nil {
		t.Fatalf("SetPref: %v", err)
	}
	val, ok, err := st.GetPref("theme")
	if err != nil || !ok || val != "dark" {
		t.Fatalf("GetPref: val=%q ok=%v err=%v", val, ok, err)
	}
}
