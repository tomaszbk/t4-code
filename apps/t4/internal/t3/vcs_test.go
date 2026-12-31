package t3

import (
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func TestGitLogAndPorcelain(t *testing.T) {
	raw := strings.Join([]string{"abc123456", "abc1234", "parent1 parent2", "A | subject\x1fwith punctuation", "Someone", "2026-01-01T00:00:00Z", "HEAD -> main, tag: v1, origin/main", ""}, "\x00")
	nodes, err := parseGitLog(raw)
	if err != nil || len(nodes) != 1 || !nodes[0].IsHead || len(nodes[0].Parents) != 2 || nodes[0].Refs[0] != "main" || nodes[0].Refs[1] != "tag: v1" {
		t.Fatalf("%+v %v", nodes, err)
	}
	if _, err = parseGitLog("broken"); err == nil {
		t.Fatal("accepted truncated record")
	}
	var page CommitGraphPage
	page.parseGitStatus("## main...origin/main [ahead 3, behind 4]\x00R  new name\x00old name\x00 M two\nlines\x00?? new\x00")
	want := []VCSFileStatus{{"new name", "R ", "old name"}, {"two\nlines", " M", ""}, {"new", "??", ""}}
	if page.Ahead != 3 || page.Behind != 4 || page.Branch != "main" || !reflect.DeepEqual(page.ChangedFiles, want) {
		t.Fatalf("%+v", page)
	}
}

func TestCommitGraphPages(t *testing.T) {
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not available")
	}
	dir := t.TempDir()
	if page, err := GetCommitGraph(dir, 1, 0); err != nil || page.VCSKind != "none" {
		t.Fatal(page, err)
	}
	git := func(args ...string) {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(cmd.Environ(), "GIT_CONFIG_GLOBAL="+os.DevNull, "GIT_CONFIG_NOSYSTEM=1", "GIT_AUTHOR_NAME=Tester", "GIT_AUTHOR_EMAIL=t@example.org", "GIT_COMMITTER_NAME=Tester", "GIT_COMMITTER_EMAIL=t@example.org")
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("git %v: %s %v", args, out, err)
		}
	}
	git("init", "-q", "-b", "main")
	if page, err := GetCommitGraph(dir, 1, 0); err != nil || page.Branch != "main" || len(page.Commits) != 0 {
		t.Fatal(page, err)
	}
	git("commit", "--allow-empty", "-m", "first")
	git("commit", "--allow-empty", "-m", "second")
	if err := os.WriteFile(filepath.Join(dir, "file with spaces"), nil, 0600); err != nil {
		t.Fatal(err)
	}
	page, err := GetCommitGraph(dir, 1, 0)
	if err != nil || !page.HasMore || len(page.Commits) != 1 || !page.Commits[0].IsHead || page.Commits[0].Subject != "second" || len(page.ChangedFiles) != 1 || len(page.Branches) != 1 {
		t.Fatal(page, err)
	}
	next, err := GetCommitGraph(dir, 1, 1)
	if err != nil || next.HasMore || len(next.Commits) != 1 || next.Commits[0].Hash != page.Commits[0].Parents[0] || next.Commits[0].IsHead {
		t.Fatal(next, err)
	}
}

func TestKaiGraph(t *testing.T) {
	raw := `[{"revision":"r2","working":true,"parents":["r1"],"branches":["main"]},{"revision":"r1","commit":"short","description":"title\nbody","written":1000}]`
	nodes, err := parseKaiLog(raw, 0)
	if err != nil || len(nodes) != 2 || nodes[0].Subject != "Working copy" || nodes[0].Parents[0] != nodes[1].Hash || nodes[1].Subject != "title" || nodes[1].DateISO != "1970-01-01T00:00:01Z" {
		t.Fatal(nodes, err)
	}
	if next, err := parseKaiLog(raw, 1); err != nil || !reflect.DeepEqual(next, nodes[1:]) {
		t.Fatal(next, err)
	}
}

