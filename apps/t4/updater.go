package main

import (
	"context"
	"crypto/ed25519"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/tzbk/t4-go/internal/platform"
)

const (
	defaultUpdateFeedBase = "https://github.com/tomaszbk/t4-code/releases/latest/download"
	updatePublicKeyHex    = "687861dbb0558373a813c0a2487bd63adc15df3e14dd4d6ca8da00fc460b378e"
	maxFeedBytes          = 262_144
	maxPackageBytes       = 1 << 30
)

type DesktopUpdateReleaseNote struct {
	Version    string   `json:"version"`
	Items      []string `json:"items"`
	TotalItems int      `json:"totalItems"`
}

type DesktopUpdateState struct {
	Enabled                      bool                       `json:"enabled"`
	Status                       string                     `json:"status"`
	Channel                      string                     `json:"channel"`
	CurrentVersion               string                     `json:"currentVersion"`
	HostArch                     string                     `json:"hostArch"`
	AppArch                      string                     `json:"appArch"`
	RunningUnderArm64Translation bool                       `json:"runningUnderArm64Translation"`
	AvailableVersion             *string                    `json:"availableVersion"`
	DownloadedVersion            *string                    `json:"downloadedVersion"`
	ReleaseNotes                 []DesktopUpdateReleaseNote `json:"releaseNotes"`
	OmittedReleaseCount          int                        `json:"omittedReleaseCount"`
	DownloadPercent              *int                       `json:"downloadPercent"`
	CheckedAt                    *string                    `json:"checkedAt"`
	Message                      *string                    `json:"message"`
	ErrorContext                 *string                    `json:"errorContext"`
	CanRetry                     bool                       `json:"canRetry"`
}

type DesktopUpdateCheckResult struct {
	Checked bool               `json:"checked"`
	State   DesktopUpdateState `json:"state"`
}

type DesktopUpdateActionResult struct {
	Accepted  bool               `json:"accepted"`
	Completed bool               `json:"completed"`
	State     DesktopUpdateState `json:"state"`
}

type signedFeedEnvelope struct {
	Release   string `json:"release"`
	Signature string `json:"signature"`
}

type signedFeedPackage struct {
	File   string `json:"file"`
	SHA256 string `json:"sha256"`
	Size   int64  `json:"size"`
}

type signedFeedRelease struct {
	Version string             `json:"version"`
	File    string             `json:"file"`
	SHA256  string             `json:"sha256"`
	Size    int64              `json:"size"`
	Android *signedFeedPackage `json:"android,omitempty"`
	Linux   *signedFeedPackage `json:"linux,omitempty"`
	Notes   []string           `json:"notes"`
}

type t4Updater struct {
	mu           sync.Mutex
	emit         func(string, any)
	quit         func()
	client       *http.Client
	feedBase     string
	pubKey       ed25519.PublicKey
	currentVer   string
	goos         string
	goarch       string
	state        DesktopUpdateState
	pendingPkg   *signedFeedPackage
	pendingVer   string
	downloadedTo string
}

func runtimeArch() string {
	switch runtime.GOARCH {
	case "arm64":
		return "arm64"
	case "amd64":
		return "x64"
	default:
		return "other"
	}
}

func newT4Updater(emit func(string, any), quit func()) *t4Updater {
	pub, _ := hex.DecodeString(updatePublicKeyHex)
	base := strings.TrimSpace(os.Getenv("T4_FEED"))
	if base == "" {
		base = defaultUpdateFeedBase
	}
	arch := runtimeArch()
	u := &t4Updater{
		emit:       emit,
		quit:       quit,
		client:     &http.Client{Timeout: 15 * time.Second},
		feedBase:   strings.TrimRight(base, "/"),
		pubKey:     ed25519.PublicKey(pub),
		currentVer: AppVersion,
		goos:       runtime.GOOS,
		goarch:     runtime.GOARCH,
		state: DesktopUpdateState{
			Enabled:        true,
			Status:         "idle",
			Channel:        "latest",
			CurrentVersion: AppVersion,
			HostArch:       arch,
			AppArch:        arch,
			ReleaseNotes:   []DesktopUpdateReleaseNote{},
		},
	}
	return u
}

