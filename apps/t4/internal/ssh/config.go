package ssh

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"
)

// ErrNoDirectPath is returned when Eco can only reach the peer through the
// coordinator relay, which does not carry TCP tunnels.
var ErrNoDirectPath = errors.New("eco has no direct UDP path to that computer (coordinator relay does not carry tunnels)")

// HostEntry represents a paired Eco host discovered from `eco host list`.
type HostEntry struct {
	Alias        string `json:"alias"`
	HostName     string `json:"hostName"`
	User         string `json:"user,omitempty"`
	Port         int    `json:"port,omitempty"`
	IdentityFile string `json:"identityFile,omitempty"`
	ProxyJump    string `json:"proxyJump,omitempty"`
}

// findEcoBinary locates the `eco` CLI even when launched from a GUI app with a minimal PATH,
// or from the bundled libeco.so inside Android's nativeLibraryDir.
func findEcoBinary() (string, error) {
	if nativeDir := strings.TrimSpace(os.Getenv("T4_NATIVE_LIB_DIR")); nativeDir != "" {
		bundled := filepath.Join(nativeDir, "libeco.so")
		if info, err := os.Stat(bundled); err == nil && !info.IsDir() {
			return bundled, nil
		}
	}
	if p, err := exec.LookPath("eco"); err == nil {
		return p, nil
	}
	home, _ := os.UserHomeDir()
	candidates := []string{
		filepath.Join(home, ".local", "bin", "eco"),
		"/opt/homebrew/bin/eco",
		"/usr/local/bin/eco",
		"/usr/bin/eco",
	}
	for _, c := range candidates {
		if c == "" {
			continue
		}
		if info, err := os.Stat(c); err == nil && !info.IsDir() && info.Mode()&0o111 != 0 {
			return c, nil
		}
	}
	return "", errors.New("eco CLI not found in PATH or ~/.local/bin")
}

// LoadDefaultConfig discovers paired Eco computers via `eco host list`.
func LoadDefaultConfig() ([]HostEntry, error) {
	ecoBin, err := findEcoBinary()
	if err != nil {
		return nil, nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, ecoBin, "host", "list").Output()
	if err != nil {
		return nil, nil
	}
	return ParseEcoHosts(string(out)), nil
}

// ParseEcoHosts parses tab/whitespace-separated lines from `eco host list`:
// `<alias>\t<host:port>\t<keyPath>[\t<share>]`.
func ParseEcoHosts(output string) []HostEntry {
	var entries []HostEntry
	for _, raw := range strings.Split(output, "\n") {
		line := strings.TrimSpace(raw)
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		fields := strings.Fields(line)
		if len(fields) == 0 {
			continue
		}
		alias := fields[0]
		if !validHost(alias) {
			continue
		}
		entry := HostEntry{Alias: alias, HostName: alias}
		if len(fields) >= 2 {
			addr := fields[1]
			if host, portStr, err := net.SplitHostPort(addr); err == nil && host != "" {
				entry.HostName = host
				if p, err := strconv.Atoi(portStr); err == nil && p > 0 {
					entry.Port = p
				}
			} else if addr != "" {
				entry.HostName = addr
			}
		}
		if len(fields) >= 3 {
			entry.IdentityFile = fields[2]
		}
		entries = append(entries, entry)
	}
	return entries
}

// syncBuffer is a concurrency-safe byte buffer for reading subprocess stderr while running.
type syncBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *syncBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *syncBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

// Tunnel tracks an active Eco local TCP port forward to a remote T3 server.
type Tunnel struct {
	Host       string `json:"host"`
	LocalPort  int    `json:"localPort"`
	RemotePort int    `json:"remotePort"`
	LocalURL   string `json:"localUrl"`
	cmd        *exec.Cmd
	stderr     syncBuffer
	err        error // read only after exited
	exited     chan struct{}
}

// TunnelManager manages Eco port-forward tunnels for remote T3 environments.
type TunnelManager struct {
	mu      sync.Mutex
	tunnels map[string]*Tunnel
}

func NewTunnelManager() *TunnelManager {
	return &TunnelManager{tunnels: make(map[string]*Tunnel)}
}

