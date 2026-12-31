package media

import (
	"context"
	"runtime"
	"time"
)

// AudioSource identifies which audio stream(s) to capture.
// Designed for both Annotate voice+screen recording and future continuous proactive assistant capture.
type AudioSource string

const (
	AudioSourceMic         AudioSource = "mic"
	AudioSourceSystemAudio AudioSource = "system"
	AudioSourceMicAndSys   AudioSource = "mic+system"
)

// CaptureConfig configures continuous or session-scoped PCM/encoded audio capture.
type CaptureConfig struct {
	Source     AudioSource `json:"source"`
	SampleRate int         `json:"sampleRate"` // default 16000 Hz for Parakeet STT
	Channels   int         `json:"channels"`   // default 1 (mono)
	ChunkMs    int         `json:"chunkMs"`    // rolling chunk duration for streaming STT
}

// AudioFrame represents a timestamped PCM chunk synchronized with screen/annotation events.
type AudioFrame struct {
	TimestampMs int64       `json:"timestampMs"`
	Source      AudioSource `json:"source"`
	SampleRate  int         `json:"sampleRate"`
	PCM16LE     []byte      `json:"-"`
	RMSLevel    float64     `json:"rmsLevel"`
}

// CaptureBackend is the platform abstraction for continuous mic + system audio capture:
//   - macOS: AVFoundation + ScreenCaptureKit (SCStreamConfiguration.capturesAudio)
//   - Linux: PipeWire (pw-stream / GStreamer appsink, matching t4-blood/linux/voz/micro.c)
//   - Android: WebView MediaRecorder -> Parakeet endpoint
type CaptureBackend interface {
	Name() string
	SupportsSystemAudio() bool
	Start(ctx context.Context, cfg CaptureConfig, onFrame func(AudioFrame)) error
	Stop() error
}

// Capabilities reports what media backends are available on the current OS.
type Capabilities struct {
	OS                  string `json:"os"`
	MicBackend          string `json:"micBackend"`
	SystemAudioBackend  string `json:"systemAudioBackend"`
	ScreenCaptureEngine string `json:"screenCaptureEngine"`
	ContinuousReady     bool   `json:"continuousReady"`
	DetectedAt          string `json:"detectedAt"`
}

func HostCapabilities() Capabilities {
	caps := Capabilities{
		OS:         runtime.GOOS,
		DetectedAt: time.Now().UTC().Format(time.RFC3339),
	}
	switch runtime.GOOS {
	case "darwin":
		caps.MicBackend = "AVAudioEngine"
		caps.SystemAudioBackend = "ScreenCaptureKit"
		caps.ScreenCaptureEngine = "ScreenCaptureKit"
		caps.ContinuousReady = true
	case "linux":
		caps.MicBackend = "PipeWire"
		caps.SystemAudioBackend = "PipeWire Monitor"
		caps.ScreenCaptureEngine = "XDG ScreenCast Portal + PipeWire"
		caps.ContinuousReady = true
	case "android":
		caps.MicBackend = "WebView MediaRecorder -> Parakeet"
		caps.SystemAudioBackend = "none"
		caps.ScreenCaptureEngine = "none"
		caps.ContinuousReady = false
	default:
		caps.MicBackend = "WebView MediaRecorder"
		caps.SystemAudioBackend = "unsupported"
		caps.ScreenCaptureEngine = "unsupported"
	}
	return caps
}
