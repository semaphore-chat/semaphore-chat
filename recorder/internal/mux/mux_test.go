package mux

import (
	"errors"
	"sort"
	"testing"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/clock"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/framer"
)

const ntpToUnixSeconds = 2_208_988_800

func ntpOf(unixNs int64) uint64 {
	ns := unixNs + ntpToUnixSeconds*int64(time.Second)
	sec := uint64(ns / int64(time.Second))
	frac := (uint64(ns%int64(time.Second)) << 32) / uint64(time.Second)
	return sec<<32 | frac
}

func keyframe(w, h int) []byte {
	part := 20
	tag := uint32(part)<<5 | 1<<4
	b := []byte{byte(tag), byte(tag >> 8), byte(tag >> 16), 0x9d, 0x01, 0x2a, byte(w), byte(w >> 8), byte(h), byte(h >> 8)}
	return append(b, make([]byte, part)...)
}

func interframe() []byte {
	part := 10
	tag := uint32(part)<<5 | 1<<4 | 1
	return append([]byte{byte(tag), byte(tag >> 8), byte(tag >> 16)}, make([]byte, part)...)
}

func truncated() []byte {
	part := 5000
	tag := uint32(part)<<5 | 1<<4 | 1
	return append([]byte{byte(tag), byte(tag >> 8), byte(tag >> 16)}, make([]byte, 100)...)
}

type write struct {
	chunk int
	kind  Kind
	key   bool
	ms    int64
}

type rec struct {
	opened []Chunk
	closed []Chunk
	writes []write
	asks   []string
}

type fakeWriter struct {
	r     *rec
	index int
}

func (w *fakeWriter) WriteVideo(key bool, ms int64, _ []byte) error {
	w.r.writes = append(w.r.writes, write{w.index, Video, key, ms})
	return nil
}

func (w *fakeWriter) WriteAudio(ms int64, _ []byte) error {
	w.r.writes = append(w.r.writes, write{w.index, Audio, false, ms})
	return nil
}

func (w *fakeWriter) Close() error { return nil }

func newMux(cfg Config) (*Mux, *rec) {
	r := &rec{}
	m := New(cfg, Hooks{
		Open: func(c Chunk) (Writer, error) {
			r.opened = append(r.opened, c)
			return &fakeWriter{r: r, index: c.Index}, nil
		},
		Closed:   func(c Chunk) { r.closed = append(r.closed, c) },
		Keyframe: func(reason string) { r.asks = append(r.asks, reason) },
	})
	return m, r
}

var t0 = time.Date(2026, 12, 5, 12, 0, 0, 0, time.UTC)

// frameNs is video frame i's sender time: 30 fps, 3000 ticks a frame.
func frameNs(i int) int64 { return t0.UnixNano() + int64(i)*int64(time.Second)/30 }

type event struct {
	at   time.Time
	kind Kind
	f    framer.Frame
}

func TestSenderReportsPutBothTracksOnOneTimeline(t *testing.T) {
	m, r := newMux(DefaultConfig(20 * time.Second))
	m.AddTrack(Video, 90000)
	m.AddTrack(Audio, 48000)
	vBase, aBase := uint32(0xffff_f000), uint32(500_000) // video RTP time wraps
	var evs []event
	for i := 0; i < 60; i++ { // 2 s of video, arriving 30 ms after capture
		data := interframe()
		if i == 0 {
			data = keyframe(3440, 1440)
		}
		evs = append(evs, event{time.Unix(0, frameNs(i)).Add(30 * time.Millisecond), Video,
			framer.Frame{Timestamp: vBase + uint32(i*3000), Data: data}})
	}
	// Audio starts 0.5 s before the video and arrives in 100 ms bursts
	for j := -25; j < 100; j++ {
		sent := t0.Add(time.Duration(j) * 20 * time.Millisecond)
		burst := sent.Truncate(100 * time.Millisecond).Add(100 * time.Millisecond)
		evs = append(evs, event{burst, Audio, framer.Frame{Timestamp: aBase + uint32(j*960), Data: []byte{0xfc}}})
	}
	sort.SliceStable(evs, func(a, b int) bool { return evs[a].at.Before(evs[b].at) })
	for _, e := range evs {
		m.Frame(e.kind, e.f, e.at)
	}
	if len(r.opened) != 0 {
		t.Fatal("wrote before the sender reports")
	}
	// The reports map each clock to the sender's: video frame 10, audio packet 5
	m.SenderReport(Video, vBase+30000, ntpOf(frameNs(10)))
	if len(r.opened) != 0 {
		t.Fatal("wrote before the audio report")
	}
	m.SenderReport(Audio, aBase+5*960, ntpOf(t0.Add(100*time.Millisecond).UnixNano()))
	if err := m.Close(); err != nil {
		t.Fatal(err)
	}

	if len(r.opened) != 1 || r.opened[0].Sync != clock.SyncReport || !r.opened[0].HasAudio {
		t.Fatalf("opened %+v", r.opened)
	}
	if d := r.opened[0].StartNs - t0.UnixNano(); d < -1 || d > 1 {
		t.Fatalf("chunk starts %d ns off the first keyframe", d)
	}
	var video, audio []int64
	last := int64(-1)
	for _, w := range r.writes {
		if w.ms < last {
			t.Fatalf("written out of order: %d after %d", w.ms, last)
		}
		last = w.ms
		if w.kind == Video {
			video = append(video, w.ms)
		} else {
			audio = append(audio, w.ms)
		}
	}
	if len(video) != 60 || video[30] != 1000 || video[59] != 1967 {
		t.Fatalf("video at %v", video)
	}
	// Audio before the first keyframe is dropped; the rest lines up with it
	if len(audio) != 100 || audio[0] != 0 || audio[50] != 1000 {
		t.Fatalf("audio at %v", audio)
	}
	if len(r.closed) != 1 || (time.Duration(r.closed[0].EndNs-r.closed[0].StartNs)-2*time.Second).Abs() > time.Microsecond {
		t.Fatalf("closed %+v", r.closed)
	}
}

