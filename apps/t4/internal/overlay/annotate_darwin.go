//go:build darwin

package overlay

import (
	"context"
	"os"
	"path/filepath"
)

// mac/voz.m separates the nonactivating NSPanel ink layer from the
// ScreenCaptureKit source. Single frames use the silent main-display helper.
func PlatformOverlayInfo() Capabilities {
	return Capabilities{OS: "darwin", NativeOverlayStack: "NSPanel + ScreenCaptureKit", ProactiveHUDReady: true}
}
func captureScreen(ctx context.Context) ([]byte, error) {
	dir, err := os.MkdirTemp("", "t4-capture-*")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(dir)
	path := filepath.Join(dir, "screen.png")
	if _, err = captureCommand(ctx, "/usr/sbin/screencapture", "-x", "-m", "-t", "png", path); err != nil {
		return nil, err
	}
	return os.ReadFile(path)
}
