package t3

import (
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

type testEvents struct {
	code      chan CodeExecEvent
	terminals chan TerminalEvent
}

func (*testEvents) EmitState(AppSnapshot)                {}
func (*testEvents) EmitThreadView(ThreadView)            {}
func (*testEvents) EmitTextDelta(TextDeltaEvent)         {}
func (e *testEvents) EmitTerminalEvent(ev TerminalEvent) { e.terminals <- ev }
func (e *testEvents) EmitCodeExec(ev CodeExecEvent)      { e.code <- ev }

func (e *testEvents) nextCode(t *testing.T) CodeExecEvent {
	t.Helper()
	select {
	case ev := <-e.code:
		return ev
	case <-time.After(5 * time.Second):
		t.Fatal("execution event timed out")
		return CodeExecEvent{}
	}
}

func TestCodeExecLocal(t *testing.T) {
	if _, err := exec.LookPath("sh"); err != nil {
		t.Skip("shell unavailable")
	}
	events := &testEvents{code: make(chan CodeExecEvent, 10)}
	m := NewManager(nil, "", events)
	defer m.Stop()
	req := CodeExecRequest{ExecID: "block", Language: "sh", Cwd: t.TempDir(), Code: "printf 'hello'; printf ' stderr' >&2; exit 7"}
	if err := m.StartCodeExec(req); err != nil {
		t.Fatal(err)
	}
	var output strings.Builder
	for {
		ev := events.nextCode(t)
		if ev.ExecID != req.ExecID {
			t.Fatal(ev)
		}
		output.WriteString(ev.Chunk)
		if !ev.Running {
			if ev.ExitCode != 7 || ev.Error == "" || output.String() != "hello stderr" {
				t.Fatal(ev, output.String())
			}
			break
		}
	}
	req.Cwd = filepath.Join(req.Cwd, "missing")
	if err := m.StartCodeExec(req); err == nil {
		t.Fatal("accepted missing directory")
	}
	req.Language = "unsupported"
	req.Cwd = t.TempDir()
	if err := m.StartCodeExec(req); err == nil {
		t.Fatal("accepted unsupported language")
	}
}

func TestCodeExecCancel(t *testing.T) {
	if _, err := exec.LookPath("sh"); err != nil {
		t.Skip("shell unavailable")
	}
	events := &testEvents{code: make(chan CodeExecEvent, 10)}
	m := NewManager(nil, "", events)
	defer m.Stop()
	req := CodeExecRequest{ExecID: "slow", Language: "sh", Cwd: t.TempDir(), Code: "sleep 30 & printf ready; wait"}
	if err := m.StartCodeExec(req); err != nil {
		t.Fatal(err)
	}
	if ev := events.nextCode(t); !ev.Running || ev.Chunk != "" {
		t.Fatal(ev)
	}
	if ev := events.nextCode(t); !ev.Running || ev.Chunk != "ready" {
		t.Fatal(ev)
	}
	if err := m.StartCodeExec(req); err == nil {
		t.Fatal("accepted duplicate ID")
	}
	if err := m.StopCodeExec(req.ExecID); err != nil {
		t.Fatal(err)
	}
	if ev := events.nextCode(t); ev.Running || ev.ExitCode == 0 || !strings.Contains(ev.Error, "canceled") {
		t.Fatal(ev)
	}
}

func TestSnippetUnicode(t *testing.T) {
	var got []string
	w := codeOutput{emit: func(s string) { got = append(got, s) }}
	for _, b := range []byte("😀") {
		_, _ = w.Write([]byte{b})
	}
	if len(got) != 1 || got[0] != "😀" {
		t.Fatal(got)
	}
}

func TestSnippetLanguages(t *testing.T) {
	for _, tc := range []struct{ lang, program, source string }{
		{"bash", "bash", "printf ok"},
		{"zsh", "zsh", "printf ok"},
		{"python", "python3", "print('ok')"},
		{"js", "node", "console.log('ok')"},
		{"ts", "node", "const message: string = 'ok'; console.log(message)"},
		{"go", "go", "package main\nfunc main(){println(\"ok\")}"},
	} {
		t.Run(tc.lang, func(t *testing.T) {
			if _, err := exec.LookPath(tc.program); err != nil {
				t.Skip("runtime unavailable")
			}
			if tc.lang == "ts" {
				if _, err := exec.LookPath("tsx"); err != nil {
					if err := exec.Command("node", "--experimental-strip-types", "--version").Run(); err != nil {
						t.Skip("no TypeScript runtime")
					}
				}
			}
			cmd, cleanup, err := snippetCommand(t.Context(), CodeExecRequest{Language: tc.lang, Code: tc.source, Cwd: t.TempDir()})
			if err != nil {
				t.Fatal(err)
			}
			defer cleanup()
			if out, err := cmd.CombinedOutput(); err != nil || !strings.Contains(string(out), "ok") {
				t.Fatalf("%s: %v", out, err)
			}
		})
	}
}
