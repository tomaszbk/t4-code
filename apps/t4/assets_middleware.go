package main

import (
	"io/fs"
	"net/http"
	"net/url"
	"path"
	"strings"

	"github.com/wailsapp/wails/v3/pkg/application"
)

// spaPath returns the request path to serve: files as they are, and the page itself for
// the client-side routes of T3, so /settings/voice survives a reload. A missing file keeps
// its path and answers 404, because HTML in place of a script fails in confusing ways.
func spaPath(dist fs.FS, requested string) string {
	clean := path.Clean("/" + requested)
	if clean == "/" || strings.HasPrefix(clean, "/wails/") || strings.HasPrefix(clean, "/assets/") {
		return requested
	}
	if info, err := fs.Stat(dist, clean[1:]); err == nil && !info.IsDir() {
		return requested
	}
	if path.Ext(clean) != "" {
		return requested
	}
	return "/"
}

// t4AssetMiddleware answers T4's own endpoints and sends client-side routes to the page.
func t4AssetMiddleware(svc *T4Service, dist fs.FS) application.Middleware {
	return func(next http.Handler) http.Handler {
		return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			switch r.URL.Path {
			case "/__t4_bootstrap.json":
				svc.serveBootstrap(w, r)
				return
			case "/__t4_annotate_file":
				svc.serveAnnotateFile(w, r)
				return
			}
			// Attachments of paired servers: /t4-asset/<serverId>/<attachmentId>
			const prefix = "/t4-asset/"
			if !strings.HasPrefix(r.URL.Path, prefix) {
				if serve := spaPath(dist, r.URL.Path); serve != r.URL.Path {
					r = r.Clone(r.Context())
					r.URL.Path, r.URL.RawPath = serve, ""
				}
				next.ServeHTTP(w, r)
				return
			}
			rest := strings.TrimPrefix(r.URL.Path, prefix)
			parts := strings.SplitN(rest, "/", 2)
			if len(parts) != 2 || parts[0] == "" || parts[1] == "" {
				http.NotFound(w, r)
				return
			}
			serverID, err1 := url.PathUnescape(parts[0])
			attID, err2 := url.PathUnescape(parts[1])
			if err1 != nil || err2 != nil {
				http.Error(w, "bad asset path", http.StatusBadRequest)
				return
			}
			data, contentType, err := svc.mgr.FetchAsset(r.Context(), serverID, attID)
			if err != nil {
				http.Error(w, err.Error(), http.StatusBadGateway)
				return
			}
			if contentType == "" {
				contentType = http.DetectContentType(data)
			}
			w.Header().Set("Content-Type", contentType)
			w.Header().Set("Cache-Control", "private, max-age=300")
			w.WriteHeader(http.StatusOK)
			_, _ = w.Write(data)
		})
	}
}
