package main

import "github.com/wailsapp/wails/v3/pkg/application"

// macMenu follows T3's desktop menu, without Speech and without items T4 cannot do.
// Actions named as in T3 go to the page through t4:menu-action.
func macMenu(send func(action string)) *application.Menu {
	action := func(name string) func(*application.Context) {
		return func(*application.Context) { send(name) }
	}
	menu := application.NewMenu()

	app := menu.AddSubmenu("T4")
	app.AddRole(application.About)
	app.AddSeparator()
	app.Add("Settings...").SetAccelerator("CmdOrCtrl+,").OnClick(action("open-settings"))
	app.AddSeparator()
	app.AddRole(application.ServicesMenu)
	app.AddSeparator()
	app.AddRole(application.Hide)
	app.AddRole(application.HideOthers)
	app.AddRole(application.UnHide)
	app.AddSeparator()
	app.AddRole(application.Quit)

	// Cmd+W belongs to T3's tab close, so closing the window has no shortcut.
	file := menu.AddSubmenu("File")
	file.AddRole(application.CloseWindow)
	if item := file.FindByRole(application.CloseWindow); item != nil {
		item.SetLabel("Close Window").RemoveAccelerator()
	}

	edit := menu.AddSubmenu("Edit")
	edit.AddRole(application.Undo)
	edit.AddRole(application.Redo)
	edit.AddSeparator()
	edit.AddRole(application.Cut)
	edit.AddRole(application.Copy)
	edit.AddRole(application.Paste)
	edit.AddRole(application.PasteAndMatchStyle)
	if item := edit.FindByRole(application.PasteAndMatchStyle); item != nil {
		item.SetLabel("Paste as Text").SetAccelerator("CmdOrCtrl+Shift+v")
	}
	edit.AddRole(application.Delete)
	edit.AddSeparator()
	edit.AddRole(application.SelectAll)

	view := menu.AddSubmenu("View")
	view.AddRole(application.Reload)
	view.AddSeparator()
	view.Add("Actual Size").SetAccelerator("CmdOrCtrl+0").OnClick(action("zoom-reset"))
	view.Add("Zoom In").SetAccelerator("CmdOrCtrl+=").OnClick(action("zoom-in"))
	view.Add("Zoom Out").SetAccelerator("CmdOrCtrl+-").OnClick(action("zoom-out"))
	view.AddSeparator()
	view.AddRole(application.ToggleFullscreen)

	menu.AddRole(application.WindowMenu)
	return menu
}
