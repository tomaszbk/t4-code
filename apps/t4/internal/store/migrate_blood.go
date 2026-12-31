package store

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

const (
	prefMigratedBloodServers = "t4:migratedBloodServersV1"
	prefConnectionCatalog    = "t3:connectionCatalog"
	bloodKeychainService     = "local.t4"
)

// BloodTokenLookup resolves a bearer token stored by T4 Blood for serverID.
type BloodTokenLookup func(serverID string) string

// ImportBloodServers migrates paired servers from a legacy T4 Blood installation
// (<dataDir>/t4.db + credenciales/<id>.ficha or OS keyring "local.t4") into t4-go.db
// and merges any newly imported remote servers into an existing t3:connectionCatalog.
func (s *Store) ImportBloodServers(dataDir string) (int, error) {
	return s.importBloodServersWith(dataDir, func(serverID string) string {
		return lookupBloodToken(dataDir, serverID)
	})
}

func (s *Store) importBloodServersWith(dataDir string, lookup BloodTokenLookup) (int, error) {
	if done, ok, err := s.GetPref(prefMigratedBloodServers); err != nil {
		return 0, err
	} else if ok && done == "1" {
		return 0, nil
	}

	bloodDBPath := filepath.Join(dataDir, "t4.db")
	if _, err := os.Stat(bloodDBPath); err != nil {
		if errors.Is(err, os.ErrNotExist) {
			_ = s.SetPref(prefMigratedBloodServers, "1")
			return 0, nil
		}
		return 0, err
	}

	dsn := "file:" + bloodDBPath + "?mode=ro&_pragma=busy_timeout(3000)"
	bdb, err := sql.Open("sqlite", dsn)
	if err != nil {
		return 0, err
	}
	defer func() { _ = bdb.Close() }()

	rows, err := bdb.Query(`SELECT id, nombre, direccion FROM equipos ORDER BY orden`)
	if err != nil {
		// Different schema or not a T4 Blood DB; don't block startup.
		return 0, nil
	}
	defer rows.Close()

	existingList, err := s.ListServers()
	if err != nil {
		return 0, err
	}
	existing := make(map[string]ServerRecord, len(existingList))
	for _, rec := range existingList {
		existing[rec.ID] = rec
	}

	var imported []ServerRecord
	allResolved := true
	for rows.Next() {
		var id, label, rawURL string
		if err := rows.Scan(&id, &label, &rawURL); err != nil {
			continue
		}
		id = strings.TrimSpace(id)
		label = strings.TrimSpace(label)
		rawURL = strings.TrimSpace(strings.TrimRight(rawURL, "/"))
		if id == "" || rawURL == "" {
			continue
		}
		if cur, ok := existing[id]; ok && strings.TrimSpace(cur.Token) != "" {
			continue
		}
		token := strings.TrimSpace(lookup(id))
		if token == "" {
			allResolved = false
			continue
		}
		if label == "" {
			label = rawURL
		}
		rec := ServerRecord{
			ID:      id,
			Label:   label,
			BaseURL: rawURL,
			Token:   token,
		}
		if err := s.UpsertServer(rec); err != nil {
			return len(imported), err
		}
		existing[id] = rec
		imported = append(imported, rec)
	}
	if err := rows.Err(); err != nil {
		return len(imported), err
	}

	if len(imported) > 0 {
		_ = s.mergeIntoConnectionCatalog(imported)
	}
	if allResolved {
		_ = s.SetPref(prefMigratedBloodServers, "1")
	}
	return len(imported), nil
}

