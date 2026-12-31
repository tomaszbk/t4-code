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

// EnsureSSHEnvironment forwards a local port to the T3 Server of an SSH host, reusing a
// working tunnel, and optionally asks that server for a pairing code.
func (m *Manager) EnsureSSHEnvironment(ctx context.Context, target ssh.Target, pair bool) (SSHEnvironment, error) {
	client := &http.Client{Timeout: 3 * time.Second}
	tunnel, err := m.tunnels.Ensure(ctx, target, func(ctx context.Context, origin string) error {
		_, err := ProbeEnvironment(ctx, client, origin)
		return err
	})
	if err != nil {
		return SSHEnvironment{}, err
	}
	out := SSHEnvironment{
		HTTPBaseURL: tunnel.LocalURL + "/",
		WSBaseURL:   "ws" + strings.TrimPrefix(tunnel.LocalURL, "http") + "/",
		RemotePort:  tunnel.RemotePort,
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
