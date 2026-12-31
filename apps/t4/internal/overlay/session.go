package overlay

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/google/uuid"
)

// AnnotatePhase is what the pencil button needs to know.
type AnnotatePhase string

const (
	AnnotateIdle      AnnotatePhase = "idle"
	AnnotateRecording AnnotatePhase = "recording"
	AnnotateFinishing AnnotatePhase = "finishing"
)

// AnnotateState mirrors the floating bar.
type AnnotateState struct {
	Phase      AnnotatePhase `json:"phase"`
	SessionID  string        `json:"sessionId"`
	ServerID   string        `json:"serverId"`
	ThreadID   string        `json:"threadId"`
	Paused     bool          `json:"paused"`
	Capturing  bool          `json:"capturing"`
	Microphone string        `json:"microphone"`
	Notes      int           `json:"notes"`
	Files      int           `json:"files"`
	Error      string        `json:"error,omitempty"`
}

// AnnotateFile is a finished drawing, screenshot or clip, ready for UploadLocalFile.
type AnnotateFile struct {
	Path       string `json:"path"`
	Name       string `json:"name"`
	MimeType   string `json:"mimeType"`
	SizeBytes  int64  `json:"sizeBytes"`
	IsImage    bool   `json:"isImage"`
	DurationMs int64  `json:"durationMs,omitempty"`
}

// AnnotateSegment is a piece of the finished notes: words, or the Name of a file that
// goes between them.
type AnnotateSegment struct {
	Text string `json:"text,omitempty"`
	File string `json:"file,omitempty"`
}

// AnnotateResult is delivered once per session. It goes to the draft that was open when
// the session started and is never sent on its own.
type AnnotateResult struct {
	SessionID string            `json:"sessionId"`
	ServerID  string            `json:"serverId"`
	ThreadID  string            `json:"threadId"`
	Segments  []AnnotateSegment `json:"segments"`
	Files     []AnnotateFile    `json:"files"`
	Cancelled bool              `json:"cancelled"`
	Warning   string            `json:"warning,omitempty"`
}

// Transcribe turns 16 kHz PCM16 into text. With locate it also returns when each
// pointing word was said, in milliseconds from the start of the recording.
type Transcribe func(ctx context.Context, pcm []byte, locate bool) (string, []int64, error)

// AnnotateConfig describes a new session.
type AnnotateConfig struct {
	ServerID   string
	ThreadID   string
	Dark       bool
	WithoutMic bool
	// Notice is shown in the bar, e.g. why there is no microphone.
	Notice     string
	Transcribe Transcribe
}

// Annotator runs at most one floating session.
type Annotator struct {
	root       func() (string, error)
	open       func() (Engine, error)
	onState    func(AnnotateState)
	onComplete func(AnnotateResult)

	mu  sync.Mutex
	cur *session
}

var (
	ErrAnnotateOpen   = errors.New("an annotation session is already open")
	ErrAnnotateClosed = errors.New("no annotation session is open")
)

// NewAnnotator stores sessions in private directories under root.
func NewAnnotator(root func() (string, error), onState func(AnnotateState), onComplete func(AnnotateResult)) *Annotator {
	return &Annotator{root: root, open: openEngine, onState: onState, onComplete: onComplete}
}

// NativeAvailable reports whether this device can show the floating bar.
func NativeAvailable() bool { return nativeAvailable() }

const (
	pollEvery     = 30 * time.Millisecond
	finishTimeout = 15 * time.Second
	phraseTimeout = 125 * time.Second
	photoTimeout  = 4 * time.Second

	maxPhraseBytes = 16000 * 2 * 10
	maxImageBytes  = 16 << 20
	// MaxUploadBytes is T3's limit for one attachment.
	MaxUploadBytes = 50 << 20
	maxFiles       = 100
	keepFiles      = 7 * 24 * time.Hour
)

