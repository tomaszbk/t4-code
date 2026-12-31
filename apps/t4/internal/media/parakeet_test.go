package media

import (
	"bytes"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"io"
	"math"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"sync"
	"testing"
	"time"
)

// fakeT3 implements the /api/voice contract of T3 Server.
type fakeT3 struct {
	t *testing.T
	*httptest.Server
	mu         sync.Mutex
	pcm16      bool
	model      string // selected model
	ultra      string // state of Parakeet Ultra
	busy       int    // transcribe requests that still answer speech_busy
	statusBusy int
	calls      []string
	text       func(pcm []byte) string
	onDownload func(*http.Request)
}

func newFakeT3(t *testing.T) *fakeT3 {
	f := &fakeT3{t: t, pcm16: true, model: ParakeetUltraModel, ultra: "installed"}
	f.Server = httptest.NewServer(http.HandlerFunc(f.serve))
	t.Cleanup(f.Close)
	return f
}

func (f *fakeT3) models() map[string]any {
	ultra := map[string]any{"id": ParakeetUltraModel, "state": f.ultra, "size": ParakeetUltraBytes,
		"active": f.ultra == "installed" && f.model == ParakeetUltraModel}
	return map[string]any{"models": []any{map[string]any{"id": "other", "state": "installed", "active": f.model == "other"}, ultra}}
}

func (f *fakeT3) serve(w http.ResponseWriter, r *http.Request) {
	reply := func(status int, v any) {
		w.WriteHeader(status)
		_ = json.NewEncoder(w).Encode(v)
	}
	if r.URL.Path == "/.well-known/t3/environment" {
		if r.Header.Get("Authorization") != "" {
			f.t.Error("credential sent before the environment was verified")
		}
		reply(200, map[string]any{"environmentId": "env-1", "capabilities": map[string]any{"voicePcm16": f.pcm16}})
		return
	}
	if r.Header.Get("Authorization") != "Bearer secret" {
		reply(401, nil)
		return
	}
	body, _ := io.ReadAll(r.Body)
	action := strings.TrimPrefix(r.URL.Path, "/api/voice/")
	if action == "models/download" && f.onDownload != nil {
		f.onDownload(r)
	}
	f.mu.Lock()
	defer f.mu.Unlock()
	f.calls = append(f.calls, r.Method+" "+action)
	if r.Method == http.MethodPost && strings.HasPrefix(action, "models/") && action != "models/prepare" {
		var p struct{ ModelID string }
		if json.Unmarshal(body, &p) != nil || p.ModelID != ParakeetUltraModel {
			f.t.Errorf("%s with body %s", action, body)
		}
	}
	switch action {
	case "status":
		state := "missing-model"
		if f.statusBusy > 0 {
			f.statusBusy--
			state = "transcribing"
		} else if f.model != ParakeetUltraModel || f.ultra == "installed" {
			state = "ready"
		}
		reply(200, map[string]any{"supported": true, "state": state, "modelId": f.model})
	case "models", "models/cancel":
		reply(200, f.models())
	case "models/download":
		f.ultra = "installed"
		reply(200, f.models())
	case "models/select":
		f.model = ParakeetUltraModel
		reply(200, f.models())
	case "models/prepare":
		w.WriteHeader(204)
	case "transcribe":
		if f.busy > 0 {
			f.busy--
			reply(400, map[string]any{"reason": "speech_busy"})
			return
		}
		head := binary.LittleEndian.Uint32(body)
		n := head &^ pcm16Flag
		if string(body[4:4+n]) != transcribeOptions || (head&pcm16Flag != 0) != f.pcm16 {
			reply(400, map[string]any{"reason": "invalid_audio"})
			return
		}
		text := " hola "
		if f.text != nil {
			text = f.text(body[4+n:])
		}
		reply(200, map[string]any{"text": text})
	default:
		reply(404, nil)
	}
}

func (f *fakeT3) count(call string) (n int) {
	f.mu.Lock()
	defer f.mu.Unlock()
	for _, c := range f.calls {
		if c == call {
			n++
		}
	}
	return n
}

