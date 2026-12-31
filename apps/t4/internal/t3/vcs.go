package t3

import (
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/google/uuid"
)

type CommitNode struct {
	Hash      string   `json:"hash"`
	ShortHash string   `json:"shortHash"`
	Parents   []string `json:"parents"`
	Subject   string   `json:"subject"`
	Author    string   `json:"author"`
	DateISO   string   `json:"dateISO"`
	Refs      []string `json:"refs"`
	IsHead    bool     `json:"isHead"`
}

type VCSFileStatus struct {
	Path   string `json:"path"`
	Status string `json:"status"`
	From   string `json:"from,omitempty"`
}

type CommitGraphPage struct {
	Commits      []CommitNode    `json:"commits"`
	HasMore      bool            `json:"hasMore"`
	Branch       string          `json:"branch"`
	Branches     []string        `json:"branches"`
	VCSKind      string          `json:"vcsKind"`
	ChangedFiles []VCSFileStatus `json:"changedFiles"`
	Ahead        int             `json:"ahead"`
	Behind       int             `json:"behind"`
	Additions    int             `json:"additions"`
	Deletions    int             `json:"deletions"`
	IsRemote     bool            `json:"isRemote"`
}

// The seven fields and records are NUL terminated. Commit subjects, authors,
// and file names may contain characters commonly used as separators.
const gitLogFormat = "--format=%H%x00%h%x00%P%x00%s%x00%an%x00%aI%x00%D"

func parseGitLog(raw string) ([]CommitNode, error) {
	fields := strings.Split(strings.TrimSuffix(raw, "\x00"), "\x00")
	nodes := []CommitNode{}
	if raw == "" {
		return nodes, nil
	}
	if len(fields)%7 != 0 {
		return nil, fmt.Errorf("incomplete git log record")
	}
	for len(fields) > 0 {
		n := CommitNode{Hash: fields[0], ShortHash: fields[1], Parents: strings.Fields(fields[2]), Subject: fields[3], Author: fields[4], DateISO: fields[5], Refs: []string{}}
		for _, ref := range strings.Split(fields[6], ", ") {
			if ref == "HEAD" || strings.HasPrefix(ref, "HEAD -> ") {
				n.IsHead = true
				if ref == "HEAD" {
					continue
				}
				ref = strings.TrimPrefix(ref, "HEAD -> ")
			}
			if ref != "" {
				n.Refs = append(n.Refs, ref)
			}
		}
		nodes = append(nodes, n)
		fields = fields[7:]
	}
	return nodes, nil
}

func (p *CommitGraphPage) parseGitStatus(raw string) {
	lines := strings.Split(raw, "\x00")
	header := strings.TrimPrefix(lines[0], "## ")
	header = strings.TrimPrefix(strings.TrimPrefix(header, "No commits yet on "), "Initial commit on ")
	p.Branch, _, _ = strings.Cut(header, "...")
	if strings.HasPrefix(p.Branch, "HEAD (") {
		p.Branch = "HEAD"
	}
	if _, counts, ok := strings.Cut(header, " ["); ok {
		for _, entry := range strings.Split(strings.TrimSuffix(counts, "]"), ", ") {
			key, num, _ := strings.Cut(entry, " ")
			switch key {
			case "ahead":
				p.Ahead, _ = strconv.Atoi(num)
			case "behind":
				p.Behind, _ = strconv.Atoi(num)
			}
		}
	}
	for i := 1; i < len(lines); i++ {
		if len(lines[i]) < 4 {
			continue
		}
		file := VCSFileStatus{Status: lines[i][:2], Path: lines[i][3:]}
		if strings.ContainsAny(file.Status, "RC") && i+1 < len(lines) {
			i++
			file.From = lines[i]
		}
		p.ChangedFiles = append(p.ChangedFiles, file)
	}
}

func repoRead(ctx context.Context, dir, program string, args ...string) (string, error) {
	cmd := exec.CommandContext(ctx, program, args...)
	cmd.Dir = dir
	cmd.Env = append(cmd.Environ(), "GIT_OPTIONAL_LOCKS=0", "GIT_TERMINAL_PROMPT=0", "LC_ALL=C")
	out, err := cmd.Output()
	if err != nil {
		if e, ok := err.(*exec.ExitError); ok && len(e.Stderr) > 0 {
			return "", fmt.Errorf("%s: %s", filepath.Base(program), strings.TrimSpace(string(e.Stderr)))
		}
		return "", err
	}
	return string(out), nil
}

