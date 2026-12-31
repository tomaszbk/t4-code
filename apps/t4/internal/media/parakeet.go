package media

import (
	"bytes"
	"context"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"
)

// ParakeetUltraModel is the only speech model T4 selects or downloads.
const ParakeetUltraModel = "handy-computer/parakeet-ultra-gguf"

// ParakeetUltraBytes is the size of the one-time model download.
const ParakeetUltraBytes = 740_363_168

const (
	// transcribeOptions is T3's SpeechTranscriptionOptions, sent in front of the samples.
	transcribeOptions = `{"speechLanguage":"auto","speechTranslateToEnglish":false,"speechCustomWords":[],"speechRemoveFillerWords":true,"speechSilenceFiltering":true}`
	pcm16Flag         = uint32(0x8000_0000)
	maxVoiceResponse  = 1 << 20

	statusTimeout     = 15 * time.Second
	prepareTimeout    = 2 * time.Minute
	downloadTimeout   = 30 * time.Minute
	transcribeTimeout = 2 * time.Minute
)

const (
	msgBusy         = "Local speech recognition is busy. Try again in a moment."
	msgTimeout      = "Local speech recognition timed out."
	msgNoAccess     = "T4 needs permission to dictate. Pair this computer with T3 Code again."
	msgOutdated     = "Update T3 Code on this computer to use Parakeet Ultra."
	msgUnexpected   = "T3 Code returned an invalid speech response."
	msgUnavailable  = "Local speech recognition is unavailable on this computer."
	msgUnreachable  = "Could not reach T3 Code on this computer."
	msgNeedsModel   = "Set up Parakeet Ultra before dictating."
	msgWrongMachine = "The local T3 Code environment changed. Reconnect and try again."
)

// VoiceError is safe to show: it never carries a response body, URL or credential.
type VoiceError struct {
	Message string
	Busy    bool
	cause   error
}

func (e *VoiceError) Error() string { return e.Message }
func (e *VoiceError) Unwrap() error { return e.cause }

func voiceErr(message string) error { return &VoiceError{Message: message} }

var errBusy = &VoiceError{Message: msgBusy, Busy: true}

func isBusy(err error) bool {
	var v *VoiceError
	return errors.As(err, &v) && v.Busy
}

// ParakeetClient speaks the /api/voice protocol of T3 Server.
type ParakeetClient struct {
	HTTP *http.Client
	// backoff between attempts while another transcription holds the model.
	backoff []time.Duration
}

func NewParakeetClient() *ParakeetClient {
	return &ParakeetClient{
		HTTP: &http.Client{
			// A redirect could forward recorded audio to another host.
			CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
		},
		backoff: []time.Duration{0, 100 * time.Millisecond, 200 * time.Millisecond, 400 * time.Millisecond,
			800 * time.Millisecond, 800 * time.Millisecond, 800 * time.Millisecond},
	}
}

// LocalOrigin returns the numeric loopback origin of a T3 address, or false when the
// address belongs to another machine. Pinning localhost to an IP keeps name resolution
// from ever sending audio off this computer.
func LocalOrigin(address string) (string, bool) {
	u, err := url.Parse(strings.TrimRight(address, "/"))
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.User != nil ||
		u.Path != "" || u.RawQuery != "" || u.Fragment != "" {
		return "", false
	}
	host := u.Hostname()
	if host == "localhost" {
		host = "127.0.0.1"
	}
	if ip := net.ParseIP(host); ip == nil || !ip.IsLoopback() {
		return "", false
	}
	port := u.Port()
	if port == "" {
		port = map[string]string{"http": "80", "https": "443"}[u.Scheme]
	}
	return u.Scheme + "://" + net.JoinHostPort(host, port), true
}

// Environment is the part of GET /.well-known/t3/environment that matters for voice.
type Environment struct {
	ID                 string
	VoiceTranscription bool
	VoicePCM16         bool
}

