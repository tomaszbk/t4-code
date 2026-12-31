package t3

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

type localRuntimeInfo struct {
	PID           int    `json:"pid"`
	Origin        string `json:"origin"`
	ServerVersion string `json:"serverVersion"`
}

// DiscoverServers finds local T3 Server (~/.t3/userdata/server-runtime.json),
// saved-environments.json entries, and optionally Tailscale peers.
func DiscoverServers(ctx context.Context, t3Home string, includeTailscale bool) []DiscoveredServer {
	httpClient := &http.Client{Timeout: 3 * time.Second}
	var found []DiscoveredServer
	seen := map[string]bool{}

	if t3Home != "" {
		userData := filepath.Join(t3Home, "userdata")
		// 1. Local running T3 server
		if raw, err := os.ReadFile(filepath.Join(userData, "server-runtime.json")); err == nil {
			var rt localRuntimeInfo
			if json.Unmarshal(raw, &rt) == nil && rt.Origin != "" {
				if base, err := NormalizeBaseURL(rt.Origin); err == nil {
					if env, err := ProbeEnvironment(ctx, httpClient, base); err == nil {
						seen[env.EnvironmentID] = true
						found = append(found, DiscoveredServer{
							ID:          env.EnvironmentID,
							Label:       env.Label,
							BaseURL:     base,
							Source:      "local",
							CanAutoPair: true,
							Note:        "Running locally",
						})
					}
				}
			}
		}

		// 2. Saved environments from T3 Code
		if raw, err := os.ReadFile(filepath.Join(userData, "saved-environments.json")); err == nil {
			var doc struct {
				Records []map[string]any `json:"records"`
			}
			if json.Unmarshal(raw, &doc) == nil {
				for _, rec := range doc.Records {
					if rec["desktopSsh"] != nil || rec["relayManaged"] != nil {
						continue
					}
					id := strField(rec, "environmentId")
					base, err := NormalizeBaseURL(strField(rec, "httpBaseUrl"))
					if id == "" || err != nil || seen[id] {
						continue
					}
					seen[id] = true
					found = append(found, DiscoveredServer{
						ID:      id,
						Label:   strField(rec, "label"),
						BaseURL: base,
						Source:  "saved",
						Note:    "Saved in T3 Code",
					})
				}
			}
		}
	}

	// 3. Tailscale peers (optional)
	if includeTailscale {
		for _, candidate := range discoverTailscaleCandidates(ctx) {
			env, err := ProbeEnvironment(ctx, httpClient, candidate)
			if err != nil || seen[env.EnvironmentID] {
				continue
			}
			seen[env.EnvironmentID] = true
			found = append(found, DiscoveredServer{
				ID:      env.EnvironmentID,
				Label:   env.Label,
				BaseURL: candidate,
				Source:  "tailscale",
				Note:    "Found on Tailscale",
			})
		}
	}

	return found
}

// CreateLocalPairingToken invokes the local `t3` CLI to mint a single-use pairing code for local T3 Server.
func CreateLocalPairingToken(ctx context.Context, t3Home string) (string, error) {
	t3Bin := findT3Binary(t3Home)
	if t3Bin == "" {
		return "", fmt.Errorf("local t3 CLI not found")
	}
	tctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()

	cmd := exec.CommandContext(tctx, t3Bin, "auth", "pairing", "create", "--base-dir", t3Home, "--ttl", "5m", "--label", "T4", "--json")
	cmd.Env = append(os.Environ(), "T3CODE_HOME="+t3Home)
	out, err := cmd.Output()
	if err != nil {
		return "", fmt.Errorf("t3 auth pairing create failed: %w", err)
	}
	var payload struct {
		Credential string `json:"credential"`
	}
	if err := json.Unmarshal(out, &payload); err != nil || strings.TrimSpace(payload.Credential) == "" {
		return "", fmt.Errorf("invalid pairing output from t3 CLI")
	}
	return strings.TrimSpace(payload.Credential), nil
}

func findT3Binary(t3Home string) string {
	home, _ := os.UserHomeDir()
	candidates := []string{
		filepath.Join(t3Home, "bin", "t3"),
		filepath.Join(home, ".local", "bin", "t3"),
		"/opt/homebrew/bin/t3",
		"/usr/local/bin/t3",
		"/usr/bin/t3",
	}
	for _, c := range candidates {
		if info, err := os.Stat(c); err == nil && !info.IsDir() && info.Mode()&0o111 != 0 {
			return c
		}
	}
	if p, err := exec.LookPath("t3"); err == nil {
		return p
	}
	return ""
}

func discoverTailscaleCandidates(ctx context.Context) []string {
	var bins []string
	if runtime.GOOS == "darwin" {
		bins = []string{"/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/opt/homebrew/bin/tailscale", "/usr/local/bin/tailscale", "tailscale"}
	} else {
		bins = []string{"/usr/bin/tailscale", "/usr/local/bin/tailscale", "tailscale"}
	}
	var out []byte
	for _, bin := range bins {
		if strings.HasPrefix(bin, "/") {
			if _, err := os.Stat(bin); err != nil {
				continue
			}
		}
		tctx, cancel := context.WithTimeout(ctx, 4*time.Second)
		cmd := exec.CommandContext(tctx, bin, "status", "--json")
		cmd.Env = append(os.Environ(), "TAILSCALE_BE_CLI=1")
		b, err := cmd.Output()
		cancel()
		if err == nil {
			out = b
			break
		}
	}
	if len(out) == 0 {
		return nil
	}
	var doc struct {
		Peer map[string]struct {
			Online       bool     `json:"Online"`
			OS           string   `json:"OS"`
			TailscaleIPs []string `json:"TailscaleIPs"`
			DNSName      string   `json:"DNSName"`
		} `json:"Peer"`
	}
	if json.Unmarshal(out, &doc) != nil {
		return nil
	}
	var urls []string
	for _, p := range doc.Peer {
		if !p.Online || p.OS == "android" || p.OS == "iOS" || p.OS == "tvOS" {
			continue
		}
		if len(p.TailscaleIPs) > 0 {
			urls = append(urls, fmt.Sprintf("http://%s:3773", p.TailscaleIPs[0]))
		}
		if dns := strings.TrimSuffix(p.DNSName, "."); dns != "" {
			urls = append(urls, "https://"+dns)
		}
		if len(urls) >= 24 {
			break
		}
	}
	return urls
}