func (u *t4Updater) setStateLocked(next DesktopUpdateState) DesktopUpdateState {
	if next.ReleaseNotes == nil {
		next.ReleaseNotes = []DesktopUpdateReleaseNote{}
	}
	u.state = next
	if u.emit != nil {
		u.emit("t4:update-state", next)
	}
	return next
}

func (u *t4Updater) State() DesktopUpdateState {
	u.mu.Lock()
	defer u.mu.Unlock()
	return u.state
}

func parseThreePartVersion(v string) ([3]uint64, bool) {
	parts := strings.Split(strings.TrimSpace(v), ".")
	if len(parts) != 3 {
		return [3]uint64{}, false
	}
	var out [3]uint64
	for i, p := range parts {
		if p == "" || len(p) > 9 {
			return [3]uint64{}, false
		}
		n, err := strconv.ParseUint(p, 10, 64)
		if err != nil {
			return [3]uint64{}, false
		}
		out[i] = n
	}
	return out, true
}

func isNewerVersion(candidate, current string) bool {
	a, okA := parseThreePartVersion(candidate)
	if !okA {
		return false
	}
	b, okB := parseThreePartVersion(current)
	if !okB {
		return true
	}
	for i := range 3 {
		if a[i] != b[i] {
			return a[i] > b[i]
		}
	}
	return false
}

func validPackageFile(name string) bool {
	if name == "" || len(name) > 100 || strings.HasPrefix(name, ".") {
		return false
	}
	for i := 0; i < len(name); i++ {
		b := name[i]
		ok := (b >= '0' && b <= '9') || (b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z') || b == '-' || b == '_' || b == '.'
		if !ok {
			return false
		}
	}
	return true
}

func verifySignedFeed(raw []byte, pub ed25519.PublicKey) (*signedFeedRelease, error) {
	var env signedFeedEnvelope
	if err := json.Unmarshal(raw, &env); err != nil {
		return nil, errors.New("invalid update feed")
	}
	sig, err := hex.DecodeString(env.Signature)
	if err != nil || len(pub) != ed25519.PublicKeySize || !ed25519.Verify(pub, []byte(env.Release), sig) {
		return nil, errors.New("invalid update signature")
	}
	var rel signedFeedRelease
	if err := json.Unmarshal([]byte(env.Release), &rel); err != nil {
		return nil, errors.New("invalid update payload")
	}
	if _, ok := parseThreePartVersion(rel.Version); !ok {
		return nil, errors.New("invalid release version")
	}
	return &rel, nil
}

func (u *t4Updater) packageForPlatform(rel *signedFeedRelease) *signedFeedPackage {
	switch u.goos {
	case "darwin":
		p := signedFeedPackage{File: rel.File, SHA256: rel.SHA256, Size: rel.Size}
		if validPackageFile(p.File) && p.Size > 0 && p.Size <= maxPackageBytes && len(p.SHA256) == 64 {
			return &p
		}
	case "linux":
		if rel.Linux == nil {
			return nil
		}
		want := "T4-linux-x86_64.tar.gz"
		if u.goarch == "arm64" {
			want = "T4-linux-arm64.tar.gz"
		}
		if rel.Linux.File == want && rel.Linux.Size > 0 && rel.Linux.Size <= maxPackageBytes && len(rel.Linux.SHA256) == 64 {
			cp := *rel.Linux
			return &cp
		}
	case "android":
		if rel.Android != nil && validPackageFile(rel.Android.File) && rel.Android.Size > 0 && rel.Android.Size <= maxPackageBytes && len(rel.Android.SHA256) == 64 {
			cp := *rel.Android
			return &cp
		}
	}
	return nil
}

func strPtr(s string) *string { return &s }
func intPtr(n int) *int       { return &n }

func (u *t4Updater) Check(ctx context.Context) DesktopUpdateCheckResult {
	u.mu.Lock()
	cur := u.state
	cur.Status = "checking"
	cur.Message = nil
	cur.ErrorContext = nil
	cur.CanRetry = false
	u.setStateLocked(cur)
	feedURL := u.feedBase + "/latest.json"
	u.mu.Unlock()

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, feedURL, nil)
	if err != nil {
		return u.failCheck("Could not build update request.")
	}
	resp, err := u.client.Do(req)
	if err != nil {
		return u.failCheck("Could not reach the update server.")
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return u.failCheck(fmt.Sprintf("Update server returned HTTP %d.", resp.StatusCode))
	}
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxFeedBytes))
	if err != nil {
		return u.failCheck("Could not read update feed.")
	}
	rel, err := verifySignedFeed(body, u.pubKey)
	if err != nil {
		return u.failCheck(err.Error())
	}

	now := time.Now().UTC().Format(time.RFC3339)
	pkg := u.packageForPlatform(rel)

	u.mu.Lock()
	defer u.mu.Unlock()
	next := u.state
	next.CheckedAt = &now
	next.Message = nil
	next.ErrorContext = nil
	next.CanRetry = false
	next.DownloadPercent = nil

	if !isNewerVersion(rel.Version, u.currentVer) || pkg == nil {
		u.pendingPkg = nil
		u.pendingVer = ""
		next.Status = "up-to-date"
		next.AvailableVersion = nil
		next.DownloadedVersion = nil
		next.ReleaseNotes = []DesktopUpdateReleaseNote{}
		return DesktopUpdateCheckResult{Checked: true, State: u.setStateLocked(next)}
	}

	u.pendingPkg = pkg
	u.pendingVer = rel.Version
	ver := rel.Version
	next.AvailableVersion = &ver
	if len(rel.Notes) > 0 {
		next.ReleaseNotes = []DesktopUpdateReleaseNote{{
			Version:    rel.Version,
			Items:      rel.Notes,
			TotalItems: len(rel.Notes),
		}}
	} else {
		next.ReleaseNotes = []DesktopUpdateReleaseNote{}
	}
	if u.downloadedTo != "" && next.DownloadedVersion != nil && *next.DownloadedVersion == rel.Version {
		next.Status = "downloaded"
	} else {
		next.DownloadedVersion = nil
		next.Status = "available"
	}
	return DesktopUpdateCheckResult{Checked: true, State: u.setStateLocked(next)}
}

