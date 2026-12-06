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
	"strings"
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

// needFFmpeg returns the ffmpeg the tests make and decode Opus with, and
// skips without it (CI and the test image have it; REQUIRE_FFPROBE=1 makes
// it a failure).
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

// encoderFFmpeg is the encoder binary under test: the image's minimal build
// (RECORDER_TEST_AAC_FFMPEG, set in the test image), since the encoder's
// delay is that build's. Without it, the system ffmpeg stands in, except
// where REQUIRE_FFPROBE=1.
func encoderFFmpeg(t *testing.T, system string) string {
	t.Helper()
	if p := os.Getenv("RECORDER_TEST_AAC_FFMPEG"); p != "" {
		return p
	}
	if os.Getenv("REQUIRE_FFPROBE") == "1" {
		t.Fatal("RECORDER_TEST_AAC_FFMPEG is not set: the test image has the minimal ffmpeg")
	}
	t.Log("RECORDER_TEST_AAC_FFMPEG not set: testing the system ffmpeg's encoder")
	return system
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

// beepOpus is 1.5 s of 20 ms Opus packets: silence, then a 1 kHz beep from
// 0.5 s.
func beepOpus(t *testing.T, ffmpeg string) (packets [][]byte, preSkip int) {
	t.Helper()
	src := filepath.Join(t.TempDir(), "in.ogg")
	if out, err := exec.Command(ffmpeg, "-v", "error", "-f", "lavfi", "-i",
		"aevalsrc=if(gte(t\\,0.5)\\,0.5*sin(2*PI*1000*t)\\,0):s=48000:d=1.5",
		"-c:a", "libopus", "-b:a", "96k", "-frame_duration", "20", src).CombinedOutput(); err != nil {
		if os.Getenv("REQUIRE_FFPROBE") == "1" {
			t.Fatalf("no libopus encoder: %v %s", err, out)
		}
		t.Skipf("no libopus encoder here: %v %s", err, out)
	}
	raw, err := os.ReadFile(src)
	if err != nil {
		t.Fatal(err)
	}
	return oggPackets(t, raw)
}

const base = uint32(0xffff_0000) // wraps during the tests

// encode pushes the packets (packet i at RTP time base+960*i+shift(i),
// skipping those shift returns -1 for) and returns the AAC frames.
func encode(t *testing.T, encoder string, packets [][]byte, shift func(i int) int64) []Output {
	t.Helper()
	var (
		mu  sync.Mutex
		out []Output
	)
	e := New(Config{FFmpeg: encoder, Log: slog.New(slog.NewTextHandler(io.Discard, nil)),
		Emit: func(o Output) { mu.Lock(); out = append(out, o); mu.Unlock() }})
	at := time.Now()
	for i, p := range packets {
		d := shift(i)
		if d < 0 {
			continue
		}
		e.Push(base+uint32(int64(i*960)+d), p, at.Add(time.Duration(i)*20*time.Millisecond)) //nolint:gosec // test
	}
	e.Close()
	mu.Lock()
	defer mu.Unlock()
	for k, o := range out {
		if want := base - EncoderDelay + uint32(k*FrameSamples); o.Timestamp != want { //nolint:gosec // test
			t.Fatalf("frame %d at %d, want %d (the encoder restarted?)", k, o.Timestamp, want)
		}
	}
	return out
}

// firstLoud decodes the frames (as ADTS) and returns the first loud
// sample's index (sample s is RTP time base-EncoderDelay+s).
func firstLoud(t *testing.T, ffmpeg string, out []Output) int {
	t.Helper()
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
	for i := 0; i+1 < len(pcm); i += 2 {
		if math.Abs(float64(int16(binary.LittleEndian.Uint16(pcm[i:])))) > 3000 { //nolint:gosec // PCM
			return i / 2
		}
	}
	return -1
}

// TestEncoderTiming encodes real Opus (a 1 kHz beep at 0.5 s over silence)
// pushed as RTP with a 200 ms hole before the beep, and checks that the AAC
// frames' timestamps put the beep where it was: the hole is filled, and the
// encoder's delay is accounted for.
func TestEncoderTiming(t *testing.T) {
	ffmpeg := needFFmpeg(t)
	enc := encoderFFmpeg(t, ffmpeg)
	packets, preSkip := beepOpus(t, ffmpeg)
	out := encode(t, enc, packets, func(i int) int64 {
		if i >= 10 && i < 20 { // 200-400 ms lost
			return -1
		}
		return 0
	})
	if len(out) < 60 {
		t.Fatalf("%d AAC frames", len(out))
	}
	// The beep was at base+24000 plus the Opus encoder's own delay (pre-skip)
	first, want := firstLoud(t, ffmpeg, out), EncoderDelay+24000+preSkip
	if first < 0 || math.Abs(float64(first-want)) > 48 { // 1 ms
		t.Fatalf("beep at sample %d, want %d (pre-skip %d)", first, want, preSkip)
	}
	t.Logf("%s: beep at %d, want %d: %+.2f ms", enc, first, want, float64(first-want)/48)
}

// TestEncoderLongGap: a 30 s hole (a muted share) is filled with silence
// without overflowing the input queue, so the encoder doesn't restart and
// the beep after the hole is 30 s later, in time.
func TestEncoderLongGap(t *testing.T) {
	ffmpeg := needFFmpeg(t)
	enc := encoderFFmpeg(t, ffmpeg)
	packets, preSkip := beepOpus(t, ffmpeg)
	const hole = 30 * 48000
	out := encode(t, enc, packets, func(i int) int64 {
		if i >= 10 { // after 200 ms, everything comes 30 s later
			return hole
		}
		return 0
	})
	if n := len(out); n < (hole+72000)/FrameSamples {
		t.Fatalf("%d AAC frames", n)
	}
	first, want := firstLoud(t, ffmpeg, out), EncoderDelay+24000+preSkip+hole
	if first < 0 || math.Abs(float64(first-want)) > 48 {
		t.Fatalf("beep at sample %d, want %d", first, want)
	}
}

// TestEncoderBackoff: an encoder that can't start is retried after 1, 2,
// 4 s... (input arrival time), not at every packet, and the audio in
// between is dropped.
func TestEncoderBackoff(t *testing.T) {
	var logs bytes.Buffer
	var emitted int
	e := New(Config{FFmpeg: filepath.Join(t.TempDir(), "no-ffmpeg"), Log: slog.New(slog.NewTextHandler(&logs, nil)),
		Emit: func(Output) { emitted++ }})
	at := time.Now()
	for i := range 500 { // 10 s
		e.Push(uint32(i*960), []byte{31 << 3, 0xff, 0xfe}, at.Add(time.Duration(i)*20*time.Millisecond)) //nolint:gosec // test
	}
	e.Close()
	// Tries at 0, 1, 3 and 7 s
	if n := strings.Count(logs.String(), "could not start the AAC encoder"); n != 4 {
		t.Fatalf("%d tries:\n%s", n, logs.String())
	}
	if emitted != 0 {
		t.Fatalf("%d frames", emitted)
	}
	var b Encoder
	b.cfg.Log = slog.New(slog.NewTextHandler(io.Discard, nil))
	for range 10 {
		b.failed(at, "x", nil)
	}
	if b.backoff != maxBackoff {
		t.Fatalf("backoff %v", b.backoff)
	}
	b.startedAt = at
	b.failed(at.Add(2*stableAfter), "x", nil) // it had run fine: start over
	if b.backoff != minBackoff {
		t.Fatalf("backoff after a good run %v", b.backoff)
	}
}
