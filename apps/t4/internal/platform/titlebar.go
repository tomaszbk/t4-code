package platform

// TitleBarAction is what a double click on a window's title bar does.
type TitleBarAction int

const (
	TitleBarZoom TitleBarAction = iota
	TitleBarMinimize
	TitleBarNothing
)

// titleBarAction reads macOS's AppleActionOnDoubleClick, which is empty until someone
// changes it. Its "Fill" and "Maximize" both end at the same frame in a Wails window.
func titleBarAction(preference string) TitleBarAction {
	switch preference {
	case "Minimize":
		return TitleBarMinimize
	case "None":
		return TitleBarNothing
	}
	return TitleBarZoom
}
