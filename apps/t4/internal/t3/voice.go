package t3

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"time"

	"github.com/tzbk/t4-go/internal/media"
)

// VoiceServer is a paired T3 Server that can transcribe.
type VoiceServer struct {
	ID      string
	Label   string
	BaseURL string
	Token   string
	Local   bool // runs on this computer
}

// ErrNoLocalVoice explains why a remote server is not used for speech.
var ErrNoLocalVoice = errors.New("Pair T3 Code on this computer to use the microphone. Audio is never sent to a remote server.")

// LocalVoiceServer finds a paired T3 Server on this computer, preferring preferredID.
// A server paired through its network name counts when it is the one running here:
// its loopback address is used instead. SSH tunnels look local but are not.
func (m *Manager) LocalVoiceServer(ctx context.Context, preferredID string) (VoiceServer, error) {
	m.mu.RLock()
	paired := make([]VoiceServer, 0, len(m.sessions))
	for id, s := range m.sessions {
		v := VoiceServer{ID: id, Label: m.servers[id].Label, BaseURL: s.BaseURL, Token: s.Token, Local: true}
		if id == preferredID {
			paired = append([]VoiceServer{v}, paired...)
		} else {
			paired = append(paired, v)
		}
	}
	m.mu.RUnlock()

	loopback := func(v VoiceServer) (VoiceServer, bool) {
		origin, ok := media.LocalOrigin(v.BaseURL)
		if !ok || m.isTunnel(origin) {
			return v, false
		}
		v.BaseURL = origin
		return v, true
	}
	if len(paired) > 0 && paired[0].ID == preferredID {
		if v, ok := loopback(paired[0]); ok {
			return v, nil
		}
	}
	if origin, id := m.runningHere(ctx); id != "" {
		for _, v := range paired {
			if v.ID == id {
				v.BaseURL = origin
				return v, nil
			}
		}
	}
	for _, v := range paired {
		if v, ok := loopback(v); ok {
			return v, nil
		}
	}
	return VoiceServer{}, ErrNoLocalVoice
}

// PairedVoiceServer returns the server itself, for devices that cannot run T3.
func (m *Manager) PairedVoiceServer(serverID string) (VoiceServer, error) {
	base, token, err := m.ServerCredentials(serverID)
	if err != nil {
		return VoiceServer{}, err
	}
	m.mu.RLock()
	defer m.mu.RUnlock()
	return VoiceServer{ID: serverID, Label: m.servers[serverID].Label, BaseURL: base, Token: token}, nil
}

func (m *Manager) isTunnel(origin string) bool {
	u, err := url.Parse(origin)
	if err != nil {
		return false
	}
	port, _ := strconv.Atoi(u.Port())
	return m.tunnels.HasLocalPort(port)
}

// runningHere returns the loopback origin and environment of the local T3 Server.
func (m *Manager) runningHere(ctx context.Context) (string, string) {
	if m.t3Home == "" {
		return "", ""
	}
	raw, err := os.ReadFile(filepath.Join(m.t3Home, "userdata", "server-runtime.json"))
	if err != nil {
		return "", ""
	}
	var rt localRuntimeInfo
	if json.Unmarshal(raw, &rt) != nil {
		return "", ""
	}
	origin, ok := media.LocalOrigin(rt.Origin)
	if !ok {
		return "", ""
	}
	env, err := ProbeEnvironment(ctx, &http.Client{Timeout: 3 * time.Second}, origin)
	if err != nil {
		return "", ""
	}
	return origin, env.EnvironmentID
}