func fastClient() *ParakeetClient {
	c := NewParakeetClient()
	for i := range c.backoff {
		c.backoff[i] = time.Duration(i) * time.Millisecond
	}
	return c
}

func TestVoiceFrame(t *testing.T) {
	pcm := []byte{0x00, 0x80, 0xff, 0x7f, 0x00, 0x00, 0x00, 0x40} // -32768, 32767, 0, 16384
	frame := VoiceFrame(pcm, true)
	n := uint32(len(transcribeOptions))
	if got := binary.LittleEndian.Uint32(frame); got != n|0x80000000 {
		t.Fatalf("PCM16 header %#x", got)
	}
	if string(frame[4:4+n]) != transcribeOptions || !json.Valid(frame[4:4+n]) || !bytes.Equal(frame[4+n:], pcm) {
		t.Fatal("PCM16 frame body")
	}
	frame = VoiceFrame(pcm, false)
	if got := binary.LittleEndian.Uint32(frame); got != n {
		t.Fatalf("Float32 header %#x", got)
	}
	for i, want := range []float32{-1, 32767.0 / 32768, 0, 0.5} {
		if got := math.Float32frombits(binary.LittleEndian.Uint32(frame[4+int(n)+4*i:])); got != want {
			t.Errorf("sample %d = %v, want %v", i, got, want)
		}
	}
}

func TestTranscribeRetriesWhileBusy(t *testing.T) {
	for _, pcm16 := range []bool{true, false} {
		f := newFakeT3(t)
		f.pcm16, f.busy, f.statusBusy = pcm16, 2, 1
		text, err := fastClient().TranscribePCM16(t.Context(), f.URL, "secret", make([]byte, 64), pcm16)
		if err != nil || text != "hola" {
			t.Fatalf("pcm16=%v: %q, %v", pcm16, text, err)
		}
		if n := f.count("POST transcribe"); n != 3 {
			t.Errorf("transcribe calls = %d", n)
		}
	}
	f := newFakeT3(t)
	f.busy = 1000
	_, err := fastClient().TranscribePCM16(t.Context(), f.URL, "secret", make([]byte, 64), true)
	if !isBusy(err) || f.count("POST transcribe") != 7 {
		t.Fatalf("permanently busy: %v after %d calls", err, f.count("POST transcribe"))
	}
	c := NewParakeetClient()
	c.backoff = []time.Duration{0, time.Hour}
	ctx, cancel := context.WithCancel(t.Context())
	time.AfterFunc(30*time.Millisecond, cancel)
	if _, err := c.TranscribePCM16(ctx, f.URL, "secret", make([]byte, 64), true); !errors.Is(err, context.Canceled) {
		t.Fatalf("cancelled during backoff: %v", err)
	}
}

func TestEnsureReady(t *testing.T) {
	cases := []struct {
		name, model, ultra string
		allow              bool
		want               Readiness
		calls              []string
	}{
		{"active", ParakeetUltraModel, "installed", false, Readiness{Ready: true, VoicePCM16: true}, []string{"POST models/prepare"}},
		{"another model is active", "other", "installed", false, Readiness{Ready: true, VoicePCM16: true}, []string{"POST models/select", "POST models/prepare"}},
		{"asks first", ParakeetUltraModel, "downloadable", false, Readiness{NeedsDownload: true, VoicePCM16: true}, nil},
		{"asks first with another model", "other", "downloadable", false, Readiness{NeedsDownload: true, VoicePCM16: true}, nil},
		{"downloads", "other", "downloadable", true, Readiness{Ready: true, VoicePCM16: true}, []string{"POST models/download", "POST models/select", "POST models/prepare"}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			f := newFakeT3(t)
			f.model, f.ultra, f.statusBusy = tc.model, tc.ultra, 1
			got, err := fastClient().EnsureReady(t.Context(), f.URL, "secret", tc.allow)
			if err != nil || got != tc.want {
				t.Fatalf("got %+v, %v", got, err)
			}
			var posts []string
			for _, c := range f.calls {
				if strings.HasPrefix(c, "POST") {
					posts = append(posts, c)
				}
			}
			if strings.Join(posts, ",") != strings.Join(tc.calls, ",") {
				t.Fatalf("calls %v, want %v", posts, tc.calls)
			}
		})
	}
	f := newFakeT3(t)
	f.model, f.ultra = "other", "downloading"
	if _, err := fastClient().EnsureReady(t.Context(), f.URL, "secret", true); err == nil || f.count("POST models/download") != 0 {
		t.Fatalf("second download started: %v", err)
	}
}