func (p *CommitGraphPage) readGit(ctx context.Context, dir string, limit, offset int) error {
	status, err := repoRead(ctx, dir, "git", "status", "--porcelain=v1", "-b", "-z", "-uall")
	if err != nil {
		return err
	}
	p.parseGitStatus(status)
	refs, err := repoRead(ctx, dir, "git", "branch", "-a", "--format=%(refname:short)")
	if err != nil {
		return err
	}
	for branch := range strings.Lines(refs) {
		branch = strings.TrimSpace(branch)
		if branch != "" && !strings.HasPrefix(branch, "(HEAD ") {
			p.Branches = append(p.Branches, branch)
		}
	}
	// Restrict traversal to user refs, excluding private checkpoint histories.
	args := []string{"log", "--parents", "--decorate=short", "--topo-order", "--branches", "--remotes", "--tags", "-n", strconv.Itoa(limit + 1), "--skip=" + strconv.Itoa(offset), "-z", gitLogFormat}
	diffs := [][]string{{"diff", "--numstat", "HEAD", "--"}}
	if strings.HasPrefix(status, "## No commits yet on ") || strings.HasPrefix(status, "## Initial commit on ") {
		diffs = [][]string{{"diff", "--numstat"}, {"diff", "--cached", "--numstat"}}
	} else {
		args = append(args, "HEAD")
	}
	for _, diff := range diffs {
		stats, err := repoRead(ctx, dir, "git", diff...)
		if err != nil {
			return err
		}
		for line := range strings.Lines(stats) {
			added, rest, _ := strings.Cut(line, "\t")
			deleted, _, _ := strings.Cut(rest, "\t")
			// Git reports "-" for binary files.
			a, _ := strconv.Atoi(added)
			d, _ := strconv.Atoi(deleted)
			p.Additions += a
			p.Deletions += d
		}
	}
	raw, err := repoRead(ctx, dir, "git", args...)
	if err != nil {
		return err
	}
	p.Commits, err = parseGitLog(raw)
	return err
}

func kaiProgram() (string, error) {
	program, err := exec.LookPath("kai")
	if err != nil {
		home, _ := os.UserHomeDir()
		if home == "" {
			return "", err
		}
		program = filepath.Join(home, ".local", "bin", "kai")
		if _, err := os.Stat(program); err != nil {
			return "", err
		}
	}
	return program, nil
}

func (p *CommitGraphPage) readKai(ctx context.Context, dir string, limit, offset int) error {
	program, err := kaiProgram()
	if err != nil {
		return nil // The marker still identifies the repository without the optional CLI.
	}
	status, err := repoRead(ctx, dir, program, "status", "--json")
	if err != nil {
		return err
	}
	var st struct {
		Branch        string
		Ahead, Behind int
		Files         []struct{ Path, From, Change string }
	}
	if err = json.Unmarshal([]byte(status), &st); err != nil {
		return fmt.Errorf("kai status: %w", err)
	}
	p.Branch, p.Ahead, p.Behind = st.Branch, st.Ahead, st.Behind
	for _, f := range st.Files {
		code := map[string]string{"added": "A", "removed": "D", "moved": "R"}[f.Change]
		if code == "" {
			code = "M"
		}
		p.ChangedFiles = append(p.ChangedFiles, VCSFileStatus{Path: f.Path, From: f.From, Status: code})
	}
	raw, err := repoRead(ctx, dir, program, "log", "-n", strconv.Itoa(offset+limit+1), "--json")
	if err != nil {
		return err
	}
	p.Commits, err = parseKaiLog(raw, offset)
	seen := map[string]bool{}
	if st.Branch != "" {
		p.Branches = append(p.Branches, st.Branch)
		seen[st.Branch] = true
	}
	for _, node := range p.Commits {
		for _, name := range node.Refs {
			if !seen[name] {
				p.Branches = append(p.Branches, name)
				seen[name] = true
			}
		}
	}
	return err
}

