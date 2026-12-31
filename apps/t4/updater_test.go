package main

import (
	"context"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestUpdaterSignedFeedCheckAndDownload(t *testing.T) {
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	payload := []byte("fake-linux-tarball-bytes")
	sum := sha256.Sum256(payload)
	rel := signedFeedRelease{
		Version: "0.9.0",
		File:    "T4-mac.zip",
		SHA256:  hex.EncodeToString(sum[:]),
		Size:    int64(len(payload)),
		Linux: &signedFeedPackage{
			File:   "T4-linux-x86_64.tar.gz",
			SHA256: hex.EncodeToString(sum[:]),
			Size:   int64(len(payload)),
		},
		Notes: []string{"Linux build added"},
	}
	relBytes, _ := json.Marshal(rel)
	sig := ed25519.Sign(priv, relBytes)
	feedBytes, _ := json.Marshal(signedFeedEnvelope{
		Release:   string(relBytes),
		Signature: hex.EncodeToString(sig),
	})

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/latest.json":
			_, _ = w.Write(feedBytes)
		case "/T4-linux-x86_64.tar.gz":
			_, _ = w.Write(payload)
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer srv.Close()

	u := newT4Updater(nil, nil)
	u.feedBase = srv.URL
	u.pubKey = pub
	u.currentVer = "0.5.1"
	u.goos = "linux"
	u.goarch = "amd64"

	res := u.Check(context.Background())
	if !res.Checked || res.State.Status != "available" || res.State.AvailableVersion == nil || *res.State.AvailableVersion != "0.9.0" {
		t.Fatalf("unexpected check state: %+v", res)
	}
	if len(res.State.ReleaseNotes) != 1 || res.State.ReleaseNotes[0].Items[0] != "Linux build added" {
		t.Fatalf("unexpected notes: %+v", res.State.ReleaseNotes)
	}

	dl := u.Download(context.Background())
	if !dl.Accepted || !dl.Completed || dl.State.Status != "downloaded" {
		t.Fatalf("unexpected download result: %+v", dl)
	}

	// Reject tampered signature
	badFeed, _ := json.Marshal(signedFeedEnvelope{Release: string(relBytes), Signature: hex.EncodeToString(make([]byte, 64))})
	if _, err := verifySignedFeed(badFeed, pub); err == nil {
		t.Fatal("expected tampered signature to fail")
	}
}

func TestUpdaterDownloadURLPinsVersionOnGitHubLatestFeed(t *testing.T) {
	u := newT4Updater(nil, nil)
	got := u.downloadURL("0.5.11", "T4-mac.zip")
	want := "https://github.com/tomaszbk/t4-code/releases/download/v0.5.11/T4-mac.zip"
	if got != want {
		t.Fatalf("downloadURL = %q, want %q", got, want)
	}
	u.feedBase = "http://127.0.0.1:8080"
	if got := u.downloadURL("0.5.11", "T4-mac.zip"); got != "http://127.0.0.1:8080/T4-mac.zip" {
		t.Fatalf("custom feedBase downloadURL = %q", got)
	}
}

func TestCleanRelaunchEnvStripsWebKitOverrides(t *testing.T) {
	in := []string{
		"WAYLAND_DISPLAY=wayland-1",
		"WEBKIT_DISABLE_DMABUF_RENDERER=1",
		"__NV_DISABLE_EXPLICIT_SYNC=1",
		"HOME=/home/tzbk",
	}
	got := cleanRelaunchEnv(in)
	if len(got) != 2 || got[0] != "WAYLAND_DISPLAY=wayland-1" || got[1] != "HOME=/home/tzbk" {
		t.Fatalf("cleanRelaunchEnv = %v", got)
	}
}