// Environment identifies who is listening before any credential or audio is sent.
func (c *ParakeetClient) Environment(ctx context.Context, baseURL string) (Environment, error) {
	body, err := c.do(ctx, http.MethodGet, baseURL, "/.well-known/t3/environment", "", nil, "", 5*time.Second)
	if err != nil {
		return Environment{}, err
	}
	var raw struct {
		EnvironmentID string `json:"environmentId"`
		Capabilities  struct {
			VoiceTranscription *bool `json:"voiceTranscription"`
			VoicePCM16         bool  `json:"voicePcm16"`
		} `json:"capabilities"`
	}
	if json.Unmarshal(body, &raw) != nil || raw.EnvironmentID == "" {
		return Environment{}, voiceErr(msgUnexpected)
	}
	v := raw.Capabilities.VoiceTranscription
	return Environment{ID: raw.EnvironmentID, VoiceTranscription: v == nil || *v, VoicePCM16: raw.Capabilities.VoicePCM16}, nil
}

// VerifyEnvironment fails unless baseURL is the paired environment and can transcribe.
func (c *ParakeetClient) VerifyEnvironment(ctx context.Context, baseURL, environmentID string) (Environment, error) {
	env, err := c.Environment(ctx, baseURL)
	if err != nil {
		return env, err
	}
	if environmentID == "" || env.ID != environmentID {
		return env, voiceErr(msgWrongMachine)
	}
	if !env.VoiceTranscription {
		return env, voiceErr(msgUnavailable)
	}
	return env, nil
}

// VoiceStatus is T3's current speech state.
type VoiceStatus struct {
	Supported    bool   `json:"supported"`
	Ready        bool   `json:"ready"`
	MissingModel bool   `json:"missingModel"`
	Transcribing bool   `json:"transcribing"`
	ModelID      string `json:"modelId"`
	VoicePCM16   bool   `json:"voicePcm16"`
}

// Status combines the environment capabilities with GET /api/voice/status.
func (c *ParakeetClient) Status(ctx context.Context, baseURL, token string) (*VoiceStatus, error) {
	env, err := c.Environment(ctx, baseURL)
	if err != nil {
		return nil, err
	}
	if !env.VoiceTranscription {
		return &VoiceStatus{}, nil
	}
	st, err := c.status(ctx, baseURL, token)
	if err != nil {
		return nil, err
	}
	st.VoicePCM16 = env.VoicePCM16
	return st, nil
}

func (c *ParakeetClient) status(ctx context.Context, baseURL, token string) (*VoiceStatus, error) {
	body, err := c.do(ctx, http.MethodGet, baseURL, "/api/voice/status", token, nil, "", statusTimeout)
	if err != nil {
		return nil, err
	}
	var raw struct {
		Supported *bool  `json:"supported"`
		State     string `json:"state"`
		ModelID   string `json:"modelId"`
	}
	if json.Unmarshal(body, &raw) != nil || raw.Supported == nil {
		return nil, voiceErr(msgUnexpected)
	}
	st := &VoiceStatus{Supported: *raw.Supported, ModelID: raw.ModelID}
	if !st.Supported {
		return st, nil
	}
	switch raw.State {
	case "ready":
		st.Ready = true
	case "missing-model":
		st.MissingModel = true
	case "transcribing":
		st.Transcribing = true
	default:
		return nil, voiceErr(msgUnexpected)
	}
	if st.ModelID == "" {
		return nil, voiceErr(msgUnexpected)
	}
	return st, nil
}

// idleStatus waits out a phrase T3 is still finishing. Only the GET repeats.
func (c *ParakeetClient) idleStatus(ctx context.Context, baseURL, token string) (*VoiceStatus, error) {
	for _, wait := range c.backoff {
		if err := pause(ctx, wait); err != nil {
			return nil, err
		}
		st, err := c.status(ctx, baseURL, token)
		if err != nil {
			return nil, err
		}
		if !st.Supported {
			return nil, voiceErr(msgUnavailable)
		}
		if !st.Transcribing {
			return st, nil
		}
	}
	return nil, errBusy
}

