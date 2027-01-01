//go:build android && cgo && !server

package main

/*
#include <stdlib.h>
static char *ecoHome(void) { return getenv("ECO_HOME"); }
static char *nativeLibDir(void) { return getenv("T4_NATIVE_LIB_DIR"); }
*/
import "C"

import (
	"encoding/json"
	"os"
	"path/filepath"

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

// Java sets these after loading libwails, so Go's startup environment can miss them.
func configurePhoneEco() {
	if dir := C.GoString(C.nativeLibDir()); dir != "" {
		os.Setenv("T4_NATIVE_LIB_DIR", dir)
	}
	if home := C.GoString(C.ecoHome()); home != "" {
		os.Setenv("ECO_HOME", home)
		os.Setenv("ECO_KEY", filepath.Join(home, "client.key"))
	}
}