func parseKaiLog(raw string, offset int) ([]CommitNode, error) {
	var rows []struct {
		Revision, Commit, Author, Description string
		Created, Written                      int64
		Working                               bool
		Parents, Branches                     []string
	}
	if err := json.Unmarshal([]byte(raw), &rows); err != nil {
		return nil, fmt.Errorf("kai log: %w", err)
	}
	nodes := []CommitNode{}
	for _, r := range rows[min(len(rows), offset):] {
		// Kai parent links are revision IDs. The short commit ID is display only.
		if r.Revision == "" {
			continue
		}
		n := CommitNode{Hash: r.Revision, ShortHash: r.Commit, Parents: r.Parents, Refs: r.Branches, Subject: firstNonEmptyLine(r.Description), Author: r.Author, IsHead: r.Working}
		if n.ShortHash == "" {
			n.ShortHash = n.Hash[:min(8, len(n.Hash))]
		}
		if n.IsHead && n.Subject == "" {
			n.Subject = "Working copy"
		}
		if r.Created == 0 {
			r.Created = r.Written
		}
		if r.Created != 0 {
			n.DateISO = time.UnixMilli(r.Created).UTC().Format(time.RFC3339)
		}
		if n.Parents == nil {
			n.Parents = []string{}
		}
		if n.Refs == nil {
			n.Refs = []string{}
		}
		nodes = append(nodes, n)
	}
	return nodes, nil
}

func GetCommitGraph(repoPath string, limit, offset int) (CommitGraphPage, error) {
	page := CommitGraphPage{VCSKind: "none", Commits: []CommitNode{}, ChangedFiles: []VCSFileStatus{}, Branches: []string{}}
	if info, err := os.Stat(repoPath); err != nil || !info.IsDir() {
		return page, fmt.Errorf("invalid repository path %q", repoPath)
	}
	if limit <= 0 {
		limit = 60
	}
	limit = min(limit, 1000)
	if offset < 0 || offset > int(^uint(0)>>1)-limit-1 {
		return page, fmt.Errorf("invalid graph offset")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	var err error
	if fi, e := os.Stat(filepath.Join(repoPath, ".kai")); e == nil && fi.IsDir() {
		page.VCSKind = "kai"
		err = page.readKai(ctx, repoPath, limit, offset)
	} else if _, e := os.Stat(filepath.Join(repoPath, ".git")); e == nil {
		page.VCSKind = "git"
		err = page.readGit(ctx, repoPath, limit, offset)
	}
	if len(page.Commits) > limit {
		page.HasMore = true
		page.Commits = page.Commits[:limit]
	}
	return page, err
}

func (m *Manager) VCSRefreshStatus(ctx context.Context, serverID, cwd string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "vcs.refreshStatus", map[string]any{"cwd": cwd, "localOnly": m.isLocal(serverID)})
}
func (m *Manager) VCSListRefs(ctx context.Context, serverID, cwd string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "vcs.listRefs", map[string]any{"cwd": cwd, "refKind": "local", "limit": 200})
}
func (m *Manager) VCSCreateRef(ctx context.Context, serverID, cwd, refName string, switchRef bool) (map[string]any, error) {
	return m.rpc(ctx, serverID, "vcs.createRef", map[string]any{"cwd": cwd, "refName": refName, "switchRef": switchRef})
}
func (m *Manager) VCSSwitchRef(ctx context.Context, serverID, cwd, refName string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "vcs.switchRef", map[string]any{"cwd": cwd, "refName": refName})
}
func (m *Manager) VCSPull(ctx context.Context, serverID, cwd string) (map[string]any, error) {
	return m.rpc(ctx, serverID, "vcs.pull", map[string]any{"cwd": cwd})
}
func (m *Manager) GitRunStackedAction(ctx context.Context, serverID, cwd, action, commitMessage string, filePaths []string) (map[string]any, error) {
	body := map[string]any{"actionId": uuid.NewString(), "cwd": cwd, "action": action}
	if commitMessage != "" {
		body["commitMessage"] = commitMessage
	}
	if len(filePaths) > 0 {
		body["filePaths"] = filePaths
	}
	result, err := m.rpc(ctx, serverID, "git.runStackedAction", body)
	if strField(result, "kind") == "action_failed" {
		return nil, fmt.Errorf("git action failed: %s", strField(result, "message"))
	}
	if finished := mapField(result, "result"); finished != nil {
		return finished, err
	}
	return result, err
}
func (m *Manager) ListDirectory(ctx context.Context, serverID, path string) (map[string]any, error) {
	if path == "" {
		path = "~/"
	}
	// Current T3 calls its folder picker filesystem.browse. Some hosts
	// expose filesystem.listDirectory instead.
	result, err := m.rpc(ctx, serverID, "filesystem.browse", map[string]any{"partialPath": path})
	if err != nil && ctx.Err() == nil {
		msg := strings.ToLower(err.Error())
		if strings.Contains(msg, "unknown") || strings.Contains(msg, "not implemented") || strings.Contains(msg, "refused request") || strings.Contains(msg, "not found: filesystem.browse") {
			return m.rpc(ctx, serverID, "filesystem.listDirectory", map[string]any{"path": path})
		}
	}
	return result, err
}

