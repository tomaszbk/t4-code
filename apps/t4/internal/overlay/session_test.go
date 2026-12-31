package overlay

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"image"
	"image/png"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"
)

type fakeEngine struct {
	mu       sync.Mutex
	commands []map[string]any
	events   [][]byte
	dead     bool
	closed   bool
	session  string
	dir      string
	n        int
	onSend   func(map[string]any)
}

func (e *fakeEngine) Send(data []byte) error {
	var c map[string]any
	if err := json.Unmarshal(data, &c); err != nil {
		return err
	}
	e.mu.Lock()
	if e.dead {
		e.mu.Unlock()
		return errors.New("dead")
	}
	e.commands = append(e.commands, c)
	if c["tipo"] == "abrir" {
		e.session, e.dir = c["sesion"].(string), c["carpeta"].(string)
	}
	f := e.onSend
	e.mu.Unlock()
	if f != nil {
		f(c)
	}
	return nil
}

func (e *fakeEngine) Next() ([]byte, error) {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.dead {
		return nil, errors.New("dead")
	}
	if len(e.events) == 0 {
		return nil, nil
	}
	ev := e.events[0]
	e.events = e.events[1:]
	return ev, nil
}

func (e *fakeEngine) answer(f func(map[string]any)) { e.mu.Lock(); e.onSend = f; e.mu.Unlock() }

func (e *fakeEngine) Close() { e.mu.Lock(); e.closed = true; e.mu.Unlock() }

func (e *fakeEngine) emit(kind string, ms int64, fields map[string]any) {
	e.mu.Lock()
	defer e.mu.Unlock()
	ev := map[string]any{"tipo": kind, "sesion": e.session, "ms": ms}
	for k, v := range fields {
		ev[k] = v
	}
	data, _ := json.Marshal(ev)
	e.events = append(e.events, data)
}

