package t3

import (
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"

	"github.com/tzbk/t4-go/internal/store"
)

func TestLocalVoiceServer(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		_, _ = w.Write([]byte(`{"environmentId":"mac"}`))
	}))
	defer srv.Close()
	home := t.TempDir()
	runtime := filepath.Join(home, "userdata", "server-runtime.json")
	if err := os.MkdirAll(filepath.Dir(runtime), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(runtime, []byte(`{"origin":"`+srv.URL+`"}`), 0o600); err != nil {
		t.Fatal(err)
	}
	st, err := store.Open(filepath.Join(t.TempDir(), "t.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer st.Close()
	pick := func(t3Home, preferred string, servers map[string]string) (VoiceServer, error) {
		m := NewManager(st, t3Home, nil)
		for id, base := range servers {
			m.sessions[id] = NewServerSession(id, id, base, "token-"+id, SyncCursor{}, SessionCallbacks{})
			m.servers[id] = ServerInfo{ID: id, Label: "Label " + id}
		}
		return m.LocalVoiceServer(t.Context(), preferred)
	}
	remote := "http://100.64.0.9:3773"
	cases := []struct {
		name, home, preferred string
		servers               map[string]string
		id, base              string
	}{
		{"active server is local", home, "dev", map[string]string{"dev": "http://localhost:4000", "mac": srv.URL}, "dev", "http://127.0.0.1:4000"},
		{"remote active uses this computer", home, "box", map[string]string{"box": remote, "mac": srv.URL}, "mac", srv.URL},
		{"paired by network name", home, "mac", map[string]string{"mac": "https://mac.tailnet.ts.net"}, "mac", srv.URL},
		{"without runtime file", "", "box", map[string]string{"box": remote, "mac": "http://127.0.0.1:3773"}, "mac", "http://127.0.0.1:3773"},
		{"only remote", home, "box", map[string]string{"box": remote}, "", ""},
		{"nothing paired", home, "", nil, "", ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got, err := pick(tc.home, tc.preferred, tc.servers)
			if tc.id == "" {
				if !errors.Is(err, ErrNoLocalVoice) {
					t.Fatalf("got %+v, %v", got, err)
				}
				return
			}
			if err != nil || got.ID != tc.id || got.BaseURL != tc.base || got.Token != "token-"+tc.id || !got.Local {
				t.Fatalf("got %+v, %v", got, err)
			}
		})
	}
}
