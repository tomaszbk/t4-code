//go:build darwin && !ios && cgo

package overlay

import (
	"os/exec"
	"path/filepath"
	"testing"
)

// Runs the Objective-C engine without showing panels, asking for permissions or
// touching the microphone or the screen.
func TestNativeEngine(t *testing.T) {
	if !nativeAvailable() {
		t.Skip("needs macOS 14.2")
	}
	clang, err := exec.LookPath("clang")
	if err != nil {
		t.Skip("clang not found")
	}
	bin := filepath.Join(t.TempDir(), "voz_pruebas")
	args := []string{"-fobjc-arc", "-Wall", "-Wextra", "-Werror", "-mmacosx-version-min=12.0", "testdata/voz_pruebas.m", "-o", bin}
	for _, f := range []string{"AppKit", "AVFoundation", "ScreenCaptureKit", "CoreMedia", "CoreVideo", "CoreGraphics", "ImageIO"} {
		args = append(args, "-framework", f)
	}
	if out, err := exec.Command(clang, args...).CombinedOutput(); err != nil {
		t.Fatalf("compile: %v\n%s", err, out)
	}
	out, err := exec.Command(bin).CombinedOutput()
	if err != nil {
		t.Fatalf("%v\n%s", err, out)
	}
	t.Logf("%s", out)
}
