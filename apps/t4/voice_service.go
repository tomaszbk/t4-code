package main

import (
	"context"
	"encoding/base64"
	"errors"
	"fmt"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"time"

	"github.com/tzbk/t4-go/internal/media"
	"github.com/tzbk/t4-go/internal/overlay"
	"github.com/tzbk/t4-go/internal/platform"
	"github.com/tzbk/t4-go/internal/t3"
)

// voiceService joins the local T3 Server's Parakeet Ultra with the floating bar.
type voiceService struct {
	parakeet  *media.ParakeetClient
	annotator *overlay.Annotator
	mgr       *t3.Manager
	mobile    bool

	mu       sync.Mutex
	starting context.CancelFunc // a session waiting for the model
	download context.CancelFunc
}

func newVoiceService(mgr *t3.Manager, emit func(string, any)) *voiceService {
	return &voiceService{
		parakeet: media.NewParakeetClient(),
		mgr:      mgr,
		mobile:   runtime.GOOS == "android" || runtime.GOOS == "ios",
		annotator: overlay.NewAnnotator(
			func() (string, error) {
				dir, err := platform.CacheDir()
				return filepath.Join(dir, "annotate"), err
			},
			func(st overlay.AnnotateState) { emit("t4:annotate-state", st) },
			func(r overlay.AnnotateResult) { emit("t4:annotate-complete", r) },
		),
	}
}

// server picks who transcribes and checks its identity before it gets a credential.
// Computers only use a T3 Server running on them. A phone uses the paired server.
func (v *voiceService) server(ctx context.Context, serverID string) (t3.VoiceServer, error) {
	var (
		srv t3.VoiceServer
		err error
	)
	if v.mobile {
		srv, err = v.mgr.PairedVoiceServer(serverID)
	} else {
		srv, err = v.mgr.LocalVoiceServer(ctx, serverID)
	}
	if err != nil {
		return srv, err
	}
	_, err = v.parakeet.VerifyEnvironment(ctx, srv.BaseURL, srv.ID)
	return srv, err
}

// VoiceInfo tells the UI whether dictation can start and what to offer otherwise.
type VoiceInfo struct {
	Ready              bool   `json:"ready"`
	NeedsModelDownload bool   `json:"needsModelDownload"`
	Installing         bool   `json:"installing"`
	Downloaded         int64  `json:"downloaded"`
	Size               int64  `json:"size"`
	ServerID           string `json:"serverId"`
	ServerLabel        string `json:"serverLabel"`
	Local              bool   `json:"local"`
	Error              string `json:"error,omitempty"`
}

func (v *voiceService) info(srv t3.VoiceServer, err error) VoiceInfo {
	out := VoiceInfo{ServerID: srv.ID, ServerLabel: srv.Label, Local: srv.Local, Size: media.ParakeetUltraBytes}
	if err != nil {
		out.Error = err.Error()
	}
	return out
}

// GetVoiceStatus reads the state of Parakeet Ultra without changing anything.
func (s *T4Service) GetVoiceStatus(serverID string) VoiceInfo {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	srv, err := s.voice.server(ctx, serverID)
	if err != nil {
		return s.voice.info(srv, err)
	}
	model, err := s.voice.parakeet.Model(ctx, srv.BaseURL, srv.Token)
	out := s.voice.info(srv, err)
	out.Ready = model.State == "installed" && model.Active
	out.NeedsModelDownload = model.State == "downloadable"
	out.Installing = model.State == "downloading" || model.State == "verifying"
	out.Downloaded = model.Downloaded
	return out
}

// PrepareVoice selects and loads Parakeet Ultra before recording. It never downloads.
func (s *T4Service) PrepareVoice(serverID string) VoiceInfo {
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	srv, err := s.voice.server(ctx, serverID)
	if err != nil {
		return s.voice.info(srv, err)
	}
	ready, err := s.voice.parakeet.EnsureReady(ctx, srv.BaseURL, srv.Token, false)
	out := s.voice.info(srv, err)
	out.Ready, out.NeedsModelDownload = ready.Ready, ready.NeedsDownload
	return out
}

// DownloadParakeetModel installs the model after the user agreed. It returns when
// Parakeet Ultra is ready.
func (s *T4Service) DownloadParakeetModel(serverID string) error {
	v := s.voice
	ctx, cancel := context.WithTimeout(context.Background(), 35*time.Minute)
	defer cancel()
	v.mu.Lock()
	if v.download != nil {
		v.mu.Unlock()
		return errors.New("Parakeet Ultra is already downloading.")
	}
	v.download = cancel
	v.mu.Unlock()
	defer func() { v.mu.Lock(); v.download = nil; v.mu.Unlock() }()
	srv, err := v.server(ctx, serverID)
	if err != nil {
		return err
	}
	_, err = v.parakeet.EnsureReady(ctx, srv.BaseURL, srv.Token, true)
	return err
}

