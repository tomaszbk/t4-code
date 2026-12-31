package store

import (
	"database/sql"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"time"

	_ "modernc.org/sqlite"
)

// ServerRecord persists a paired T3 server and its sync cursor.
type ServerRecord struct {
	ID             string `json:"id"`
	Label          string `json:"label"`
	BaseURL        string `json:"baseUrl"`
	Token          string `json:"token,omitempty"`
	LastShellSeq   uint64 `json:"lastShellSeq"`
	LastEventLogID string `json:"lastEventLogId"`
	UpdatedAt      string `json:"updatedAt"`
}

// Store provides durable SQLite caching for multi-server T3 data and preferences.
type Store struct {
	db *sql.DB
}

// Open initializes (or opens) the SQLite cache at dbPath with WAL and 0600 permissions.
func Open(dbPath string) (*Store, error) {
	if err := os.MkdirAll(filepath.Dir(dbPath), 0o700); err != nil {
		return nil, fmt.Errorf("create store dir: %w", err)
	}
	// Ensure restrictive permissions before SQLite creates/opens the file.
	if _, err := os.Stat(dbPath); os.IsNotExist(err) {
		f, err := os.OpenFile(dbPath, os.O_CREATE|os.O_RDWR, 0o600)
		if err != nil {
			return nil, fmt.Errorf("create db file: %w", err)
		}
		_ = f.Close()
	}

	dsn := fmt.Sprintf("file:%s?_pragma=journal_mode(WAL)&_pragma=busy_timeout(5000)&_pragma=foreign_keys(ON)", dbPath)
	db, err := sql.Open("sqlite", dsn)
	if err != nil {
		return nil, fmt.Errorf("open sqlite: %w", err)
	}
	db.SetMaxOpenConns(1)

	s := &Store{db: db}
	if err := s.migrate(); err != nil {
		_ = db.Close()
		return nil, err
	}
	return s, nil
}

func (s *Store) Close() error {
	if s == nil || s.db == nil {
		return nil
	}
	return s.db.Close()
}

func (s *Store) migrate() error {
	const schema = `
CREATE TABLE IF NOT EXISTS servers (
	id TEXT PRIMARY KEY,
	label TEXT NOT NULL,
	base_url TEXT NOT NULL,
	token TEXT NOT NULL DEFAULT '',
	last_shell_seq INTEGER NOT NULL DEFAULT 0,
	last_event_log_id TEXT NOT NULL DEFAULT '',
	updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS projects (
	server_id TEXT NOT NULL,
	id TEXT NOT NULL,
	data_json TEXT NOT NULL,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (server_id, id)
);

CREATE TABLE IF NOT EXISTS threads (
	server_id TEXT NOT NULL,
	id TEXT NOT NULL,
	project_id TEXT NOT NULL DEFAULT '',
	updated_at TEXT NOT NULL,
	data_json TEXT NOT NULL,
	PRIMARY KEY (server_id, id)
);

CREATE INDEX IF NOT EXISTS idx_threads_server_updated ON threads(server_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS thread_snapshots (
	server_id TEXT NOT NULL,
	thread_id TEXT NOT NULL,
	last_seq INTEGER NOT NULL DEFAULT 0,
	event_log_id TEXT NOT NULL DEFAULT '',
	data_json TEXT NOT NULL,
	updated_at TEXT NOT NULL,
	PRIMARY KEY (server_id, thread_id)
);

CREATE TABLE IF NOT EXISTS preferences (
	key TEXT PRIMARY KEY,
	value TEXT NOT NULL
);
`
	_, err := s.db.Exec(schema)
	return err
}

func nowISO() string {
	return time.Now().UTC().Format(time.RFC3339Nano)
}

// ImportLegacyServersJSON imports paired servers from T4 Blood's servers.json
// when this store has no servers yet, preserving existing multi-PC pairings.
func (s *Store) ImportLegacyServersJSON(path string) (int, error) {
	existing, err := s.ListServers()
	if err != nil || len(existing) > 0 {
		return 0, err
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return 0, nil
		}
		return 0, err
	}
	var legacy []struct {
		ID     string `json:"id"`
		Nombre string `json:"nombre"`
		Label  string `json:"label"`
		URL    string `json:"url"`
		Base   string `json:"baseUrl"`
		Token  string `json:"token"`
	}
	if err := json.Unmarshal(raw, &legacy); err != nil {
		return 0, err
	}
	imported := 0
	for _, entry := range legacy {
		baseURL := entry.URL
		if baseURL == "" {
			baseURL = entry.Base
		}
		if entry.ID == "" || baseURL == "" {
			continue
		}
		label := entry.Nombre
		if label == "" {
			label = entry.Label
		}
		if label == "" {
			label = baseURL
		}
		if err := s.UpsertServer(ServerRecord{
			ID:      entry.ID,
			Label:   label,
			BaseURL: baseURL,
			Token:   entry.Token,
		}); err != nil {
			return imported, err
		}
		imported++
	}
	return imported, nil
}

