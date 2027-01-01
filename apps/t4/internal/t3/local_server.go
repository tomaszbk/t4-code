package t3

import (
	"context"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"time"
)

// A cold start after login takes about 20s on a MacBook Air.
const localServerStartTimeout = 60 * time.Second

const localServerStopTimeout = 10 * time.Second

// localServer is a T3 Server that T4 started, and so stops when it quits.
type localServer struct {
	cmd  *exec.Cmd
	done chan struct{}
	err  error
}

// EnsureLocalServer starts this computer's T3 Server with `t3 serve` when none answers, so T4
// alone can host threads here. A server that was already running, such as T3 Code's, is left
// alone; Stop ends only a server started here.
func (m *Manager) EnsureLocalServer() error {
	if runtime.GOOS == "android" || m.t3Home == "" {
		return nil
	}
	if m.localServerListening() {
		return nil
	}
	bin := findT3Binary(m.t3Home)
	if bin == "" {
		return errors.New("t3 CLI not found, so T4 cannot host threads on this computer")
	}
	logDir := filepath.Join(m.t3Home, "userdata", "logs")
	if err := os.MkdirAll(logDir, 0o700); err != nil {
		return err
	}
	// serve prints a pairing code, so only the owner may read its output.
	logPath := filepath.Join(logDir, "t4-server.log")
	out, err := os.OpenFile(logPath, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
	if err != nil {
		return err
	}
	defer out.Close()

	cmd := exec.Command(bin, "serve", "--base-dir", m.t3Home)
	cmd.Env = append(os.Environ(), "T3CODE_HOME="+m.t3Home)
	cmd.Stdout, cmd.Stderr = out, out
	m.mu.Lock()
	if m.ctx.Err() != nil {
		m.mu.Unlock()
		return nil
	}
	if err := cmd.Start(); err != nil {
		m.mu.Unlock()
		return fmt.Errorf("start t3 serve: %w", err)
	}
	server := &localServer{cmd: cmd, done: make(chan struct{})}
	m.localServer = server
	m.mu.Unlock()
	go func() {
		server.err = cmd.Wait()
		close(server.done)
	}()

	ctx, cancel := context.WithTimeout(m.ctx, localServerStartTimeout)
	defer cancel()
	tick := time.NewTicker(250 * time.Millisecond)
	defer tick.Stop()
	for {
		if m.localServerListening() {
			return nil
		}
		select {
		case <-server.done:
			// It also exits when another launcher started this home's server first.
			if m.localServerListening() {
				return nil
			}
			return fmt.Errorf("t3 serve exited (%v), see %s", server.err, logPath)
		case <-ctx.Done():
			return fmt.Errorf("T3 Server did not answer within %s, see %s", localServerStartTimeout, logPath)
		case <-tick.C:
		}
	}
}

func (m *Manager) localServerListening() bool {
	origin := m.runtimeOrigin()
	return origin != "" && Listening(origin)
}

// stopLocalServer asks the server T4 started to shut down, so it can end its agents cleanly.
func (m *Manager) stopLocalServer() {
	m.mu.Lock()
	server := m.localServer
	m.localServer = nil
	m.mu.Unlock()
	if server == nil {
		return
	}
	select {
	case <-server.done:
		return
	default:
	}
	if err := terminateProcess(server.cmd.Process); err != nil {
		_ = server.cmd.Process.Kill()
	}
	select {
	case <-server.done:
	case <-time.After(localServerStopTimeout):
		_ = server.cmd.Process.Kill()
		<-server.done
	}
}
