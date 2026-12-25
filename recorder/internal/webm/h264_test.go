package webm

import (
	"encoding/binary"
	"encoding/json"
	"log/slog"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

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

func TestH264WriterOutputReadsBackWithFFprobe(t *testing.T) {
	// libx264 baseline 1920x1080 parameter sets; the slices aren't decoded
	sps := []byte{0x67, 0x42, 0xc0, 0x28, 0xd9, 0x00, 0x78, 0x02, 0x27, 0xe5, 0xc0, 0x44, 0x00, 0x00, 0x03, 0x00,
		0x04, 0x00, 0x00, 0x03, 0x00, 0xf0, 0x3c, 0x60, 0xc9, 0x20}
	pps := []byte{0x68, 0xcb, 0x83, 0xcb, 0x20}
	avcC := append([]byte{1, sps[1], sps[2], sps[3], 0xff, 0xe1, 0, byte(len(sps))}, sps...)
	avcC = append(append(avcC, 1, 0, byte(len(pps))), pps...)
	nal := func(n []byte) []byte { return append(binary.BigEndian.AppendUint32(nil, uint32(len(n))), n...) }

	path := filepath.Join(t.TempDir(), "c-000001.mkv")
	w, err := CreateH264(path, 1920, 1080, avcC, true, []byte{0x11, 0x90}, slog.Default())
	if err != nil {
		t.Fatal(err)
	}
	for i := range 30 {
		data := nal([]byte{0x41, 0x9a, 0x02})
		if i%10 == 0 {
			data = append(append(nal(sps), nal(pps)...), nal([]byte{0x65, 0x88, 0x84})...)
		}
		if err := w.WriteVideo(i%10 == 0, int64(i*33), data); err != nil {
			t.Fatal(err)
		}
		if err := w.WriteAudio(int64(i*21), []byte{0x21, 0x10, 0x00, 0x00, 0x00, 0x1c}); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	var probe struct {
		Streams []struct {
			CodecName string `json:"codec_name"`
			Profile   string `json:"profile"`
			Width     int    `json:"width"`
			Height    int    `json:"height"`
			Channels  int    `json:"channels"`
			Rate      string `json:"sample_rate"`
		} `json:"streams"`
		Format struct {
			FormatName string `json:"format_name"`
		} `json:"format"`
	}
	out := ffprobe(t, "-v", "fatal", "-show_streams", "-show_format", "-of", "json", path)
	if err := json.Unmarshal(out, &probe); err != nil {
		t.Fatalf("%v: %s", err, out)
	}
	if len(probe.Streams) != 2 || probe.Format.FormatName != "matroska,webm" {
		t.Fatalf("probe %s", out)
	}
	v, a := probe.Streams[0], probe.Streams[1]
	if v.CodecName != "h264" || v.Width != 1920 || v.Height != 1080 || v.Profile != "Constrained Baseline" {
		t.Fatalf("video %+v", v)
	}
	if a.CodecName != "aac" || a.Channels != 2 || a.Rate != "48000" || a.Profile != "LC" {
		t.Fatalf("audio %+v", a)
	}
}