func (m *Manager) CreateProject(ctx context.Context, serverID, title, workspaceRoot string, createWorkspaceRootIfMissing bool) (string, error) {
	id := uuid.NewString()
	_, err := m.rpc(ctx, serverID, "projects.mutate", map[string]any{"type": "project.create", "commandId": uuid.NewString(), "projectId": id, "title": title, "workspaceRoot": workspaceRoot, "createWorkspaceRootIfMissing": createWorkspaceRootIfMissing})
	if err != nil {
		return "", err
	}
	return id, nil
}

// isLocal reports whether a server shares this computer's disk. The web client connects to
// the servers itself, so one that was never opened from here is known only by its id.
func (m *Manager) isLocal(serverID string) bool {
	if serverID == "" || serverID == m.HostEnvironmentID() {
		return true
	}
	m.mu.RLock()
	defer m.mu.RUnlock()
	return m.servers[serverID].IsLocal
}

func (m *Manager) GetVCSState(ctx context.Context, serverID, cwd string, limit, offset int) (CommitGraphPage, error) {
	if m.isLocal(serverID) {
		return GetCommitGraph(cwd, limit, offset)
	}
	page := CommitGraphPage{IsRemote: true, VCSKind: "none", Commits: []CommitNode{}, Branches: []string{}, ChangedFiles: []VCSFileStatus{}}
	status, err := m.VCSRefreshStatus(ctx, serverID, cwd)
	if err != nil {
		return page, err
	}
	if status["isRepo"] == false || status["vcsKind"] == "none" {
		return page, nil
	}
	refs, err := m.VCSListRefs(ctx, serverID, cwd)
	if err != nil {
		return page, err
	}
	if refs["isRepo"] == false {
		return page, nil
	}
	page.VCSKind = cmp.Or(strField(status, "vcsKind"), strField(refs, "vcsKind"), "git")
	page.Branch = cmp.Or(strField(status, "branch"), strField(status, "refName"))
	page.Ahead = cmp.Or(intField(status, "ahead"), intField(status, "aheadCount"))
	page.Behind = cmp.Or(intField(status, "behind"), intField(status, "behindCount"))
	tree := mapField(status, "workingTree")
	files := sliceField(tree, "files")
	if files == nil {
		files = sliceField(status, "changedFiles")
	}
	for _, raw := range files {
		f, _ := raw.(map[string]any)
		path, _ := raw.(string)
		path = cmp.Or(path, strField(f, "path"))
		if path != "" {
			page.ChangedFiles = append(page.ChangedFiles, VCSFileStatus{Path: path, Status: cmp.Or(strField(f, "status"), strField(f, "change"), "M"), From: strField(f, "from")})
			page.Additions += cmp.Or(intField(f, "additions"), intField(f, "insertions"))
			page.Deletions += intField(f, "deletions")
		}
	}
	for _, totals := range []map[string]any{status, tree} {
		if totals["additions"] != nil || totals["insertions"] != nil {
			page.Additions = cmp.Or(intField(totals, "additions"), intField(totals, "insertions"))
		}
		if totals["deletions"] != nil {
			page.Deletions = intField(totals, "deletions")
		}
	}
	branches := sliceField(refs, "refs")
	if branches == nil {
		branches = sliceField(refs, "branches")
	}
	for _, raw := range branches {
		ref, _ := raw.(map[string]any)
		name, _ := raw.(string)
		name = cmp.Or(name, strField(ref, "name"), strField(ref, "refName"))
		if name != "" {
			page.Branches = append(page.Branches, name)
			if page.Branch == "" && boolField(ref, "current") {
				page.Branch = name
			}
		}
	}
	return page, nil
}

