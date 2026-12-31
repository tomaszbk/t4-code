package ssh

import (
	"bufio"
	"bytes"
	"context"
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

// HostEntry represents a concrete SSH host entry parsed from ~/.ssh/config.
type HostEntry struct {
	Alias        string `json:"alias"`
	HostName     string `json:"hostName"`
	User         string `json:"user,omitempty"`
	Port         int    `json:"port,omitempty"`
	IdentityFile string `json:"identityFile,omitempty"`
	ProxyJump    string `json:"proxyJump,omitempty"`
}

// LoadDefaultConfig reads and parses ~/.ssh/config.
func LoadDefaultConfig() ([]HostEntry, error) {
	home, err := os.UserHomeDir()
	if err != nil {
		return nil, err
	}
	path := filepath.Join(home, ".ssh", "config")
	data, err := os.ReadFile(path)
	if os.IsNotExist(err) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return ParseConfig(string(data), filepath.Dir(path)), nil
}

// ParseConfig parses OpenSSH config syntax into concrete host entries (skipping wildcards).
func ParseConfig(content, baseDir string) []HostEntry {
	var entries []HostEntry
	var current []*HostEntry

	scanner := bufio.NewScanner(strings.NewReader(content))
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		key, val := splitDirective(line)
		if key == "" {
			continue
		}
		switch strings.ToLower(key) {
		case "include":
			for _, pattern := range strings.Fields(val) {
				full := pattern
				if !filepath.IsAbs(full) && baseDir != "" {
					full = filepath.Join(baseDir, full)
				}
				matches, _ := filepath.Glob(full)
				for _, m := range matches {
					if b, err := os.ReadFile(m); err == nil {
						entries = append(entries, ParseConfig(string(b), filepath.Dir(m))...)
					}
				}
			}
		case "host":
			current = nil
			for _, alias := range strings.Fields(val) {
				if strings.ContainsAny(alias, "*?!") {
					continue
				}
				entries = append(entries, HostEntry{Alias: alias, HostName: alias, Port: 22})
				current = append(current, &entries[len(entries)-1])
			}
		case "match":
			current = nil
		case "hostname":
			for _, h := range current {
				h.HostName = val
			}
		case "user":
			for _, h := range current {
				h.User = val
			}
		case "port":
			if p, err := strconv.Atoi(val); err == nil && p > 0 {
				for _, h := range current {
					h.Port = p
				}
			}
		case "identityfile":
			for _, h := range current {
				if h.IdentityFile == "" {
					h.IdentityFile = val
				}
			}
		case "proxyjump":
			for _, h := range current {
				h.ProxyJump = val
			}
		}
	}
	return entries
}

func splitDirective(line string) (string, string) {
	// Support both `Key Value` and `Key=Value`
	if idx := strings.IndexAny(line, " \t="); idx != -1 {
		key := strings.TrimSpace(line[:idx])
		val := strings.TrimSpace(strings.TrimLeft(line[idx+1:], "= \t"))
		return key, val
	}
	return "", ""
}

// Tunnel tracks an active SSH local port forward to a remote T3 server.
type Tunnel struct {
	Host       string `json:"host"`
	LocalPort  int    `json:"localPort"`
	RemotePort int    `json:"remotePort"`
	LocalURL   string `json:"localUrl"`
	cmd        *exec.Cmd
	stderr     bytes.Buffer // read only after exited
	err        error        // read only after exited
	exited     chan struct{}
}

// TunnelManager manages SSH port-forward tunnels for remote T3 environments.
type TunnelManager struct {
	mu      sync.Mutex
	tunnels map[string]*Tunnel
}

func NewTunnelManager() *TunnelManager {
	return &TunnelManager{tunnels: make(map[string]*Tunnel)}
}

// Open forwards a free loopback port to remotePort on host.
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
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return nil, fmt.Errorf("allocate local port: %w", err)
	}
	localPort := ln.Addr().(*net.TCPAddr).Port
	_ = ln.Close()

	forward := fmt.Sprintf("127.0.0.1:%d:127.0.0.1:%d", localPort, remotePort)
	cmd, err := command(context.Background(), target, []string{"-N", "-o", "ExitOnForwardFailure=yes", "-L", forward}, "")
	if err != nil {
		return nil, err
	}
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
		return nil, fmt.Errorf("start ssh tunnel: %w", err)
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

// Ensure returns a tunnel to the T3 Server of target that answers healthy, reusing an open
// one. It waits for ssh to connect and reports what ssh said when it cannot.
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
	ctx, cancel := context.WithTimeout(ctx, 25*time.Second)
	defer cancel()
	for {
		if err = healthy(ctx, t.LocalURL); err == nil {
			return t, nil
		}
		select {
		case <-t.exited:
			return nil, sshError("connect to "+target.Alias, t.err, t.stderr.String())
		case <-ctx.Done():
			m.Close(key)
			return nil, fmt.Errorf("T3 Server did not answer on %s: %w", target.Alias, err)
		case <-time.After(250 * time.Millisecond):
		}
	}
}

func (t *Tunnel) stop() {
	_ = t.cmd.Process.Kill()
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
