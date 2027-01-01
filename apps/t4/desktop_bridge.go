package main

import (
	"context"
	"encoding/base64"
	"errors"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"github.com/tzbk/t4-go/internal/platform"
	"github.com/tzbk/t4-go/internal/ssh"
	"github.com/tzbk/t4-go/internal/t3"
)

// These methods back window.desktopBridge in apps/web/src/wailsBridge.ts.

func (s *T4Service) GetPreference(key string) (*string, error) {
	value, ok, err := s.st.GetPref(key)
	if err != nil || !ok {
		return nil, err
	}
	return &value, nil
}

// LocalEnvironmentToken returns a working credential for the T3 Server of this computer,
// pairing with it the first time.
func (s *T4Service) LocalEnvironmentToken() (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 40*time.Second)
	defer cancel()
	return s.mgr.LocalToken(ctx)
}

// OpenExternal opens a web page or an editor link. It reports whether it could.
func (s *T4Service) OpenExternal(target string) bool { return openSafely(target) }

// OpenSystemSettings opens a macOS privacy pane.
func (s *T4Service) OpenSystemSettings(pane string) bool {
	if pane != "full-disk-access" || platform.RuntimeInfo().OS != "darwin" {
		return false
	}
	return platform.OpenExternal("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_AllFiles") == nil
}

// PickFolder shows the system folder dialog. It returns "" when the user cancels.
func (s *T4Service) PickFolder(initialPath string) (string, error) {
	if s.app == nil {
		return "", errors.New("the folder picker is not available")
	}
	dialog := s.app.Dialog.OpenFile().CanChooseDirectories(true).CanChooseFiles(false).CanCreateDirectories(true)
	if initialPath == "~" || strings.HasPrefix(initialPath, "~/") {
		home, _ := os.UserHomeDir()
		initialPath = home + initialPath[1:]
	}
	if info, err := os.Stat(initialPath); err == nil && info.IsDir() {
		dialog.SetDirectory(initialPath)
	}
	if s.window != nil {
		dialog.AttachToWindow(s.window)
	}
	return dialog.PromptForSingleSelection()
}

// SetAppearance makes native parts of the window follow T3's theme.
func (s *T4Service) SetAppearance(theme string) { platform.SetAppearance(theme) }

// SetSystemBars makes the bars of a phone follow the page. Computers have none.
func (s *T4Service) SetSystemBars(background string, dark bool) { paintSystemBars(background, dark) }

func (s *T4Service) SetBadge(count int) { platform.SetBadge(count) }

func (s *T4Service) RevealWindow() {
	if s.window != nil {
		s.window.Show().Focus()
	}
}

// ToggleWindowZoom does what a double click on a title bar does on this computer: fills the
// screen and restores the previous size, or minimizes or nothing if System Settings says so.
func (s *T4Service) ToggleWindowZoom() {
	if s.window == nil || s.window.IsFullscreen() {
		return
	}
	switch platform.TitleBarDoubleClick() {
	case platform.TitleBarZoom:
		s.window.ToggleMaximise()
	case platform.TitleBarMinimize:
		s.window.Minimise()
	}
}

func (s *T4Service) WindowMinimise() {
	if s.window != nil {
		s.window.Minimise()
	}
}

func (s *T4Service) WindowToggleMaximise() {
	if s.window != nil {
		s.window.ToggleMaximise()
	}
}

func (s *T4Service) WindowClose() {
	if s.window != nil {
		s.window.Close()
	}
}

func (s *T4Service) WriteClipboardPNG(base64PNG string) error {
	png, err := base64.StdEncoding.DecodeString(base64PNG)
	if err != nil {
		return err
	}
	return platform.WriteClipboardPNG(png)
}

// SetZoom applies and remembers the page zoom.
func (s *T4Service) SetZoom(factor float64) error {
	factor = clampZoom(factor)
	s.applyZoom(factor)
	return s.st.SetPref(prefZoom, strconv.FormatFloat(factor, 'f', -1, 64))
}

func (s *T4Service) zoom() float64 {
	raw, _, _ := s.st.GetPref(prefZoom)
	factor, err := strconv.ParseFloat(raw, 64)
	if err != nil {
		return 1
	}
	return clampZoom(factor)
}