// videoOnly feeds frames (keyframe at the given indexes and sizes) at 30 fps,
// anchored by a report at frame 0.
func videoOnly(t *testing.T, cfg Config, n int, frame func(i int) []byte) *rec {
	t.Helper()
	m, r := newMux(cfg)
	m.AddTrack(Video, 90000)
	for i := 0; i < n; i++ {
		at := time.Unix(0, frameNs(i))
		f := framer.Frame{Timestamp: uint32(i * 3000), Data: frame(i)}
		if i == 0 {
			m.Frame(Video, f, at)
			m.SenderReport(Video, 0, ntpOf(frameNs(0)))
			continue
		}
		m.Frame(Video, f, at)
	}
	if err := m.Close(); err != nil {
		t.Fatal(err)
	}
	return r
}

func TestRolloverOnKeyframeAndSizeChange(t *testing.T) {
	cfg := DefaultConfig(time.Second)
	cfg.KeyframeWait = 200 * time.Millisecond
	r := videoOnly(t, cfg, 70, func(i int) []byte {
		switch i {
		case 0, 40, 45:
			return keyframe(3440, 1440)
		case 50:
			return keyframe(1720, 720) // a simulcast layer switch
		}
		return interframe()
	})
	// Chunk 0: no keyframe at 1 s, so one is asked for at 1.2 s (frame 36);
	// the keyframe at frame 45 is too early for a new chunk; frame 50 changes size
	if len(r.opened) != 3 {
		t.Fatalf("opened %d chunks: %+v", len(r.opened), r.opened)
	}
	if r.opened[1].StartNs != frameNs(40) || r.opened[2].StartNs != frameNs(50) {
		t.Fatalf("chunk starts %d %d", r.opened[1].StartNs-t0.UnixNano(), r.opened[2].StartNs-t0.UnixNano())
	}
	if r.opened[2].Width != 1720 || r.opened[2].Height != 720 {
		t.Fatalf("chunk 2 size %dx%d", r.opened[2].Width, r.opened[2].Height)
	}
	for i, c := range r.closed[:2] {
		if c.EndNs != r.opened[i+1].StartNs {
			t.Fatalf("chunk %d ends at %d, next starts at %d", i, c.EndNs, r.opened[i+1].StartNs)
		}
	}
	if len(r.asks) != 1 || r.asks[0] != "chunk length" {
		t.Fatalf("keyframe requests %v", r.asks)
	}
	// Each chunk's first write is its keyframe at 0 ms
	seen := map[int]bool{}
	for _, w := range r.writes {
		if !seen[w.chunk] {
			seen[w.chunk] = true
			if !w.key || w.ms != 0 {
				t.Fatalf("chunk %d starts with %+v", w.chunk, w)
			}
		}
	}
}

