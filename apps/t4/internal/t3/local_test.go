package t3

import (
	"context"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"

	"github.com/tzbk/t4-go/internal/store"
)

func TestExchangePairingTokenSpeaksT3(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/oauth/token" {
			_, _ = w.Write([]byte(`{"environmentId":"env","label":"Mac"}`))
			return
		}
		// T3 accepts only these literals (packages/contracts/src/auth.ts).
		for field, want := range map[string]string{
			"grant_type":           "urn:ietf:params:oauth:grant-type:token-exchange",
			"subject_token":        "code",
			"subject_token_type":   "urn:t3:params:oauth:token-type:environment-bootstrap",
			"requested_token_type": "urn:ietf:params:oauth:token-type:access_token",
		} {
			if got := r.FormValue(field); got != want {
				t.Errorf("%s = %q, want %q", field, got, want)
			}
		}
		_, _ = w.Write([]byte(`{"access_token":"token"}`))
	}))
	defer srv.Close()
	env, token, err := ExchangePairingToken(context.Background(), srv.Client(), PairingLink{BaseURL: srv.URL, Token: "code"})
	if err != nil || token != "token" || env.EnvironmentID != "env" {
		t.Fatalf("env %+v, token %q, err %v", env, token, err)
	}
}

func TestLocalTokenKeepsWorkingCredential(t *testing.T) {
	status, body := http.StatusOK, `{"authenticated":true}`
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer saved" {
			t.Errorf("authorization = %q", r.Header.Get("Authorization"))
		}
		w.WriteHeader(status)
		_, _ = w.Write([]byte(body))
	}))
	defer srv.Close()
	st, err := store.Open(filepath.Join(t.TempDir(), "t4.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer st.Close()
	home := t.TempDir()
	if err := os.MkdirAll(filepath.Join(home, "userdata"), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := st.UpsertServer(store.ServerRecord{ID: "here", Label: "Mac", BaseURL: srv.URL, Token: "saved"}); err != nil {
		t.Fatal(err)
	}
	m := NewManager(st, home, nil)
	if token, err := m.LocalToken(context.Background()); err != nil || token != "saved" {
		t.Fatalf("token %q, err %v", token, err)
	}
	// A server that is starting must not cost the pairing.
	status, body = http.StatusServiceUnavailable, ""
	if token, err := m.LocalToken(context.Background()); err != nil || token != "saved" {
		t.Fatalf("while starting: token %q, err %v", token, err)
	}
	// A revoked credential pairs again, which here fails because no T3 runs in this home.
	status, body = http.StatusOK, `{"authenticated":false}`
	if token, err := m.LocalToken(context.Background()); err == nil {
		t.Fatalf("revoked credential was returned: %q", token)
	}
}

func TestStartPassiveKeepsCredentialsWithoutConnecting(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(_ http.ResponseWriter, r *http.Request) {
		t.Errorf("unexpected request %s", r.URL)
	}))
	defer srv.Close()
	st, err := store.Open(filepath.Join(t.TempDir(), "t4.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer st.Close()
	if err := st.UpsertServer(store.ServerRecord{ID: "here", Label: "Mac", BaseURL: srv.URL, Token: "saved"}); err != nil {
		t.Fatal(err)
	}
	m := NewManager(st, "", nil)
	if err := m.StartPassive(); err != nil {
		t.Fatal(err)
	}
	defer m.Stop()
	voice, err := m.LocalVoiceServer(context.Background(), "here")
	if err != nil || voice.Token != "saved" || voice.BaseURL != srv.URL {
		t.Fatalf("voice server %+v, err %v", voice, err)
	}
}
