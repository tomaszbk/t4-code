package t3

import (
	"context"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/tzbk/t4-go/internal/media"
	"github.com/tzbk/t4-go/internal/store"
)

// HostEnvironmentID is the environment recorded in this computer's T3 home, or "".
func (m *Manager) HostEnvironmentID() string {
	if m.t3Home == "" {
		return ""
	}
	raw, err := os.ReadFile(filepath.Join(m.t3Home, "userdata", "environment-id"))
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(raw))
}

// LocalServer finds the T3 Server of this computer among the paired records and in T3's
// own runtime file. Its token is empty while it is not paired. It never waits on HTTP.
func (m *Manager) LocalServer(records []store.ServerRecord) (store.ServerRecord, bool) {
	host := m.HostEnvironmentID()
	origin := m.runtimeOrigin()
	for _, rec := range records {
		if host == "" || rec.ID != host {
			continue
		}
		if origin != "" {
			rec.BaseURL = origin
			return rec, true
		}
		if loopback, ok := media.LocalOrigin(rec.BaseURL); ok && !m.isTunnel(loopback) {
			rec.BaseURL = loopback
			return rec, true
		}
	}
	if origin != "" {
		name, _ := os.Hostname()
		return store.ServerRecord{ID: host, Label: strings.TrimSuffix(name, ".local"), BaseURL: origin}, true
	}
	for _, rec := range records {
		if loopback, ok := media.LocalOrigin(rec.BaseURL); ok && !m.isTunnel(loopback) {
			rec.BaseURL = loopback
			return rec, true
		}
	}
	return store.ServerRecord{}, false
}

func (m *Manager) runtimeOrigin() string {
	if m.t3Home == "" {
		return ""
	}
	raw, err := os.ReadFile(filepath.Join(m.t3Home, "userdata", "server-runtime.json"))
	if err != nil {
		return ""
	}
	var rt localRuntimeInfo
	if json.Unmarshal(raw, &rt) != nil {
		return ""
	}
	origin, _ := media.LocalOrigin(rt.Origin)
	return origin
}

// Listening reports whether something accepts connections at a loopback origin. A refused
// loopback connection fails at once, so this is quick either way.
func Listening(origin string) bool {
	u, err := url.Parse(origin)
	if err != nil || u.Port() == "" {
		return false
	}
	conn, err := net.DialTimeout("tcp", u.Host, 250*time.Millisecond)
	if err != nil {
		return false
	}
	_ = conn.Close()
	return true
}

// LocalToken returns a credential the local T3 Server accepts, pairing with it when T4 has
// none or the saved one was revoked.
func (m *Manager) LocalToken(ctx context.Context) (string, error) {
	records, err := m.st.ListServers()
	if err != nil {
		return "", err
	}
	local, ok := m.LocalServer(records)
	if !ok {
		return "", errors.New("T3 Server is not running on this computer.")
	}
	if local.Token != "" {
		valid, err := sessionAccepted(ctx, local.BaseURL, local.Token)
		// Only a clear answer from the server replaces a saved credential.
		if err != nil || valid {
			return local.Token, nil
		}
	}
	info, err := m.AutoPairLocal(ctx)
	if err != nil {
		return "", err
	}
	records, err = m.st.ListServers()
	if err != nil {
		return "", err
	}
	for _, rec := range records {
		if rec.ID == info.ID && rec.Token != "" {
			return rec.Token, nil
		}
	}
	return "", errors.New("T4 could not pair with the local T3 Server.")
}

func sessionAccepted(ctx context.Context, baseURL, token string) (bool, error) {
	ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, baseURL+"/api/auth/session", nil)
	if err != nil {
		return false, err
	}
	req.Header.Set("Authorization", "Bearer "+token)
	req.Header.Set("x-t3-orchestration-protocol", "2")
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return false, err
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusUnauthorized {
		return false, nil
	}
	if resp.StatusCode != http.StatusOK {
		return false, errors.New(resp.Status)
	}
	var state struct {
		Authenticated *bool `json:"authenticated"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&state); err != nil {
		return false, err
	}
	if state.Authenticated == nil {
		return false, errors.New("unexpected session answer")
	}
	return *state.Authenticated, nil
}
