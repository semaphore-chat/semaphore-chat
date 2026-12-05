package webm

import (
	"encoding/json"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

// ffprobe runs ffprobe, skipping the test where it isn't installed (the
// Docker test image and CI have it; REQUIRE_FFPROBE=1 makes it a failure).
func ffprobe(t *testing.T, args ...string) []byte {
	t.Helper()
	if _, err := exec.LookPath("ffprobe"); err != nil {
		if os.Getenv("REQUIRE_FFPROBE") == "1" {
			t.Fatal("ffprobe not found")
		}
		t.Skip("ffprobe not found")
	}
	out, err := exec.Command("ffprobe", args...).CombinedOutput()
	if err != nil {
		t.Fatalf("ffprobe: %v\n%s", err, out)
	}
	return out
}

func vp8Key(w, h int) []byte {
	part := 20
	tag := uint32(part)<<5 | 1<<4
	b := []byte{byte(tag), byte(tag >> 8), byte(tag >> 16), 0x9d, 0x01, 0x2a, byte(w), byte(w >> 8), byte(h), byte(h >> 8)}
	return append(b, make([]byte, part)...)
}

func vp8Inter() []byte {
	tag := uint32(10)<<5 | 1<<4 | 1
	return append([]byte{byte(tag), byte(tag >> 8), byte(tag >> 16)}, make([]byte, 10)...)
}

// An Opus packet: TOC for CELT fullband 20 ms, mono, one frame
var opus = []byte{0xfc, 0xff, 0xfe}

func TestWriterOutputReadsBackWithFFprobe(t *testing.T) {
	path := filepath.Join(t.TempDir(), "c-000000.webm")
	w, err := Create(path, 3440, 1440, true)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(path + PartSuffix); err != nil {
		t.Fatal("no .part while writing")
	}
	// 1 s: video at 30 fps (keyframe first), audio every 20 ms, interleaved
	for i := 0; i < 50; i++ {
		ms := int64(i * 20)
		for v := 0; v < 30; v++ {
			vms := int64(v) * 1000 / 30
			if vms >= ms && vms < ms+20 {
				data := vp8Inter()
				if v == 0 {
					data = vp8Key(3440, 1440)
				}
				if err := w.WriteVideo(v == 0, vms, data); err != nil {
					t.Fatal(err)
				}
			}
		}
		if err := w.WriteAudio(ms, opus); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(path + PartSuffix); !os.IsNotExist(err) {
		t.Fatal(".part left after close")
	}

	var probe struct {
		Streams []struct {
			CodecName string `json:"codec_name"`
			Width     int    `json:"width"`
			Height    int    `json:"height"`
			Channels  int    `json:"channels"`
			Rate      string `json:"sample_rate"`
		} `json:"streams"`
		Packets []struct {
			Stream int    `json:"stream_index"`
			Pts    string `json:"pts_time"`
			Flags  string `json:"flags"`
		} `json:"packets"`
		Format struct {
			Name string `json:"format_name"`
		} `json:"format"`
	}
	out := ffprobe(t, "-v", "error", "-show_streams", "-show_packets", "-show_format", "-of", "json", path)
	if err := json.Unmarshal(out, &probe); err != nil {
		t.Fatal(err)
	}
	if probe.Format.Name != "matroska,webm" || len(probe.Streams) != 2 {
		t.Fatalf("format %q, %d streams", probe.Format.Name, len(probe.Streams))
	}
	v, a := probe.Streams[0], probe.Streams[1]
	if v.CodecName != "vp8" || v.Width != 3440 || v.Height != 1440 {
		t.Fatalf("video stream %+v", v)
	}
	if a.CodecName != "opus" || a.Channels != 2 || a.Rate != "48000" {
		t.Fatalf("audio stream %+v", a)
	}
	var vPts, aPts []string
	for _, p := range probe.Packets {
		if p.Stream == 0 {
			vPts = append(vPts, p.Pts)
		} else {
			aPts = append(aPts, p.Pts)
		}
	}
	if len(vPts) != 30 || vPts[0] != "0.000000" || vPts[1] != "0.033000" || vPts[29] != "0.966000" {
		t.Fatalf("video pts %v", vPts)
	}
	if probe.Packets[0].Flags[0] != 'K' {
		t.Fatalf("first packet flags %q", probe.Packets[0].Flags)
	}
	if len(aPts) != 50 || aPts[0] != "0.000000" || aPts[49] != "0.980000" {
		t.Fatalf("audio pts %v", aPts)
	}
}

func TestWriterVideoOnly(t *testing.T) {
	path := filepath.Join(t.TempDir(), "v.webm")
	w, err := Create(path, 640, 360, false)
	if err != nil {
		t.Fatal(err)
	}
	if err := w.WriteVideo(true, 0, vp8Key(640, 360)); err != nil {
		t.Fatal(err)
	}
	if err := w.WriteAudio(0, opus); err != nil { // ignored without a track
		t.Fatal(err)
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	out := ffprobe(t, "-v", "error", "-show_entries", "stream=codec_name", "-of", "csv=p=0", path)
	if string(out) != "vp8\n" {
		t.Fatalf("streams %q", out)
	}
}

func TestWriterReportsAWriteError(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "x.webm")
	w, err := Create(path, 640, 360, true)
	if err != nil {
		t.Fatal(err)
	}
	// Break the file under the writer: later writes fail, and the error
	// comes back instead of blocking the writer
	_ = w.file.f.Close()
	for i := 0; i < 100; i++ {
		_ = w.WriteVideo(i == 0, int64(i*33), vp8Key(640, 360))
		_ = w.WriteAudio(int64(i*33), opus)
	}
	if err := w.Close(); err == nil {
		t.Fatal("no error from Close")
	}
	if _, err := os.Stat(path); !os.IsNotExist(err) {
		t.Fatal("a failed chunk was renamed into place")
	}
}

// A chunk file is never overwritten, finished or still being written.
func TestCreateNeverOverwrites(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "c-000000.webm")
	w, err := Create(path, 640, 360, false)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := Create(path, 640, 360, false); !errors.Is(err, os.ErrExist) {
		t.Fatalf("second create while writing: %v", err)
	}
	if err := w.WriteVideo(true, 0, vp8Key(640, 360)); err != nil {
		t.Fatal(err)
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	before, _ := os.ReadFile(path)
	if _, err := Create(path, 640, 360, false); !errors.Is(err, os.ErrExist) {
		t.Fatalf("create over a finished chunk: %v", err)
	}
	after, _ := os.ReadFile(path)
	if len(before) == 0 || string(before) != string(after) {
		t.Fatal("the finished chunk changed")
	}
}
