package main

import (
	"encoding/base64"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/tzbk/t4-go/internal/media"
	"github.com/tzbk/t4-go/internal/store"
)

// A paired local T3 Server whose Parakeet Ultra is installed on demand. No test here
// opens the floating bar.
func TestVoiceService(t *testing.T) {
	t.Setenv("T4_DATA_DIR", t.TempDir())
	var installed, audio atomic.Bool
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		reply := func(v any) { _ = json.NewEncoder(w).Encode(v) }
		models := func() {
			state := "downloadable"
			if installed.Load() {
				state = "installed"
			}
			reply(map[string]any{"models": []any{map[string]any{"id": media.ParakeetUltraModel, "state": state, "active": installed.Load()}}})
		}
		if r.URL.Path != "/.well-known/t3/environment" && r.Header.Get("Authorization") != "Bearer secret" {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		switch r.URL.Path {
		case "/.well-known/t3/environment":
			reply(map[string]any{"environmentId": "mac", "capabilities": map[string]any{"voicePcm16": true}})
		case "/api/voice/status":
			state := "missing-model"
			if installed.Load() {
				state = "ready"
			}
			reply(map[string]any{"supported": true, "state": state, "modelId": media.ParakeetUltraModel})
		case "/api/voice/models", "/api/voice/models/cancel":
			models()
		case "/api/voice/models/download":
			installed.Store(true)
			models()
		case "/api/voice/models/prepare":
			w.WriteHeader(http.StatusNoContent)
		case "/api/voice/transcribe":
			body, _ := io.ReadAll(r.Body)
			audio.Store(strings.HasSuffix(string(body), "}\x01\x02\x03\x04"))
			reply(map[string]any{"text": "hola"})
		default:
			w.WriteHeader(http.StatusNotFound)
		}
	}))
	defer srv.Close()
	st, err := store.Open(filepath.Join(t.TempDir(), "t.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer st.Close()
	for id, base := range map[string]string{"mac": srv.URL, "box": "http://192.0.2.1:3773"} {
		if err := st.UpsertServer(store.ServerRecord{ID: id, Label: id, BaseURL: base, Token: "secret"}); err != nil {
			t.Fatal(err)
		}
	}
	svc := NewT4Service(st, "")
	if err := svc.Start(); err != nil {
		t.Fatal(err)
	}
	defer svc.Shutdown()

	pcm := base64.StdEncoding.EncodeToString([]byte{1, 2, 3, 4})
	// The active server is remote, so the local one transcribes.
	info := svc.PrepareVoice("box")
	if !info.NeedsModelDownload || info.Ready || info.ServerID != "mac" || !info.Local || info.Error != "" {
		t.Fatalf("before download %+v", info)
	}
	if got, err := svc.StartNativeAnnotateSession("box", "thread", true, false); err != nil || !got.NeedsModelDownload {
		t.Fatalf("annotate before download: %+v, %v", got, err)
	}
	if _, err := svc.TranscribeAudioBase64("box", "audio/pcm;rate=16000", pcm); err == nil || audio.Load() {
		t.Fatalf("transcribed without the model: %v", err)
	}
	if err := svc.DownloadParakeetModel("box"); err != nil {
		t.Fatal(err)
	}
	if info := svc.GetVoiceStatus("box"); !info.Ready || info.NeedsModelDownload {
		t.Fatalf("after download %+v", info)
	}
	got, err := svc.TranscribeAudioBase64("box", "audio/pcm;rate=16000", "data:audio/pcm;base64,"+pcm)
	if err != nil || got.Text != "hola" || !audio.Load() {
		t.Fatalf("%+v, %v", got, err)
	}
	if err := svc.CancelParakeetDownload("box"); err != nil {
		t.Fatal(err)
	}
	if err := svc.FinishNativeAnnotateSession(); err == nil {
		t.Error("finished a session that never opened")
	}
	secret := filepath.Join(os.Getenv("T4_DATA_DIR"), "t4-go.db")
	if err := os.WriteFile(secret, []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := svc.UploadLocalFile("mac", secret, "a.png"); err == nil {
		t.Error("uploaded a file outside the annotation folder")
	}
	if err := svc.DiscardLocalFile(secret); err == nil {
		t.Error("removed a file outside the annotation folder")
	}
	if err := svc.ForgetServer("mac"); err != nil {
		t.Fatal(err)
	}
	if info := svc.PrepareVoice("box"); info.Error == "" || info.Ready {
		t.Fatalf("remote only %+v", info)
	}
}
