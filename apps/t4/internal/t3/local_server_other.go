//go:build !unix

package t3

import "os"

func terminateProcess(p *os.Process) error { return p.Kill() }
