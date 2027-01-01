package ssh

import (
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"testing"
	"time"
)

func TestParseEcoPending(t *testing.T) {
	if got := ParseEcoPending("none\n"); got == nil || len(got) != 0 {
		t.Fatalf("expected empty array, got %#v", got)
	}
	got := ParseEcoPending("pending\t6588-3474\tkey\tmy phone\t127.0.0.1:58125\tid\r\n" +
		"pending\tbad code\tkey\tbad\taddr\tid\npending\tshort\n" +
		"pending\t1234-0000\tkey2\tmac\t[::1]:88\tid2")
	want := []EcoPendingRequest{{"6588-3474", "key", "my phone", "127.0.0.1:58125", "id"}, {"1234-0000", "key2", "mac", "[::1]:88", "id2"}}
	if !slices.Equal(got, want) {
		t.Fatalf("got %#v", got)
	}
}

func TestParseEcoInvite(t *testing.T) {
	got, err := ParseEcoInvite("invite\tPXQK-G9GN\t300\r\n")
	if err != nil || got != (EcoInvite{"PXQK-G9GN", 300}) {
		t.Fatalf("%+v %v", got, err)
	}
	for _, bad := range []string{"none", "pending\tabc\t12", "invite\tabc\t0", "invite\tabc\t-1", "invite\tabc\t300s", "invite\ta b\t300", "invite\t\t300"} {
		if _, err := ParseEcoInvite(bad); err == nil {
			t.Errorf("accepted %q", bad)
		}
	}
}

func TestParseEcoPairVerification(t *testing.T) {
	code, name, ok := ParseEcoPairVerification("verification code 6588-3474 from My Mac; approve it on the server if it shows the same code\n")
	if !ok || code != "6588-3474" || name != "My Mac" {
		t.Fatalf("%q %q %v", code, name, ok)
	}
	for _, bad := range []string{"paired with host", "verification code --bad from mac;", "verification code abc from ;", "verification code abc from mac"} {
		if _, _, ok := ParseEcoPairVerification(bad); ok {
			t.Errorf("accepted %q", bad)
		}
	}
}

func TestParseEcoPaired(t *testing.T) {
	alias, key, ok := ParseEcoPaired("paired with host:80, server key abc\npaired\tmy-mac\tabc\r\n")
	if !ok || alias != "my-mac" || key != "abc" {
		t.Fatalf("%q %q %v", alias, key, ok)
	}
	for _, bad := range []string{"paired with host:80, server key abc", "paired\tmac", "paired\tmac\t", "paired\t--bad\tkey", "paired\ta/b\tkey", "paired\tmac\tkey\textra"} {
		if _, _, ok := ParseEcoPaired(bad); ok {
			t.Errorf("accepted %q", bad)
		}
	}
}

func TestEcoPairInputs(t *testing.T) {
	for _, addr := range []string{"mac.local:22", "192.168.1.10:65535", "[::1]:1", "[fe80::1%en0]:4444"} {
		if !validEcoAddress(addr) {
			t.Errorf("rejected %q", addr)
		}
	}
	for _, addr := range []string{"", "-flag:80", ":80", "host", "host:", "host:0", "host:65536", "host:+22", "host:http", "user@host:80", "a/b:80", "bad host:80", "::1:22", "[bad]:80", "host;cmd:80"} {
		if validEcoAddress(addr) {
			t.Errorf("accepted %q", addr)
		}
	}
	for _, name := range []string{"-flag", "a b", "a\nb", "a\x00b", "a/b", "user@host"} {
		if validEcoName(name) {
			t.Errorf("accepted %q", name)
		}
	}
	for _, code := range []string{"", "--help", "a/b", "abc\n", "a b", "a;b", "a_b"} {
		if ecoCode.MatchString(code) {
			t.Errorf("accepted %q", code)
		}
	}
}

