//go:build !(darwin && !ios && cgo)

package platform

import (
	"bytes"
	"errors"
	"os"
	"os/exec"
	"runtime"
	"slices"
	"strings"
)

func DisableTextCorrections() {}

func SetAppearance(string) {}

func SetBadge(int) {}

func TitleBarDoubleClick() TitleBarAction { return TitleBarZoom }

// WriteClipboardPNG copies an image with the clipboard tool of the session.
func WriteClipboardPNG(png []byte) error {
	if len(png) == 0 || runtime.GOOS != "linux" {
		return errors.New("copying images is not available on this device")
	}
	cmd := exec.Command("xclip", "-selection", "clipboard", "-t", "image/png", "-i")
	if os.Getenv("WAYLAND_DISPLAY") != "" {
		cmd = exec.Command("wl-copy", "--type", "image/png")
	}
	cmd.Stdin = bytes.NewReader(png)
	if err := cmd.Run(); err != nil {
		return errors.New("could not copy the image. Install wl-clipboard or xclip")
	}
	return nil
}

// PreferredLanguages reads LANGUAGE and LANG, most preferred first.
func PreferredLanguages() []string {
	var out []string
	for _, value := range append(strings.Split(os.Getenv("LANGUAGE"), ":"), os.Getenv("LC_ALL"), os.Getenv("LANG")) {
		if tag := languageTag(value); tag != "" && !slices.Contains(out, tag) {
			out = append(out, tag)
		}
	}
	return out
}

// SystemLocale is the time and region format as a language tag, such as es-AR.
func SystemLocale() string {
	for _, name := range []string{"LC_ALL", "LC_TIME", "LANG"} {
		if tag := languageTag(os.Getenv(name)); tag != "" {
			return tag
		}
	}
	return ""
}