func (e *fakeEngine) file(t *testing.T, ext string, data []byte) string {
	t.Helper()
	e.mu.Lock()
	defer e.mu.Unlock()
	e.n++
	path := filepath.Join(e.dir, strings.Repeat("x", e.n)+ext)
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

func (e *fakeEngine) sent(kind string) (out []map[string]any) {
	e.mu.Lock()
	defer e.mu.Unlock()
	for _, c := range e.commands {
		if c["tipo"] == kind {
			out = append(out, c)
		}
	}
	return out
}

type bench struct {
	*Annotator
	engine  *fakeEngine
	results chan AnnotateResult
	root    string
	mu      sync.Mutex
	states  []AnnotateState
}

func newBench(t *testing.T) *bench {
	b := &bench{engine: &fakeEngine{}, results: make(chan AnnotateResult, 1), root: filepath.Join(t.TempDir(), "annotate")}
	b.Annotator = NewAnnotator(func() (string, error) { return b.root, nil },
		func(s AnnotateState) { b.mu.Lock(); b.states = append(b.states, s); b.mu.Unlock() },
		func(r AnnotateResult) { b.results <- r })
	b.open = func() (Engine, error) { return b.engine, nil }
	return b
}

func (b *bench) last() AnnotateState {
	b.mu.Lock()
	defer b.mu.Unlock()
	if len(b.states) == 0 {
		return AnnotateState{}
	}
	return b.states[len(b.states)-1]
}

func (b *bench) result(t *testing.T) AnnotateResult {
	t.Helper()
	select {
	case r := <-b.results:
		return r
	case <-time.After(5 * time.Second):
		t.Fatal("the session did not finish")
		return AnnotateResult{}
	}
}

func eventually(t *testing.T, what string, ok func() bool) {
	t.Helper()
	for end := time.Now().Add(5 * time.Second); time.Now().Before(end); time.Sleep(2 * time.Millisecond) {
		if ok() {
			return
		}
	}
	t.Fatal("timed out: " + what)
}

func testPNG(t *testing.T) []byte {
	t.Helper()
	var buf bytes.Buffer
	if err := png.Encode(&buf, image.NewGray(image.Rect(0, 0, 2, 2))); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func say(text string) Transcribe {
	return func(context.Context, []byte, bool) (string, []int64, error) { return text, nil, nil }
}

func TestAnnotateSession(t *testing.T) {
	b, e := newBench(t), &fakeEngine{}
	b.engine = e
	located := make(chan bool, 1)
	st, err := b.Start(AnnotateConfig{ServerID: "srv", ThreadID: "thr", Dark: true, Transcribe: func(_ context.Context, pcm []byte, locate bool) (string, []int64, error) {
		located <- locate
		if len(pcm) != 64000 {
			t.Errorf("pcm %d bytes", len(pcm))
		}
		return "Mové esto y listo.", []int64{500}, nil
	}})
	if err != nil || st.Phase != AnnotateRecording || !b.Active() {
		t.Fatalf("%+v, %v", st, err)
	}
	if _, err := b.Start(AnnotateConfig{}); !errors.Is(err, ErrAnnotateOpen) {
		t.Fatalf("second session: %v", err)
	}
	open := e.sent("abrir")[0]
	info, err := os.Stat(e.dir)
	if err != nil || info.Mode().Perm() != 0o700 || filepath.Base(e.dir) != e.session || open["oscuro"] != true || open["sinMicro"] != false {
		t.Fatalf("open %v, %v, %v", open, info, err)
	}
	// Every requested photo comes back; the drawing is the user's own.
	e.answer(func(c map[string]any) {
		switch c["tipo"] {
		case "foto":
			e.emit("foto", 9000, map[string]any{"pedido": c["pedido"], "ruta": e.file(t, ".png", testPNG(t))})
		case "terminar":
			e.emit("pantalla", 9500, map[string]any{"si": false, "alTerminar": true})
			e.emit("foto", 9600, map[string]any{"pedido": "", "tomada": 9400, "ruta": e.file(t, ".png", testPNG(t))})
			e.emit("video", 9700, map[string]any{"ruta": e.file(t, ".mp4", []byte("mp4")), "mime": "video/mp4", "duracionMs": 1200})
			e.emit("fin", 9800, nil)
		}
	})
	e.emit("listoMicro", 10, nil)
	eventually(t, "listening", func() bool { return b.last().Microphone == "Listening" })
	e.emit("pantalla", 100, map[string]any{"si": true})
	recording := e.file(t, ".pcm", make([]byte, 64000))
	e.emit("audio", 3100, map[string]any{"ruta": recording, "desde": 1000})
	if !<-located {
		t.Error("pointing words are not located while capturing")
	}
	eventually(t, "photo for the pointing word", func() bool { return b.last().Files == 1 })
	if ask := e.sent("foto"); len(ask) != 1 || ask[0]["ms"] != 1500.0 {
		t.Fatalf("photo requests %v", ask)
	}
	if _, err := os.Stat(recording); !os.IsNotExist(err) {
		t.Error("audio stays on disk after reading it")
	}
	e.emit("nota", 9000, map[string]any{"texto": "  typed "})
	eventually(t, "typed note", func() bool { return b.last().Notes == 2 })
	if err := b.Finish(); err != nil {
		t.Fatal(err)
	}
	r := b.result(t)
	want := "Mové esto {mark-1.png} y listo. typed {mark-2.png} {clip-1.mp4}"
	if flat(r.Segments) != want || r.Warning != "" || r.Cancelled || r.ServerID != "srv" || r.ThreadID != "thr" {
		t.Fatalf("result %+v", r)
	}
	if len(r.Files) != 3 || !r.Files[0].IsImage || r.Files[2].MimeType != "video/mp4" || r.Files[2].DurationMs != 1200 {
		t.Fatalf("files %+v", r.Files)
	}
	if len(e.sent("cerrar")) != 1 || !e.closed || b.Active() || b.last().Phase != AnnotateIdle {
		t.Error("the bar was not closed")
	}
	if err := b.Finish(); !errors.Is(err, ErrAnnotateClosed) {
		t.Errorf("finish after the end: %v", err)
	}
	for _, f := range r.Files {
		got, data, err := b.ReadFile(f.Path)
		if err != nil || int64(len(data)) != f.SizeBytes || got.MimeType != f.MimeType {
			t.Fatalf("ReadFile: %+v, %v", got, err)
		}
		if err := b.Discard(f.Path); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := os.Stat(e.dir); !os.IsNotExist(err) {
		t.Error("empty session folder remains")
	}
}

func TestAnnotateCancelAndPause(t *testing.T) {
	b := newBench(t)
	stopped := make(chan struct{})
	if _, err := b.Start(AnnotateConfig{Transcribe: func(ctx context.Context, _ []byte, _ bool) (string, []int64, error) {
		<-ctx.Done()
		close(stopped)
		return "", nil, ctx.Err()
	}}); err != nil {
		t.Fatal(err)
	}
	e := b.engine
	e.answer(func(c map[string]any) {
		if c["tipo"] == "pausa" {
			e.emit("pausa", 50, map[string]any{"si": c["si"]})
		}
	})
	for _, want := range []bool{true, false} {
		if err := b.TogglePause(); err != nil {
			t.Fatal(err)
		}
		eventually(t, "pause", func() bool { return b.last().Paused == want })
	}
	e.emit("audio", 2000, map[string]any{"ruta": e.file(t, ".pcm", make([]byte, 3200))})
	eventually(t, "transcribing", func() bool { return b.last().Microphone == "Transcribing…" })
	if err := b.Cancel(); err != nil {
		t.Fatal(err)
	}
	if r := b.result(t); !r.Cancelled || len(r.Segments) != 0 || len(r.Files) != 0 {
		t.Fatalf("%+v", r)
	}
	<-stopped
	if _, err := os.Stat(e.dir); !os.IsNotExist(err) {
		t.Error("cancelled files remain")
	}
	b.engine = &fakeEngine{}
	if _, err := b.Start(AnnotateConfig{WithoutMic: true}); err != nil {
		t.Fatalf("reopen: %v", err)
	}
	b.engine.emit("cancelar", 5, nil) // the X of the bar
	if r := b.result(t); !r.Cancelled {
		t.Fatalf("%+v", r)
	}
	b.engine = &fakeEngine{}
	if _, err := b.Start(AnnotateConfig{WithoutMic: true}); err != nil {
		t.Fatal(err)
	}
	b.Shutdown()
	if r := b.result(t); !r.Cancelled || b.Active() {
		t.Fatalf("shutdown: %+v", r)
	}
}

func TestAnnotateFailures(t *testing.T) {
	t.Run("transcription", func(t *testing.T) {
		b := newBench(t)
		_, _ = b.Start(AnnotateConfig{Transcribe: func(context.Context, []byte, bool) (string, []int64, error) {
			return "", nil, errors.New("Speech is busy.")
		}})
		e := b.engine
		e.emit("audio", 2000, map[string]any{"ruta": e.file(t, ".pcm", make([]byte, 3200))})
		e.emit("nota", 2100, map[string]any{"texto": "kept"})
		e.emit("fin", 2200, nil)
		if r := b.result(t); flat(r.Segments) != "kept" || !strings.HasSuffix(r.Warning, "Speech is busy.") {
			t.Fatalf("%+v", r)
		}
	})
	t.Run("helper dies", func(t *testing.T) {
		b := newBench(t)
		_, _ = b.Start(AnnotateConfig{Transcribe: say("still here")})
		e := b.engine
		e.emit("audio", 2000, map[string]any{"ruta": e.file(t, ".pcm", make([]byte, 3200))})
		eventually(t, "note", func() bool { return b.last().Notes == 1 })
		e.mu.Lock()
		e.dead = true
		e.mu.Unlock()
		if r := b.result(t); flat(r.Segments) != "still here" || r.Warning == "" {
			t.Fatalf("%+v", r)
		}
	})
	t.Run("fatal", func(t *testing.T) {
		b := newBench(t)
		_, _ = b.Start(AnnotateConfig{Transcribe: say("")})
		b.engine.emit("fatal", 0, map[string]any{"texto": "Cannot open."})
		if r := b.result(t); r.Warning != "Cannot open." || len(r.Segments) != 0 {
			t.Fatalf("%+v", r)
		}
	})
	t.Run("engine unavailable", func(t *testing.T) {
		b := newBench(t)
		b.open = func() (Engine, error) { return nil, errors.New("no helper") }
		if _, err := b.Start(AnnotateConfig{}); err == nil || b.Active() {
			t.Fatal("started without an engine")
		}
		if left, _ := os.ReadDir(b.root); len(left) != 0 {
			t.Errorf("left %v", left)
		}
	})
}

// Events with paths outside the session, wrong types or other sessions are ignored.
func TestAnnotateRejectsForeignFiles(t *testing.T) {
	b := newBench(t)
	_, _ = b.Start(AnnotateConfig{Transcribe: say("never")})
	e := b.engine
	outside := filepath.Join(filepath.Dir(b.root), "outside.png")
	if err := os.WriteFile(outside, testPNG(t), 0o600); err != nil {
		t.Fatal(err)
	}
	link := filepath.Join(e.dir, "link.png")
	if err := os.Symlink(outside, link); err != nil {
		t.Fatal(err)
	}
	loose := e.file(t, ".png", testPNG(t))
	if err := os.Chmod(loose, 0o644); err != nil {
		t.Fatal(err)
	}
	for _, path := range []string{outside, link, loose, filepath.Join(e.dir, "..", "..", "outside.png"), ""} {
		e.emit("foto", 10, map[string]any{"pedido": "", "ruta": path})
	}
	e.emit("foto", 10, map[string]any{"pedido": "never asked", "ruta": e.file(t, ".png", testPNG(t))})
	e.emit("audio", 10, map[string]any{"ruta": outside})
	e.emit("nota", 10, map[string]any{"texto": "other", "sesion": "another"})
	e.emit("fin", 20, nil)
	if r := b.result(t); len(r.Segments) != 0 || len(r.Files) != 0 {
		t.Fatalf("%+v", r)
	}
	if _, err := os.Stat(outside); err != nil {
		t.Error("removed a file outside the session")
	}
	id := filepath.Join(b.root, "0b0f8f3e-3a52-4a8e-9a26-6e3d0f7c1a11")
	_ = os.Mkdir(id, 0o700)
	_ = os.Symlink(outside, filepath.Join(id, "a.png"))
	_ = os.WriteFile(filepath.Join(id, "a.pcm"), []byte("x"), 0o600)
	for _, path := range []string{outside, "/etc/hosts", filepath.Join(id, "a.png"), filepath.Join(id, "a.pcm"), filepath.Join(id, "..", "..", "outside.png")} {
		if _, _, err := b.ReadFile(path); err == nil {
			t.Errorf("ReadFile(%q) succeeded", path)
		}
	}
	old := time.Now().Add(-2 * keepFiles)
	_ = os.Chtimes(id, old, old)
	b.Purge()
	if _, err := os.Stat(id); !os.IsNotExist(err) {
		t.Error("old session not purged")
	}
}

func TestNotebook(t *testing.T) {
	var b notebook
	// Transcripts arrive late and out of order.
	b.addNote(newNote("Second, change this color.", 5000, 7000, 1, nil))
	b.addNote(newNote("First here and here", 1000, 3000, 1, []int64{500, 1900}))
	b.addNote(newNote("no capture here", 9000, 9500, 0, nil))
	b.addMark(mark{ms: 2900, path: "c", source: 1})
	b.addMark(mark{ms: 1500, path: "a", source: 1})
	b.addMark(mark{ms: 5900, path: "auto", source: 1})
	b.addMark(mark{ms: 6000, path: "drawn", manual: true, source: 1})
	b.addMark(mark{ms: 8000, path: "alone", manual: true, source: 0})
	if b.needsPhoto(6100, 1) || !b.needsPhoto(6100, 2) {
		t.Error("needsPhoto ignores drawings or windows")
	}
	got := flat(b.segments([]string{"1", "2", "3", "4"}).trimmed())
	want := "First here {1} and here {2} Second, change this {3} color. {4} no capture here"
	if got != want {
		t.Fatalf("got  %q\nwant %q", got, want)
	}
	// A drawing without a pointing word goes where the phrase was.
	b = notebook{}
	b.addNote(newNote("one two three four", 0, 4000, 1, nil))
	b.addMark(mark{ms: 2100, path: "x", manual: true, source: 1})
	if got := flat(b.segments([]string{"1"}).trimmed()); got != "one two {1} three four" {
		t.Fatalf("%q", got)
	}
}

// Drawing first and talking after puts the drawing at the start of its sentence.
func TestNotebookFlowsAsOneParagraph(t *testing.T) {
	var b notebook
	b.addMark(mark{ms: 500, path: "a", manual: true})
	b.addNote(newNote("Doble clic no hace nada. Mal.", 1000, 3000, 0, nil))
	b.addMark(mark{ms: 5000, path: "b", manual: true})
	b.addNote(newNote("¿Y estos dos?", 6000, 8000, 0, nil))
	want := []AnnotateSegment{{File: "1"}, {Text: " Doble clic no hace nada. Mal. "}, {File: "2"}, {Text: " ¿Y estos dos?"}}
	if got := b.segments([]string{"1", "2"}).trimmed(); !slices.Equal(got, want) {
		t.Fatalf("got  %q\nwant %q", got, want)
	}
	// A file that ends a phrase keeps its period.
	b = notebook{}
	b.addNote(newNote("mirá esto.", 0, 2000, 1, []int64{1500}))
	b.addMark(mark{ms: 1500, path: "a", source: 1})
	if got := flat(b.segments([]string{"1"}).trimmed()); got != "mirá esto {1}." {
		t.Fatalf("%q", got)
	}
	// Without words there are only files.
	b = notebook{}
	b.addMark(mark{ms: 1, path: "a", manual: true})
	b.addMark(mark{ms: 9000, path: "b", manual: true})
	if got := flat(b.segments([]string{"1", "2"}).trimmed()); got != "{1} {2}" {
		t.Fatalf("%q", got)
	}
}

// flat writes the segments on one line, with files in braces.
func flat(segments []AnnotateSegment) string {
	var out strings.Builder
	for _, s := range segments {
		out.WriteString(s.Text)
		if s.File != "" {
			out.WriteString("{" + s.File + "}")
		}
	}
	return out.String()
}
