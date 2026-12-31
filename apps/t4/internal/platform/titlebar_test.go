package platform

import "testing"

func TestTitleBarAction(t *testing.T) {
	for preference, want := range map[string]TitleBarAction{
		"": TitleBarZoom, "Maximize": TitleBarZoom, "Fill": TitleBarZoom,
		"Minimize": TitleBarMinimize, "None": TitleBarNothing,
	} {
		if got := titleBarAction(preference); got != want {
			t.Errorf("%q: got %v, want %v", preference, got, want)
		}
	}
}
