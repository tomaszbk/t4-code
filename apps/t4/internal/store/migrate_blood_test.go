package store

import (
	"database/sql"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func createBloodDB(t *testing.T, dir string) {
	t.Helper()
	db, err := sql.Open("sqlite", filepath.Join(dir, "t4.db"))
	if err != nil {
		t.Fatalf("open blood db: %v", err)
	}
	defer func() { _ = db.Close() }()
	_, err = db.Exec(`
CREATE TABLE equipos (
	id TEXT PRIMARY KEY,
	direccion TEXT NOT NULL,
	nombre TEXT NOT NULL,
	orden INTEGER NOT NULL
);
INSERT INTO equipos (id, direccion, nombre, orden) VALUES
	('env-local', 'http://127.0.0.1:3773', 'cachyos', 1),
	('env-mbp', 'http://100.112.36.63:3773', 'MacBook Pro', 2),
	('env-air', 'https://relay.example.com', 'MacBook Air', 3);
`)
	if err != nil {
		t.Fatalf("seed blood db: %v", err)
	}
}

func TestImportBloodServersAndMergeCatalog(t *testing.T) {
	dir := t.TempDir()
	createBloodDB(t, dir)
	credDir := filepath.Join(dir, "credenciales")
	if err := os.MkdirAll(credDir, 0o700); err != nil {
		t.Fatalf("mkdir credenciales: %v", err)
	}
	if err := os.WriteFile(filepath.Join(credDir, "env-mbp.ficha"), []byte("tok-mbp\n"), 0o600); err != nil {
		t.Fatalf("write ficha: %v", err)
	}

	st, err := Open(filepath.Join(dir, "t4-go.db"))
	if err != nil {
		t.Fatalf("open store: %v", err)
	}
	defer func() { _ = st.Close() }()

	// Simulate T4 Go having already booted once with only the local server and an empty catalog.
	if err := st.UpsertServer(ServerRecord{
		ID:      "env-local",
		Label:   "cachyos",
		BaseURL: "http://127.0.0.1:3773",
		Token:   "tok-local",
	}); err != nil {
		t.Fatalf("upsert local: %v", err)
	}
	emptyCatalog := `{"schemaVersion":1,"targets":[],"profiles":[],"credentials":[],"remoteDpopTokens":[],"disabledEnvironmentIds":[],"pinnedEnvironmentIds":[]}`
	if err := st.SetPref(prefConnectionCatalog, emptyCatalog); err != nil {
		t.Fatalf("set empty catalog: %v", err)
	}

	n, err := st.importBloodServersWith(dir, func(id string) string {
		if id == "env-mbp" {
			raw, _ := os.ReadFile(filepath.Join(credDir, id+".ficha"))
			return string(raw)
		}
		if id == "env-air" {
			return "tok-air"
		}
		return ""
	})
	if err != nil {
		t.Fatalf("importBloodServersWith: %v", err)
	}
	if n != 2 {
		t.Fatalf("expected 2 imported servers, got %d", n)
	}

	servers, err := st.ListServers()
	if err != nil {
		t.Fatalf("ListServers: %v", err)
	}
	if len(servers) != 3 {
		t.Fatalf("expected 3 total servers, got %d", len(servers))
	}

	catRaw, ok, err := st.GetPref(prefConnectionCatalog)
	if err != nil || !ok {
		t.Fatalf("expected connectionCatalog pref, ok=%v err=%v", ok, err)
	}
	var cat struct {
		Targets     []map[string]any `json:"targets"`
		Profiles    []map[string]any `json:"profiles"`
		Credentials []map[string]any `json:"credentials"`
	}
	if err := json.Unmarshal([]byte(catRaw), &cat); err != nil {
		t.Fatalf("unmarshal catalog: %v", err)
	}
	if len(cat.Targets) != 2 || len(cat.Profiles) != 2 || len(cat.Credentials) != 2 {
		t.Fatalf("expected 2 remote entries in catalog, got targets=%d profiles=%d creds=%d", len(cat.Targets), len(cat.Profiles), len(cat.Credentials))
	}

	// Second run is a no-op because prefMigratedBloodServers is set.
	if err := st.DeleteServer("env-air"); err != nil {
		t.Fatalf("delete server: %v", err)
	}
	n2, err := st.importBloodServersWith(dir, func(id string) string { return "tok-" + id })
	if err != nil || n2 != 0 {
		t.Fatalf("expected 0 on second run, got n=%d err=%v", n2, err)
	}
}
