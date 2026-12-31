//go:build !darwin && !linux

package overlay

import (
	"context"
	"fmt"
	"runtime"
)

func PlatformOverlayInfo() Capabilities {
	return Capabilities{OS: runtime.GOOS, NativeOverlayStack: "Wails Secondary Transparent Window"}
}
func captureScreen(context.Context) ([]byte, error) {
	return nil, fmt.Errorf("screen capture unavailable on %s", runtime.GOOS)
}