// Start opens the floating bar. The session outlives this call.
func (a *Annotator) Start(cfg AnnotateConfig) (AnnotateState, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.cur != nil {
		return AnnotateState{}, ErrAnnotateOpen
	}
	root, err := a.root()
	if err != nil {
		return AnnotateState{}, err
	}
	if err := os.MkdirAll(root, 0o700); err != nil {
		return AnnotateState{}, err
	}
	id := uuid.NewString()
	dir := filepath.Join(root, id)
	if err := os.Mkdir(dir, 0o700); err != nil {
		return AnnotateState{}, fmt.Errorf("create the notes folder: %w", err)
	}
	engine, err := a.open()
	if err != nil {
		_ = os.Remove(dir)
		return AnnotateState{}, err
	}
	ctx, cancel := context.WithCancel(context.Background())
	s := &session{
		cfg: cfg, id: id, dir: dir, engine: engine, notify: a.onState,
		ctx: ctx, cancel: cancel, notice: cfg.Notice,
		commands: make(chan command), jobs: make(chan phrase, 4096), heard: make(chan transcript), done: make(chan struct{}),
	}
	s.send(map[string]any{"tipo": "abrir", "sesion": id, "carpeta": dir, "dictado": false, "integrada": false,
		"oscuro": cfg.Dark, "sinMicro": cfg.WithoutMic, "titulo": ""})
	if s.broken {
		cancel()
		engine.Close()
		_ = os.RemoveAll(dir)
		return AnnotateState{}, errors.New("could not open the annotation bar")
	}
	a.cur = s
	first := s.state()
	go s.transcribe()
	go func() {
		result := s.run()
		a.mu.Lock()
		a.cur = nil
		a.mu.Unlock()
		a.onState(AnnotateState{Phase: AnnotateIdle, Error: result.Warning})
		a.onComplete(result)
		close(s.done)
	}()
	return first, nil
}

type command int

const (
	cmdFinish command = iota
	cmdCancel
	cmdPause
)

func (a *Annotator) command(c command) error {
	a.mu.Lock()
	s := a.cur
	a.mu.Unlock()
	if s == nil {
		return ErrAnnotateClosed
	}
	select {
	case s.commands <- c:
		return nil
	case <-s.ctx.Done():
		return ErrAnnotateClosed
	}
}

// Finish closes the bar and delivers the notes once every phrase is transcribed.
func (a *Annotator) Finish() error { return a.command(cmdFinish) }

// Cancel discards the session and its files.
func (a *Annotator) Cancel() error { return a.command(cmdCancel) }

func (a *Annotator) TogglePause() error { return a.command(cmdPause) }

// Active reports whether a session is open.
func (a *Annotator) Active() bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.cur != nil
}

// Shutdown discards the open session. It may run on the UI thread, so it waits only briefly.
func (a *Annotator) Shutdown() {
	a.mu.Lock()
	s := a.cur
	a.mu.Unlock()
	if s == nil {
		return
	}
	go func() { _ = a.command(cmdCancel) }()
	select {
	case <-s.done:
	case <-time.After(time.Second):
	}
}

// Purge removes folders of sessions whose files were never uploaded.
func (a *Annotator) Purge() {
	root, err := a.root()
	if err != nil {
		return
	}
	entries, _ := os.ReadDir(root)
	for _, e := range entries {
		info, err := e.Info()
		if err == nil && e.IsDir() && uuid.Validate(e.Name()) == nil && time.Since(info.ModTime()) > keepFiles {
			_ = os.RemoveAll(filepath.Join(root, e.Name()))
		}
	}
}

// ReadFile reads a finished file. Only files directly inside a session folder are
// readable: the path comes back from the WebView, which also renders agent output.
func (a *Annotator) ReadFile(path string) (AnnotateFile, []byte, error) {
	fail := errors.New("this recording is no longer available")
	rel, root, err := a.locate(path)
	if err != nil {
		return AnnotateFile{}, nil, fail
	}
	defer root.Close()
	data, err := readPrivate(root, rel, MaxUploadBytes)
	if err != nil {
		return AnnotateFile{}, nil, fail
	}
	f := AnnotateFile{Path: path, Name: filepath.Base(path), SizeBytes: int64(len(data))}
	f.MimeType, f.IsImage = mimeOf(path)
	if f.MimeType == "" {
		return AnnotateFile{}, nil, fail
	}
	return f, data, nil
}