func (s *Store) UpsertServer(rec ServerRecord) error {
	if rec.UpdatedAt == "" {
		rec.UpdatedAt = nowISO()
	}
	_, err := s.db.Exec(`
		INSERT INTO servers (id, label, base_url, token, last_shell_seq, last_event_log_id, updated_at)
		VALUES (?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT(id) DO UPDATE SET
			label = excluded.label,
			base_url = excluded.base_url,
			token = CASE WHEN excluded.token != '' THEN excluded.token ELSE servers.token END,
			last_shell_seq = CASE WHEN excluded.last_shell_seq > 0 THEN excluded.last_shell_seq ELSE servers.last_shell_seq END,
			last_event_log_id = CASE WHEN excluded.last_event_log_id != '' THEN excluded.last_event_log_id ELSE servers.last_event_log_id END,
			updated_at = excluded.updated_at
	`, rec.ID, rec.Label, rec.BaseURL, rec.Token, rec.LastShellSeq, rec.LastEventLogID, rec.UpdatedAt)
	return err
}

func (s *Store) UpdateServerCursor(serverID string, seq uint64, eventLogID string) error {
	_, err := s.db.Exec(`
		UPDATE servers SET last_shell_seq = ?, last_event_log_id = ?, updated_at = ?
		WHERE id = ?
	`, seq, eventLogID, nowISO(), serverID)
	return err
}

func (s *Store) DeleteServer(serverID string) error {
	tx, err := s.db.Begin()
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	for _, q := range []string{
		`DELETE FROM thread_snapshots WHERE server_id = ?`,
		`DELETE FROM threads WHERE server_id = ?`,
		`DELETE FROM projects WHERE server_id = ?`,
		`DELETE FROM servers WHERE id = ?`,
	} {
		if _, err := tx.Exec(q, serverID); err != nil {
			return err
		}
	}
	return tx.Commit()
}

