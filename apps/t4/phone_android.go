//go:build android && cgo && !server

package main

import (
	"encoding/json"

	"github.com/wailsapp/wails/v3/pkg/application"
)

// openOnPhone hands a link to the app Android chooses for it.
func openOnPhone(target string) bool {
	application.Android.OpenURL(target)
	return true
}

// paintSystemBars continues the page behind the status and navigation bars.
func paintSystemBars(background string, dark bool) {
	icons := "dark"
	if dark {
		icons = "light"
	}
	payload, _ := json.Marshal(map[string]string{"style": icons, "color": background})
	application.Android.SetStatusBar(string(payload))
}
