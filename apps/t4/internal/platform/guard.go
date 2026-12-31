package platform

import (
	"os"
	"runtime"
	"strings"
)

// EnvProbe abstracts OS/environment lookups for deterministic testing.
type EnvProbe struct {
	GOOS       string
	LookupEnv  func(string) (string, bool)
	SetEnv     func(string, string) error
	PathExists func(string) bool
}

func defaultProbe() EnvProbe {
	return EnvProbe{
		GOOS:      runtime.GOOS,
		LookupEnv: os.LookupEnv,
		SetEnv:    os.Setenv,
		PathExists: func(p string) bool {
			_, err := os.Stat(p)
			return err == nil
		},
	}
}

// ApplyGraphicsWorkarounds MUST be called in main() BEFORE initializing Wails/WebKitGTK.
// On Linux with Wayland + NVIDIA, WebKitGTK's DMABUF renderer causes blank windows or crashes
// under KWin/Wayland (e.g., CachyOS + RTX 3070). Setting WEBKIT_DISABLE_DMABUF_RENDERER=1
// prevents that unless the user explicitly configured the env var themselves.
func ApplyGraphicsWorkarounds() bool {
	return applyGraphicsWorkarounds(defaultProbe())
}

func applyGraphicsWorkarounds(p EnvProbe) bool {
	if p.GOOS != "linux" {
		return false
	}
	if _, alreadySet := p.LookupEnv("WEBKIT_DISABLE_DMABUF_RENDERER"); alreadySet {
		return false
	}
	if !isWayland(p) || !hasNvidiaGPU(p) {
		return false
	}
	_ = p.SetEnv("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
	return true
}

func isWayland(p EnvProbe) bool {
	if v, ok := p.LookupEnv("WAYLAND_DISPLAY"); ok && strings.TrimSpace(v) != "" {
		return true
	}
	if v, ok := p.LookupEnv("XDG_SESSION_TYPE"); ok && strings.EqualFold(strings.TrimSpace(v), "wayland") {
		return true
	}
	return false
}

func hasNvidiaGPU(p EnvProbe) bool {
	nvidiaPaths := []string{
		"/proc/driver/nvidia/version",
		"/sys/module/nvidia",
		"/sys/module/nvidia_drm",
		"/dev/nvidia0",
		"/dev/nvidiactl",
	}
	for _, path := range nvidiaPaths {
		if p.PathExists(path) {
			return true
		}
	}
	return false
}