// CancelParakeetDownload also tells T3, which would otherwise keep downloading.
func (s *T4Service) CancelParakeetDownload(serverID string) error {
	v := s.voice
	v.mu.Lock()
	stop := v.download
	v.mu.Unlock()
	if stop != nil {
		stop()
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	srv, err := v.server(ctx, serverID)
	if err != nil {
		return err
	}
	return v.parakeet.CancelDownload(ctx, srv.BaseURL, srv.Token)
}

func (v *voiceService) transcribe(ctx context.Context, serverID string, pcm []byte) (string, error) {
	srv, err := v.server(ctx, serverID)
	if err != nil {
		return "", err
	}
	ready, err := v.parakeet.EnsureReady(ctx, srv.BaseURL, srv.Token, false)
	if err != nil {
		return "", err
	}
	if !ready.Ready {
		return "", errors.New("Set up Parakeet Ultra before dictating.")
	}
	return v.parakeet.TranscribePCM16(ctx, srv.BaseURL, srv.Token, pcm, ready.VoicePCM16)
}

type TranscribeResult struct {
	Text string `json:"text"`
}

// TranscribeAudioBase64 transcribes a dictation with Parakeet Ultra. The UI sends
// audio/pcm;rate=16000. WAV and compressed recordings are converted first.
func (s *T4Service) TranscribeAudioBase64(serverID, mimeType, base64Data string) (*TranscribeResult, error) {
	if strings.HasPrefix(base64Data, "data:") {
		_, base64Data, _ = strings.Cut(base64Data, ",")
	}
	raw, err := base64.StdEncoding.DecodeString(base64Data)
	if err != nil {
		return nil, fmt.Errorf("decode audio: %w", err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	pcm, err := media.DecodeAudio(ctx, mimeType, raw)
	if err != nil {
		return nil, err
	}
	text, err := s.voice.transcribe(ctx, serverID, pcm)
	if err != nil {
		return nil, err
	}
	return &TranscribeResult{Text: text}, nil
}

// AnnotateStart is the outcome of the pencil button.
type AnnotateStart struct {
	NeedsModelDownload bool                  `json:"needsModelDownload"`
	Cancelled          bool                  `json:"cancelled"`
	State              overlay.AnnotateState `json:"state"`
}

// StartNativeAnnotateSession opens the floating bar for a draft. Without a usable
// microphone it still opens, for drawing and typed notes, and says why. When only the
// model is missing it asks for consent instead.
func (s *T4Service) StartNativeAnnotateSession(serverID, threadID string, darkMode, withoutMic bool) (AnnotateStart, error) {
	return s.voice.start(serverID, threadID, darkMode, withoutMic)
}

func (v *voiceService) start(serverID, threadID string, dark, withoutMic bool) (AnnotateStart, error) {
	if v.annotator.Active() {
		return AnnotateStart{}, overlay.ErrAnnotateOpen
	}
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	v.mu.Lock()
	if v.starting != nil {
		v.mu.Unlock()
		return AnnotateStart{}, overlay.ErrAnnotateOpen
	}
	v.starting = cancel
	v.mu.Unlock()
	defer func() { v.mu.Lock(); v.starting = nil; v.mu.Unlock() }()

	cfg := overlay.AnnotateConfig{ServerID: serverID, ThreadID: threadID, Dark: dark, WithoutMic: withoutMic}
	if !withoutMic {
		srv, err := v.server(ctx, serverID)
		var ready media.Readiness
		if err == nil {
			ready, err = v.parakeet.EnsureReady(ctx, srv.BaseURL, srv.Token, false)
		}
		if errors.Is(ctx.Err(), context.Canceled) {
			return AnnotateStart{Cancelled: true}, nil
		}
		if err != nil {
			cfg.WithoutMic, cfg.Notice = true, err.Error()
		} else if ready.NeedsDownload {
			return AnnotateStart{NeedsModelDownload: true}, nil
		}
		cfg.Transcribe = func(ctx context.Context, pcm []byte, locate bool) (string, []int64, error) {
			text, err := v.parakeet.TranscribePCM16(ctx, srv.BaseURL, srv.Token, pcm, ready.VoicePCM16)
			if err != nil || !locate {
				return text, nil, err
			}
			short, cancel := context.WithTimeout(ctx, 1500*time.Millisecond)
			defer cancel()
			return text, v.parakeet.LocateDeictics(short, srv.BaseURL, srv.Token, text, pcm, ready.VoicePCM16), nil
		}
	}
	// Cancel may have arrived without a microphone to wait for.
	if ctx.Err() != nil {
		return AnnotateStart{Cancelled: true}, nil
	}
	state, err := v.annotator.Start(cfg)
	return AnnotateStart{State: state}, err
}

// FinishNativeAnnotateSession closes the bar. t4:annotate-complete follows once
// everything is transcribed.
func (s *T4Service) FinishNativeAnnotateSession() error { return s.voice.annotator.Finish() }

// CancelNativeAnnotateSession discards the session, or stops one that is still starting.
func (s *T4Service) CancelNativeAnnotateSession() error {
	s.voice.mu.Lock()
	stop := s.voice.starting
	s.voice.mu.Unlock()
	if stop != nil {
		stop()
		return nil
	}
	return s.voice.annotator.Cancel()
}

func (s *T4Service) ToggleAnnotatePause() error { return s.voice.annotator.TogglePause() }

// UploadLocalFile uploads a finished drawing or clip from disk, without passing it
// through the WebView, and then removes the local copy. It only accepts files that
// belong to an annotation session.
func (s *T4Service) UploadLocalFile(serverID, path, name string) (*t3.Attachment, error) {
	file, data, err := s.voice.annotator.ReadFile(path)
	if err != nil {
		return nil, err
	}
	if name = filepath.Base(strings.TrimSpace(name)); filepath.Ext(name) != filepath.Ext(path) {
		name = file.Name
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	att, err := s.mgr.UploadAttachment(ctx, serverID, name, file.MimeType, data, file.IsImage)
	if err != nil {
		return nil, err
	}
	_ = s.voice.annotator.Discard(path)
	return att, nil
}

// DiscardLocalFile removes a drawing or clip the user took out of the draft.
func (s *T4Service) DiscardLocalFile(path string) error { return s.voice.annotator.Discard(path) }
