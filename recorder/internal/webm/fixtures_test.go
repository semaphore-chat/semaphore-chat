package webm

import (
	"bytes"
	"encoding/json"
	"log/slog"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"testing"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/h264"
)

const (
	fixtureFPS     = 30
	fixtureSeconds = 2
)

type fixtureChunk struct {
	File string `json:"file"`
	// The chunk's duration as the recorder reports it (none while open)
	DurationSeconds float64 `json:"durationSeconds,omitempty"`
	Width           int     `json:"width"`
	Height          int     `json:"height"`
	HasAudio        bool    `json:"hasAudio"`
}

// annexB is seconds of a test picture, one keyframe a second, as access units.
func annexB(t *testing.T, width, height int) []h264.Frame {
	t.Helper()
	out, err := exec.Command("ffmpeg", "-v", "error", "-f", "lavfi", "-i",
		"testsrc2=size="+strconv.Itoa(width)+"x"+strconv.Itoa(height)+":rate="+strconv.Itoa(fixtureFPS), "-t", strconv.Itoa(fixtureSeconds),
		"-pix_fmt", "yuv420p", "-c:v", "libx264", "-threads", "1", "-b:v", "90k", "-bf", "0",
		"-x264-params", "keyint=30:min-keyint=30:scenecut=0:aud=1:repeat-headers=1",
		"-flags", "+bitexact", "-f", "h264", "-").Output()
	if err != nil {
		t.Fatal(err)
	}
	var p h264.Parser
	var frames []h264.Frame
	aud := []byte{0, 0, 0, 1, 9}
	for len(out) > 0 {
		end := len(out)
		if i := bytes.Index(out[len(aud):], aud); i >= 0 {
			end = i + len(aud)
		}
		f := p.Parse(out[:end])
		if !f.Valid {
			t.Fatal("invalid access unit")
		}
		frames, out = append(frames, f), out[end:]
	}
	return frames
}

// aacFrames is a tone as raw AAC-LC frames, 48 kHz stereo.
func aacFrames(t *testing.T) [][]byte {
	t.Helper()
	out, err := exec.Command("ffmpeg", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000",
		"-t", strconv.Itoa(fixtureSeconds+1), "-ac", "2", "-c:a", "aac", "-b:a", "48k", "-flags", "+bitexact", "-f", "adts", "-").Output()
	if err != nil {
		t.Fatal(err)
	}
	var frames [][]byte
	for len(out) >= 7 {
		n := int(out[3]&3)<<11 | int(out[4])<<3 | int(out[5])>>5
		h := 7
		if out[1]&1 == 0 {
			h = 9
		}
		frames, out = append(frames, out[h:n]), out[n:]
	}
	return frames
}

// TestGenerateFixtures writes the replay chunk fixtures with the recorder's
// own parser and writer, when FIXTURES_DIR is set (scripts/fixtures.sh).
// Every chunk is 2 s of 30 fps video with a keyframe a second.
func TestGenerateFixtures(t *testing.T) {
	dir := os.Getenv("FIXTURES_DIR")
	if dir == "" {
		t.Skip("FIXTURES_DIR not set")
	}
	restore(t)
	indexEvery = 10 * time.Millisecond
	big, small, tone := annexB(t, 320, 180), annexB(t, 256, 144), aacFrames(t)
	var manifest []fixtureChunk
	for _, c := range []struct {
		name    string
		video   []h264.Frame
		audioAt int64 // ms; -1: no audio track
		open    bool
	}{
		{name: "c-000000.mkv", video: big},
		{name: "c-000001.mkv", video: big},
		{name: "c-000002.mkv", video: small},             // a size change
		{name: "c-000003.mkv", video: big, audioAt: -1},  // no audio
		{name: "c-000004.mkv", video: big, audioAt: 600}, // late audio
		{name: "c-000005.mkv", video: big, open: true},
	} {
		first := c.video[0]
		path := filepath.Join(t.TempDir(), c.name)
		w, err := CreateH264(path, first.Width, first.Height, first.Config, c.audioAt >= 0, []byte{0x11, 0x90}, slog.Default())
		if err != nil {
			t.Fatal(err)
		}
		records, audio := 0, 0
		for i, f := range c.video {
			ms := int64(i*1000+fixtureFPS/2) / fixtureFPS
			// Audio frames are 1024 samples at 48 kHz
			for c.audioAt >= 0 {
				at := c.audioAt + (int64(audio)*64+1)/3
				if at > ms {
					break
				}
				if err := w.WriteAudio(at, tone[audio]); err != nil {
					t.Fatal(err)
				}
				audio++
				records++
			}
			if err := w.WriteVideo(f.Key, ms, f.Data); err != nil {
				t.Fatal(err)
			}
			records++
		}
		m := fixtureChunk{File: c.name, Width: first.Width, Height: first.Height, HasAudio: c.audioAt >= 0}
		files := map[string]string{IndexPath(path): IndexPath(c.name)}
		if c.open {
			// As it is on disk while being written
			eventually(t, "the open chunk's index", func() bool { return size(IndexPath(path)) == int64(8+20*records) })
			m.File += PartSuffix
			files[path+PartSuffix] = m.File
		} else {
			if err := w.Close(); err != nil {
				t.Fatal(err)
			}
			m.DurationSeconds = fixtureSeconds
			files[path] = c.name
		}
		for from, to := range files {
			b, err := os.ReadFile(from)
			if err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(filepath.Join(dir, to), b, 0o644); err != nil { //nolint:gosec // committed test data
				t.Fatal(err)
			}
		}
		if c.open {
			if err := w.Close(); err != nil {
				t.Fatal(err)
			}
		}
		manifest = append(manifest, m)
	}
	b, err := json.MarshalIndent(manifest, "", "  ")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "manifest.json"), append(b, '\n'), 0o644); err != nil { //nolint:gosec // committed test data
		t.Fatal(err)
	}
}