// ModelInfo describes Parakeet Ultra in T3's catalog.
type ModelInfo struct {
	State      string `json:"state"` // downloadable | downloading | verifying | installed
	Active     bool   `json:"active"`
	Downloaded int64  `json:"downloaded"`
	Size       int64  `json:"size"`
}

// Model reads Parakeet Ultra's installation state without changing anything.
func (c *ParakeetClient) Model(ctx context.Context, baseURL, token string) (ModelInfo, error) {
	body, err := c.do(ctx, http.MethodGet, baseURL, "/api/voice/models", token, nil, "", statusTimeout)
	if err != nil {
		return ModelInfo{}, err
	}
	return parseModel(body)
}

func parseModel(body []byte) (ModelInfo, error) {
	var raw struct {
		Cancelled bool `json:"cancelled"`
		Models    []struct {
			ID string `json:"id"`
			ModelInfo
		} `json:"models"`
	}
	if json.Unmarshal(body, &raw) != nil {
		return ModelInfo{}, voiceErr(msgUnexpected)
	}
	if raw.Cancelled {
		return ModelInfo{}, voiceErr("The Parakeet Ultra download was cancelled.")
	}
	for _, m := range raw.Models {
		if m.ID != ParakeetUltraModel {
			continue
		}
		switch m.State {
		case "downloadable", "downloading", "verifying", "installed":
			return m.ModelInfo, nil
		}
		return ModelInfo{}, voiceErr(msgUnexpected)
	}
	return ModelInfo{}, voiceErr(msgOutdated)
}

func (c *ParakeetClient) modelAction(ctx context.Context, baseURL, token, action string, timeout time.Duration) (ModelInfo, error) {
	payload, _ := json.Marshal(map[string]string{"modelId": ParakeetUltraModel})
	body, err := c.do(ctx, http.MethodPost, baseURL, "/api/voice/models/"+action, token, payload, "application/json", timeout)
	if err != nil {
		return ModelInfo{}, err
	}
	return parseModel(body)
}

// Readiness is the result of preparing Parakeet Ultra.
type Readiness struct {
	Ready         bool `json:"ready"`
	NeedsDownload bool `json:"needsDownload"`
	VoicePCM16    bool `json:"voicePcm16"`
}

// EnsureReady makes Parakeet Ultra the loaded model. An installed model is selected
// without asking. A missing one is downloaded only with allowDownload, so the caller
// can ask for consent first.
func (c *ParakeetClient) EnsureReady(ctx context.Context, baseURL, token string, allowDownload bool) (Readiness, error) {
	env, err := c.Environment(ctx, baseURL)
	if err != nil {
		return Readiness{}, err
	}
	if !env.VoiceTranscription {
		return Readiness{}, voiceErr(msgUnavailable)
	}
	out := Readiness{VoicePCM16: env.VoicePCM16}
	st, err := c.idleStatus(ctx, baseURL, token)
	if err != nil {
		return out, err
	}
	if !st.Ready || st.ModelID != ParakeetUltraModel {
		model, err := c.Model(ctx, baseURL, token)
		if err != nil {
			return out, err
		}
		if model.State == "downloading" || model.State == "verifying" {
			return out, voiceErr("T3 Code is already installing Parakeet Ultra. Try again when it finishes.")
		}
		if model.State == "downloadable" {
			if !allowDownload {
				out.NeedsDownload = true
				return out, nil
			}
			model, err = c.modelAction(ctx, baseURL, token, "download", downloadTimeout)
			if err != nil {
				return out, &VoiceError{Message: "Could not download Parakeet Ultra. " + err.Error(), cause: err}
			}
			if model.State != "installed" {
				return out, voiceErr("The Parakeet Ultra download did not finish.")
			}
		}
		if !model.Active {
			model, err = c.modelAction(ctx, baseURL, token, "select", statusTimeout)
			if err != nil {
				return out, err
			}
			if !model.Active {
				return out, voiceErr("Could not select Parakeet Ultra in T3 Code.")
			}
		}
		st, err = c.idleStatus(ctx, baseURL, token)
		if err != nil {
			return out, err
		}
		if !st.Ready || st.ModelID != ParakeetUltraModel {
			return out, voiceErr("Parakeet Ultra is not ready in T3 Code.")
		}
	}
	if _, err := c.do(ctx, http.MethodPost, baseURL, "/api/voice/models/prepare", token, nil, "", prepareTimeout); err != nil {
		return out, err
	}
	out.Ready = true
	return out, nil
}