func cleanRelaunchEnv(env []string) []string {
	out := make([]string, 0, len(env))
	for _, entry := range env {
		if strings.HasPrefix(entry, "WEBKIT_DISABLE_DMABUF_RENDERER=") ||
			strings.HasPrefix(entry, "__NV_DISABLE_EXPLICIT_SYNC=") {
			continue
		}
		out = append(out, entry)
	}
	return out
}

func (u *t4Updater) downloadURL(version, file string) string {
	const latestSuffix = "/releases/latest/download"
	if strings.HasSuffix(u.feedBase, latestSuffix) && version != "" {
		return strings.TrimSuffix(u.feedBase, latestSuffix) + "/releases/download/v" + version + "/" + file
	}
	return u.feedBase + "/" + file
}

func (u *t4Updater) failCheck(msg string) DesktopUpdateCheckResult {
	u.mu.Lock()
	defer u.mu.Unlock()
	now := time.Now().UTC().Format(time.RFC3339)
	next := u.state
	next.Status = "error"
	next.CheckedAt = &now
	next.Message = strPtr(msg)
	next.ErrorContext = strPtr("check")
	next.CanRetry = true
	return DesktopUpdateCheckResult{Checked: true, State: u.setStateLocked(next)}
}

func (u *t4Updater) Download(ctx context.Context) DesktopUpdateActionResult {
	u.mu.Lock()
	pkg := u.pendingPkg
	ver := u.pendingVer
	if pkg == nil || ver == "" {
		st := u.state
		u.mu.Unlock()
		return DesktopUpdateActionResult{Accepted: false, Completed: false, State: st}
	}
	next := u.state
	next.Status = "downloading"
	next.DownloadPercent = intPtr(0)
	next.Message = nil
	next.ErrorContext = nil
	next.CanRetry = false
	u.setStateLocked(next)
	url := u.downloadURL(ver, pkg.File)
	u.mu.Unlock()

	dataDir, err := platform.DataDir()
	if err != nil {
		return u.failAction("download", "Could not resolve update directory.")
	}
	updDir := filepath.Join(dataDir, "update")
	if err := os.MkdirAll(updDir, 0o700); err != nil {
		return u.failAction("download", "Could not create update directory.")
	}
	dst := filepath.Join(updDir, pkg.File+".part")
	finalPath := filepath.Join(updDir, pkg.File)

	dlClient := &http.Client{Timeout: 10 * time.Minute}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return u.failAction("download", "Invalid update download URL.")
	}
	resp, err := dlClient.Do(req)
	if err != nil {
		return u.failAction("download", "Could not download the update.")
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return u.failAction("download", fmt.Sprintf("Update download failed (HTTP %d).", resp.StatusCode))
	}

	f, err := os.OpenFile(dst, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o600)
	if err != nil {
		return u.failAction("download", "Could not save update file.")
	}
	hasher := sha256.New()
	var written int64
	lastPct := -1
	buf := make([]byte, 64*1024)
	for {
		n, rerr := resp.Body.Read(buf)
		if n > 0 {
			if written+int64(n) > pkg.Size+1024 {
				_ = f.Close()
				_ = os.Remove(dst)
				return u.failAction("download", "Downloaded update exceeded expected size.")
			}
			if _, werr := f.Write(buf[:n]); werr != nil {
				_ = f.Close()
				_ = os.Remove(dst)
				return u.failAction("download", "Could not write update file.")
			}
			_, _ = hasher.Write(buf[:n])
			written += int64(n)
			if pkg.Size > 0 {
				pct := int((written * 100) / pkg.Size)
				if pct > 100 {
					pct = 100
				}
				if pct != lastPct && pct%5 == 0 {
					lastPct = pct
					u.mu.Lock()
					st := u.state
					st.DownloadPercent = intPtr(pct)
					u.setStateLocked(st)
					u.mu.Unlock()
				}
			}
		}
		if rerr == io.EOF {
			break
		}
		if rerr != nil {
			_ = f.Close()
			_ = os.Remove(dst)
			return u.failAction("download", "Update download was interrupted.")
		}
	}
	if err := f.Close(); err != nil {
		_ = os.Remove(dst)
		return u.failAction("download", "Could not finish saving update.")
	}
	if written != pkg.Size || hex.EncodeToString(hasher.Sum(nil)) != strings.ToLower(pkg.SHA256) {
		_ = os.Remove(dst)
		return u.failAction("download", "Update checksum verification failed.")
	}
	if err := os.Rename(dst, finalPath); err != nil {
		_ = os.Remove(dst)
		return u.failAction("download", "Could not finalize update package.")
	}

	u.mu.Lock()
	defer u.mu.Unlock()
	u.downloadedTo = finalPath
	st := u.state
	st.Status = "downloaded"
	st.DownloadedVersion = strPtr(ver)
	st.DownloadPercent = intPtr(100)
	return DesktopUpdateActionResult{Accepted: true, Completed: true, State: u.setStateLocked(st)}
}

