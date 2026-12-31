//go:build linux

package overlay

import (
	"context"
	"fmt"
	"os"
	"strings"
)

func wayland() bool {
	return os.Getenv("WAYLAND_DISPLAY") != "" || strings.EqualFold(os.Getenv("XDG_SESSION_TYPE"), "wayland")
}

// As in linux/voz/{portal,x11,pantalla}.c, the source is independent of
// the GTK ink layer. Single-frame helpers don't start a portal dialog.
func PlatformOverlayInfo() Capabilities {
	stack := "X11 Overlay + PipeWire"
	if wayland() {
		stack = "gtk-layer-shell + XDG ScreenCast Portal + PipeWire"
	}
	return Capabilities{OS: "linux", NativeOverlayStack: stack, ProactiveHUDReady: true}
}
func captureScreen(ctx context.Context) ([]byte, error) {
	if wayland() {
		return captureCommand(ctx, "grim", "-")
	}
	if os.Getenv("DISPLAY") == "" {
		return nil, fmt.Errorf("no active display")
	}
	return captureCommand(ctx, "import", "-window", "root", "png:-")
}
