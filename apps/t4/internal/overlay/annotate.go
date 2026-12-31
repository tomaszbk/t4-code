package overlay

import (
	"bytes"
	"context"
	"encoding/base64"
	"flag"
	"fmt"
	"image/png"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/google/uuid"
	"github.com/tzbk/t4-go/internal/platform"
)

type Mode string

const (
	ModeNativeAnnotate Mode = "native_annotate"
	ModeProactiveHUD   Mode = "proactive_hud"
)

// StrokePoint is a normalized coordinate + timestamp relative to session start (ms).
type StrokePoint struct {
	X           float64 `json:"x"`
	Y           float64 `json:"y"`
	TimestampMs int64   `json:"timestampMs"`
	Pressure    float64 `json:"pressure,omitempty"`
}

// StrokeEvent records a single annotation stroke synchronized with the recording clock.
type StrokeEvent struct {
	ID      string        `json:"id"`
	Color   string        `json:"color"`
	Width   float64       `json:"width"`
	Tool    string        `json:"tool"` // pen | arrow | rect | highlight
	StartMs int64         `json:"startMs"`
	EndMs   int64         `json:"endMs"`
	Points  []StrokePoint `json:"points"`
}

// SessionState describes an active or idle overlay session.
type SessionState struct {
	ID          string        `json:"id"`
	Mode        Mode          `json:"mode"`
	Active      bool          `json:"active"`
	Recording   bool          `json:"recording"`
	StartedAtMs int64         `json:"startedAtMs"`
	Strokes     []StrokeEvent `json:"strokes"`
	OutputDir   string        `json:"outputDir,omitempty"`
}

type Capabilities struct {
	OS                 string `json:"os"`
	NativeOverlayStack string `json:"nativeOverlayStack"`
	ProactiveHUDReady  bool   `json:"proactiveHudReady"`
	// NativeAnnotate is true when the floating bar works here. Otherwise the UI falls
	// back to drawing over a still screenshot.
	NativeAnnotate bool `json:"nativeAnnotate"`
}

type Manager struct {
	mu      sync.Mutex
	session SessionState
}

func NewManager() *Manager {
	return &Manager{}
}

func (m *Manager) Capabilities() Capabilities {
	caps := PlatformOverlayInfo()
	caps.NativeAnnotate = NativeAvailable()
	return caps
}

func (m *Manager) State() SessionState {
	m.mu.Lock()
	defer m.mu.Unlock()
	cp := m.session
	cp.Strokes = append([]StrokeEvent(nil), m.session.Strokes...)
	return cp
}

// StartNativeAnnotate initializes a timestamp-synchronized native annotation session.
func (m *Manager) StartNativeAnnotate(sessionID, outputDir string) SessionState {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.session = SessionState{
		ID:          sessionID,
		Mode:        ModeNativeAnnotate,
		Active:      true,
		Recording:   true,
		StartedAtMs: time.Now().UnixMilli(),
		Strokes:     nil,
		OutputDir:   outputDir,
	}
	return m.session
}

// AppendStroke adds a timestamped annotation stroke to the active session.
func (m *Manager) AppendStroke(ev StrokeEvent) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	if !m.session.Active {
		return fmt.Errorf("no active overlay session")
	}
	nowRel := time.Now().UnixMilli() - m.session.StartedAtMs
	if ev.StartMs == 0 {
		ev.StartMs = nowRel
	}
	if ev.EndMs == 0 {
		ev.EndMs = nowRel
	}
	m.session.Strokes = append(m.session.Strokes, ev)
	return nil
}

// StopSession ends the active overlay session and returns its final recorded timeline.
func (m *Manager) StopSession() SessionState {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.session.Active = false
	m.session.Recording = false
	cp := m.session
	cp.Strokes = append([]StrokeEvent(nil), m.session.Strokes...)
	return cp
}

// SaveAnnotatedPNG stores the composited frame under the session's private directory.
func SaveAnnotatedPNG(sessionID, base64PNG string) (string, error) {
	if !filepath.IsLocal(sessionID) || sessionID == "." || strings.ContainsAny(sessionID, `/\`) {
		return "", fmt.Errorf("invalid annotation session ID")
	}
	data, err := base64.StdEncoding.DecodeString(strings.TrimPrefix(base64PNG, "data:image/png;base64,"))
	if err != nil {
		return "", fmt.Errorf("decode PNG: %w", err)
	}
	cfg, err := png.DecodeConfig(bytes.NewReader(data))
	if err != nil || int64(cfg.Width)*int64(cfg.Height) > 64<<20 {
		return "", fmt.Errorf("invalid or oversized PNG")
	}
	if _, err = png.Decode(bytes.NewReader(data)); err != nil {
		return "", err
	}
	dir, err := platform.DataDir()
	if err != nil {
		return "", err
	}
	root, err := os.OpenRoot(dir)
	if err != nil {
		return "", err
	}
	defer root.Close()
	rel := filepath.Join("annotate", sessionID)
	if err = root.MkdirAll(rel, 0700); err != nil {
		return "", err
	}
	name := filepath.Join(rel, uuid.NewString()+".png")
	if err = root.WriteFile(name, data, 0600); err != nil {
		return "", err
	}
	return filepath.Join(dir, name), nil
}

// Only explicit capture calls may invoke a non-interactive screenshot tool.
func CaptureScreenPNG() ([]byte, error) {
	if flag.Lookup("test.v") != nil || strings.HasSuffix(os.Args[0], ".test") {
		return nil, fmt.Errorf("screen capture disabled in tests")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	data, err := captureScreen(ctx)
	if err != nil {
		return nil, fmt.Errorf("capture screen: %w", err)
	}
	if _, err = png.DecodeConfig(bytes.NewReader(data)); err != nil {
		return nil, fmt.Errorf("capture did not return PNG: %w", err)
	}
	return data, nil
}

func captureCommand(ctx context.Context, program string, args ...string) ([]byte, error) {
	return exec.CommandContext(ctx, program, args...).Output()
}