func fakePairingCLI(t *testing.T, script string) string {
	t.Helper()
	if runtime.GOOS == "windows" {
		t.Skip("requires POSIX shell")
	}
	dir := t.TempDir()
	t.Setenv("T4_NATIVE_LIB_DIR", "")
	t.Setenv("PATH", dir)
	t.Setenv("ECO_HOME", dir)
	t.Setenv("ECO_CONTROL_SOCKET", "")
	if err := os.WriteFile(filepath.Join(dir, "eco"), []byte("#!/bin/sh\nset -eu\n"+script), 0700); err != nil {
		t.Fatal(err)
	}
	return dir
}

func TestRemoveEcoHost(t *testing.T) {
	dir := fakePairingCLI(t, `
test "$#" = 3 && test "$1" = host && test "$2" = remove || exit 1
echo "$3" > "$ECO_HOME/removed"
if [ "$3" = missing ]; then echo "unknown host" >&2; exit 1; fi
`)
	for _, alias := range []string{"", "--help", "bad host", "a/b", "a;b", "a\nb", "a..b", strings.Repeat("x", 65)} {
		if err := RemoveEcoHost(alias); err == nil {
			t.Fatalf("accepted %q", alias)
		}
	}
	if err := RemoveEcoHost("missing"); err == nil || !strings.Contains(err.Error(), "unknown host") {
		t.Fatalf("expected CLI failure, got %v", err)
	}
	if err := RemoveEcoHost("my-mac.local"); err != nil {
		t.Fatal(err)
	}
	if got, err := os.ReadFile(filepath.Join(dir, "removed")); err != nil || string(got) != "my-mac.local\n" {
		t.Fatalf("unexpected alias %q: %v", got, err)
	}
}

func TestEcoControlAndJoin(t *testing.T) {
	fakePairingCLI(t, `
case "$*" in
 "join phone") read -r code; test "$code" = AB-12; printf 'paired\tmac\tkey\n'; exit 0 ;;
 "control pending") test "$ECO_CONTROL_SOCKET" = "$ECO_HOME/control"; echo "eco: control endpoint unavailable" >&2; exit 1 ;;
esac
test "$ECO_CONTROL_SOCKET" = custom
case "$*" in
 invite) printf 'invite\tAB-12\t300\n' ;;
 "invite cancel"|"control approve 1234-5678 full"|"control approve 1234-5678 guest"|"control deny 1234-5678"|"control approve known@ticket both"|"control deny known@ticket") echo ok ;;
 *) exit 1 ;;
esac
`)
	ctx := t.Context()
	if got, err := ListEcoPending(ctx); err == nil || len(got) != 0 {
		t.Fatalf("expected error when control socket unavailable, got %v %v", got, err)
	}
	t.Setenv("ECO_CONTROL_SOCKET", "custom")
	if invite, err := CreateEcoInvite(ctx); err != nil || invite.Code != "AB-12" {
		t.Fatalf("%v %v", invite, err)
	}
	if host, err := JoinEcoInvite(ctx, "AB-12", "phone"); err != nil || host.Alias != "mac" || host.ServerKey != "key" {
		t.Fatalf("%v %v", host, err)
	}
	for _, err := range []error{
		CancelEcoInvite(ctx),
		ApproveEcoPending(ctx, "1234-5678", ""),
		ApproveEcoPending(ctx, "1234-5678", "guest"),
		DenyEcoPending(ctx, "1234-5678"),
		ApproveEcoPending(ctx, "known@ticket", "guest"),
		DenyEcoPending(ctx, "known@ticket"),
	} {
		if err != nil {
			t.Fatal(err)
		}
	}
	if err := ApproveEcoPending(ctx, "1234-5678", "admin"); err == nil {
		t.Fatal("accepted invalid access level")
	}
}

