package ssh

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os/exec"
	"strconv"
	"strings"
	"time"
)

const defaultRemotePort = 3773

// Target is an SSH destination: an alias of ~/.ssh/config, or a host typed by the user.
type Target struct {
	Alias    string  `json:"alias"`
	Hostname string  `json:"hostname"`
	Username *string `json:"username"`
	Port     *int    `json:"port"`
}

// Key identifies the tunnel of a target.
func (t Target) Key() string {
	_, args, err := t.args()
	if err != nil {
		return t.Alias
	}
	return strings.Join(args, " ")
}

func validHost(host string) bool {
	return host != "" && !strings.HasPrefix(host, "-") && !strings.ContainsAny(host, " \t\r\n@/")
}

// args returns the destination and the flags that select it.
func (t Target) args() (string, []string, error) {
	host := t.Alias
	if host == "" {
		host = t.Hostname
	}
	if !validHost(host) {
		return "", nil, errors.New("invalid SSH host")
	}
	var flags []string
	if t.Username != nil && *t.Username != "" {
		if !validHost(*t.Username) {
			return "", nil, errors.New("invalid SSH user")
		}
		flags = append(flags, "-l", *t.Username)
	}
	if t.Port != nil {
		if *t.Port < 1 || *t.Port > 65535 {
			return "", nil, errors.New("invalid SSH port")
		}
		flags = append(flags, "-p", strconv.Itoa(*t.Port))
	}
	return host, append(flags, "--", host), nil
}

func command(ctx context.Context, t Target, options []string, remote string) (*exec.Cmd, error) {
	_, destination, err := t.args()
	if err != nil {
		return nil, err
	}
	args := append([]string{"-o", "BatchMode=yes", "-o", "ConnectTimeout=10"}, options...)
	args = append(args, destination...)
	if remote != "" {
		args = append(args, remote)
	}
	return exec.CommandContext(ctx, "ssh", args...), nil
}

// Resolve asks OpenSSH itself what an alias means, so Match blocks and includes count.
func Resolve(ctx context.Context, alias string) (Target, error) {
	alias = strings.TrimSpace(alias)
	if !validHost(alias) {
		return Target{}, errors.New("invalid SSH host")
	}
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, "ssh", "-G", "--", alias).Output()
	if err != nil {
		return Target{}, fmt.Errorf("resolve %s: %w", alias, err)
	}
	return parseResolved(alias, string(out)), nil
}

func parseResolved(alias, output string) Target {
	t := Target{Alias: alias, Hostname: alias}
	for _, line := range strings.Split(output, "\n") {
		key, value, _ := strings.Cut(strings.TrimSpace(line), " ")
		switch key {
		case "hostname":
			t.Hostname = value
		case "user":
			t.Username = &value
		case "port":
			if port, err := strconv.Atoi(value); err == nil {
				t.Port = &port
			}
		}
	}
	return t
}

// remotePairing looks where T3 installs its command, because a non-interactive SSH shell
// often has a short PATH.
const remotePairing = `PATH="$HOME/.t3/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH" t3 auth pairing create --ttl 5m --label T4 --json`

// RemotePairingToken asks the T3 Server of an SSH host for a single-use pairing code.
func RemotePairingToken(ctx context.Context, t Target) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, 40*time.Second)
	defer cancel()
	cmd, err := command(ctx, t, nil, remotePairing)
	if err != nil {
		return "", err
	}
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	out, err := cmd.Output()
	if err != nil {
		return "", sshError("pair with "+t.Hostname, err, stderr.String())
	}
	var payload struct {
		Credential string `json:"credential"`
	}
	if json.Unmarshal(out, &payload) != nil || strings.TrimSpace(payload.Credential) == "" {
		return "", errors.New("the remote t3 command did not return a pairing code")
	}
	return strings.TrimSpace(payload.Credential), nil
}

func sshError(action string, err error, stderr string) error {
	lines := strings.Split(strings.TrimSpace(stderr), "\n")
	if last := strings.TrimSpace(lines[len(lines)-1]); last != "" {
		return fmt.Errorf("could not %s: %s", action, last)
	}
	return fmt.Errorf("could not %s: %w", action, err)
}