func TestStatusAndEnvironment(t *testing.T) {
	f := newFakeT3(t)
	f.ultra = "downloadable"
	c := fastClient()
	st, err := c.Status(t.Context(), f.URL, "secret")
	if err != nil || !st.MissingModel || st.Ready || !st.VoicePCM16 || !st.Supported || st.ModelID != ParakeetUltraModel {
		t.Fatalf("%+v, %v", st, err)
	}
	if _, err := c.VerifyEnvironment(t.Context(), f.URL, "env-1"); err != nil {
		t.Fatal(err)
	}
	if _, err := c.VerifyEnvironment(t.Context(), f.URL, "env-2"); err == nil {
		t.Fatal("accepted another environment")
	}
	if _, err := c.Status(t.Context(), f.URL, "wrong"); err == nil || err.Error() != msgNoAccess {
		t.Fatalf("wrong credential: %v", err)
	}
	if err := c.CancelDownload(t.Context(), f.URL, "secret"); err != nil || f.count("POST models/cancel") != 1 {
		t.Fatalf("cancel: %v", err)
	}
}

func TestRedirectsDoNotForwardAudio(t *testing.T) {
	other := httptest.NewServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { t.Error("followed a redirect") }))
	defer other.Close()
	srv := httptest.NewServer(http.RedirectHandler(other.URL, http.StatusTemporaryRedirect))
	defer srv.Close()
	if _, err := fastClient().Status(t.Context(), srv.URL, "secret"); err == nil {
		t.Fatal("expected an error")
	}
}

func TestLocalOrigin(t *testing.T) {
	for in, want := range map[string]string{
		"http://localhost:3773":        "http://127.0.0.1:3773",
		"http://127.0.0.1:3773/":       "http://127.0.0.1:3773",
		"http://[::1]:3773":            "http://[::1]:3773",
		"https://localhost":            "https://127.0.0.1:443",
		"http://100.64.0.2:3773":       "",
		"http://localhost.example.com": "",
		"http://user@localhost:3773":   "",
		"http://localhost:3773/x":      "",
		"ftp://localhost":              "",
	} {
		if got, ok := LocalOrigin(in); got != want || ok != (want != "") {
			t.Errorf("LocalOrigin(%q) = %q, %v", in, got, ok)
		}
	}
}

func TestSplitWords(t *testing.T) {
	text := "Acá está el botón, y ESTA línea here."
	var cues []string
	for _, w := range SplitWords(text) {
		if w.Cue != "" {
			cues = append(cues, w.Cue+"|"+text[:w.End])
		}
	}
	want := "aca|Acá,esta|Acá está el botón, y ESTA,here|Acá está el botón, y ESTA línea here"
	if strings.Join(cues, ",") != want {
		t.Fatalf("cues %q", cues)
	}
}

func TestLocateDeictics(t *testing.T) {
	f := newFakeT3(t)
	// "here" is heard once 1 s of audio is included and again after 3 s.
	f.text = func(pcm []byte) string {
		return strings.Repeat("look here ", min(2, (len(pcm)/2/PCMSampleRate+1)/2))
	}
	got := fastClient().LocateDeictics(t.Context(), f.URL, "secret", "look here look here", make([]byte, 2*4*PCMSampleRate), true)
	if len(got) != 2 || got[0] < 1000 || got[0] > 1200 || got[1] < 3000 || got[1] > 3200 {
		t.Fatalf("times %v", got)
	}
}

