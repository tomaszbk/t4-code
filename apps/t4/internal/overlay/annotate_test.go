package overlay

import (
	"bytes"
	"encoding/base64"
	"image"
	"image/png"
	"os"
	"path/filepath"
	"testing"
)

func TestNativeAnnotateTimeline(t *testing.T) {
	mgr := NewManager()
	st := mgr.StartNativeAnnotate("sess-1", t.TempDir())
	if !st.Active || st.Mode != ModeNativeAnnotate {
		t.Fatalf("unexpected initial state: %+v", st)
	}
	if err := mgr.AppendStroke(StrokeEvent{
		ID:    "stroke-1",
		Color: "#ff5555",
		Width: 3,
		Tool:  "pen",
		Points: []StrokePoint{
			{X: 0.1, Y: 0.2, TimestampMs: 10},
			{X: 0.4, Y: 0.5, TimestampMs: 45},
		},
	}); err != nil {
		t.Fatalf("AppendStroke: %v", err)
	}
	final := mgr.StopSession()
	if final.Active || len(final.Strokes) != 1 {
		t.Fatalf("unexpected final state: %+v", final)
	}
}

func TestAnnotationPNG(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("T4_DATA_DIR", dir)
	var buf bytes.Buffer
	if err := png.Encode(&buf, image.NewRGBA(image.Rect(0, 0, 2, 2))); err != nil {
		t.Fatal(err)
	}
	data := "data:image/png;base64," + base64.StdEncoding.EncodeToString(buf.Bytes())
	path, err := SaveAnnotatedPNG("session", data)
	if err != nil {
		t.Fatal(err)
	}
	got, err := os.ReadFile(path)
	if err != nil || !bytes.Equal(got, buf.Bytes()) || filepath.Dir(path) != filepath.Join(dir, "annotate", "session") {
		t.Fatalf("saved PNG %q: %v", path, err)
	}
	if _, err := SaveAnnotatedPNG("../escape", data); err == nil {
		t.Fatal("session escaped")
	}
	if _, err := SaveAnnotatedPNG("session", "AAAA"); err == nil {
		t.Fatal("accepted invalid PNG")
	}
	if caps := PlatformOverlayInfo(); caps.OS == "" || caps.NativeOverlayStack == "" {
		t.Fatal(caps)
	}
	if _, err := CaptureScreenPNG(); err == nil {
		t.Fatal("capture should be disabled during tests")
	}
}