// Discard removes a finished file, and its folder once empty.
func (a *Annotator) Discard(path string) error {
	rel, root, err := a.locate(path)
	if err != nil {
		return err
	}
	defer root.Close()
	if err := root.Remove(rel); err != nil {
		return err
	}
	_ = root.Remove(filepath.Dir(rel)) // fails while other files remain
	return nil
}

func (a *Annotator) locate(path string) (string, *os.Root, error) {
	base, err := a.root()
	if err != nil {
		return "", nil, err
	}
	rel, err := filepath.Rel(base, path)
	if err != nil || !filepath.IsLocal(rel) || uuid.Validate(filepath.Dir(rel)) != nil {
		return "", nil, errors.New("not an annotation file")
	}
	root, err := os.OpenRoot(base)
	return rel, root, err
}

func mimeOf(path string) (string, bool) {
	switch filepath.Ext(path) {
	case ".png":
		return "image/png", true
	case ".mp4":
		return "video/mp4", false
	case ".webm":
		return "video/webm", false
	}
	return "", false
}

// readPrivate reads a regular file only its owner can access.
func readPrivate(root *os.Root, name string, limit int64) ([]byte, error) {
	if st, err := root.Lstat(name); err != nil || !st.Mode().IsRegular() {
		return nil, errors.New("not a regular file")
	}
	f, err := root.Open(name)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	st, err := f.Stat()
	if err != nil || !st.Mode().IsRegular() || st.Mode().Perm()&0o077 != 0 || st.Size() == 0 || st.Size() > limit {
		return nil, errors.New("invalid recording")
	}
	return io.ReadAll(io.LimitReader(f, limit))
}

type phrase struct {
	pcm      []byte
	from, to int64
	source   int
}

type transcript struct {
	phrase
	text  string
	times []int64
	err   error
}

type clip struct {
	path     string
	duration int64
}

type wantedPhoto struct {
	ms      int64
	source  int
	expires time.Time
}

// session belongs to the goroutine in run. Only the channels are shared.
type session struct {
	cfg    AnnotateConfig
	id     string
	dir    string
	engine Engine
	notify func(AnnotateState)
	ctx    context.Context
	cancel context.CancelFunc

	commands chan command
	jobs     chan phrase
	heard    chan transcript
	done     chan struct{}

	broken    bool // the engine is gone
	mic       bool
	paused    bool
	closing   bool // no new audio or capture, waiting for "fin"
	draining  bool // "fin" arrived, waiting for transcripts
	discarded bool
	deadline  time.Time
	pending   int
	wanted    map[string]wantedPhoto

	// source counts captured windows. It changes whenever capture starts, stops or
	// pauses, so a photo is never attached to words about another window.
	source       int
	noteSource   int
	capturing    bool
	captureFrom  int64
	captureUntil int64 // set once finishing: only photos already taken count
	pausedUntil  int64

	book      notebook
	clips     []clip
	notice    string // last success, hidden while there is a problem
	problem   string
	lost      string // why a phrase is missing from the text
	lastBar   string
	lastState AnnotateState
}

func (s *session) send(command map[string]any) {
	data, err := json.Marshal(command)
	if err == nil {
		err = s.engine.Send(data)
	}
	if err != nil {
		s.broken = true
	}
}

func (s *session) transcribe() {
	for {
		var p phrase
		select {
		case <-s.ctx.Done():
			return
		case p = <-s.jobs:
		}
		text, times, err := s.cfg.Transcribe(s.ctx, p.pcm, p.source != 0)
		clear(p.pcm)
		p.pcm = nil
		select {
		case <-s.ctx.Done():
			return
		case s.heard <- transcript{p, text, times, err}:
		}
	}
}

func (s *session) run() AnnotateResult {
	defer s.engine.Close()
	defer s.cancel()
	tick := time.NewTicker(pollEvery)
	defer tick.Stop()
	for !s.discarded && !s.finished() {
		s.refresh()
		select {
		case c := <-s.commands:
			s.obey(c)
		case t := <-s.heard:
			s.receive(t)
		case <-tick.C:
			s.poll()
			s.expire(time.Now())
		}
	}
	// Commands that arrive from here on find no session.
	s.cancel()
	s.send(map[string]any{"tipo": "cerrar"})
	result := AnnotateResult{SessionID: s.id, ServerID: s.cfg.ServerID, ThreadID: s.cfg.ThreadID,
		Segments: []AnnotateSegment{}, Files: []AnnotateFile{}, Cancelled: s.discarded}
	if s.discarded {
		_ = os.RemoveAll(s.dir)
		return result
	}
	s.collect(&result)
	return result
}

