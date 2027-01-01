package main

import (
	"embed"
	"fmt"
	"io/fs"
	"log"
	"os"
	"path/filepath"
	"runtime"
	"sync"

	"github.com/tzbk/t4-go/internal/overlay"
	"github.com/tzbk/t4-go/internal/platform"
	"github.com/tzbk/t4-go/internal/store"
	"github.com/tzbk/t4-go/internal/t3"
	"github.com/wailsapp/wails/v3/pkg/application"
	"github.com/wailsapp/wails/v3/pkg/events"
)

// T3 Code's real web client, built from apps/web.
//
//go:embed all:webdist
var assets embed.FS

//go:embed build/linux/icons/256x256.png
var appIconPNG []byte

func init() {
	application.RegisterEvent[t3.AppSnapshot]("t4:state")
	application.RegisterEvent[t3.ThreadView]("t4:thread-view")
	application.RegisterEvent[t3.TextDeltaEvent]("t4:text-delta")
	application.RegisterEvent[t3.CodeExecEvent]("t4:code-exec")
	application.RegisterEvent[t3.TerminalEvent]("t4:terminal-event")
	application.RegisterEvent[overlay.AnnotateState]("t4:annotate-state")
	application.RegisterEvent[overlay.AnnotateResult]("t4:annotate-complete")
	application.RegisterEvent[DesktopUpdateState]("t4:update-state")
	application.RegisterEvent[string]("t4:menu-action")
}

func main() {
	if len(os.Args) > 1 && (os.Args[1] == "--version" || os.Args[1] == "-v") {
		fmt.Printf("T4 %s\n", AppVersion)
		return
	}
	platform.ApplyGraphicsWorkarounds()
	platform.UsePrivateTempDir()
	configurePhoneEco()
	if runtime.GOOS == "linux" {
		if err := platform.EnsureLinuxDesktopIntegration(appIconPNG); err != nil {
			log.Printf("Linux desktop integration: %v", err)
		}
	}
	// Also before the first WebView, which reads them once.
	platform.DisableTextCorrections()

	embedded, err := fs.Sub(assets, "webdist")
	if err != nil {
		log.Fatalf("open embedded client: %v", err)
	}
	dist := gzipFS{embedded}

	dataDir, err := platform.DataDir()
	if err != nil {
		log.Fatalf("resolve data dir: %v", err)
	}
	st, err := store.Open(filepath.Join(dataDir, "t4-go.db"))
	if err != nil {
		log.Fatalf("open sqlite cache: %v", err)
	}
	defer func() { _ = st.Close() }()
	if imported, err := st.ImportLegacyServersJSON(filepath.Join(dataDir, "servers.json")); err != nil {
		log.Printf("legacy servers.json import warning: %v", err)
	} else if imported > 0 {
		log.Printf("imported %d paired server(s) from legacy servers.json", imported)
	}
	if imported, err := st.ImportBloodServers(dataDir); err != nil {
		log.Printf("legacy t4.db import warning: %v", err)
	} else if imported > 0 {
		log.Printf("imported %d paired server(s) from T4 Blood t4.db", imported)
	}

	svc := NewT4Service(st, platform.T3HomeDir())

	app := application.New(application.Options{
		Name:        "T4",
		Icon:        appIconPNG,
		Description: "Native multi-server client for T3 Code",
		Services: []application.Service{
			application.NewService(svc),
		},
		Assets: application.AssetOptions{
			Handler:    application.AssetFileServerFS(dist),
			Middleware: t4AssetMiddleware(svc, dist),
		},
		Mac: application.MacOptions{
			ApplicationShouldTerminateAfterLastWindowClosed: true,
		},
		Linux: application.LinuxOptions{
			ApplicationID: platform.LinuxApplicationID,
		},
		Android: application.AndroidOptions{
			BackgroundColour: application.NewRGB(17, 18, 22),
		},
		OnShutdown: func() {
			svc.Shutdown()
		},
	})

	svc.AttachApp(app)
	if err := svc.Start(); err != nil {
		log.Printf("t4 service start warning: %v", err)
	}

	if runtime.GOOS == "darwin" {
		app.Menu.Set(macMenu(func(action string) { svc.emit("t4:menu-action", action) }))
	}

	options := application.WebviewWindowOptions{
		Title:          "T4",
		Width:          1360,
		Height:         860,
		Frameless:      runtime.GOOS == "linux",
		BackgroundType: application.BackgroundTypeSolid,
		Permissions: map[application.PermissionType]application.Permission{
			application.PermissionMicrophone:    application.PermissionAllow,
			application.PermissionCamera:        application.PermissionAllow,
			application.PermissionNotifications: application.PermissionAllow,
			application.PermissionClipboardRead: application.PermissionAllow,
		},
		Mac: application.MacWindow{
			InvisibleTitleBarHeight: 44,
			Backdrop:                application.MacBackdropNormal,
			TitleBar:                application.MacTitleBarHiddenInset,
		},
		Linux: application.LinuxWindow{
			WindowIsTranslucent: false,
			WebviewGpuPolicy:    application.WebviewGpuPolicyAlways,
		},
		BackgroundColour: application.NewRGB(17, 18, 22),
		URL:              "/",
	}
	if platform.UseLinuxFrameless {
		// Before activation Wails queues window creation asynchronously. Once activated,
		// NewWithOptions runs synchronously and Hidden defers the first GTK presentation.
		options.Hidden = true
		open := sync.OnceFunc(func() {
			application.InvokeSync(func() {
				svc.window = app.Window.NewWithOptions(options)
				platform.ApplyLinuxFrameless(svc.window.NativeWindow())
				svc.window.Show()
			})
		})
		app.Event.OnApplicationEvent(events.Linux.ApplicationStartup, func(*application.ApplicationEvent) { open() })
	} else {
		svc.window = app.Window.NewWithOptions(options)
	}

	if err := app.Run(); err != nil {
		log.Fatal(err)
	}
}
