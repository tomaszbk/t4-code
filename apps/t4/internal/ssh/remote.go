package ssh

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"os/exec"
	"strings"
	"time"
)

const defaultRemotePort = 3773

// Target is an Eco host destination discovered from `eco host list` or typed by the user.
type Target struct {
	Alias    string  `json:"alias"`
	Hostname string  `json:"hostname"`
	Username *string `json:"username"`
	Port     *int    `json:"port"`
}

// Key identifies the tunnel of a target.
func (t Target) Key() string {
	host, err := t.hostName()
	if err != nil {
		return t.Alias
	}
	return host
}

func validHost(host string) bool {
	return host != "" && !strings.HasPrefix(host, "-") && !strings.ContainsAny(host, " \t\r\n@/")
}

func (t Target) hostName() (string, error) {
	host := strings.TrimSpace(t.Alias)
	if host == "" {
		host = strings.TrimSpace(t.Hostname)
	}
	if !validHost(host) {
		return "", errors.New("invalid Eco host")
	}
	return host, nil
}

// Resolve looks up an Eco host alias in `eco host list`, falling back to the typed alias.
func Resolve(_ context.Context, alias string) (Target, error) {
	alias = strings.TrimSpace(alias)
	if !validHost(alias) {
		return Target{}, errors.New("invalid Eco host")
	}
	hosts, _ := LoadDefaultConfig()
	for _, h := range hosts {
		if h.Alias == alias {
			t := Target{Alias: h.Alias, Hostname: h.HostName}
			if h.Port > 0 {
				p := h.Port
				t.Port = &p
			}
			return t, nil
		}
	}
	return Target{Alias: alias, Hostname: alias}, nil
}

// remotePairing looks where T3 installs its CLI, because non-interactive remote shells
// often have a minimal PATH.
const remotePairing = `PATH="$HOME/.t3/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH" t3 auth pairing create --ttl 5m --label T4 --json`

// RemotePairingToken asks the T3 Server on an Eco host for a single-use pairing code.
func RemotePairingToken(ctx context.Context, t Target) (string, error) {
	alias, err := t.hostName()
	if err != nil {
		return "", err
	}
	ecoBin, err := findEcoBinary()
	if err != nil {
		return "", err
	}
	ctx, cancel := context.WithTimeout(ctx, 40*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, ecoBin, "--host", alias, "run", "--", "sh", "-lc", remotePairing)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		return "", ecoError("pair with "+alias, err, stderr.String())
	}
	var payload struct {
		Credential string `json:"credential"`
	}
	if json.Unmarshal(out, &payload) != nil || strings.TrimSpace(payload.Credential) == "" {
		return "", errors.New("the remote t3 command did not return a pairing code")
	}
	return strings.TrimSpace(payload.Credential), nil
}

// DirectFallbackOrigins returns reachable candidate HTTP origins (e.g. Tailscale IPv4 or LAN IP)
// discovered via Eco when Eco's coordinator relay cannot carry a TCP forward tunnel.
func DirectFallbackOrigins(ctx context.Context, t Target, remotePort int) []string {
	if remotePort <= 0 {
		remotePort = defaultRemotePort
	}
	seen := map[string]struct{}{}
	var origins []string
	addHost := func(h string) {
		h = strings.TrimSpace(h)
		if h == "" || strings.ContainsAny(h, " \t\r\n/") {
			return
		}
		origin := fmt.Sprintf("http://%s", net.JoinHostPort(h, fmt.Sprintf("%d", remotePort)))
		if _, ok := seen[origin]; !ok {
			seen[origin] = struct{}{}
			origins = append(origins, origin)
		}
	}

	alias, err := t.hostName()
	if err == nil {
		if ecoBin, berr := findEcoBinary(); berr == nil {
			qctx, cancel := context.WithTimeout(ctx, 8*time.Second)
			out, rerr := exec.CommandContext(qctx, ecoBin, "--host", alias, "run", "--", "sh", "-lc", "tailscale ip -4 2>/dev/null || true").Output()
			cancel()
			if rerr == nil {
				for _, line := range strings.Split(string(out), "\n") {
					if ip := net.ParseIP(strings.TrimSpace(line)); ip != nil {
						addHost(ip.String())
					}
				}
			}
		}
	}

	if ip := net.ParseIP(strings.TrimSpace(t.Hostname)); ip != nil {
		addHost(ip.String())
	} else if t.Hostname != "" && t.Hostname != t.Alias {
		addHost(t.Hostname)
	}
	return origins
}

func ecoError(action string, err error, stderr string) error {
	lines := strings.Split(strings.TrimSpace(stderr), "\n")
	if last := strings.TrimSpace(lines[len(lines)-1]); last != "" {
		return fmt.Errorf("could not %s: %s", action, last)
	}
	return fmt.Errorf("could not %s: %w", action, err)
}