func TestLocalKaiStateAndRevert(t *testing.T) {
	program, err := kaiProgram()
	if err != nil {
		t.Skip("kai not available")
	}
	dir := t.TempDir()
	kai := func(args ...string) {
		t.Helper()
		if _, err := repoRead(t.Context(), dir, program, args...); err != nil {
			t.Fatalf("kai %v: %v", args, err)
		}
	}
	write := func(name, content string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(content), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	kai("init")
	write("tracked.txt", "one\n")
	kai("commit", "-m", "initial")
	write("tracked.txt", "two\n")
	write("added.txt", "extra\n")

	m := NewManager(nil, "", nil)
	defer m.Stop()
	m.servers["local"] = ServerInfo{IsLocal: true}

	page, err := m.GetVCSState(t.Context(), "local", dir, 10, 0)
	if err != nil || page.VCSKind != "kai" || page.Branch != "main" || len(page.ChangedFiles) != 2 {
		t.Fatalf("unexpected kai state: %+v err=%v", page, err)
	}
	if err := m.VCSRevertFiles(t.Context(), "local", dir, []string{"tracked.txt", "added.txt"}); err != nil {
		t.Fatalf("VCSRevertFiles kai: %v", err)
	}
	if data, err := os.ReadFile(filepath.Join(dir, "tracked.txt")); err != nil || string(data) != "one\n" {
		t.Fatalf("tracked.txt=%q err=%v", string(data), err)
	}
	if _, err := os.Stat(filepath.Join(dir, "added.txt")); !os.IsNotExist(err) {
		t.Fatalf("added.txt still exists: %v", err)
	}
}

func TestLocalVCSStateAndRevert(t *testing.T) {
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not available")
	}
	dir := t.TempDir()
	t.Setenv("GIT_CONFIG_GLOBAL", os.DevNull)
	t.Setenv("GIT_CONFIG_NOSYSTEM", "1")
	m := NewManager(nil, "", nil)
	defer m.Stop()
	m.servers["local"] = ServerInfo{IsLocal: true}
	git := func(args ...string) {
		t.Helper()
		if _, err := repoRead(t.Context(), dir, "git", args...); err != nil {
			t.Fatal(err)
		}
	}
	write := func(name, content string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(content), 0600); err != nil {
			t.Fatal(err)
		}
	}
	git("init", "-q", "-b", "main")
	write("tracked", "one\ntwo\n")
	write("other", "unchanged\n")
	git("add", "tracked", "other")
	write("tracked", "one\ntwo\nthree\n")
	page, err := m.GetVCSState(t.Context(), "", dir, 10, 0)
	if err != nil || page.IsRemote || page.Additions != 4 || page.Deletions != 0 {
		t.Fatal(page, err)
	}
	git("-c", "user.name=Tester", "-c", "user.email=tester@example.com", "commit", "-qm", "initial")
	write("tracked", "replaced\ntwo\n")
	git("add", "tracked")
	write("tracked", "replaced\ntwo\nthree\n")
	write("untracked file", "untracked\n")
	page, err = m.GetVCSState(t.Context(), "local", dir, 10, 0)
	if err != nil || page.IsRemote || page.Additions != 2 || page.Deletions != 1 || len(page.ChangedFiles) != 2 {
		t.Fatal(page, err)
	}
	outside := t.TempDir()
	if err := os.Symlink(outside, filepath.Join(dir, "link")); err != nil {
		t.Fatal(err)
	}
	for _, paths := range [][]string{nil, {""}, {"."}, {"../other"}, {"tracked", "sub/../../outside"}, {filepath.Join(dir, "tracked")}, {"link/outside"}, {`..\outside`}} {
		if err := m.VCSRevertFiles(t.Context(), "local", dir, paths); err == nil {
			t.Fatalf("allowed %q", paths)
		}
	}
	if data, _ := os.ReadFile(filepath.Join(dir, "tracked")); string(data) != "replaced\ntwo\nthree\n" {
		t.Fatal("modified a file before validating the entire request")
	}
	if err := m.VCSRevertFiles(t.Context(), "local", dir, []string{"tracked", "untracked file"}); err != nil {
		t.Fatal(err)
	}
	if data, err := os.ReadFile(filepath.Join(dir, "tracked")); err != nil || string(data) != "one\ntwo\n" {
		t.Fatal(string(data), err)
	}
	if _, err := os.Stat(filepath.Join(dir, "untracked file")); !os.IsNotExist(err) {
		t.Fatal("untracked file still exists", err)
	}
	git("diff", "--cached", "--exit-code")
	write("other", "preserve\n")
	write("o*", "literal\n")
	if err := m.VCSRevertFiles(t.Context(), "local", dir, []string{"o*"}); err != nil {
		t.Fatal(err)
	}
	if data, _ := os.ReadFile(filepath.Join(dir, "other")); string(data) != "preserve\n" {
		t.Fatal("Git interpreted a file name as a pathspec")
	}
}

func TestHostEnvironmentIsLocal(t *testing.T) {
	home := t.TempDir()
	if err := os.MkdirAll(filepath.Join(home, "userdata"), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(home, "userdata", "environment-id"), []byte("here\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	m := NewManager(nil, home, nil)
	defer m.Stop()
	m.servers["here"], m.servers["pc"] = ServerInfo{ID: "here"}, ServerInfo{ID: "pc"}
	if !m.isLocal("here") || m.isLocal("pc") || m.isLocal("unknown") {
		t.Fatal("only the server of this computer reads this disk")
	}
}