func (s *session) finished() bool { return s.draining && s.pending == 0 && len(s.wanted) == 0 }

func (s *session) obey(c command) {
	switch {
	case c == cmdCancel:
		s.discarded = true
	case s.closing:
	case c == cmdFinish:
		s.finish()
	case c == cmdPause:
		s.send(map[string]any{"tipo": "pausa", "si": !s.paused})
	}
}

func (s *session) finish() {
	s.close(finishTimeout)
	s.send(map[string]any{"tipo": "terminar"})
}

func (s *session) close(wait time.Duration) {
	s.closing = true
	s.deadline = time.Now().Add(wait)
}

func (s *session) drain(wait time.Duration) {
	s.close(wait)
	s.draining = true
	s.mic = false
	s.capturing = false
}

func (s *session) poll() {
	// Bounded, so a flood of events cannot starve commands.
	for i := 0; i < 256 && !s.discarded && !s.broken; i++ {
		data, err := s.engine.Next()
		if err != nil {
			s.broken = true
			break
		}
		if data == nil {
			break
		}
		s.event(data)
	}
	if s.broken && !s.draining && !s.discarded {
		s.fail("The annotation bar closed unexpectedly.")
	}
}

func (s *session) fail(message string) {
	s.problem = message
	s.source++
	s.captureUntil = 0
	s.drain(phraseTimeout)
	clear(s.wanted)
}

func (s *session) expire(now time.Time) {
	for id, w := range s.wanted {
		if now.After(w.expires) {
			delete(s.wanted, id)
		}
	}
	if s.closing && now.After(s.deadline) {
		if s.pending > 0 {
			s.lost = "It took too long."
		} else if !s.draining {
			s.problem = "Could not finish recording"
		}
		s.pending = 0
		clear(s.wanted)
		s.draining = true
	}
}

type engineEvent struct {
	Type      string `json:"tipo"`
	Session   string `json:"sesion"`
	Ms        int64  `json:"ms"`
	Path      string `json:"ruta"`
	From      *int64 `json:"desde"`
	Text      string `json:"texto"`
	Request   string `json:"pedido"`
	Taken     *int64 `json:"tomada"`
	OtherView bool   `json:"otraFuente"`
	On        bool   `json:"si"`
	Finishing bool   `json:"alTerminar"`
	Duration  int64  `json:"duracionMs"`
}

func (s *session) event(data []byte) {
	var e engineEvent
	if json.Unmarshal(data, &e) != nil || e.Session != s.id || e.Ms < 0 || e.Ms > 86_400_000 {
		return
	}
	switch e.Type {
	case "listoMicro":
		s.mic = !s.paused && !s.closing
	case "audio":
		s.audio(e)
	case "foto":
		s.photo(e)
	case "video":
		s.video(e)
	case "nota":
		s.write(strings.TrimSpace(e.Text), e.Ms, e.Ms, s.sourceForNotes(), nil)
	case "pantalla":
		s.screen(e)
	case "pausa":
		s.paused = e.On
		if e.On {
			s.pausedUntil = e.Ms + 1
			s.source++
			s.mic, s.capturing, s.captureUntil = false, false, 0
		}
	case "error":
		s.problem = e.Text
	case "fatal":
		s.fail(e.Text)
	case "fin":
		s.drain(phraseTimeout)
	case "cancelar":
		s.discarded = true
	}
}

func (s *session) screen(e engineEvent) {
	s.source++
	last := e.Finishing && !e.On && s.capturing && !s.paused
	s.capturing = e.On && !s.closing && !s.paused
	if last {
		s.captureUntil = e.Ms
		if !s.closing {
			s.close(finishTimeout)
		}
		return
	}
	s.captureUntil = 0
	s.captureFrom = e.Ms
	if s.capturing {
		s.noteSource = s.source
		s.problem = ""
	}
}

