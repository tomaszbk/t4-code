package platform

import (
	"net/url"
	"slices"
	"strings"
)

// Editors T3 opens through links, with the shapes T3's own desktop app accepts.
var editorSchemes = []string{"cursor", "vscode", "vscode-insiders", "vscodium"}

// SafeExternalURL returns a link the OS may open for page content: web pages and editor
// links, never local files or other app schemes.
func SafeExternalURL(raw string) (string, bool) {
	u, err := url.Parse(strings.TrimSpace(raw))
	if err != nil {
		return "", false
	}
	switch {
	case u.Scheme == "http" || u.Scheme == "https":
		return u.String(), u.Host != ""
	case u.User != nil:
		return "", false
	case slices.Contains(editorSchemes, u.Scheme):
		remote, ok := strings.CutPrefix(u.Path, "/ssh-remote+")
		return u.String(), u.Host == "file" && len(u.Path) > 1 || u.Host == "vscode-remote" && ok && remote != ""
	case u.Scheme == "zed":
		return u.String(), u.Host == "ssh" && len(u.Path) > 1
	case u.Scheme == "jetbrains":
		return u.String(), u.Host == "gateway" && u.Path == "/ssh/environment" && u.Query().Get("h") != ""
	}
	return "", false
}
