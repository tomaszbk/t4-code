//go:build linux && !android

package overlay

import (
	"os"
	"strconv"
	"testing"
	"time"

	"golang.org/x/sys/unix"
)

// The test binary stands in for t4-voz: it answers every packet on fd 3.
func init() {
	if os.Getenv("T4_FAKE_VOZ") != "1" {
		return
	}
	if len(os.Args) != 2 {
		os.Exit(2)
	}
	if ms, err := strconv.ParseInt(os.Args[1], 10, 64); err != nil || ms <= 0 {
		os.Exit(2)
	}
	buf := make([]byte, maxEngineMessage)
	for {
		n, _, err := unix.Recvfrom(3, buf, 0)
		if err == unix.EAGAIN {
			time.Sleep(time.Millisecond)
			continue
		}
		if err != nil || n == 0 || string(buf[:n]) == "exit" {
			os.Exit(0)
		}
		_ = unix.Send(3, append([]byte("echo "), buf[:n]...), unix.MSG_NOSIGNAL)
	}
}

func TestLinuxEngine(t *testing.T) {
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("T4_VOZ_HELPER", exe)
	t.Setenv("T4_FAKE_VOZ", "1")
	e, err := openEngine()
	if err != nil {
		t.Fatal(err)
	}
	defer e.Close()
	for _, m := range []string{"one", "two"} {
		if err := e.Send([]byte(m)); err != nil {
			t.Fatal(err)
		}
	}
	for _, want := range []string{"echo one", "echo two"} {
		var got []byte
		eventually(t, want, func() bool { got, err = e.Next(); return err != nil || got != nil })
		if err != nil || string(got) != want {
			t.Fatalf("got %q, %v", got, err)
		}
	}
	_ = e.Send([]byte("exit"))
	eventually(t, "end of the helper", func() bool { _, err := e.Next(); return err != nil })
	e.Close()
	if e.Send([]byte("x")) == nil {
		t.Error("sent to a closed engine")
	}
}