func (s *Store) ListServers() ([]ServerRecord, error) {
	rows, err := s.db.Query(`
		SELECT id, label, base_url, token, last_shell_seq, last_event_log_id, updated_at
		FROM servers ORDER BY label ASC, id ASC
	`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	var out []ServerRecord
	for rows.Next() {
		var r ServerRecord
		if err := rows.Scan(&r.ID, &r.Label, &r.BaseURL, &r.Token, &r.LastShellSeq, &r.LastEventLogID, &r.UpdatedAt); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

func (s *Store) ReplaceProjects(serverID string, items map[string]any) error {
	tx, err := s.db.Begin()
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	if _, err := tx.Exec(`DELETE FROM projects WHERE server_id = ?`, serverID); err != nil {
		return err
	}
	now := nowISO()
	for id, v := range items {
		raw, err := json.Marshal(v)
		if err != nil {
			return err
		}
		if _, err := tx.Exec(`INSERT INTO projects (server_id, id, data_json, updated_at) VALUES (?, ?, ?, ?)`, serverID, id, string(raw), now); err != nil {
			return err
		}
	}
	return tx.Commit()
}

func (s *Store) UpsertProject(serverID, projectID string, v any) error {
	raw, err := json.Marshal(v)
	if err != nil {
		return err
	}
	_, err = s.db.Exec(`
		INSERT INTO projects (server_id, id, data_json, updated_at)
		VALUES (?, ?, ?, ?)
		ON CONFLICT(server_id, id) DO UPDATE SET data_json = excluded.data_json, updated_at = excluded.updated_at
	`, serverID, projectID, string(raw), nowISO())
	return err
}

func (s *Store) DeleteProject(serverID, projectID string) error {
	_, err := s.db.Exec(`DELETE FROM projects WHERE server_id = ? AND id = ?`, serverID, projectID)
	return err
}

func (s *Store) LoadProjectsJSON(serverID string) ([]json.RawMessage, error) {
	rows, err := s.db.Query(`SELECT data_json FROM projects WHERE server_id = ?`, serverID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []json.RawMessage
	for rows.Next() {
		var raw string
		if err := rows.Scan(&raw); err != nil {
			return nil, err
		}
		out = append(out, json.RawMessage(raw))
	}
	return out, rows.Err()
}

func (s *Store) ReplaceThreads(serverID string, items map[string]struct {
	ProjectID string
	UpdatedAt string
	Value     any
}) error {
	tx, err := s.db.Begin()
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	if _, err := tx.Exec(`DELETE FROM threads WHERE server_id = ?`, serverID); err != nil {
		return err
	}
	for id, item := range items {
		raw, err := json.Marshal(item.Value)
		if err != nil {
			return err
		}
		if _, err := tx.Exec(`INSERT INTO threads (server_id, id, project_id, updated_at, data_json) VALUES (?, ?, ?, ?, ?)`,
			serverID, id, item.ProjectID, item.UpdatedAt, string(raw)); err != nil {
			return err
		}
	}
	return tx.Commit()
}

func (s *Store) UpsertThread(serverID, threadID, projectID, updatedAt string, v any) error {
	raw, err := json.Marshal(v)
	if err != nil {
		return err
	}
	_, err = s.db.Exec(`
		INSERT INTO threads (server_id, id, project_id, updated_at, data_json)
		VALUES (?, ?, ?, ?, ?)
		ON CONFLICT(server_id, id) DO UPDATE SET
			project_id = excluded.project_id,
			updated_at = excluded.updated_at,
			data_json = excluded.data_json
	`, serverID, threadID, projectID, updatedAt, string(raw))
	return err
}

func (s *Store) DeleteThread(serverID, threadID string) error {
	_, err := s.db.Exec(`DELETE FROM threads WHERE server_id = ? AND id = ?`, serverID, threadID)
	return err
}

func (s *Store) LoadThreadsJSON(serverID string) ([]json.RawMessage, error) {
	rows, err := s.db.Query(`SELECT data_json FROM threads WHERE server_id = ? ORDER BY updated_at DESC`, serverID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []json.RawMessage
	for rows.Next() {
		var raw string
		if err := rows.Scan(&raw); err != nil {
			return nil, err
		}
		out = append(out, json.RawMessage(raw))
	}
	return out, rows.Err()
}

func (s *Store) SaveThreadSnapshot(serverID, threadID string, seq uint64, eventLogID string, v any) error {
	raw, err := json.Marshal(v)
	if err != nil {
		return err
	}
	_, err = s.db.Exec(`
		INSERT INTO thread_snapshots (server_id, thread_id, last_seq, event_log_id, data_json, updated_at)
		VALUES (?, ?, ?, ?, ?, ?)
		ON CONFLICT(server_id, thread_id) DO UPDATE SET
			last_seq = excluded.last_seq,
			event_log_id = excluded.event_log_id,
			data_json = excluded.data_json,
			updated_at = excluded.updated_at
	`, serverID, threadID, seq, eventLogID, string(raw), nowISO())
	return err
}

func (s *Store) LoadThreadSnapshotJSON(serverID, threadID string) (json.RawMessage, uint64, string, error) {
	var raw, logID string
	var seq uint64
	err := s.db.QueryRow(`
		SELECT data_json, last_seq, event_log_id FROM thread_snapshots WHERE server_id = ? AND thread_id = ?
	`, serverID, threadID).Scan(&raw, &seq, &logID)
	if err == sql.ErrNoRows {
		return nil, 0, "", nil
	}
	if err != nil {
		return nil, 0, "", err
	}
	return json.RawMessage(raw), seq, logID, nil
}

func (s *Store) SetPref(key, value string) error {
	_, err := s.db.Exec(`
		INSERT INTO preferences (key, value) VALUES (?, ?)
		ON CONFLICT(key) DO UPDATE SET value = excluded.value
	`, key, value)
	return err
}

func (s *Store) GetPref(key string) (string, bool, error) {
	var val string
	err := s.db.QueryRow(`SELECT value FROM preferences WHERE key = ?`, key).Scan(&val)
	if err == sql.ErrNoRows {
		return "", false, nil
	}
	if err != nil {
		return "", false, err
	}
	return val, true, nil
}

func (s *Store) AllPrefs() (map[string]string, error) {
	rows, err := s.db.Query(`SELECT key, value FROM preferences`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make(map[string]string)
	for rows.Next() {
		var k, v string
		if err := rows.Scan(&k, &v); err != nil {
			return nil, err
		}
		out[k] = v
	}
	return out, rows.Err()
}
