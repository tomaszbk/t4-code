package t3

import (
	"context"
	"net/http"
	"strings"
	"time"

	"github.com/tzbk/t4-go/internal/ssh"
)

// SSHEnvironment is a remote T3 Server reached through a local port forward.
type SSHEnvironment struct {
	HTTPBaseURL  string `json:"httpBaseUrl"`
	WSBaseURL    string `json:"wsBaseUrl"`
	PairingToken string `json:"pairingToken"`
	RemotePort   int    `json:"remotePort"`
}

// EnsureSSHEnvironment forwards a local port to the T3 Server of an Eco host, reusing a
// working tunnel, or falls back to a directly reachable LAN/Tailscale origin discovered
// through Eco when Eco's coordinator relay cannot carry a tunnel.
func (m *Manager) EnsureSSHEnvironment(ctx context.Context, target ssh.Target, pair bool) (SSHEnvironment, error) {
	client := &http.Client{Timeout: 3 * time.Second}
	var origin string
	remotePort := 3773
	tunnel, err := m.tunnels.Ensure(ctx, target, func(ctx context.Context, candidate string) error {
		_, err := ProbeEnvironment(ctx, client, candidate)
		return err
	})
	if err == nil {
		origin = tunnel.LocalURL
		remotePort = tunnel.RemotePort
	} else if err == ssh.ErrNoDirectPath {
		for _, candidate := range ssh.DirectFallbackOrigins(ctx, target, remotePort) {
			if _, perr := ProbeEnvironment(ctx, client, candidate); perr == nil {
				origin = candidate
				break
			}
		}
		if origin == "" {
			return SSHEnvironment{}, err
		}
	} else {
		return SSHEnvironment{}, err
	}
	out := SSHEnvironment{
		HTTPBaseURL: origin + "/",
		WSBaseURL:   "ws" + strings.TrimPrefix(origin, "http") + "/",
		RemotePort:  remotePort,
	}
	if pair {
		if out.PairingToken, err = ssh.RemotePairingToken(ctx, target); err != nil {
			return SSHEnvironment{}, err
		}
	}
	return out, nil
}

// DisconnectSSHEnvironment closes the tunnel of an SSH host.
func (m *Manager) DisconnectSSHEnvironment(target ssh.Target) { m.tunnels.Close(target.Key()) }