func (s *T4Service) applyZoom(factor float64) {
	if s.window != nil {
		s.window.SetZoom(factor)
	}
}

func clampZoom(factor float64) float64 {
	if !(factor > 0) {
		return 1
	}
	return min(max(factor, 0.5), 3)
}

// MediaRead is an image or video the page may show but not read.
type MediaRead struct {
	Status   int    `json:"status"`
	MimeType string `json:"mimeType"`
	Data     string `json:"data"`
}

// ReadMedia downloads web media for copying or saving it.
func (s *T4Service) ReadMedia(rawURL string) (*MediaRead, error) {
	target, ok := platform.SafeExternalURL(rawURL)
	if !ok || !strings.HasPrefix(target, "http") {
		return nil, errors.New("not a web address")
	}
	client := &http.Client{Timeout: time.Minute}
	resp, err := client.Get(target)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	const limit = 100 << 20
	data, err := io.ReadAll(io.LimitReader(resp.Body, limit+1))
	if err != nil {
		return nil, err
	}
	if len(data) > limit {
		return nil, errors.New("the file is too large")
	}
	return &MediaRead{
		Status: resp.StatusCode, MimeType: resp.Header.Get("Content-Type"),
		Data: base64.StdEncoding.EncodeToString(data),
	}, nil
}

// SaveDownload asks where to save a file the page made, such as an exported theme.
func (s *T4Service) SaveDownload(name, base64Data string) error {
	if s.app == nil {
		return errors.New("saving files is not available")
	}
	if platform.RuntimeInfo().IsMobile {
		return errors.New("saving files is not available on this device")
	}
	data, err := base64.StdEncoding.DecodeString(base64Data)
	if err != nil {
		return err
	}
	dialog := s.app.Dialog.SaveFile().SetFilename(filepath.Base(filepath.Clean("/" + name)))
	if home, err := os.UserHomeDir(); err == nil {
		dialog.SetDirectory(filepath.Join(home, "Downloads"))
	}
	if s.window != nil {
		dialog.AttachToWindow(s.window)
	}
	path, err := dialog.PromptForSingleSelection()
	if err != nil || path == "" {
		return err
	}
	return os.WriteFile(path, data, 0o644)
}

func (s *T4Service) ResolveSSHHost(alias string) (ssh.Target, error) {
	return ssh.Resolve(context.Background(), alias)
}

func (s *T4Service) EnsureSSHEnvironment(target ssh.Target, issuePairingToken bool) (t3.SSHEnvironment, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 75*time.Second)
	defer cancel()
	return s.mgr.EnsureSSHEnvironment(ctx, target, issuePairingToken)
}

func (s *T4Service) DisconnectSSHEnvironment(target ssh.Target) {
	s.mgr.DisconnectSSHEnvironment(target)
}

var ecoPair = &ssh.EcoPairManager{}

func (s *T4Service) RemoveEcoHost(alias string) error {
	return ssh.RemoveEcoHost(alias)
}

func (s *T4Service) ListEcoPending() ([]ssh.EcoPendingRequest, error) {
	return ssh.ListEcoPending(context.Background())
}

func (s *T4Service) ApproveEcoPending(code, access string) error {
	return ssh.ApproveEcoPending(context.Background(), code, access)
}

func (s *T4Service) DenyEcoPending(code string) error {
	return ssh.DenyEcoPending(context.Background(), code)
}

func (s *T4Service) CreateEcoInvite() (ssh.EcoInvite, error) {
	return ssh.CreateEcoInvite(context.Background())
}

func (s *T4Service) CancelEcoInvite() error {
	return ssh.CancelEcoInvite(context.Background())
}

func (s *T4Service) JoinEcoInvite(code, name string) (ssh.EcoPairedHost, error) {
	return ssh.JoinEcoInvite(context.Background(), code, name)
}

func (s *T4Service) StartEcoPair(address, name string) (ssh.EcoPairStatus, error) {
	return ecoPair.Start(address, name)
}

func (s *T4Service) GetEcoPairStatus(sessionID string) (ssh.EcoPairStatus, error) {
	return ecoPair.Status(sessionID)
}

func (s *T4Service) CancelEcoPair(sessionID string) {
	ecoPair.Cancel(sessionID)
}
