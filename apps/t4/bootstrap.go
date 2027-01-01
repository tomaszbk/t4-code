package main

import (
	"encoding/json"
	"net"
	"net/http"
	"net/url"
	"runtime"
	"slices"
	"strings"

	"github.com/tzbk/t4-go/internal/overlay"
	"github.com/tzbk/t4-go/internal/platform"
	"github.com/tzbk/t4-go/internal/t3"
)

const (
	prefClientSettings    = "t3:clientSettings"
	prefConnectionCatalog = "t3:connectionCatalog"
	prefZoom              = "t4:zoom"

	// T3's own id for the server of this computer (PRIMARY_LOCAL_ENVIRONMENT_ID).
	primaryEnvironmentID = "primary"
)

type appBranding struct {
	BaseName    string `json:"baseName"`
	StageLabel  string `json:"stageLabel"`
	DisplayName string `json:"displayName"`
}

// localBootstrap extends T3's DesktopEnvironmentBootstrap with the saved credential.
type localBootstrap struct {
	ID            string `json:"id"`
	Label         string `json:"label"`
	HTTPBaseURL   string `json:"httpBaseUrl"`
	WSBaseURL     string `json:"wsBaseUrl"`
	BearerToken   string `json:"bearerToken,omitempty"`
	EnvironmentID string `json:"environmentId,omitempty"`
}

type savedServer struct {
	ID      string `json:"id"`
	Label   string `json:"label"`
	BaseURL string `json:"baseUrl"`
	Token   string `json:"token"`
	IsLocal bool   `json:"isLocal"`
}

// webBootstrap is everything T3's web client must know before its first line runs.
type webBootstrap struct {
	Platform                string           `json:"platform"`
	DMABUFDisabled          bool             `json:"dmabufDisabled,omitempty"`
	Branding                appBranding      `json:"branding"`
	LocalBootstraps         []localBootstrap `json:"localBootstraps"`
	SavedServers            []savedServer    `json:"savedServers"`
	HostEnvironmentID       string           `json:"hostEnvironmentId,omitempty"`
	NativeAnnotateAvailable bool             `json:"nativeAnnotateAvailable"`
	ClientSettings          json.RawMessage  `json:"clientSettings"`
	Zoom                    float64          `json:"zoom"`
	SystemLocale            string           `json:"systemLocale,omitempty"`
	PreferredLanguages      []string         `json:"preferredLanguages,omitempty"`
}

func (s *T4Service) webBootstrap() (webBootstrap, error) {
	info := platform.RuntimeInfo()
	out := webBootstrap{
		Platform:                info.OS,
		DMABUFDisabled:          info.DMABUFDisabled,
		Branding:                appBranding{BaseName: "T4", StageLabel: "Beta", DisplayName: "T4"},
		LocalBootstraps:         []localBootstrap{},
		SavedServers:            []savedServer{},
		HostEnvironmentID:       s.mgr.HostEnvironmentID(),
		NativeAnnotateAvailable: overlay.NativeAvailable(),
		ClientSettings:          json.RawMessage("null"),
		Zoom:                    s.zoom(),
		SystemLocale:            platform.SystemLocale(),
		PreferredLanguages:      platform.PreferredLanguages(),
	}
	records, err := s.st.ListServers()
	if err != nil {
		return out, err
	}
	local, hasLocal := s.mgr.LocalServer(records)
	// With the local server down T3 would wait for it and hide every remote one.
	if hasLocal && t3.Listening(local.BaseURL) {
		out.LocalBootstraps = append(out.LocalBootstraps, localBootstrap{
			ID:            primaryEnvironmentID,
			Label:         local.Label,
			HTTPBaseURL:   local.BaseURL,
			WSBaseURL:     "ws" + strings.TrimPrefix(local.BaseURL, "http"),
			BearerToken:   local.Token,
			EnvironmentID: local.ID,
		})
	}
	for _, rec := range records {
		out.SavedServers = append(out.SavedServers, savedServer{
			ID: rec.ID, Label: rec.Label, BaseURL: rec.BaseURL, Token: rec.Token,
			IsLocal: hasLocal && rec.ID == local.ID,
		})
	}
	if raw, ok, err := s.st.GetPref(prefClientSettings); err == nil && ok && json.Valid([]byte(raw)) {
		out.ClientSettings = json.RawMessage(raw)
	}
	return out, nil
}

var windowHosts = []string{"wails.localhost", "localhost", "127.0.0.1", "[::1]", "::1"}

// fromWindow accepts only requests made by T4's own page. The bootstrap holds credentials,
// so a page in a frame, a rebound DNS name or another computer must not read it.
func fromWindow(r *http.Request) bool {
	host := r.Host
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	if host != "" && !slices.Contains(windowHosts, host) {
		return false
	}
	if site := r.Header.Get("Sec-Fetch-Site"); site != "" && site != "same-origin" && site != "none" {
		return false
	}
	if origin := r.Header.Get("Origin"); origin != "" {
		u, err := url.Parse(origin)
		if err != nil || !slices.Contains(windowHosts, u.Hostname()) {
			return false
		}
	}
	if remote, _, err := net.SplitHostPort(r.RemoteAddr); err == nil {
		if ip := net.ParseIP(remote); ip != nil && !ip.IsLoopback() && !ip.IsUnspecified() {
			// Wails fills in a documentation address for requests of its own WebView.
			if !ip.Equal(net.IPv4(192, 0, 2, 1)) {
				return false
			}
		}
	}
	return true
}

func (s *T4Service) serveBootstrap(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet || !fromWindow(r) {
		http.Error(w, "forbidden", http.StatusForbidden)
		return
	}
	// The local server is only listed while it answers, so wait for the one T4 is starting.
	if s.localServer != nil {
		select {
		case <-s.localServer:
		case <-r.Context().Done():
			return
		}
	}
	payload, err := s.webBootstrap()
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	// The page waits for this answer, so the zoom is right before the first paint.
	if payload.Zoom != 1 {
		s.applyZoom(payload.Zoom)
	}
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	_ = json.NewEncoder(w).Encode(payload)
}

// serveAnnotateFile streams a finished drawing or clip into the page, which adds it to the
// draft like any other attachment. Only files of annotation sessions are reachable.
func (s *T4Service) serveAnnotateFile(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet || !fromWindow(r) {
		http.Error(w, "forbidden", http.StatusForbidden)
		return
	}
	file, data, err := s.voice.annotator.ReadFile(r.URL.Query().Get("path"))
	if err != nil {
		http.Error(w, err.Error(), http.StatusNotFound)
		return
	}
	w.Header().Set("Content-Type", file.MimeType)
	w.Header().Set("Cache-Control", "no-store")
	_, _ = w.Write(data)
}

func openSafely(raw string) bool {
	target, ok := platform.SafeExternalURL(raw)
	if ok && runtime.GOOS == "android" {
		return openOnPhone(target)
	}
	return ok && platform.OpenExternal(target) == nil
}
