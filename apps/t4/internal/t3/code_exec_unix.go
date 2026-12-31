//go:build unix

package t3

import (
	"os/exec"
	"syscall"
)

// A shell or go run can have children holding the output pipe open.
// Cancellation targets only the new process group owned by this snippet.
func configureSnippetProcess(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	cmd.Cancel = func() error { return syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL) }
}
