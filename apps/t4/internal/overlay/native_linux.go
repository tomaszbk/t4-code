//go:build linux && !android

package overlay

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"sync"
	"time"

	"golang.org/x/sys/unix"
)

// The floating bar on Linux is a separate GTK 3 process (linux/voz), so it does not
// share GTK with WebKit and T4 builds without its headers. Its fd 3 is a SOCK_SEQPACKET
// socket: one JSON message per packet. Closing the socket ends the process.
const helperName = "t4-voz"

func findHelper() string {
	candidates := []string{os.Getenv("T4_VOZ_HELPER")}
	if exe, err := os.Executable(); err == nil {
		if real, err := filepath.EvalSymlinks(exe); err == nil {
			exe = real
		}
		dir := filepath.Dir(exe)
		candidates = append(candidates, filepath.Join(dir, "lib", helperName), filepath.Join(dir, "..", "lib", "t4", helperName))
	}
	for _, path := range append(candidates, "/usr/lib/t4/"+helperName) {
		if !filepath.IsAbs(path) {
			continue
		}
		if st, err := os.Stat(path); err == nil && st.Mode().IsRegular() && st.Mode()&0o111 != 0 {
			return path
		}
	}
	return ""
}

func nativeAvailable() bool {
	return findHelper() != "" && (os.Getenv("WAYLAND_DISPLAY") != "" || os.Getenv("DISPLAY") != "")
}

type linuxEngine struct {
	mu   sync.Mutex
	fd   int
	buf  []byte
	proc *os.Process
	done chan struct{}
}

func openEngine() (Engine, error) {
	path := findHelper()
	if path == "" {
		return nil, errors.New("the floating annotation helper (t4-voz) is not installed")
	}
	var now unix.Timespec
	if err := unix.ClockGettime(unix.CLOCK_MONOTONIC, &now); err != nil {
		return nil, err
	}
	pair, err := unix.Socketpair(unix.AF_UNIX, unix.SOCK_SEQPACKET|unix.SOCK_CLOEXEC|unix.SOCK_NONBLOCK, 0)
	if err != nil {
		return nil, err
	}
	remote := os.NewFile(uintptr(pair[1]), "t4-voz")
	defer remote.Close()
	cmd := exec.Command(path, strconv.FormatInt(now.Nano()/int64(time.Millisecond), 10))
	cmd.ExtraFiles = []*os.File{remote}
	e := &linuxEngine{fd: pair[0], buf: make([]byte, maxEngineMessage), done: make(chan struct{})}
	started := make(chan error, 1)
	go func() {
		// The helper dies with the thread that started it (PR_SET_PDEATHSIG), so that
		// thread has to live as long as the helper.
		runtime.LockOSThread()
		defer runtime.UnlockOSThread()
		defer close(e.done)
		err := cmd.Start()
		started <- err
		if err == nil {
			_ = cmd.Wait()
		}
	}()
	if err := <-started; err != nil {
		_ = unix.Close(pair[0])
		return nil, err
	}
	e.proc = cmd.Process
	return e, nil
}

func (e *linuxEngine) Send(command []byte) error {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.fd < 0 {
		return errors.New("the annotation bar is closed")
	}
	return unix.Send(e.fd, command, unix.MSG_NOSIGNAL)
}

func (e *linuxEngine) Next() ([]byte, error) {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.fd < 0 {
		return nil, errors.New("the annotation bar is closed")
	}
	n, _, err := unix.Recvfrom(e.fd, e.buf, 0)
	switch {
	case errors.Is(err, unix.EAGAIN) || errors.Is(err, unix.EINTR):
		return nil, nil
	case err != nil:
		return nil, err
	case n == 0:
		return nil, errors.New("the annotation bar closed unexpectedly")
	}
	return e.buf[:n], nil
}

func (e *linuxEngine) Close() {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.fd < 0 {
		return
	}
	_ = unix.Close(e.fd)
	e.fd = -1
	go func() {
		select {
		case <-e.done:
		case <-time.After(3 * time.Second):
			_ = e.proc.Kill()
		}
	}()
}
