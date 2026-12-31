//go:build darwin && !ios && cgo

package platform

/*
#include <stdlib.h>
#cgo CFLAGS: -fobjc-arc -Wall
#cgo LDFLAGS: -framework AppKit
void t4DisableTextCorrections(void);
void t4SetAppearance(int mode);
void t4SetBadge(int count);
int t4WriteClipboardPNG(const void *bytes, int length);
char *t4PreferredLanguages(void);
char *t4SystemLocale(void);
char *t4TitleBarDoubleClick(void);
*/
import "C"

import (
	"errors"
	"strings"
	"unsafe"
)

// DisableTextCorrections turns off autocorrect, smart quotes and predictions in T4's
// WebView. Call it before the first window exists.
func DisableTextCorrections() { C.t4DisableTextCorrections() }

// SetAppearance follows "light", "dark" or, for anything else, the system.
func SetAppearance(theme string) {
	C.t4SetAppearance(C.int(map[string]int{"light": 1, "dark": 2}[theme]))
}

// SetBadge shows a count on the Dock icon, and nothing for zero.
func SetBadge(count int) { C.t4SetBadge(C.int(count)) }

// WriteClipboardPNG copies an image.
func WriteClipboardPNG(png []byte) error {
	if len(png) == 0 || C.t4WriteClipboardPNG(unsafe.Pointer(&png[0]), C.int(len(png))) == 0 {
		return errors.New("could not copy the image")
	}
	return nil
}

func takeString(raw *C.char) string {
	defer C.free(unsafe.Pointer(raw))
	return C.GoString(raw)
}

// PreferredLanguages lists the languages of System Settings, most preferred first.
func PreferredLanguages() []string {
	return strings.Fields(takeString(C.t4PreferredLanguages()))
}

// SystemLocale is the region format as a language tag, such as es-AR.
func SystemLocale() string { return languageTag(takeString(C.t4SystemLocale())) }

// TitleBarDoubleClick is the action chosen in System Settings.
func TitleBarDoubleClick() TitleBarAction {
	return titleBarAction(takeString(C.t4TitleBarDoubleClick()))
}
