package ssh

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"net"
	"net/netip"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode"

	"github.com/google/uuid"
)

type EcoPendingRequest struct {
	Code      string `json:"code"`
	PublicKey string `json:"publicKey"`
	Name      string `json:"name"`
	Address   string `json:"address"`
	ID        string `json:"id"`
}

type EcoInvite struct {
	Code             string `json:"code"`
	ExpiresInSeconds int    `json:"expiresInSeconds"`
}

type EcoPairedHost struct {
	Alias     string `json:"alias"`
	ServerKey string `json:"serverKey"`
	Address   string `json:"address"`
}

type EcoPairStatus struct {
	SessionID  string `json:"sessionId"`
	Status     string `json:"status"`
	Code       string `json:"code"`
	ServerName string `json:"serverName"`
	Address    string `json:"address"`
	Alias      string `json:"alias"`
	Error      string `json:"error"`
}

var ecoCode = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9-]*$`)
var ecoHostname = regexp.MustCompile(`^[a-zA-Z0-9_][a-zA-Z0-9_.-]*$`)

func validEcoAddress(address string) bool {
	host, port, err := net.SplitHostPort(address)
	if err != nil || !validEcoName(host) {
		return false
	}
	p, err := strconv.ParseUint(port, 10, 16)
	if err != nil || p == 0 {
		return false
	}
	if strings.HasPrefix(address, "[") {
		ip, err := netip.ParseAddr(host)
		return err == nil && ip.Is6()
	}
	return ecoHostname.MatchString(host)
}

func validEcoName(name string) bool {
	return validHost(name) && strings.IndexFunc(name, unicode.IsControl) < 0
}

func ParseEcoPending(output string) []EcoPendingRequest {
	requests := []EcoPendingRequest{}
	for line := range strings.Lines(output) {
		f := strings.Split(strings.TrimRight(line, "\r\n"), "\t")
		if len(f) != 6 || f[0] != "pending" || !ecoCode.MatchString(f[1]) || f[2] == "" || f[4] == "" || f[5] == "" {
			continue
		}
		requests = append(requests, EcoPendingRequest{Code: f[1], PublicKey: f[2], Name: f[3], Address: f[4], ID: f[5]})
	}
	return requests
}

func ParseEcoInvite(output string) (EcoInvite, error) {
	f := strings.Split(strings.TrimRight(output, "\r\n"), "\t")
	if len(f) == 3 && f[0] == "invite" && ecoCode.MatchString(f[1]) {
		if ttl, err := strconv.Atoi(f[2]); err == nil && ttl > 0 {
			return EcoInvite{Code: f[1], ExpiresInSeconds: ttl}, nil
		}
	}
	return EcoInvite{}, errors.New("invalid Eco invite response")
}

func ParseEcoPairVerification(line string) (code, serverName string, ok bool) {
	rest, prefix := strings.CutPrefix(line, "verification code ")
	code, rest, from := strings.Cut(rest, " from ")
	serverName, _, end := strings.Cut(rest, ";")
	if !prefix || !from || !end || !ecoCode.MatchString(code) || strings.TrimSpace(serverName) == "" {
		return "", "", false
	}
	return code, serverName, true
}

func ParseEcoPaired(output string) (alias, serverKey string, ok bool) {
	for line := range strings.Lines(output) {
		f := strings.Split(strings.TrimRight(line, "\r\n"), "\t")
		if len(f) == 3 && f[0] == "paired" && validEcoName(f[1]) && strings.TrimSpace(f[2]) != "" {
			return f[1], f[2], true
		}
	}
	return "", "", false
}

func ecoControlSocket() (string, error) {
	if socket := os.Getenv("ECO_CONTROL_SOCKET"); socket != "" {
		return socket, nil
	}
	home := os.Getenv("ECO_HOME")
	if home == "" {
		userHome, err := os.UserHomeDir()
		if err != nil {
			return "", err
		}
		home = filepath.Join(userHome, ".eco")
	}
	return filepath.Join(home, "control"), nil
}

func runEcoControl(ctx context.Context, args ...string) (string, error) {
	bin, err := findEcoBinary()
	if err != nil {
		return "", err
	}
	socket, err := ecoControlSocket()
	if err != nil {
		return "", err
	}
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, bin, args...)
	cmd.Env = append(os.Environ(), "ECO_CONTROL_SOCKET="+socket)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		return "", ecoError("run eco "+args[0], err, stderr.String())
	}
	return string(out), nil
}

func ListEcoPending(ctx context.Context) ([]EcoPendingRequest, error) {
	out, err := runEcoControl(ctx, "control", "pending")
	if err != nil {
		return []EcoPendingRequest{}, err
	}
	return ParseEcoPending(out), nil
}

func RemoveEcoHost(alias string) error {
	if !ecoHostname.MatchString(alias) || len(alias) > 64 || strings.Contains(alias, "..") {
		return errors.New("invalid Eco host alias")
	}
	_, err := runEcoControl(context.Background(), "host", "remove", alias)
	return err
}

func validEcoRequest(code string) bool {
	digits, ticket, hasTicket := strings.Cut(code, "@")
	return ecoCode.MatchString(digits) && ((!hasTicket && digits != "known") || ecoCode.MatchString(ticket))
}

func ApproveEcoPending(ctx context.Context, code, access string) error {
	if !validEcoRequest(code) {
		return errors.New("invalid Eco request code")
	}
	mode := strings.TrimSpace(access)
	if mode == "" {
		mode = "full"
	}
	// Eco invitations require two-way pairing and identify the request by its ticket.
	if strings.HasPrefix(code, "known@") {
		mode = "both"
	} else if mode != "full" && mode != "guest" {
		return errors.New("invalid Eco access level")
	}
	_, err := runEcoControl(ctx, "control", "approve", code, mode)
	return err
}

func DenyEcoPending(ctx context.Context, code string) error {
	if !validEcoRequest(code) {
		return errors.New("invalid Eco request code")
	}
	_, err := runEcoControl(ctx, "control", "deny", code)
	return err
}

func CreateEcoInvite(ctx context.Context) (EcoInvite, error) {
	out, err := runEcoControl(ctx, "invite")
	if err != nil {
		return EcoInvite{}, err
	}
	return ParseEcoInvite(out)
}

func CancelEcoInvite(ctx context.Context) error {
	_, err := runEcoControl(ctx, "invite", "cancel")
	return err
}

func ecoPairCommand(ctx context.Context, name string, args ...string) (*exec.Cmd, error) {
	if name != "" {
		if !validEcoName(name) {
			return nil, errors.New("invalid Eco device name")
		}
		args = append(args, name)
	}
	bin, err := findEcoBinary()
	if err != nil {
		return nil, err
	}
	if runtime.GOOS == "android" && args[0] == "pair" {
		key := os.Getenv("ECO_KEY")
		if key == "" {
			return nil, errors.New("missing Android Eco client key path")
		}
		if _, err := os.Stat(key); errors.Is(err, os.ErrNotExist) {
			if err := exec.CommandContext(ctx, bin, "keygen", key).Run(); err != nil {
				return nil, fmt.Errorf("create Eco client identity: %w", err)
			}
		} else if err != nil {
			return nil, err
		}
	}
	return exec.CommandContext(ctx, bin, args...), nil
}

func JoinEcoInvite(ctx context.Context, code, name string) (EcoPairedHost, error) {
	if !ecoCode.MatchString(code) {
		return EcoPairedHost{}, errors.New("invalid Eco invite code")
	}
	ctx, cancel := context.WithTimeout(ctx, 2*time.Minute)
	defer cancel()
	cmd, err := ecoPairCommand(ctx, name, "join")
	if err != nil {
		return EcoPairedHost{}, err
	}
	cmd.Stdin = strings.NewReader(code + "\n")
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		return EcoPairedHost{}, ecoError("join Eco invite", err, stderr.String())
	}
	alias, key, ok := ParseEcoPaired(string(out))
	if !ok {
		return EcoPairedHost{}, errors.New("missing Eco pairing confirmation")
	}
	return EcoPairedHost{Alias: alias, ServerKey: key}, nil
}

type EcoPairManager struct {
	mu       sync.Mutex
	sessions map[string]*ecoPairSession
}

type ecoPairSession struct {
	status EcoPairStatus
	cancel context.CancelFunc
	done   chan struct{}
}

func (m *EcoPairManager) Start(address, name string) (EcoPairStatus, error) {
	if !validEcoAddress(address) {
		return EcoPairStatus{}, errors.New("invalid Eco address, expected host:port")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	cmd, err := ecoPairCommand(ctx, name, "pair", address)
	if err != nil {
		cancel()
		return EcoPairStatus{}, err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		cancel()
		return EcoPairStatus{}, err
	}
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	if err := cmd.Start(); err != nil {
		cancel()
		return EcoPairStatus{}, err
	}

	id := uuid.NewString()
	session := &ecoPairSession{status: EcoPairStatus{SessionID: id, Status: "waiting", Address: address}, cancel: cancel, done: make(chan struct{})}
	m.mu.Lock()
	if m.sessions == nil {
		m.sessions = make(map[string]*ecoPairSession)
	}
	m.sessions[id] = session
	m.mu.Unlock()

	verified := make(chan struct{})
	go func() {
		defer cancel()
		var alias, serverName string
		scanner := bufio.NewScanner(stdout)
		for scanner.Scan() {
			line := scanner.Text()
			if code, server, ok := ParseEcoPairVerification(line); ok {
				serverName = server
				m.mu.Lock()
				if session.status.Code == "" {
					session.status.Code = code
					session.status.ServerName = server
					close(verified)
				}
				m.mu.Unlock()
			}
			if paired, _, ok := ParseEcoPaired(line); ok {
				alias = paired
			}
		}
		if scanner.Err() != nil {
			stdout.Close()
		}
		err := cmd.Wait()
		m.mu.Lock()
		alreadyCancelled := session.status.Status == "cancelled"
		m.mu.Unlock()
		var hostErr error
		resolvedAlias := resolveEcoHostAlias(name, serverName, alias, address)
		if !alreadyCancelled && err == nil && resolvedAlias != "" {
			resolvedAlias, hostErr = ensureEcoHost(ctx, cmd.Path, resolvedAlias, address, name != "")
		}
		m.mu.Lock()
		defer m.mu.Unlock()
		status := &session.status
		switch {
		case status.Status == "cancelled":
		case err == nil && resolvedAlias != "" && hostErr == nil:
			status.Status, status.Alias = "paired", resolvedAlias
		case hostErr != nil:
			status.Status, status.Error = "error", hostErr.Error()
		case ctx.Err() != nil:
			status.Status, status.Error = "error", "Eco pairing timed out"
		case err != nil:
			status.Status, status.Error = "error", ecoError("pair with "+address, err, stderr.String()).Error()
		default:
			status.Status, status.Error = "error", "missing Eco pairing confirmation"
		}
		close(session.done)
		time.AfterFunc(5*time.Minute, func() {
			m.mu.Lock()
			delete(m.sessions, id)
			m.mu.Unlock()
		})
	}()
	select {
	case <-verified:
	case <-session.done:
	case <-time.After(10 * time.Second):
	}
	return m.Status(id)
}

func sanitizeEcoAlias(raw string) string {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return ""
	}
	var b strings.Builder
	for _, r := range raw {
		switch {
		case (r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') || r == '_' || r == '-' || r == '.':
			b.WriteRune(r)
		case r == ' ':
			b.WriteByte('-')
		}
	}
	out := strings.Trim(b.String(), "-.")
	for strings.Contains(out, "..") {
		out = strings.ReplaceAll(out, "..", ".")
	}
	if len(out) > 64 {
		out = out[:64]
	}
	if !ecoHostname.MatchString(out) {
		return ""
	}
	return out
}

func resolveEcoHostAlias(explicitName, serverName, pairedAlias, address string) string {
	if explicitName = strings.TrimSpace(explicitName); explicitName != "" {
		return explicitName
	}
	if pairedAlias != "" && !strings.EqualFold(pairedAlias, "localhost") {
		return pairedAlias
	}
	if fromServer := sanitizeEcoAlias(serverName); fromServer != "" && !strings.EqualFold(fromServer, "localhost") {
		return fromServer
	}
	if pairedAlias == "" {
		return ""
	}
	if host, _, err := net.SplitHostPort(address); err == nil {
		if fromAddr := sanitizeEcoAlias(strings.ReplaceAll(host, ":", "-")); fromAddr != "" {
			return fromAddr
		}
	}
	return pairedAlias
}

func hostEntryAddress(host HostEntry) string {
	if host.HostName == "" {
		return ""
	}
	if host.Port > 0 {
		return net.JoinHostPort(host.HostName, strconv.Itoa(host.Port))
	}
	return host.HostName
}

func ensureEcoHost(ctx context.Context, bin, alias, address string, explicit bool) (string, error) {
	hosts, _ := LoadDefaultConfig()
	used := make(map[string]HostEntry, len(hosts))
	for _, host := range hosts {
		used[host.Alias] = host
		if hostEntryAddress(host) == address {
			if host.Alias == alias || !explicit {
				return host.Alias, nil
			}
		}
	}
	finalAlias := alias
	if existing, exists := used[finalAlias]; exists && hostEntryAddress(existing) != address {
		for n := 2; ; n++ {
			candidate := fmt.Sprintf("%s-%d", alias, n)
			if _, taken := used[candidate]; !taken {
				finalAlias = candidate
				break
			}
		}
	}
	ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	args := []string{"host", "add", finalAlias, address}
	if runtime.GOOS == "android" {
		if key := os.Getenv("ECO_KEY"); key != "" {
			args = append(args, key)
		}
	}
	cmd := exec.CommandContext(ctx, bin, args...)
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		return "", ecoError("register Eco host "+finalAlias, err, stderr.String())
	}
	return finalAlias, nil
}

func (m *EcoPairManager) Status(sessionID string) (EcoPairStatus, error) {
	m.mu.Lock()
	defer m.mu.Unlock()
	session := m.sessions[sessionID]
	if session == nil {
		return EcoPairStatus{}, errors.New("unknown Eco pairing session")
	}
	return session.status, nil
}

func (m *EcoPairManager) Cancel(sessionID string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if session := m.sessions[sessionID]; session != nil && session.status.Status == "waiting" {
		session.status.Status = "cancelled"
		session.cancel()
	}
}