// CancelDownload stops an installation. T3 keeps downloading after the request that
// started it is gone, so dropping that connection is not enough.
func (c *ParakeetClient) CancelDownload(ctx context.Context, baseURL, token string) error {
	payload, _ := json.Marshal(map[string]string{"modelId": ParakeetUltraModel})
	_, err := c.do(ctx, http.MethodPost, baseURL, "/api/voice/models/cancel", token, payload, "application/json", 5*time.Second)
	return err
}

// VoiceFrame builds the body of POST /api/voice/transcribe: a little-endian option
// length whose high bit marks PCM16, the JSON options, then the samples. Servers
// without PCM16 support read Float32, with -32768 represented as -1.
func VoiceFrame(pcm []byte, pcm16 bool) []byte {
	head := uint32(len(transcribeOptions))
	size := 4 + len(transcribeOptions) + 2*len(pcm)
	if pcm16 {
		head |= pcm16Flag
		size -= len(pcm)
	}
	out := make([]byte, 0, size)
	out = binary.LittleEndian.AppendUint32(out, head)
	out = append(out, transcribeOptions...)
	if pcm16 {
		return append(out, pcm...)
	}
	for i := 0; i+1 < len(pcm); i += 2 {
		sample := int16(binary.LittleEndian.Uint16(pcm[i:]))
		out = binary.LittleEndian.AppendUint32(out, math.Float32bits(float32(sample)/32768))
	}
	return out
}

// TranscribePCM16 transcribes 16 kHz mono PCM16 LE, retrying the same recording while
// T3 is busy with another one.
func (c *ParakeetClient) TranscribePCM16(ctx context.Context, baseURL, token string, pcm16LE []byte, pcm16Supported bool) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, transcribeTimeout)
	defer cancel()
	return c.transcribe(ctx, baseURL, token, pcm16LE, pcm16Supported, c.backoff)
}

func (c *ParakeetClient) transcribe(ctx context.Context, baseURL, token string, pcm []byte, pcm16 bool, waits []time.Duration) (string, error) {
	if len(pcm) == 0 || len(pcm)%2 != 0 {
		return "", voiceErr("T3 Code could not read this recording.")
	}
	frame := VoiceFrame(pcm, pcm16)
	for _, wait := range waits {
		if err := pause(ctx, wait); err != nil {
			return "", err
		}
		text, err := c.transcribeOnce(ctx, baseURL, token, frame)
		if err == nil || !isBusy(err) {
			return text, err
		}
	}
	return "", errBusy
}

func (c *ParakeetClient) transcribeOnce(ctx context.Context, baseURL, token string, frame []byte) (string, error) {
	st, err := c.status(ctx, baseURL, token)
	switch {
	case err != nil:
		return "", err
	case !st.Supported:
		return "", voiceErr(msgUnavailable)
	case st.Transcribing:
		return "", errBusy
	case !st.Ready:
		return "", voiceErr(msgNeedsModel)
	}
	body, err := c.do(ctx, http.MethodPost, baseURL, "/api/voice/transcribe", token, frame, "application/octet-stream", transcribeTimeout)
	if err != nil {
		return "", err
	}
	var res struct {
		Text *string `json:"text"`
	}
	if json.Unmarshal(body, &res) != nil || res.Text == nil {
		return "", voiceErr(msgUnexpected)
	}
	return strings.TrimSpace(*res.Text), nil
}