func (s *session) sourceForNotes() int {
	if !s.paused && (s.capturing || s.captureUntil > 0) {
		return s.noteSource
	}
	return 0
}

// read takes a file the engine wrote. Its path must be directly inside the folder.
func (s *session) read(path, ext string, limit int64) ([]byte, error) {
	if filepath.Dir(path) != s.dir || filepath.Ext(path) != ext {
		return nil, errors.New("unexpected path")
	}
	root, err := os.OpenRoot(s.dir)
	if err != nil {
		return nil, err
	}
	defer root.Close()
	return readPrivate(root, filepath.Base(path), limit)
}

func (s *session) audio(e engineEvent) {
	if s.cfg.WithoutMic || s.draining {
		return
	}
	pcm, err := s.read(e.Path, ".pcm", maxPhraseBytes)
	if err != nil || len(pcm)%2 != 0 {
		s.problem = "Could not read this recording"
		return
	}
	_ = os.Remove(e.Path)
	from := e.Ms
	if e.From != nil {
		from = max(0, min(e.Ms, *e.From))
	}
	p := phrase{pcm: pcm, from: from, to: min(e.Ms, from+int64(len(pcm))/32), source: s.sourceForNotes()}
	select {
	case s.jobs <- p:
		s.pending++
	default:
		s.lost = "There was too much audio waiting."
	}
}

func (s *session) receive(t transcript) {
	if s.pending == 0 {
		return // given up on at the deadline
	}
	s.pending--
	// The deadline is per phrase: T3 transcribes them one at a time.
	if s.closing && s.pending > 0 {
		s.deadline = time.Now().Add(phraseTimeout)
	}
	if t.err != nil {
		s.lost = t.err.Error()
		s.problem = s.lost
		return
	}
	s.write(t.text, t.from, t.to, t.source, t.times)
}

// write adds a note and asks for a screenshot of every place it points at.
func (s *session) write(text string, from, to int64, source int, times []int64) {
	if text == "" {
		return
	}
	n := newNote(text, from, to, source, times)
	earliest, latest := max(s.captureFrom, s.pausedUntil), n.to
	if s.captureUntil > 0 {
		latest = s.captureUntil
	}
	for _, c := range n.cues {
		if s.broken || source != s.sourceForNotes() || c.ms < earliest || c.ms > latest || !s.book.needsPhoto(c.ms, source) {
			continue
		}
		id := uuid.NewString()
		if s.wanted == nil {
			s.wanted = map[string]wantedPhoto{}
		}
		s.wanted[id] = wantedPhoto{ms: c.ms, source: source, expires: time.Now().Add(photoTimeout)}
		s.send(map[string]any{"tipo": "foto", "pedido": id, "ms": c.ms})
	}
	s.book.addNote(n)
	s.succeeded("Note saved")
}

func (s *session) succeeded(notice string) { s.notice, s.problem = notice, "" }

func (s *session) photo(e engineEvent) {
	manual := e.Request == ""
	m := mark{ms: e.Ms, path: e.Path, manual: manual}
	if manual {
		if e.Taken != nil {
			m.ms = max(0, min(e.Ms, *e.Taken))
		}
		if !e.OtherView {
			m.source = s.sourceForNotes()
		}
	} else {
		w, ok := s.wanted[e.Request]
		if !ok {
			return
		}
		delete(s.wanted, e.Request)
		m.ms, m.source = w.ms, w.source
		if e.Path == "" {
			return
		}
	}
	if !s.usable(e.Path, ".png", maxImageBytes) {
		s.problem = "Could not capture the selection"
		return
	}
	if !s.hasRoom() {
		return
	}
	s.book.addMark(m)
	if manual {
		s.succeeded("Drawing added")
	}
}

func (s *session) video(e engineEvent) {
	mime, image := mimeOf(e.Path)
	if s.draining || mime == "" || image || !s.usable(e.Path, filepath.Ext(e.Path), MaxUploadBytes) {
		s.problem = "Could not read this video"
		return
	}
	if s.hasRoom() {
		s.clips = append(s.clips, clip{e.Path, e.Duration})
		s.succeeded("Video added")
	}
}