func TestEcoPairSessions(t *testing.T) {
	dir := fakePairingCLI(t, `
case "$*" in
 "pair mac:22 phone") echo 'verification code 1111-2222 from mac; approve it on the server'; exec /bin/sleep 30 ;;
 "pair mac:23") printf 'paired\twork\tkey\n' ;;
 "pair mac:24") echo denied >&2; exit 1 ;;
 "pair mac:25") printf 'paired\tbadhost\tkey\n' ;;
 "pair 100.1.1.2:8443") printf 'verification code 3333-4444 from My MacBook Pro; approve it\npaired\tlocalhost\tkey\n' ;;
 "pair 100.1.1.3:8443") printf 'verification code 5555-6666 from My MacBook Pro; approve it\npaired\tlocalhost\tkey\n' ;;
 "host list") [ -f "$ECO_HOME/hosts.txt" ] && /bin/cat "$ECO_HOME/hosts.txt" || true ;;
 "host add work mac:23") echo added > "$ECO_HOME/added"; printf 'work\tmac:23\t\t\n' >> "$ECO_HOME/hosts.txt" ;;
 "host add My-MacBook-Pro 100.1.1.2:8443") printf 'My-MacBook-Pro\t100.1.1.2:8443\t\t\n' >> "$ECO_HOME/hosts.txt" ;;
 "host add My-MacBook-Pro-2 100.1.1.3:8443") printf 'My-MacBook-Pro-2\t100.1.1.3:8443\t\t\n' >> "$ECO_HOME/hosts.txt" ;;
 "host add badhost mac:25") echo "cannot write hosts.conf" >&2; exit 1 ;;
 *) exit 1 ;;
esac
`)
	var m EcoPairManager
	waiting, err := m.Start("mac:22", "phone")
	if err != nil {
		t.Fatal(err)
	}
	defer m.Cancel(waiting.SessionID)
	if waiting.Status != "waiting" || waiting.Code != "1111-2222" || waiting.ServerName != "mac" || waiting.SessionID == "" {
		t.Fatalf("%+v", waiting)
	}
	paired, err := m.Start("mac:23", "")
	if err != nil || paired.Status != "paired" || paired.Alias != "work" {
		t.Fatalf("%+v %v", paired, err)
	}
	if _, err := os.Stat(filepath.Join(dir, "added")); err != nil {
		t.Fatal(err)
	}
	denied, err := m.Start("mac:24", "")
	if err != nil || denied.Status != "error" || !strings.Contains(denied.Error, "denied") {
		t.Fatalf("%+v %v", denied, err)
	}
	hostAddErr, err := m.Start("mac:25", "")
	if err != nil || hostAddErr.Status != "error" || !strings.Contains(hostAddErr.Error, "cannot write hosts.conf") {
		t.Fatalf("%+v %v", hostAddErr, err)
	}
	waitPaired := func(address string) EcoPairStatus {
		t.Helper()
		st, err := m.Start(address, "")
		if err != nil {
			t.Fatal(err)
		}
		m.mu.Lock()
		done := m.sessions[st.SessionID].done
		m.mu.Unlock()
		select {
		case <-done:
		case <-time.After(5 * time.Second):
			t.Fatalf("pair %s did not finish", address)
		}
		final, err := m.Status(st.SessionID)
		if err != nil {
			t.Fatal(err)
		}
		return final
	}
	androidFirst := waitPaired("100.1.1.2:8443")
	if androidFirst.Status != "paired" || androidFirst.Alias != "My-MacBook-Pro" {
		t.Fatalf("expected server name instead of localhost: %+v", androidFirst)
	}
	androidSecond := waitPaired("100.1.1.3:8443")
	if androidSecond.Status != "paired" || androidSecond.Alias != "My-MacBook-Pro-2" {
		t.Fatalf("expected unique alias on collision: %+v", androidSecond)
	}
	m.Cancel(waiting.SessionID)
	m.mu.Lock()
	done := m.sessions[waiting.SessionID].done
	m.mu.Unlock()
	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatal("pair process did not stop")
	}
	if got, err := m.Status(waiting.SessionID); err != nil || got.Status != "cancelled" {
		t.Fatalf("%+v %v", got, err)
	}
	if _, err := m.Status("unknown"); err == nil {
		t.Fatal("accepted unknown session")
	}
}
