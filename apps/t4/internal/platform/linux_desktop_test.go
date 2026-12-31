package platform

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestLinuxDesktopIntegration(t *testing.T) {
	data := t.TempDir()
	t.Setenv("XDG_DATA_HOME", data)
	t.Setenv("APPIMAGE", "/opt/T4 Preview/100%.AppImage")
	t.Setenv("PATH", "")
	icon := []byte("icon")
	if err := EnsureLinuxDesktopIntegration(icon); err != nil {
		t.Fatal(err)
	}
	theme := filepath.Join(data, "icons", "hicolor")
	apps := filepath.Join(data, "applications")
	png, err := os.ReadFile(filepath.Join(theme, "256x256/apps/dev.tzbk.t4.png"))
	if err != nil || string(png) != "icon" {
		t.Fatalf("icon: %q, %v", png, err)
	}
	entry, err := os.ReadFile(filepath.Join(apps, "dev.tzbk.t4.desktop"))
	if err != nil {
		t.Fatal(err)
	}
	for _, line := range []string{`Exec="/opt/T4 Preview/100%%.AppImage" %u`, "Icon=dev.tzbk.t4", "StartupWMClass=dev.tzbk.t4"} {
		if !strings.Contains(string(entry), line+"\n") {
			t.Fatalf("missing %q in %s", line, entry)
		}
	}
	if changed, err := installDesktopFiles(theme, apps, os.Getenv("APPIMAGE"), icon); err != nil || changed {
		t.Fatalf("unchanged files rewritten: %v, %v", changed, err)
	}
	if changed, err := installDesktopFiles(theme, apps, "/opt/t4", []byte("new")); err != nil || !changed {
		t.Fatalf("stale files not updated: %v, %v", changed, err)
	}
	// Temporary build executables must not overwrite an existing installed launcher.
	if changed, err := installDesktopFiles(theme, apps, "/tmp/go-build123/t4", []byte("new")); err != nil || changed {
		t.Fatalf("temporary executable overwrote launcher: %v, %v", changed, err)
	}
	// User-customized desktop entries without the managed marker must be preserved.
	custom := "[Desktop Entry]\nName=Custom T4\nExec=/custom/t4 %u\n"
	entryPath := filepath.Join(apps, "dev.tzbk.t4.desktop")
	if err := os.WriteFile(entryPath, []byte(custom), 0o644); err != nil {
		t.Fatal(err)
	}
	if changed, err := installDesktopFiles(theme, apps, "/opt/t4", []byte("new")); err != nil || changed {
		t.Fatalf("custom launcher overwritten: %v, %v", changed, err)
	}
	got, err := os.ReadFile(entryPath)
	if err != nil || string(got) != custom {
		t.Fatalf("custom launcher content changed: %q, %v", got, err)
	}
	// First run from a temporary build binary must not create a broken desktop entry.
	freshDir := t.TempDir()
	freshApps := filepath.Join(freshDir, "applications")
	if _, err := installDesktopFiles(filepath.Join(freshDir, "icons"), freshApps, "/tmp/go-build999/t4", icon); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(freshApps, "dev.tzbk.t4.desktop")); !os.IsNotExist(err) {
		t.Fatalf("temporary executable created a desktop entry: %v", err)
	}
}