func (m *Manager) VCSRevertFiles(ctx context.Context, serverID, cwd string, paths []string) error {
	if len(paths) == 0 || strings.TrimSpace(cwd) == "" {
		return fmt.Errorf("repository and file paths are required")
	}
	files := make([]string, 0, len(paths))
	seen := map[string]bool{}
	for _, path := range paths {
		// A remote host may use a different path separator.
		portable := strings.ReplaceAll(path, "\\", "/")
		clean := filepath.Clean(path)
		if !filepath.IsLocal(portable) || filepath.Clean(portable) == "." || strings.ContainsRune(path, 0) ||
			slices.Contains(strings.Split(portable, "/"), "..") || (len(portable) >= 2 && portable[1] == ':') {
			return fmt.Errorf("invalid relative file path %q", path)
		}
		if !seen[clean] {
			files = append(files, clean)
			seen[clean] = true
		}
	}
	if !m.isLocal(serverID) {
		return fmt.Errorf("reverting individual files is only supported on local repositories")
	}
	root, err := os.OpenRoot(cwd)
	if err != nil {
		return err
	}
	defer root.Close()
	for _, path := range files {
		info, err := root.Lstat(path)
		if err != nil && !os.IsNotExist(err) {
			return err
		}
		if info != nil && info.IsDir() {
			return fmt.Errorf("expected a file, got directory %q", path)
		}
	}
	if fi, err := root.Stat(".kai"); err == nil && fi.IsDir() {
		program, err := kaiProgram()
		if err != nil {
			return err
		}
		rawStatus, err := repoRead(ctx, cwd, program, "status", "--json")
		if err != nil {
			return err
		}
		var st struct {
			Revision string
			Working  struct {
				Parents []string
			}
		}
		if err := json.Unmarshal([]byte(rawStatus), &st); err != nil {
			return fmt.Errorf("kai status: %w", err)
		}
		rev := st.Revision
		if rev == "" && len(st.Working.Parents) > 0 {
			rev = st.Working.Parents[0]
		}
		if rev == "" {
			return fmt.Errorf("no committed Kai revision to restore from")
		}
		args := make([]string, 0, len(files)+2)
		args = append(args, "restore", rev)
		for _, path := range files {
			if strings.HasPrefix(path, "-") {
				path = "./" + path
			}
			args = append(args, path)
		}
		_, err = repoRead(ctx, cwd, program, args...)
		return err
	}
	if _, err := root.Stat(".git"); err != nil {
		return fmt.Errorf("not a Git or Kai repository: %w", err)
	}
	var tracked, untracked []string
	for _, path := range files {
		status, err := repoRead(ctx, cwd, "git", "--literal-pathspecs", "status", "--porcelain=v1", "-z", "-uall", "--", path)
		if err != nil {
			return err
		}
		if strings.HasPrefix(status, "?? ") {
			untracked = append(untracked, path)
		} else {
			tracked = append(tracked, path)
		}
	}
	if len(tracked) > 0 {
		_, err = repoRead(ctx, cwd, "git", append([]string{"--literal-pathspecs", "restore", "--staged", "--worktree", "--"}, tracked...)...)
		if err != nil {
			_, err = repoRead(ctx, cwd, "git", append([]string{"--literal-pathspecs", "checkout", "HEAD", "--"}, tracked...)...)
			if err != nil {
				return err
			}
		}
	}
	for _, path := range untracked {
		if err := root.Remove(path); err != nil {
			return err
		}
	}
	return nil
}