func (u *t4Updater) Install(expectedVersion string) DesktopUpdateActionResult {
	u.mu.Lock()
	archive := u.downloadedTo
	ver := u.pendingVer
	u.mu.Unlock()
	if archive == "" || ver == "" || (expectedVersion != "" && expectedVersion != ver) {
		return u.failAction("install", "No matching downloaded update is ready to install.")
	}

	if u.goos == "android" {
		if !openOnPhone("file://" + archive) {
			return u.failAction("install", "Could not open the Android installer.")
		}
		return DesktopUpdateActionResult{Accepted: true, Completed: true, State: u.State()}
	}

	exe, err := os.Executable()
	if err != nil {
		return u.failAction("install", "Could not locate the running T4 binary.")
	}
	exe, _ = filepath.EvalSymlinks(exe)

	tmpDir, err := os.MkdirTemp(filepath.Dir(archive), "extract-*")
	if err != nil {
		return u.failAction("install", "Could not prepare update staging folder.")
	}
	defer os.RemoveAll(tmpDir)

	switch u.goos {
	case "darwin":
		idx := strings.Index(exe, ".app/Contents/MacOS/")
		if idx < 0 {
			return u.failAction("install", "Run T4 from T4.app to install updates in place.")
		}
		appPath := exe[:idx+4]
		if out, err := exec.Command("/usr/bin/ditto", "-x", "-k", archive, tmpDir).CombinedOutput(); err != nil {
			return u.failAction("install", fmt.Sprintf("Could not unpack macOS update: %s", strings.TrimSpace(string(out))))
		}
		newApp := filepath.Join(tmpDir, "T4.app")
		if err := exec.Command("/usr/bin/codesign", "--verify", "--strict", newApp).Run(); err != nil {
			return u.failAction("install", "The downloaded macOS app failed signature verification.")
		}
		if out, err := exec.Command("/usr/bin/plutil", "-extract", "CFBundleIdentifier", "raw", "-o", "-", filepath.Join(newApp, "Contents", "Info.plist")).Output(); err != nil || strings.TrimSpace(string(out)) != "local.t4" {
			return u.failAction("install", "The downloaded macOS app bundle identifier does not match T4.")
		}
		stageDest := filepath.Join(filepath.Dir(appPath), ".T4-update-new.app")
		backupDest := filepath.Join(filepath.Dir(archive), "previous-T4.app")
		_ = os.RemoveAll(stageDest)
		if err := exec.Command("/usr/bin/ditto", "--clone", newApp, stageDest).Run(); err != nil {
			return u.failAction("install", "Could not copy update into Applications.")
		}
		_ = os.RemoveAll(backupDest)
		if err := os.Rename(appPath, backupDest); err != nil {
			_ = os.RemoveAll(stageDest)
			return u.failAction("install", "Could not replace T4.app. Check folder permissions.")
		}
		if err := os.Rename(stageDest, appPath); err != nil {
			_ = os.Rename(backupDest, appPath)
			return u.failAction("install", "Could not move new T4.app into place.")
		}
		_ = os.RemoveAll(backupDest)
		_ = os.Remove(archive)
		_ = exec.Command("/usr/bin/open", "-n", appPath).Start()
		if u.quit != nil {
			go func() {
				time.Sleep(250 * time.Millisecond)
				u.quit()
			}()
		}
		return DesktopUpdateActionResult{Accepted: true, Completed: true, State: u.State()}

	case "linux":
		appDir := filepath.Dir(exe)
		if _, err := os.Stat(filepath.Join(appDir, "VERSION")); err != nil {
			return u.failAction("install", "Run T4 from its installed folder to update in place.")
		}
		if out, err := exec.Command("tar", "-xzf", archive, "-C", tmpDir).CombinedOutput(); err != nil {
			return u.failAction("install", fmt.Sprintf("Could not unpack Linux update: %s", strings.TrimSpace(string(out))))
		}
		newDir := filepath.Join(tmpDir, "t4")
		out, err := exec.Command(filepath.Join(newDir, "t4"), "--version").Output()
		if err != nil || strings.TrimSpace(string(out)) != "T4 "+ver {
			return u.failAction("install", "The downloaded Linux binary did not verify cleanly.")
		}
		stageDest := filepath.Join(filepath.Dir(appDir), ".t4-update-new")
		backupDest := filepath.Join(filepath.Dir(archive), "previous-t4")
		_ = os.RemoveAll(stageDest)
		if err := exec.Command("cp", "-a", newDir, stageDest).Run(); err != nil {
			return u.failAction("install", "Could not copy update into the T4 folder.")
		}
		_ = os.RemoveAll(backupDest)
		if err := os.Rename(appDir, backupDest); err != nil {
			_ = os.RemoveAll(stageDest)
			return u.failAction("install", "Could not replace the installed T4 folder.")
		}
		if err := os.Rename(stageDest, appDir); err != nil {
			_ = os.Rename(backupDest, appDir)
			return u.failAction("install", "Could not move new T4 folder into place.")
		}
		_ = os.RemoveAll(backupDest)
		_ = os.Remove(archive)
		relaunch := exec.Command(filepath.Join(appDir, "t4"))
		relaunch.Env = cleanRelaunchEnv(os.Environ())
		_ = relaunch.Start()
		if u.quit != nil {
			go func() {
				time.Sleep(250 * time.Millisecond)
				u.quit()
			}()
		}
		return DesktopUpdateActionResult{Accepted: true, Completed: true, State: u.State()}
	}
	return u.failAction("install", "In-app install is not supported on this platform.")
}

func (u *t4Updater) failAction(ctxName, msg string) DesktopUpdateActionResult {
	u.mu.Lock()
	defer u.mu.Unlock()
	st := u.state
	st.Status = "error"
	st.Message = strPtr(msg)
	st.ErrorContext = strPtr(ctxName)
	st.CanRetry = true
	return DesktopUpdateActionResult{Accepted: true, Completed: false, State: u.setStateLocked(st)}
}