func (s *session) usable(path, ext string, limit int64) bool {
	if filepath.Dir(path) != s.dir || filepath.Ext(path) != ext {
		return false
	}
	st, err := os.Lstat(path)
	return err == nil && st.Mode().IsRegular() && st.Mode().Perm()&0o077 == 0 && st.Size() > 0 && st.Size() <= limit
}

func (s *session) hasRoom() bool {
	if len(s.book.marks)+len(s.clips) < maxFiles {
		return true
	}
	s.problem = fmt.Sprintf("Up to %d attachments per draft", maxFiles)
	return false
}

func (s *session) microphone() string {
	switch {
	case s.closing && s.pending > 0:
		return fmt.Sprintf("Transcribing… · %d left", s.pending)
	case s.closing:
		return "Finishing…"
	case s.paused:
		return "Paused"
	case s.cfg.WithoutMic:
		return "Microphone off"
	case s.pending > 0:
		return "Transcribing…"
	case !s.mic:
		return "Starting mic…"
	}
	return "Listening"
}

func (s *session) state() AnnotateState {
	phase := AnnotateRecording
	if s.closing {
		phase = AnnotateFinishing
	}
	return AnnotateState{Phase: phase, SessionID: s.id, ServerID: s.cfg.ServerID, ThreadID: s.cfg.ThreadID, Paused: s.paused,
		Capturing: s.capturing, Microphone: s.microphone(), Notes: len(s.book.notes), Files: len(s.book.marks) + len(s.clips), Error: s.problem}
}

// refresh updates the bar and the frontend when something visible changed.
func (s *session) refresh() {
	st := s.state()
	if st != s.lastState {
		s.lastState = st
		s.notify(st)
	}
	var latest string
	if n := len(s.book.notes); n > 0 {
		latest = shorten(s.book.notes[n-1].text, 360)
	}
	status := s.notice
	if s.problem != "" {
		status = shorten(s.problem, 160)
	}
	bar := fmt.Sprint(st, status, latest)
	if bar == s.lastBar || s.broken {
		return
	}
	s.lastBar = bar
	s.send(map[string]any{"tipo": "estado", "micro": st.Microphone, "agente": status, "respuesta": latest,
		"notas": st.Notes, "fotos": st.Files, "control": false, "integrada": false, "oscuro": s.cfg.Dark})
}

func shorten(text string, limit int) string {
	r := []rune(text)
	if len(r) <= limit {
		return text
	}
	return strings.TrimSpace(string(r[:limit])) + "…"
}

// collect names the files, places them in the notes and removes everything else.
func (s *session) collect(out *AnnotateResult) {
	keep := map[string]bool{}
	add := func(path, prefix string, count int, duration int64) string {
		mime, image := mimeOf(path)
		var size int64
		if st, err := os.Stat(path); err == nil {
			size = st.Size()
		}
		name := fmt.Sprintf("%s-%d%s", prefix, count, filepath.Ext(path))
		out.Files = append(out.Files, AnnotateFile{Path: path, Name: name, MimeType: mime, SizeBytes: size, IsImage: image, DurationMs: duration})
		keep[filepath.Base(path)] = true
		return name
	}
	var names []string
	for i, m := range s.book.marks {
		names = append(names, add(m.path, "mark", i+1, 0))
	}
	notes := s.book.segments(names)
	for i, c := range s.clips {
		notes.file(add(c.path, "clip", i+1, c.duration))
	}
	out.Segments = append(out.Segments, notes.trimmed()...)
	switch {
	case s.lost != "":
		out.Warning = "Part of what you said could not be turned into text. " + s.lost
	case s.broken || len(out.Segments) == 0:
		out.Warning = s.problem
	}
	entries, _ := os.ReadDir(s.dir)
	for _, e := range entries {
		if !keep[e.Name()] {
			_ = os.Remove(filepath.Join(s.dir, e.Name()))
		}
	}
	if len(keep) == 0 {
		_ = os.RemoveAll(s.dir)
	}
}
