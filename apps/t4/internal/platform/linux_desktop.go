package platform

import (
	"bytes"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

const LinuxApplicationID = "dev.tzbk.t4"

func EnsureLinuxDesktopIntegration(icon []byte) error {
	executable, err := os.Executable()
	if err != nil {
		return err
	}
	// The executable inside a mounted AppImage disappears when the app exits.
	if image := os.Getenv("APPIMAGE"); filepath.IsAbs(image) {
		executable = image
	}
	data := os.Getenv("XDG_DATA_HOME")
	if !filepath.IsAbs(data) {
		home, err := os.UserHomeDir()
		if err != nil {
			return err
		}
		data = filepath.Join(home, ".local", "share")
	}
	theme := filepath.Join(data, "icons", "hicolor")
	applications := filepath.Join(data, "applications")
	changed, err := installDesktopFiles(theme, applications, executable, icon)
	if err != nil || !changed {
		return err
	}
	icons := exec.Command("gtk-update-icon-cache", "-f", "-t", theme)
	desktop := exec.Command("update-desktop-database", applications)
	go func() {
		_ = icons.Run()
		_ = desktop.Run()
	}()
	return nil
}

const desktopManagedMarker = "# Managed by T4";

func isTemporaryExecutable(executable string) bool {
	cleaned := filepath.Clean(executable)
	tmp := filepath.Clean(os.TempDir())
	if strings.HasPrefix(cleaned, tmp+string(os.PathSeparator)) || strings.HasPrefix(cleaned, "/tmp/") {
		return true
	}
	return strings.Contains(cleaned, string(os.PathSeparator)+"go-build")
}

func installDesktopFiles(theme, applications, executable string, icon []byte) (bool, error) {
	// Desktop entries decode string escapes before parsing Exec quoting and field codes.
	escaped := strings.NewReplacer(`\`, `\\\\`, `"`, `\\"`, "$", `\\$`, "`", "\\\\`", "%", "%%", "\n", `\n`, "\r", `\r`).Replace(executable)
	entry := fmt.Sprintf(`[Desktop Entry]
%s
Name=T4
Type=Application
Exec="%s" %%u
Icon=%s
StartupWMClass=%s
Categories=Development;Utility;
Terminal=false
`, desktopManagedMarker, escaped, LinuxApplicationID, LinuxApplicationID)
	iconChanged, err := writeIfChanged(filepath.Join(theme, "256x256", "apps", LinuxApplicationID+".png"), icon)
	if err != nil {
		return false, err
	}
	if isTemporaryExecutable(executable) {
		return iconChanged, nil
	}
	entryPath := filepath.Join(applications, LinuxApplicationID+".desktop")
	if existing, readErr := os.ReadFile(entryPath); readErr == nil {
		// Preserve user-customized launchers that do not carry the managed marker.
		if !bytes.Contains(existing, []byte(desktopManagedMarker)) {
			return iconChanged, nil
		}
	} else if !os.IsNotExist(readErr) {
		return iconChanged, readErr
	}
	entryChanged, err := writeIfChanged(entryPath, []byte(entry))
	return iconChanged || entryChanged, err
}

func writeIfChanged(path string, data []byte) (bool, error) {
	existing, err := os.ReadFile(path)
	if err == nil && bytes.Equal(existing, data) {
		return false, nil
	}
	if err != nil && !os.IsNotExist(err) {
		return false, err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0755); err != nil {
		return false, err
	}
	return true, os.WriteFile(path, data, 0644)
}
