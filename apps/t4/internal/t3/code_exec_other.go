//go:build !unix

package t3

import "os/exec"

// Use CommandContext's default cancellation on non-Unix systems.
func configureSnippetProcess(*exec.Cmd) {}
