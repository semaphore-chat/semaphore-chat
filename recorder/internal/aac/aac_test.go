package aac

import (
	"bytes"
	"encoding/binary"
	"io"
	"log/slog"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"sync"
	"testing"
	"time"
)

func TestOpusSamples(t *testing.T) {
	for _, c := range []struct {
		p    []byte
		want int
	}{
		{[]byte{31 << 3}, 960},       // CELT 20 ms
		{[]byte{28 << 3}, 120},       // CELT 2.5 ms
		{[]byte{1 << 3}, 960},        // SILK 20 ms
		{[]byte{3 << 3}, 2880},       // SILK 60 ms
		{[]byte{13 << 3}, 960},       // hybrid 20 ms
		{[]byte{31<<3 | 1}, 1920},    // two frames
		{[]byte{31<<3 | 3, 3}, 2880}, // three frames
		{[]byte{3<<3 | 3, 3}, 0},     // 180 ms: too long
		{[]byte{31<<3 | 3}, 0},       // missing frame count
		{nil, 0},
	} {
		if got := OpusSamples(c.p); got != c.want {
			t.Errorf("%x: %d samples, want %d", c.p, got, c.want)
		}
	}
}

func TestSilenceFramesCoverAGap(t *testing.T) {
	var n int64
	for _, f := range silenceFrames(960*3 + 480 + 120 + 50) {
		if OpusSamples(f.packet) != int(f.samples) {
			t.Fatalf("frame %x says %d samples", f.packet, f.samples)
		}
		n += f.samples
	}
	if n != 960*3+480+120 {
		t.Fatalf("covered %d samples", n)
	}
}

func TestOggCRC(t *testing.T) {
	// The Ogg CRC (polynomial 0x04c11db7, not reflected, no final xor)
	if got := oggCRC([]byte("123456789")); got != 0x89a1897f {
		t.Fatalf("crc %08x", got)
	}
}

// needFFmpeg skips without ffmpeg (CI and the test image have it;
// REQUIRE_FFPROBE=1 makes it a failure).
func needFFmpeg(t *testing.T) string {
	t.Helper()
	p, err := exec.LookPath("ffmpeg")
	if err != nil {
		if os.Getenv("REQUIRE_FFPROBE") == "1" {
			t.Fatal("ffmpeg not found")
		}
		t.Skip("ffmpeg not found")
	}
	return p
}

// oggPackets reads the packets of an Ogg file (one packet per page or
// spanning pages), and the OpusHead pre-skip.
func oggPackets(t *testing.T, b []byte) (packets [][]byte, preSkip int) {
	t.Helper()
	var cur []byte
	for len(b) >= 27 {
		if string(b[:4]) != "OggS" {
			t.Fatal("not an Ogg page")
		}
		nseg := int(b[26])
		lacing := b[27 : 27+nseg]
		body := b[27+nseg:]
		off := 0
		for _, l := range lacing {
			cur = append(cur, body[off:off+int(l)]...)
			off += int(l)
			if l < 255 {
				packets = append(packets, cur)
				cur = nil
			}
		}
		b = body[off:]
	}
	if len(packets) < 2 || !bytes.HasPrefix(packets[0], []byte("OpusHead")) {
		t.Fatal("no OpusHead")
	}
	return packets[2:], int(binary.LittleEndian.Uint16(packets[0][10:12]))
}

// TestEncoderTiming encodes real Opus (a 1 kHz beep at 0.5 s over silence)
// pushed as RTP with a 200 ms hole before the beep, and checks that the AAC
// frames' timestamps put the beep where it was: the hole is filled, and the
// encoder's delay is accounted for.
func TestEncoderTiming(t *testing.T) {
	ffmpeg := needFFmpeg(t)
	dir := t.TempDir()
	src := filepath.Join(dir, "in.ogg")
	if out, err := exec.Command(ffmpeg, "-v", "error", "-f", "lavfi", "-i",
		"aevalsrc=if(gte(t\\,0.5)\\,0.5*sin(2*PI*1000*t)\\,0):s=48000:d=1.5",
		"-c:a", "libopus", "-b:a", "96k", "-frame_duration", "20", src).CombinedOutput(); err != nil {
		t.Skipf("no libopus encoder here: %v %s", err, out)
	}
	raw, err := os.ReadFile(src)
	if err != nil {
		t.Fatal(err)
	}
	packets, preSkip := oggPackets(t, raw)

	var (
		mu  sync.Mutex
		out []Output
	)
	e := New(Config{FFmpeg: ffmpeg, Log: slog.New(slog.NewTextHandler(io.Discard, nil)),
		Emit: func(o Output) { mu.Lock(); out = append(out, o); mu.Unlock() }})
	const base = uint32(0xffff_0000) // wraps during the test
	at := time.Now()
	for i, p := range packets {
		if i >= 10 && i < 20 { // 200-400 ms lost
			continue
		}
		e.Push(base+uint32(i*960), p, at.Add(time.Duration(i)*20*time.Millisecond))
	}
	e.Close()

	mu.Lock()
	defer mu.Unlock()
	if len(out) < 60 {
		t.Fatalf("%d AAC frames", len(out))
	}
	for k, o := range out {
		if want := base - EncoderDelay + uint32(k*FrameSamples); o.Timestamp != want {
			t.Fatalf("frame %d at %d, want %d", k, o.Timestamp, want)
		}
	}
	// Decode the frames (as ADTS) and find the beep
	var adts []byte
	for _, o := range out {
		n := len(o.Data) + 7
		adts = append(adts, 0xff, 0xf1, 0x4c, 0x80|byte(n>>11), byte(n>>3), byte(n<<5)|0x1f, 0xfc)
		adts = append(adts, o.Data...)
	}
	cmd := exec.Command(ffmpeg, "-v", "error", "-f", "aac", "-i", "pipe:0", "-f", "s16le", "-ac", "1", "pipe:1")
	cmd.Stdin = bytes.NewReader(adts)
	pcm, err := cmd.Output()
	if err != nil {
		t.Fatal(err)
	}
	first := -1
	for i := 0; i+1 < len(pcm); i += 2 {
		if math.Abs(float64(int16(binary.LittleEndian.Uint16(pcm[i:])))) > 3000 {
			first = i / 2
			break
		}
	}
	// Decoded sample s is RTP time base-EncoderDelay+s; the beep was at
	// base+24000 plus the Opus encoder's own delay (pre-skip)
	want := EncoderDelay + 24000 + preSkip
	if first < 0 || math.Abs(float64(first-want)) > 48 { // 1 ms
		t.Fatalf("beep at sample %d, want %d (pre-skip %d)", first, want, preSkip)
	}
	t.Logf("beep at %d, want %d: %+.2f ms", first, want, float64(first-want)/48)
}
