package platform

import "testing"

func TestSafeExternalURL(t *testing.T) {
	for raw, want := range map[string]bool{
		"https://example.com/a?b=c":                      true,
		"http://127.0.0.1:3773":                          true,
		"vscode://file/Users/me/a.go:3:1":                true,
		"vscode://vscode-remote/ssh-remote+host/srv/app": true,
		"zed://ssh/me@host/srv/app":                      true,
		"jetbrains://gateway/ssh/environment?h=host":     true,
		"file:///Applications/Calculator.app":            false,
		"javascript:alert(1)":                            false,
		"x-apple.systempreferences:com.apple.preference": false,
		"vscode://publisher.extension/run":               false,
		"vscode://user:pass@file/etc/passwd":             false,
		"-a Calculator":                                  false,
		"/Applications/Calculator.app":                   false,
		"":                                               false,
	} {
		if _, ok := SafeExternalURL(raw); ok != want {
			t.Errorf("SafeExternalURL(%q) = %v, want %v", raw, ok, want)
		}
	}
}

func TestLanguageTag(t *testing.T) {
	for locale, want := range map[string]string{
		"es_AR.UTF-8": "es-AR", "en_US@calendar=buddhist": "en-US", "es-419": "es-419", "C.UTF-8": "", "POSIX": "", "": "",
	} {
		if got := languageTag(locale); got != want {
			t.Errorf("languageTag(%q) = %q, want %q", locale, got, want)
		}
	}
}
