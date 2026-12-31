package main

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"io"
	"io/fs"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"testing/fstest"

	"github.com/tzbk/t4-go/internal/store"
)

func testService(t *testing.T, servers ...store.ServerRecord) (*T4Service, string) {
	t.Helper()
	st, err := store.Open(filepath.Join(t.TempDir(), "t4.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = st.Close() })
	for _, rec := range servers {
		if err := st.UpsertServer(rec); err != nil {
			t.Fatal(err)
		}
	}
	home := t.TempDir()
	if err := os.MkdirAll(filepath.Join(home, "userdata"), 0o700); err != nil {
		t.Fatal(err)
	}
	return NewT4Service(st, home), home
}

func writeHome(t *testing.T, home, name, content string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(home, "userdata", name), []byte(content), 0o600); err != nil {
		t.Fatal(err)
	}
}

func getBootstrap(t *testing.T, svc *T4Service) webBootstrap {
	t.Helper()
	w := httptest.NewRecorder()
	r := httptest.NewRequest(http.MethodGet, "http://wails.localhost/__t4_bootstrap.json", nil)
	t4AssetMiddleware(svc, fstest.MapFS{})(http.NotFoundHandler()).ServeHTTP(w, r)
	if w.Code != http.StatusOK {
		t.Fatalf("status %d: %s", w.Code, w.Body)
	}
	var out webBootstrap
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	return out
}

func TestBootstrapConnectsLocalServer(t *testing.T) {
	t3Server := httptest.NewServer(http.NotFoundHandler())
	defer t3Server.Close()
	svc, home := testService(t,
		store.ServerRecord{ID: "here", Label: "Mac", BaseURL: "http://100.64.0.1:3773", Token: "local-token"},
		store.ServerRecord{ID: "there", Label: "PC", BaseURL: "https://pc.example", Token: "remote-token"},
	)
	writeHome(t, home, "environment-id", "here\n")
	writeHome(t, home, "server-runtime.json", `{"origin":"`+t3Server.URL+`"}`)
	if err := svc.SetPreference(prefClientSettings, `{"wordWrap":true}`); err != nil {
		t.Fatal(err)
	}

	got := getBootstrap(t, svc)
	if len(got.LocalBootstraps) != 1 {
		t.Fatalf("local bootstraps = %+v", got.LocalBootstraps)
	}
	local := got.LocalBootstraps[0]
	if local.ID != "primary" || local.HTTPBaseURL != t3Server.URL || local.BearerToken != "local-token" ||
		local.WSBaseURL != "ws"+strings.TrimPrefix(t3Server.URL, "http") || local.EnvironmentID != "here" {
		t.Errorf("local = %+v", local)
	}
	if len(got.SavedServers) != 2 || !got.SavedServers[0].IsLocal || got.SavedServers[1].IsLocal {
		t.Errorf("saved servers = %+v", got.SavedServers)
	}
	if string(got.ClientSettings) != `{"wordWrap":true}` || got.Zoom != 1 || got.Branding.DisplayName != "T4" {
		t.Errorf("bootstrap = %+v", got)
	}
}

func TestBootstrapWithoutPairing(t *testing.T) {
	t3Server := httptest.NewServer(http.NotFoundHandler())
	svc, home := testService(t)
	writeHome(t, home, "environment-id", "here")
	writeHome(t, home, "server-runtime.json", `{"origin":"`+t3Server.URL+`"}`)
	if got := getBootstrap(t, svc).LocalBootstraps; len(got) != 1 || got[0].EnvironmentID != "here" || got[0].BearerToken != "" {
		t.Errorf("a running unpaired server must still be offered: %+v", got)
	}
	// A stopped server must not keep T3 waiting while remote ones work.
	t3Server.Close()
	if got := getBootstrap(t, svc); len(got.LocalBootstraps) != 0 || string(got.ClientSettings) != "null" {
		t.Errorf("bootstrap = %+v", got)
	}
}

func TestBootstrapRefusesOtherOrigins(t *testing.T) {
	svc, _ := testService(t)
	for name, change := range map[string]func(*http.Request){
		"other site":    func(r *http.Request) { r.Header.Set("Origin", "https://evil.example") },
		"opaque frame":  func(r *http.Request) { r.Header.Set("Origin", "null") },
		"cross-site":    func(r *http.Request) { r.Header.Set("Sec-Fetch-Site", "cross-site") },
		"rebound name":  func(r *http.Request) { r.Host = "evil.example" },
		"other machine": func(r *http.Request) { r.RemoteAddr = "10.0.0.8:4000" },
		"write":         func(r *http.Request) { r.Method = http.MethodPost },
	} {
		for _, path := range []string{"/__t4_bootstrap.json", "/__t4_annotate_file"} {
			r := httptest.NewRequest(http.MethodGet, "http://wails.localhost"+path, nil)
			change(r)
			w := httptest.NewRecorder()
			t4AssetMiddleware(svc, fstest.MapFS{})(http.NotFoundHandler()).ServeHTTP(w, r)
			if w.Code != http.StatusForbidden {
				t.Errorf("%s %s = %d, want 403", name, path, w.Code)
			}
		}
	}
}

func TestAnnotateFileStaysInsideSessions(t *testing.T) {
	t.Setenv("T4_DATA_DIR", t.TempDir())
	svc, home := testService(t)
	writeHome(t, home, "secret.png", "secret")
	r := httptest.NewRequest(http.MethodGet, "http://wails.localhost/__t4_annotate_file?path="+filepath.Join(home, "userdata", "secret.png"), nil)
	w := httptest.NewRecorder()
	svc.serveAnnotateFile(w, r)
	if w.Code != http.StatusNotFound {
		t.Errorf("status = %d, want 404", w.Code)
	}
}

func packed(t *testing.T, text string) *fstest.MapFile {
	t.Helper()
	var buf bytes.Buffer
	w := gzip.NewWriter(&buf)
	if _, err := w.Write([]byte(text)); err != nil {
		t.Fatal(err)
	}
	_ = w.Close()
	return &fstest.MapFile{Data: buf.Bytes()}
}

func TestSPAPath(t *testing.T) {
	dist := gzipFS{fstest.MapFS{
		"index.html":                   {Data: []byte("<html>")},
		"epub-preview.html":            {Data: []byte("<html>")},
		"favicon.ico":                  {Data: []byte("ico")},
		"manifest.webmanifest.gz":      packed(t, "{}"),
		"third-party-licenses.json.gz": packed(t, "[]"),
	}}
	for requested, want := range map[string]string{
		"/":                          "/",
		"/settings/voice":            "/",
		"/environment-1/thread-2":    "/",
		"/epub-preview.html":         "/epub-preview.html",
		"/favicon.ico":               "/favicon.ico",
		"/manifest.webmanifest":      "/manifest.webmanifest",
		"/third-party-licenses.json": "/third-party-licenses.json",
		"/assets/gone.js":            "/assets/gone.js",
		"/gone.js":                   "/gone.js",
		"/wails/runtime.js":          "/wails/runtime.js",
		"/wails/runtime":             "/wails/runtime",
	} {
		if got := spaPath(dist, requested); got != want {
			t.Errorf("spaPath(%q) = %q, want %q", requested, got, want)
		}
	}
}

func TestGzipFS(t *testing.T) {
	assets := gzipFS{fstest.MapFS{"assets/a.js.gz": packed(t, "let a"), "icon.png": {Data: []byte("png")}}}
	for name, want := range map[string]string{"assets/a.js": "let a", "icon.png": "png"} {
		data, err := fs.ReadFile(assets, name)
		if err != nil || string(data) != want {
			t.Errorf("%s = %q, %v", name, data, err)
		}
	}
	file, err := assets.Open("assets/a.js")
	if err != nil {
		t.Fatal(err)
	}
	info, _ := file.Stat()
	if _, seeks := file.(io.Seeker); !seeks || info.Size() != 5 || info.IsDir() {
		t.Errorf("unpacked file: size %d, seeks %v", info.Size(), seeks)
	}
	if _, err := assets.Open("missing.js"); !os.IsNotExist(err) {
		t.Errorf("missing file error = %v", err)
	}
}

func TestZoomIsRemembered(t *testing.T) {
	svc, _ := testService(t)
	for set, want := range map[float64]float64{1.25: 1.25, 9: 3, 0.1: 0.5, -1: 1} {
		if err := svc.SetZoom(set); err != nil {
			t.Fatal(err)
		}
		if got := svc.zoom(); got != want {
			t.Errorf("zoom after %v = %v, want %v", set, got, want)
		}
	}
}