// mergeIntoConnectionCatalog appends newly imported remote servers to an already
// initialized t3:connectionCatalog preference so upgrading from T4 Blood -> T4 Go
// restores remote PCs even if T4 Go already booted once with only the local server.
func (s *Store) mergeIntoConnectionCatalog(imported []ServerRecord) error {
	raw, ok, err := s.GetPref(prefConnectionCatalog)
	if err != nil || !ok || strings.TrimSpace(raw) == "" {
		return err
	}
	var doc map[string]any
	if err := json.Unmarshal([]byte(raw), &doc); err != nil {
		return err
	}

	targets, _ := doc["targets"].([]any)
	profiles, _ := doc["profiles"].([]any)
	credentials, _ := doc["credentials"].([]any)

	seenEnv := make(map[string]bool, len(targets))
	for _, entry := range targets {
		if m, ok := entry.(map[string]any); ok {
			if id, _ := m["environmentId"].(string); id != "" {
				seenEnv[id] = true
			}
		}
	}

	changed := false
	for _, rec := range imported {
		if seenEnv[rec.ID] || rec.Token == "" || isLoopbackBaseURL(rec.BaseURL) {
			continue
		}
		u, err := url.Parse(rec.BaseURL)
		if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
			continue
		}
		httpBase := u.String()
		if !strings.HasSuffix(httpBase, "/") {
			httpBase += "/"
		}
		wsURL := *u
		if wsURL.Scheme == "https" {
			wsURL.Scheme = "wss"
		} else {
			wsURL.Scheme = "ws"
		}
		wsBase := wsURL.String()
		if !strings.HasSuffix(wsBase, "/") {
			wsBase += "/"
		}
		origin := u.Scheme + "://" + u.Host
		connID := "bearer:" + rec.ID + ":" + origin

		targets = append(targets, map[string]any{
			"_tag":          "BearerConnectionTarget",
			"environmentId": rec.ID,
			"label":         rec.Label,
			"connectionId":  connID,
		})
		profiles = append(profiles, map[string]any{
			"_tag":          "BearerConnectionProfile",
			"environmentId": rec.ID,
			"label":         rec.Label,
			"connectionId":  connID,
			"httpBaseUrl":   httpBase,
			"wsBaseUrl":     wsBase,
		})
		credentials = append(credentials, map[string]any{
			"connectionId": connID,
			"credential": map[string]any{
				"_tag":  "BearerConnectionCredential",
				"token": rec.Token,
			},
		})
		seenEnv[rec.ID] = true
		changed = true
	}

	if !changed {
		return nil
	}
	doc["targets"] = targets
	doc["profiles"] = profiles
	doc["credentials"] = credentials
	encoded, err := json.Marshal(doc)
	if err != nil {
		return err
	}
	return s.SetPref(prefConnectionCatalog, string(encoded))
}

func isLoopbackBaseURL(raw string) bool {
	u, err := url.Parse(raw)
	if err != nil {
		return false
	}
	host := strings.ToLower(strings.TrimSpace(u.Hostname()))
	if host == "localhost" {
		return true
	}
	if ip := net.ParseIP(host); ip != nil {
		return ip.IsLoopback()
	}
	return false
}

func safeCredentialAccount(id string) bool {
	if id == "" {
		return false
	}
	for i := 0; i < len(id); i++ {
		b := id[i]
		if !((b >= '0' && b <= '9') || (b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z') || b == '-' || b == '_') {
			return false
		}
	}
	return true
}

func lookupBloodToken(dataDir, serverID string) string {
	if !safeCredentialAccount(serverID) {
		return ""
	}
	// 1. File credential store (Android + Linux fallback): <dataDir>/credenciales/<id>.ficha
	if raw, err := os.ReadFile(filepath.Join(dataDir, "credenciales", serverID+".ficha")); err == nil {
		if tok := strings.TrimSpace(string(raw)); tok != "" {
			return tok
		}
	}
	// 2. OS keyring (matches T4 Blood's llavero.blood).
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	switch runtime.GOOS {
	case "linux":
		out, err := exec.CommandContext(ctx, "secret-tool", "lookup", "service", bloodKeychainService, "account", serverID).Output()
		if err == nil {
			return strings.TrimSpace(string(out))
		}
	case "darwin":
		out, err := exec.CommandContext(ctx, "/usr/bin/security", "find-generic-password", "-s", bloodKeychainService, "-a", serverID, "-w").Output()
		if err == nil {
			return strings.TrimSpace(string(out))
		}
	}
	return ""
}