func TestTruncatedFrameIsDroppedUntilTheNextKeyframe(t *testing.T) {
	r := videoOnly(t, DefaultConfig(time.Minute), 15, func(i int) []byte {
		switch i {
		case 0, 10:
			return keyframe(3440, 1440)
		case 5:
			return truncated()
		}
		return interframe()
	})
	var written []int64
	for _, w := range r.writes {
		written = append(written, w.ms)
	}
	// Frames 5 (truncated) to 9 (depend on it) are dropped
	if len(written) != 10 || written[4] != 133 || written[5] != 333 {
		t.Fatalf("written at %v", written)
	}
	if len(r.asks) != 1 || r.asks[0] != "invalid frame" {
		t.Fatalf("keyframe requests %v", r.asks)
	}
	if r.closed[0].DroppedFrames != 5 {
		t.Fatalf("dropped %d", r.closed[0].DroppedFrames)
	}
}

func TestLossWaitsForTheNextKeyframe(t *testing.T) {
	m, r := newMux(DefaultConfig(time.Minute))
	m.AddTrack(Video, 90000)
	for i := 0; i < 15; i++ {
		f := framer.Frame{Timestamp: uint32(i * 3000), Data: interframe()}
		if i == 0 || i == 12 {
			f.Data = keyframe(3440, 1440)
		}
		if i == 6 {
			f.Lost = 3
		}
		m.Frame(Video, f, time.Unix(0, frameNs(i)))
		if i == 0 {
			m.SenderReport(Video, 0, ntpOf(frameNs(0)))
		}
	}
	if err := m.Close(); err != nil {
		t.Fatal(err)
	}
	if len(r.writes) != 9 || r.closed[0].DroppedFrames != 6 || len(r.asks) != 1 || r.asks[0] != "loss" {
		t.Fatalf("writes %d dropped %d asks %v", len(r.writes), r.closed[0].DroppedFrames, r.asks)
	}
}

func TestFallsBackToArrivalTimeWithoutAReport(t *testing.T) {
	m, r := newMux(DefaultConfig(time.Minute))
	m.AddTrack(Video, 90000)
	m.AddTrack(Audio, 48000)
	start := time.Unix(1000, 0)
	feed := func(from, to int) {
		for i := from; i < to; i++ { // 10 fps video, audio every 20 ms
			at := start.Add(time.Duration(i) * 20 * time.Millisecond)
			m.Frame(Audio, framer.Frame{Timestamp: uint32(i * 960), Data: []byte{0xfc}}, at)
			if i%5 == 0 {
				data := interframe()
				if i == 0 {
					data = keyframe(640, 360)
				}
				m.Frame(Video, framer.Frame{Timestamp: uint32(i / 5 * 9000), Data: data}, at.Add(5*time.Millisecond))
			}
		}
	}
	feed(0, 50)
	// Video has a report, audio never gets one
	m.SenderReport(Video, 0, ntpOf(time.Unix(5000, 0).UnixNano()))
	m.Tick(start.Add(10 * time.Second))
	if len(r.opened) != 0 {
		t.Fatal("gave up on the report too early")
	}
	m.Tick(start.Add(15 * time.Second))
	feed(50, 100)
	if err := m.Close(); err != nil {
		t.Fatal(err)
	}
	if len(r.opened) != 1 || r.opened[0].Sync != clock.SyncArrival {
		t.Fatalf("opened %+v", r.opened)
	}
	// Both on the arrival clock: video frame k (5 ms after audio packet 5k)
	if d := r.opened[0].StartNs - start.Add(5*time.Millisecond).UnixNano(); d != 0 {
		t.Fatalf("start off by %d", d)
	}
	var audio []int64
	for _, w := range r.writes {
		if w.kind == Audio {
			audio = append(audio, w.ms)
		}
	}
	// Audio packet 1 (20 ms) is the first at or after the keyframe (5 ms)
	if len(audio) != 99 || audio[0] != 15 {
		t.Fatalf("audio %v", audio[:5])
	}
}

// A loss asks for a keyframe on the very frame that reports it, and keeps
// asking (rate-limited) while the keyframe doesn't come, e.g. a lost PLI.
func TestLossAsksForAKeyframeAtOnceAndRepeats(t *testing.T) {
	var asks []int // frame index of each request
	i := 0
	m := New(DefaultConfig(time.Minute), Hooks{
		Open:     func(c Chunk) (Writer, error) { return &fakeWriter{r: &rec{}, index: c.Index}, nil },
		Keyframe: func(reason string) { asks = append(asks, i) },
	})
	m.AddTrack(Video, 90000)
	for ; i < 75; i++ { // 2.5 s at 30 fps; the keyframe comes back at frame 70
		f := framer.Frame{Timestamp: uint32(i * 3000), Data: interframe()}
		if i == 0 || i == 70 {
			f.Data = keyframe(3440, 1440)
		}
		if i == 10 {
			f.Lost = 1
		}
		m.Frame(Video, f, time.Unix(0, frameNs(i)))
		if i == 0 {
			m.SenderReport(Video, 0, ntpOf(frameNs(0)))
		}
	}
	if err := m.Close(); err != nil {
		t.Fatal(err)
	}
	// At once (frame 10), then every 500 ms (15 frames) until the keyframe
	want := []int{10, 25, 40, 55}
	if len(asks) != len(want) {
		t.Fatalf("keyframe requests at frames %v, want %v", asks, want)
	}
	for k := range want {
		if asks[k] != want[k] {
			t.Fatalf("keyframe requests at frames %v, want %v", asks, want)
		}
	}
}