// Open forwards a free loopback port to remotePort on the Eco host.
func (m *TunnelManager) Open(host string, remotePort int) (*Tunnel, error) {
	return m.open(Target{Alias: strings.TrimSpace(host)}, remotePort)
}

func (m *TunnelManager) open(target Target, remotePort int) (*Tunnel, error) {
	if remotePort < 0 || remotePort > 65535 {
		return nil, fmt.Errorf("invalid remote port")
	}
	if remotePort == 0 {
		remotePort = defaultRemotePort
	}
	alias, err := target.hostName()
	if err != nil {
		return nil, err
	}
	ecoBin, err := findEcoBinary()
	if err != nil {
		return nil, err
	}
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return nil, fmt.Errorf("allocate local port: %w", err)
	}
	localPort := ln.Addr().(*net.TCPAddr).Port
	_ = ln.Close()

	listen := fmt.Sprintf("127.0.0.1:%d", localPort)
	remote := fmt.Sprintf("127.0.0.1:%d", remotePort)
	cmd := exec.Command(ecoBin, "--host", alias, "forward", listen, remote)
	t := &Tunnel{
		Host:       target.Key(),
		LocalPort:  localPort,
		RemotePort: remotePort,
		LocalURL:   fmt.Sprintf("http://127.0.0.1:%d", localPort),
		cmd:        cmd,
		exited:     make(chan struct{}),
	}
	cmd.Stderr = &t.stderr
	if err := cmd.Start(); err != nil {
		return nil, fmt.Errorf("start eco forward: %w", err)
	}
	go func() {
		t.err = cmd.Wait()
		close(t.exited)
	}()

	m.mu.Lock()
	prev := m.tunnels[t.Host]
	m.tunnels[t.Host] = t
	m.mu.Unlock()
	if prev != nil {
		prev.stop()
	}
	return t, nil
}

// Ensure returns an Eco tunnel to the T3 Server of target that answers healthy, reusing an open
// one. If Eco reports no direct UDP path (coordinator relay), it aborts immediately with ErrNoDirectPath.
func (m *TunnelManager) Ensure(ctx context.Context, target Target, healthy func(context.Context, string) error) (*Tunnel, error) {
	key := target.Key()
	m.mu.Lock()
	current := m.tunnels[key]
	m.mu.Unlock()
	if current != nil && healthy(ctx, current.LocalURL) == nil {
		return current, nil
	}
	t, err := m.open(target, defaultRemotePort)
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(ctx, 12*time.Second)
	defer cancel()
	for {
		if err = healthy(ctx, t.LocalURL); err == nil {
			return t, nil
		}
		stderrText := t.stderr.String()
		if strings.Contains(strings.ToLower(stderrText), "no direct path") {
			m.Close(key)
			return nil, ErrNoDirectPath
		}
		select {
		case <-t.exited:
			return nil, ecoError("connect to "+target.Alias, t.err, t.stderr.String())
		case <-ctx.Done():
			m.Close(key)
			if strings.Contains(strings.ToLower(t.stderr.String()), "no direct path") {
				return nil, ErrNoDirectPath
			}
			return nil, fmt.Errorf("T3 Server did not answer over Eco on %s: %w", target.Alias, err)
		case <-time.After(250 * time.Millisecond):
		}
	}
}

func (t *Tunnel) stop() {
	if t.cmd != nil && t.cmd.Process != nil {
		_ = t.cmd.Process.Kill()
	}
	<-t.exited
}

// HasLocalPort reports whether a loopback port is forwarded to another machine.
func (m *TunnelManager) HasLocalPort(port int) bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	for _, t := range m.tunnels {
		if t.LocalPort == port {
			return true
		}
	}
	return false
}

// Close ends the tunnel of a target key.
func (m *TunnelManager) Close(key string) {
	m.mu.Lock()
	t := m.tunnels[key]
	delete(m.tunnels, key)
	m.mu.Unlock()
	if t != nil {
		t.stop()
	}
}

func (m *TunnelManager) CloseAll() {
	m.mu.Lock()
	all := m.tunnels
	m.tunnels = make(map[string]*Tunnel)
	m.mu.Unlock()
	for _, t := range all {
		t.stop()
	}
}