func wav(format, channels, bits uint16, rate uint32, body []byte) []byte {
	b := []byte("RIFF\x00\x00\x00\x00WAVEfmt \x10\x00\x00\x00")
	b = binary.LittleEndian.AppendUint16(b, format)
	b = binary.LittleEndian.AppendUint16(b, channels)
	b = binary.LittleEndian.AppendUint32(b, rate)
	b = binary.LittleEndian.AppendUint32(b, rate*uint32(channels*bits/8))
	b = binary.LittleEndian.AppendUint16(b, channels*bits/8)
	b = binary.LittleEndian.AppendUint16(b, bits)
	b = append(b, "LIST\x03\x00\x00\x00abc\x00data"...) // odd chunk with padding
	b = binary.LittleEndian.AppendUint32(b, uint32(len(body)))
	return append(b, body...)
}

func rms(pcm []byte) float64 {
	var sum float64
	for i := 0; i+1 < len(pcm); i += 2 {
		v := float64(int16(binary.LittleEndian.Uint16(pcm[i:])))
		sum += v * v
	}
	return math.Sqrt(sum / float64(len(pcm)/2))
}

func TestDecodeAudio(t *testing.T) {
	pcm := []byte{1, 2, 3, 4}
	for _, mime := range []string{"audio/pcm", "audio/pcm;rate=16000", "audio/pcm; rate=16000"} {
		if got, err := DecodeAudio(t.Context(), mime, pcm); err != nil || !bytes.Equal(got, pcm) {
			t.Errorf("%s: %v, %v", mime, got, err)
		}
	}
	if got, err := DecodeAudio(t.Context(), "audio/wav", wav(1, 1, 16, 16000, pcm)); err != nil || !bytes.Equal(got, pcm) {
		t.Errorf("16 kHz WAV: %v, %v", got, err)
	}
	for name, data := range map[string][]byte{"audio/pcm;rate=48000": pcm, "audio/pcm": {1}, "audio/wav": wav(1, 0, 16, 16000, pcm), "audio/x-wav": []byte("RIFF    WAVE")} {
		if _, err := DecodeAudio(t.Context(), name, data); err == nil {
			t.Errorf("%s: accepted invalid audio", name)
		}
	}
	// One second of 48 kHz stereo float: 1 kHz survives, 12 kHz must not alias.
	for hz, keep := range map[float64]bool{1000: true, 12000: false} {
		var body []byte
		for i := range 48000 {
			v := math.Float32bits(float32(0.5 * math.Sin(2*math.Pi*hz*float64(i)/48000)))
			body = binary.LittleEndian.AppendUint32(binary.LittleEndian.AppendUint32(body, v), v)
		}
		got, err := DecodeAudio(t.Context(), "audio/wav", wav(3, 2, 32, 48000, body))
		if err != nil || len(got) != 32000 {
			t.Fatalf("%v Hz: %d bytes, %v", hz, len(got), err)
		}
		if level := rms(got); (keep && math.Abs(level-11585) > 200) || (!keep && level > 50) {
			t.Errorf("%v Hz: RMS %.0f", hz, level)
		}
	}
}

// Opt-in check against a real T3 Server with a 16 kHz WAV:
// T4_LIVE_T3_URL, T4_LIVE_T3_TOKEN and T4_LIVE_WAV. It never downloads a model.
func TestLiveParakeet(t *testing.T) {
	base, token, file := os.Getenv("T4_LIVE_T3_URL"), os.Getenv("T4_LIVE_T3_TOKEN"), os.Getenv("T4_LIVE_WAV")
	if base == "" || token == "" || file == "" {
		t.Skip("no live T3 Server configured")
	}
	data, err := os.ReadFile(file)
	if err != nil {
		t.Fatal(err)
	}
	pcm, err := DecodeAudio(t.Context(), "audio/wav", data)
	if err != nil {
		t.Fatal(err)
	}
	c := NewParakeetClient()
	ready, err := c.EnsureReady(t.Context(), base, token, false)
	if err != nil || !ready.Ready {
		t.Fatalf("%+v, %v", ready, err)
	}
	text, err := c.TranscribePCM16(t.Context(), base, token, pcm, ready.VoicePCM16)
	if err != nil || text == "" {
		t.Fatalf("%q, %v", text, err)
	}
	t.Log(text)
}
