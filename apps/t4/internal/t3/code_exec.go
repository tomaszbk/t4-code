package t3

import (
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
	"unicode/utf8"
)

type CodeExecRequest struct {
	ExecID   string `json:"execId"`
	Language string `json:"language"`
	Code     string `json:"code"`
	Cwd      string `json:"cwd"`
}

type CodeExecEvent struct {
	ExecID   string `json:"execId"`
	Chunk    string `json:"chunk"`
	Running  bool   `json:"running"`
	ExitCode int    `json:"exitCode"`
	Error    string `json:"error,omitempty"`
}

// Stdout and stderr share this writer so os/exec serializes writes from both.
// Preserve incomplete UTF-8 characters across pipe reads.
type codeOutput struct {
	emit func(string)
	tail []byte
}

func (w *codeOutput) Write(p []byte) (int, error) {
	data := append(w.tail, p...)
	n := len(data)
	for i := len(data) - 1; i >= 0 && i >= len(data)-utf8.UTFMax; i-- {
		if utf8.RuneStart(data[i]) {
			if !utf8.FullRune(data[i:]) {
				n = i
			}
			break
		}
	}
	if n > 0 {
		w.emit(string(data[:n]))
	}
	w.tail = append(data[:0], data[n:]...)
	return len(p), nil
}

func snippetCommand(ctx context.Context, req CodeExecRequest) (*exec.Cmd, func(), error) {
	lang := strings.ToLower(strings.TrimSpace(req.Language))
	cleanup := func() {}
	var cmd *exec.Cmd
	switch lang {
	case "bash", "sh", "zsh", "shell", "python", "python3", "node", "js", "javascript":
		var args []string
		switch lang {
		case "shell":
			lang = "sh"
		case "python", "python3":
			lang = "python3"
			if _, err := exec.LookPath(lang); err != nil {
				lang = "python"
			}
			args = []string{"-u", "-"}
		case "js", "javascript":
			lang = "node"
		}
		cmd = exec.CommandContext(ctx, lang, args...)
		cmd.Stdin = strings.NewReader(req.Code)
	case "go", "ts", "typescript":
		dir, err := os.MkdirTemp("", "t4-code-*")
		if err != nil {
			return nil, nil, err
		}
		cleanup = func() { _ = os.RemoveAll(dir) }
		path := filepath.Join(dir, "main.ts")
		if lang == "go" {
			path = filepath.Join(dir, "main.go")
			cmd = exec.CommandContext(ctx, "go", "run", path)
		} else if tsx, err := exec.LookPath("tsx"); err == nil {
			cmd = exec.CommandContext(ctx, tsx, path)
		} else {
			cmd = exec.CommandContext(ctx, "node", "--experimental-strip-types", path)
		}
		if err = os.WriteFile(path, []byte(req.Code), 0600); err != nil {
			cleanup()
			return nil, nil, err
		}
	default:
		return nil, nil, fmt.Errorf("unsupported language %q", req.Language)
	}
	cmd.Dir = req.Cwd
	cmd.WaitDelay = 2 * time.Second
	configureSnippetProcess(cmd)
	return cmd, cleanup, nil
}

// StartCodeExec only runs snippets explicitly submitted for execution on this PC.
func (m *Manager) StartCodeExec(req CodeExecRequest) error {
	if strings.TrimSpace(req.ExecID) == "" {
		return fmt.Errorf("execution ID is required")
	}
	if info, err := os.Stat(req.Cwd); err != nil || !info.IsDir() {
		return fmt.Errorf("working directory %q is unavailable on this PC", req.Cwd)
	}
	ctx, cancel := context.WithCancel(m.ctx)
	cmd, cleanup, err := snippetCommand(ctx, req)
	if err != nil {
		cancel()
		return err
	}
	emit := func(ev CodeExecEvent) {
		ev.ExecID = req.ExecID
		if m.sink != nil {
			m.sink.EmitCodeExec(ev)
		}
	}
	// os/exec starts its output copier during Start. Hold the first chunk
	// until the running event has reached the frontend, even for fast programs.
	started := make(chan struct{})
	out := &codeOutput{emit: func(s string) {
		<-started
		emit(CodeExecEvent{Running: true, Chunk: s})
	}}
	cmd.Stdout, cmd.Stderr = out, out
	m.mu.Lock()
	defer m.mu.Unlock()
	if _, ok := m.executions[req.ExecID]; ok {
		err = fmt.Errorf("execution %q is already running", req.ExecID)
	} else {
		err = cmd.Start()
	}
	if err != nil {
		cleanup()
		cancel()
		return err
	}
	m.executions[req.ExecID] = cancel
	m.execWG.Add(1)
	go func() {
		defer m.execWG.Done()
		defer cancel()
		defer cleanup()
		emit(CodeExecEvent{Running: true})
		close(started)
		err := cmd.Wait()
		if len(out.tail) > 0 {
			out.emit(string(out.tail))
		}
		ev := CodeExecEvent{ExitCode: cmd.ProcessState.ExitCode()}
		if ctx.Err() != nil {
			ev.Error = "execution canceled"
		} else if err != nil {
			ev.Error = err.Error()
		}
		m.mu.Lock()
		delete(m.executions, req.ExecID)
		m.mu.Unlock()
		emit(ev)
	}()
	return nil
}

func (m *Manager) StopCodeExec(execID string) error {
	m.mu.RLock()
	cancel := m.executions[execID]
	m.mu.RUnlock()
	if cancel == nil {
		return fmt.Errorf("execution %q is not running", execID)
	}
	cancel()
	return nil
}