// LocateDeictics finds when each pointing word ("here", "acá") ended, in milliseconds
// from the start of pcm, by transcribing prefixes. It stops at the first busy or failed
// attempt or when ctx expires and returns what it found so far.
func (c *ParakeetClient) LocateDeictics(ctx context.Context, baseURL, token, text string, pcm []byte, pcm16 bool) []int64 {
	var cues []string
	for _, w := range SplitWords(text) {
		if w.Cue != "" {
			cues = append(cues, w.Cue)
		}
	}
	var times []int64
	from := 0
	for i, cue := range cues {
		seen := 0
		for _, prev := range cues[:i] {
			if prev == cue {
				seen++
			}
		}
		lo, hi := from, len(pcm)/2
		for hi-lo > PCMSampleRate/5 {
			mid := (lo + hi) / 2
			partial, err := c.transcribe(ctx, baseURL, token, pcm[:2*mid], pcm16, []time.Duration{0})
			if err != nil {
				return times
			}
			heard := 0
			for _, w := range SplitWords(partial) {
				if w.Cue == cue {
					heard++
				}
			}
			if heard > seen {
				hi = mid
			} else {
				lo = mid
			}
		}
		times = append(times, int64(hi)*1000/PCMSampleRate)
		from = lo
	}
	return times
}

func pause(ctx context.Context, wait time.Duration) error {
	if wait > 0 {
		t := time.NewTimer(wait)
		defer t.Stop()
		select {
		case <-ctx.Done():
		case <-t.C:
		}
	}
	return contextError(ctx.Err())
}

func contextError(err error) error {
	switch {
	case err == nil:
		return nil
	case errors.Is(err, context.Canceled):
		return &VoiceError{Message: "Dictation cancelled.", cause: err}
	default:
		return voiceErr(msgTimeout)
	}
}

func (c *ParakeetClient) do(ctx context.Context, method, baseURL, path, token string, payload []byte, contentType string, timeout time.Duration) ([]byte, error) {
	reqCtx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	req, err := http.NewRequestWithContext(reqCtx, method, strings.TrimRight(baseURL, "/")+path, bytes.NewReader(payload))
	if err != nil {
		return nil, voiceErr(msgUnreachable)
	}
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := c.HTTP.Do(req)
	if err != nil {
		if reqCtx.Err() != nil {
			return nil, contextError(reqCtx.Err())
		}
		return nil, voiceErr(msgUnreachable)
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, maxVoiceResponse))
	if err != nil {
		if reqCtx.Err() != nil {
			return nil, contextError(reqCtx.Err())
		}
		return nil, voiceErr(msgUnreachable)
	}
	if resp.StatusCode == http.StatusOK || resp.StatusCode == http.StatusNoContent {
		return body, nil
	}
	return nil, statusError(resp.StatusCode, body)
}

func statusError(status int, body []byte) error {
	switch status {
	case http.StatusUnauthorized, http.StatusForbidden:
		return voiceErr(msgNoAccess)
	case http.StatusNotFound:
		return voiceErr(msgOutdated)
	case http.StatusConflict, http.StatusTooManyRequests:
		return voiceErr(msgBusy)
	case http.StatusBadRequest:
		var e struct {
			Reason string `json:"reason"`
		}
		_ = json.Unmarshal(body, &e)
		switch e.Reason {
		case "speech_busy":
			return errBusy
		case "speech_unavailable":
			return voiceErr(msgUnavailable)
		case "invalid_audio":
			return voiceErr("T3 Code could not read this recording.")
		}
		return voiceErr("T3 Code rejected the speech request.")
	}
	return voiceErr(fmt.Sprintf("Local speech recognition failed (HTTP %d).", status))
}