type failingWriter struct {
	writes, failWriteAt int // fail the write with this index (-1 = never)
	failClose           bool
	closed              bool
}

func (w *failingWriter) WriteVideo(bool, int64, []byte) error {
	w.writes++
	if w.writes-1 == w.failWriteAt {
		return errors.New("disk full")
	}
	return nil
}

func (w *failingWriter) WriteAudio(int64, []byte) error { return nil }

func (w *failingWriter) Close() error {
	w.closed = true
	if w.failClose {
		return errors.New("close failed")
	}
	return nil
}

func feedVideo(m *Mux, n int, frame func(i int) []byte) {
	for i := 0; i < n; i++ {
		m.Frame(Video, framer.Frame{Timestamp: uint32(i * 3000), Data: frame(i)}, time.Unix(0, frameNs(i)))
		if i == 0 {
			m.SenderReport(Video, 0, ntpOf(frameNs(0)))
		}
	}
}

// A write error stops the mux, and the open chunk is still closed (its file
// and writer released) but not reported.
func TestWriteErrorStillClosesTheChunk(t *testing.T) {
	var writers []*failingWriter
	closed := 0
	m := New(DefaultConfig(time.Minute), Hooks{
		Open: func(Chunk) (Writer, error) {
			w := &failingWriter{failWriteAt: 5}
			writers = append(writers, w)
			return w, nil
		},
		Closed: func(Chunk) { closed++ },
	})
	m.AddTrack(Video, 90000)
	feedVideo(m, 20, func(i int) []byte {
		if i == 0 {
			return keyframe(640, 360)
		}
		return interframe()
	})
	if err := m.Close(); err == nil {
		t.Fatal("no error")
	}
	if len(writers) != 1 || !writers[0].closed || writers[0].writes != 6 || closed != 0 {
		t.Fatalf("writers %d, closed %v, writes %d, reported %d", len(writers), writers[0].closed, writers[0].writes, closed)
	}
}

// When closing a chunk fails at a rollover, no next chunk is opened.
func TestFailedCloseDoesNotOpenAnotherChunk(t *testing.T) {
	var writers []*failingWriter
	m := New(DefaultConfig(time.Second), Hooks{
		Open: func(Chunk) (Writer, error) {
			w := &failingWriter{failWriteAt: -1, failClose: true}
			writers = append(writers, w)
			return w, nil
		},
	})
	m.AddTrack(Video, 90000)
	feedVideo(m, 60, func(i int) []byte {
		if i%30 == 0 {
			return keyframe(640, 360)
		}
		return interframe()
	})
	if err := m.Close(); err == nil {
		t.Fatal("no error")
	}
	if len(writers) != 1 || !writers[0].closed {
		t.Fatalf("opened %d chunks", len(writers))
	}
}

// Past its length with no keyframe, a chunk asks for one again every 2 s
// (a PLI can be lost, throttled, or swallowed by the rate limit).
func TestChunkLengthKeyframeRequestRepeats(t *testing.T) {
	var asks []int
	i := 0
	cfg := DefaultConfig(time.Second)
	cfg.KeyframeWait = 200 * time.Millisecond
	m := New(cfg, Hooks{
		Open:     func(c Chunk) (Writer, error) { return &fakeWriter{r: &rec{}, index: c.Index}, nil },
		Keyframe: func(reason string) { asks = append(asks, i) },
	})
	m.AddTrack(Video, 90000)
	for ; i < 180; i++ { // 6 s, keyframe only at the start
		data := interframe()
		if i == 0 {
			data = keyframe(640, 360)
		}
		m.Frame(Video, framer.Frame{Timestamp: uint32(i * 3000), Data: data}, time.Unix(0, frameNs(i)))
		if i == 0 {
			m.SenderReport(Video, 0, ntpOf(frameNs(0)))
		}
	}
	// 1.2 s, then every 2 s: frames 36, 96, 156
	if want := []int{36, 96, 156}; len(asks) != 3 || asks[0] != want[0] || asks[1] != want[1] || asks[2] != want[2] {
		t.Fatalf("requests at frames %v, want %v", asks, want)
	}
}
