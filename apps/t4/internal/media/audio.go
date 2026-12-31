package media

import (
	"context"
	"encoding/binary"
	"errors"
	"fmt"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

// PCMSampleRate is the only rate Parakeet accepts.
const PCMSampleRate = 16000

var errAudio = errors.New("could not read this recording")

// DecodeAudio turns whatever the WebView recorded into 16 kHz mono PCM16 LE.
// "audio/pcm;rate=16000" passes through and WAV is decoded in Go. Compressed
// containers need a converter from the system.
func DecodeAudio(ctx context.Context, mimeType string, data []byte) ([]byte, error) {
	if len(data) == 0 {
		return nil, errors.New("no audio recorded")
	}
	kind, params, _ := strings.Cut(strings.ToLower(strings.ReplaceAll(mimeType, " ", "")), ";")
	if kind == "audio/pcm" {
		if (params != "" && params != "rate=16000") || len(data)%2 != 0 {
			return nil, errAudio
		}
		return data, nil
	}
	if len(data) >= 12 && string(data[:4]) == "RIFF" && string(data[8:12]) == "WAVE" {
		return decodeWAV(data)
	}
	return convertAudio(ctx, kind, data)
}

func decodeWAV(data []byte) ([]byte, error) {
	var format, channels, bits uint16
	var rate uint32
	for at := 12; at+8 <= len(data); {
		id, size := string(data[at:at+4]), int(binary.LittleEndian.Uint32(data[at+4:]))
		body := data[at+8:]
		// A recorder that was cut short leaves the size it planned to write.
		if size < 0 || size > len(body) {
			size = len(body)
		}
		body = body[:size]
		switch id {
		case "fmt ":
			if size < 16 {
				return nil, errAudio
			}
			format = binary.LittleEndian.Uint16(body)
			channels = binary.LittleEndian.Uint16(body[2:])
			rate = binary.LittleEndian.Uint32(body[4:])
			bits = binary.LittleEndian.Uint16(body[14:])
			if format == 0xfffe && size >= 26 { // WAVE_FORMAT_EXTENSIBLE
				format = binary.LittleEndian.Uint16(body[24:])
			}
		case "data":
			return wavSamples(body, format, channels, bits, rate)
		}
		at += 8 + size + size%2
	}
	return nil, errAudio
}

func wavSamples(body []byte, format, channels, bits uint16, rate uint32) ([]byte, error) {
	if channels == 0 || channels > 32 || rate < 8000 || rate > 384000 {
		return nil, errAudio
	}
	var sample func([]byte) float64
	switch {
	case format == 1 && bits == 16:
		if channels == 1 && rate == PCMSampleRate {
			return body[:len(body)&^1], nil
		}
		sample = func(b []byte) float64 { return float64(int16(binary.LittleEndian.Uint16(b))) / 32768 }
	case format == 1 && bits == 24:
		sample = func(b []byte) float64 {
			return float64(int32(uint32(b[0])<<8|uint32(b[1])<<16|uint32(b[2])<<24)) / (1 << 31)
		}
	case format == 1 && bits == 32:
		sample = func(b []byte) float64 { return float64(int32(binary.LittleEndian.Uint32(b))) / (1 << 31) }
	case format == 3 && bits == 32:
		sample = func(b []byte) float64 { return float64(math.Float32frombits(binary.LittleEndian.Uint32(b))) }
	default:
		return nil, errAudio
	}
	width := int(bits / 8)
	stride := width * int(channels)
	mono := make([]float64, len(body)/stride)
	for i := range mono {
		for ch := 0; ch < int(channels); ch++ {
			mono[i] += sample(body[i*stride+ch*width:])
		}
		mono[i] /= float64(channels)
	}
	return encodePCM16(resample(mono, int(rate))), nil
}

// resample converts to 16 kHz with a windowed sinc, so audio above 8 kHz does not alias.
func resample(in []float64, rate int) []float64 {
	if rate == PCMSampleRate || len(in) == 0 {
		return in
	}
	step := float64(rate) / PCMSampleRate
	cutoff := math.Min(1, 1/step)
	radius := 16 / cutoff
	out := make([]float64, int(float64(len(in))/step))
	for i := range out {
		center := float64(i) * step
		var sum, weight float64
		for k := max(0, int(math.Ceil(center-radius))); k <= min(len(in)-1, int(center+radius)); k++ {
			d := float64(k) - center
			w := cutoff * (0.5 + 0.5*math.Cos(math.Pi*d/radius))
			if x := math.Pi * d * cutoff; x != 0 {
				w *= math.Sin(x) / x
			}
			sum += w * in[k]
			weight += w
		}
		if weight != 0 {
			out[i] = sum / weight
		}
	}
	return out
}

func encodePCM16(in []float64) []byte {
	out := make([]byte, 0, 2*len(in))
	for _, v := range in {
		if math.IsNaN(v) {
			v = 0
		}
		out = binary.LittleEndian.AppendUint16(out, uint16(int16(math.Round(max(-32768, min(32767, v*32768))))))
	}
	return out
}

func convertAudio(ctx context.Context, kind string, data []byte) ([]byte, error) {
	ctx, cancel := context.WithTimeout(ctx, time.Minute)
	defer cancel()
	dir, err := os.MkdirTemp("", "t4-audio-*")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(dir)
	ext := map[string]string{"audio/webm": ".webm", "audio/ogg": ".ogg", "audio/mp4": ".m4a", "audio/mpeg": ".mp3"}[kind]
	in, out := filepath.Join(dir, "in"+ext), filepath.Join(dir, "out.wav")
	if err := os.WriteFile(in, data, 0o600); err != nil {
		return nil, err
	}
	// A bundled macOS app inherits a PATH without Homebrew.
	for _, tool := range []struct {
		names []string
		args  []string
	}{
		{[]string{"ffmpeg", "/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"},
			[]string{"-nostdin", "-v", "error", "-y", "-i", in, "-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", out}},
		{[]string{"/usr/bin/afconvert"}, []string{"-f", "WAVE", "-d", "LEI16@16000", "-c", "1", in, out}},
	} {
		for _, name := range tool.names {
			path, err := exec.LookPath(name)
			if err != nil {
				continue
			}
			if exec.CommandContext(ctx, path, tool.args...).Run() == nil {
				wav, err := os.ReadFile(out)
				if err != nil {
					return nil, err
				}
				if len(wav) < 12 {
					return nil, errAudio
				}
				return decodeWAV(wav)
			}
			break
		}
	}
	return nil, fmt.Errorf("could not convert this %s recording to PCM. Install FFmpeg and try again", kind)
}
