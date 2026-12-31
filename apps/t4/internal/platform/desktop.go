package platform

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

// DataDir returns the persistent per-user data directory for T4.
func DataDir() (string, error) {
	if override := strings.TrimSpace(os.Getenv("T4_DATA_DIR")); override != "" {
		if err := os.MkdirAll(override, 0o700); err != nil {
			return "", err
		}
		return override, nil
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return "", err
	}
	var dir string
	switch runtime.GOOS {
	case "darwin":
		dir = filepath.Join(home, "Library", "Application Support", "T4")
	case "linux":
		xdg := strings.TrimSpace(os.Getenv("XDG_DATA_HOME"))
		if xdg == "" {
			xdg = filepath.Join(home, ".local", "share")
		}
		dir = filepath.Join(xdg, "t4")
	case "android":
		dir = filepath.Join(home, "t4")
	default:
		cfg, err := os.UserConfigDir()
		if err != nil {
			dir = filepath.Join(home, ".t4")
		} else {
			dir = filepath.Join(cfg, "t4")
		}
	}
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return "", err
	}
	return dir, nil
}

// CacheDir returns the per-user directory for files T4 can afford to lose.
func CacheDir() (string, error) {
	if strings.TrimSpace(os.Getenv("T4_DATA_DIR")) != "" {
		dir, err := DataDir()
		return filepath.Join(dir, "cache"), err
	}
	dir, err := os.UserCacheDir()
	if err != nil {
		if dir, err = DataDir(); err != nil {
			return "", err
		}
		return filepath.Join(dir, "cache"), nil
	}
	return filepath.Join(dir, "T4"), nil
}

// UsePrivateTempDir gives temporary files a folder T4 may write on Android, where the
// default one belongs to the shell. SQLite and audio conversion need it.
func UsePrivateTempDir() {
	if runtime.GOOS != "android" || os.Getenv("TMPDIR") != "" {
		return
	}
	dir, err := CacheDir()
	if err != nil {
		return
	}
	dir = filepath.Join(dir, "tmp")
	if os.MkdirAll(dir, 0o700) == nil {
		_ = os.Setenv("TMPDIR", dir)
	}
}

// T3HomeDir returns the local T3 Code home directory (default ~/.t3).
func T3HomeDir() string {
	if env := strings.TrimSpace(os.Getenv("T3CODE_HOME")); env != "" {
		return env
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return ""
	}
	return filepath.Join(home, ".t3")
}

// OpenExternal opens a URL or file path with the OS default handler.
func OpenExternal(target string) error {
	target = strings.TrimSpace(target)
	if target == "" {
		return fmt.Errorf("empty target")
	}
	var cmd *exec.Cmd
	switch runtime.GOOS {
	case "darwin":
		cmd = exec.Command("open", target)
	case "linux":
		cmd = exec.Command("xdg-open", target)
	case "windows":
		cmd = exec.Command("rundll32", "url.dll,FileProtocolHandler", target)
	default:
		return fmt.Errorf("unsupported platform %s", runtime.GOOS)
	}
	return cmd.Start()
}

// RevealInFileManager selects/reveals a local file in Finder (macOS) or the Linux file manager.
func RevealInFileManager(path string) error {
	path = strings.TrimSpace(path)
	if path == "" {
		return fmt.Errorf("empty path")
	}
	switch runtime.GOOS {
	case "darwin":
		return exec.Command("open", "-R", path).Start()
	case "linux":
		// Try org.freedesktop.FileManager1.ShowItems via dbus-send first, fallback to opening parent dir.
		uri := "file://" + filepath.Clean(path)
		err := exec.Command(
			"dbus-send",
			"--session",
			"--dest=org.freedesktop.FileManager1",
			"--type=method_call",
			"/org/freedesktop/FileManager1",
			"org.freedesktop.FileManager1.ShowItems",
			"array:string:"+uri,
			"string:",
		).Start()
		if err == nil {
			return nil
		}
		parent := filepath.Dir(path)
		return exec.Command("xdg-open", parent).Start()
	default:
		return fmt.Errorf("reveal unsupported on %s", runtime.GOOS)
	}
}

// Info describes the current host runtime for the frontend.
type Info struct {
	OS                   string `json:"os"`
	Arch                 string `json:"arch"`
	IsWayland            bool   `json:"isWayland"`
	HasNvidia            bool   `json:"hasNvidia"`
	DMABUFDisabled       bool   `json:"dmabufDisabled"`
	IsMobile             bool   `json:"isMobile"`
	RevealLabel          string `json:"revealLabel"`
	DefaultOpenLabel     string `json:"defaultOpenLabel"`
}

func RuntimeInfo() Info {
	p := defaultProbe()
	dmabuf, _ := p.LookupEnv("WEBKIT_DISABLE_DMABUF_RENDERER")
	reveal := "Show in File Manager"
	if runtime.GOOS == "darwin" {
		reveal = "Reveal in Finder"
	}
	return Info{
		OS:               runtime.GOOS,
		Arch:             runtime.GOARCH,
		IsWayland:        runtime.GOOS == "linux" && isWayland(p),
		HasNvidia:        runtime.GOOS == "linux" && hasNvidiaGPU(p),
		DMABUFDisabled:   dmabuf == "1",
		IsMobile:         runtime.GOOS == "android" || runtime.GOOS == "ios",
		RevealLabel:      reveal,
		DefaultOpenLabel: "Open in default app",
	}
}
