// Package mux puts one sender's video and audio frames on one timeline and
// cuts it into chunks.
//
// The timeline is the sender's clock: each track's RTP time is mapped through
// its first RTCP sender report (clock.Mapping), which is how receivers
// lip-sync, so the A/V offset in a recording is the one viewers saw. Frames
// that arrive before a track's first report wait for it; if a report hasn't
// come for every track within Config.ReportWait, all tracks are mapped by
// arrival time instead (one clock either way, never a mix).
//
// Frames are written in timeline order. A chunk starts on a video keyframe
// and ends where the next one starts: on the first keyframe after
// Config.ChunkLength (asking the sender for one if none has come within
// Config.KeyframeWait of that), or at once on a keyframe of another size (a
// simulcast layer switch). Chunks don't overlap and leave no gap, so they
// join with a plain concat.
package mux

import (
	"errors"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/clock"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/framer"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/vp8"
)

// Kind is a track kind.
type Kind int

const (
	Video Kind = iota
	Audio
)

func (k Kind) String() string {
	if k == Video {
		return "video"
	}
	return "audio"
}

// Writer receives one chunk's frames, timestamps in milliseconds from the
// chunk's start.
type Writer interface {
	WriteVideo(key bool, ms int64, data []byte) error
	WriteAudio(ms int64, data []byte) error
	Close() error
}

// Chunk describes a chunk. StartNs and EndNs are Unix nanoseconds on the
// timeline (EndNs is set when it closes).
type Chunk struct {
	Index         int
	StartNs       int64
	EndNs         int64
	Width, Height int
	HasAudio      bool
	Sync          clock.Sync
	Frames        int
	AudioPackets  int
	DroppedFrames int
}

// Hooks connect the mux to its outputs.
type Hooks struct {
	// Open starts a chunk (Index and StartNs, size, HasAudio and Sync set).
	Open func(c Chunk) (Writer, error)
	// Closed reports a chunk after its writer closed.
	Closed func(c Chunk)
	// Keyframe asks the sender for a keyframe (rate-limited by the mux).
	Keyframe func(reason string)
}

// Config tunes the mux.
type Config struct {
	ChunkLength time.Duration
	// How long after ChunkLength to wait for a keyframe before asking.
	KeyframeWait time.Duration
	// How long to wait for every track's first sender report.
	ReportWait time.Duration
	// A track silent this long isn't waited for when interleaving.
	StaleTrack time.Duration
	// The longest a frame waits in the interleaving queue.
	MaxQueue time.Duration
}

// DefaultConfig is what the recorder runs with.
func DefaultConfig(chunk time.Duration) Config {
	return Config{
		ChunkLength:  chunk,
		KeyframeWait: 2 * time.Second,
		ReportWait:   15 * time.Second,
		StaleTrack:   time.Second,
		MaxQueue:     3 * time.Second,
	}
}

// While a chunk is past its length and no keyframe has come, the request
// for one is repeated this often (a PLI can be lost or throttled).
const lengthAskInterval = 2 * time.Second

// The least time between two keyframe requests. While frames are being
// dropped for want of a keyframe, the request is repeated at this pace (a
// PLI can be lost too), so a lost packet costs about a round trip of video,
// not the time to the sender's next natural keyframe.
const keyframeInterval = 500 * time.Millisecond

type item struct {
	ext     int64
	ns      int64
	data    []byte
	arrival time.Time
	frame   vp8.Frame
	lost    bool
}

type track struct {
	kind        Kind
	unwrap      clock.Unwrapper
	mapping     *clock.Mapping
	pending     []item // before the mapping is anchored
	queue       []item // on the timeline, waiting to be interleaved
	lastNs      int64
	lastArrival time.Time
}

// Mux is not safe for concurrent use: drive it from one goroutine.
type Mux struct {
	cfg   Config
	hooks Hooks

	tracks [2]*track
	first  time.Time // first frame's arrival
	now    time.Time
	sync   clock.Sync // set once every track is anchored, or on the fallback
	err    error

	cur     Writer
	chunk   Chunk
	index   int
	wantKey string // why frames are dropped until a keyframe ("" if not)
	// When the chunk-length keyframe was last asked for (timeline ns, 0 = not yet)
	lengthAskNs int64
	lastKeyAsk  time.Time
	lastVideoNs int64
	videoStepNs int64
	lastAudioNs int64
}

// New returns a mux.
func New(cfg Config, hooks Hooks) *Mux {
	return &Mux{cfg: cfg, hooks: hooks}
}

// Err returns the first writer error; the mux stops writing after one.
func (m *Mux) Err() error { return m.err }

// Sync returns how the timeline is anchored ("" until it is).
func (m *Mux) Sync() clock.Sync { return m.sync }

// Mapping returns a track's mapping (nil before AddTrack).
func (m *Mux) Mapping(k Kind) *clock.Mapping {
	if t := m.tracks[k]; t != nil {
		return t.mapping
	}
	return nil
}

// AddTrack starts a track with its RTP clock rate.
func (m *Mux) AddTrack(k Kind, clockRate uint32) {
	if m.tracks[k] != nil {
		return
	}
	m.tracks[k] = &track{kind: k, mapping: clock.NewMapping(clockRate)}
}

// SenderReport passes a track's RTCP sender report. It returns the report's
// disagreement with the anchored mapping (0 for the anchoring one).
func (m *Mux) SenderReport(k Kind, rtpTime uint32, ntp uint64) time.Duration {
	t := m.tracks[k]
	if t == nil || !t.unwrap.Started() || m.sync == clock.SyncArrival {
		return 0 // no media yet: the report's RTP time can't be placed
	}
	drift, first := t.mapping.OnSenderReport(t.unwrap.Peek(rtpTime), ntp)
	if first {
		m.place(t)
		m.update()
	}
	return drift
}

// Frame passes a track's frame with its receive time.
func (m *Mux) Frame(k Kind, f framer.Frame, arrival time.Time) {
	t := m.tracks[k]
	if t == nil || m.err != nil {
		return
	}
	if m.first.IsZero() {
		m.first = arrival
	}
	m.now = arrival
	it := item{ext: t.unwrap.Extend(f.Timestamp), data: f.Data, arrival: arrival, lost: f.Lost > 0}
	if k == Video {
		it.frame = vp8.Parse(f.Data)
	}
	t.lastArrival = arrival
	if m.sync == clock.SyncArrival && !t.mapping.Anchored() {
		t.mapping.AnchorArrival(it.ext, arrival)
	}
	if !t.mapping.Anchored() {
		t.pending = append(t.pending, it)
		// Keep at most ReportWait of it (a track whose report never comes)
		limit := int64(m.cfg.ReportWait.Seconds() * float64(t.mapping.ClockRate))
		for len(t.pending) > 1 && t.pending[len(t.pending)-1].ext-t.pending[0].ext > limit {
			t.pending = t.pending[1:]
		}
		return
	}
	it.ns = t.mapping.Time(it.ext)
	t.queue = append(t.queue, it)
	t.lastNs = it.ns
	m.update()
}

// Tick lets time pass: the report wait and the interleaving of a stale track.
func (m *Mux) Tick(now time.Time) {
	m.now = now
	if m.sync == "" && !m.first.IsZero() && now.Sub(m.first) >= m.cfg.ReportWait {
		m.fallBackToArrival()
	}
	m.update()
}

// Close writes what is queued and closes the open chunk.
func (m *Mux) Close() error {
	if m.sync != "" {
		m.drain(true)
	}
	// Close the open chunk even after an error, so its file and writer
	// are released (its Closed hook only runs if it closes cleanly)
	if m.cur != nil {
		end := max(m.lastVideoNs+max(m.videoStepNs, int64(time.Second/30)), m.lastAudioNs+int64(20*time.Millisecond))
		m.closeChunk(end)
	}
	return m.err
}

// place moves a newly anchored track's pending frames onto the timeline.
func (m *Mux) place(t *track) {
	for _, it := range t.pending {
		it.ns = t.mapping.Time(it.ext)
		t.queue = append(t.queue, it)
		t.lastNs = it.ns
	}
	t.pending = nil
}

func (m *Mux) fallBackToArrival() {
	m.sync = clock.SyncArrival
	for _, t := range m.tracks {
		if t == nil {
			continue
		}
		// Re-anchor every track (one clock for all), on its first frame
		all := append(t.queue, t.pending...)
		t.queue, t.pending = nil, nil
		t.mapping = clock.NewMapping(uint32(t.mapping.ClockRate))
		if len(all) > 0 {
			t.mapping.AnchorArrival(all[0].ext, all[0].arrival)
		}
		t.pending = all
		if t.mapping.Anchored() {
			m.place(t)
		}
	}
}

func (m *Mux) ready() bool {
	if m.sync != "" {
		return true
	}
	v := m.tracks[Video]
	if v == nil || !v.mapping.Anchored() {
		return false
	}
	if a := m.tracks[Audio]; a != nil && !a.mapping.Anchored() {
		return false
	}
	m.sync = clock.SyncReport
	return true
}

func (m *Mux) update() {
	if m.err == nil && m.ready() {
		m.drain(false)
	}
}

// drain writes queued frames in timeline order. A frame waits while another
// live track may still deliver something earlier.
func (m *Mux) drain(all bool) {
	for m.err == nil {
		var next *track
		for _, t := range m.tracks {
			if t != nil && len(t.queue) > 0 && (next == nil || t.queue[0].ns < next.queue[0].ns) {
				next = t
			}
		}
		if next == nil {
			return
		}
		head := next.queue[0]
		if !all && !m.mayWrite(next, head) {
			return
		}
		next.queue = next.queue[1:]
		m.write(next.kind, head)
	}
}

func (m *Mux) mayWrite(next *track, head item) bool {
	for _, t := range m.tracks {
		if t == nil || t == next || !t.mapping.Anchored() {
			continue
		}
		if m.now.Sub(t.lastArrival) > m.cfg.StaleTrack {
			continue // silent: don't wait for it
		}
		if t.lastNs < head.ns && time.Duration(next.lastNs-head.ns) < m.cfg.MaxQueue {
			return false
		}
	}
	return true
}

func (m *Mux) askKeyframe(reason string) {
	if !m.lastKeyAsk.IsZero() && m.now.Sub(m.lastKeyAsk) < keyframeInterval {
		return
	}
	m.lastKeyAsk = m.now
	if m.hooks.Keyframe != nil {
		m.hooks.Keyframe(reason)
	}
}

func (m *Mux) write(k Kind, it item) {
	if k == Audio {
		if m.cur == nil || !m.chunk.HasAudio || it.ns < m.chunk.StartNs {
			return // before the first chunk, or the track joined mid-chunk
		}
		m.check(m.cur.WriteAudio(ms(it.ns-m.chunk.StartNs), it.data))
		m.chunk.AudioPackets++
		m.lastAudioNs = it.ns
		return
	}

	f := it.frame
	if !f.Valid {
		// Truncated (e.g. cut by a layer switch): undecodable, and so is
		// everything that refers to it until the next keyframe
		m.chunk.DroppedFrames++
		m.wantKey = "invalid frame"
		m.askKeyframe(m.wantKey)
		return
	}
	if it.lost && !f.Key {
		// The frames in between were never complete: this one refers to
		// them, so ask for a keyframe now rather than at the next rollover
		m.wantKey = "loss"
		m.askKeyframe(m.wantKey)
	}
	switch {
	case m.cur == nil:
		if !f.Key {
			m.askKeyframe("first chunk")
			return
		}
		m.openChunk(it)
	case f.Key && (time.Duration(it.ns-m.chunk.StartNs) >= m.cfg.ChunkLength ||
		f.Width != m.chunk.Width || f.Height != m.chunk.Height):
		if m.closeChunk(it.ns); m.err != nil {
			return // don't start another chunk after a failed one
		}
		m.openChunk(it)
	case time.Duration(it.ns-m.chunk.StartNs) >= m.cfg.ChunkLength+m.cfg.KeyframeWait &&
		(m.lengthAskNs == 0 || time.Duration(it.ns-m.lengthAskNs) >= lengthAskInterval):
		m.lengthAskNs = it.ns
		m.askKeyframe("chunk length")
	}
	if m.err != nil {
		return
	}
	if m.wantKey != "" && !f.Key {
		m.chunk.DroppedFrames++
		m.askKeyframe(m.wantKey) // again, if the last request went unanswered
		return
	}
	m.wantKey = ""
	m.check(m.cur.WriteVideo(f.Key, ms(it.ns-m.chunk.StartNs), it.data))
	m.chunk.Frames++
	if m.lastVideoNs != 0 && it.ns > m.lastVideoNs {
		m.videoStepNs = it.ns - m.lastVideoNs
	}
	m.lastVideoNs = it.ns
}

func (m *Mux) openChunk(it item) {
	c := Chunk{
		Index:    m.index,
		StartNs:  it.ns,
		Width:    it.frame.Width,
		Height:   it.frame.Height,
		HasAudio: m.tracks[Audio] != nil && m.tracks[Audio].mapping.Anchored(),
		Sync:     m.sync,
	}
	w, err := m.hooks.Open(c)
	if err != nil {
		m.check(err)
		return
	}
	m.index++
	m.cur, m.chunk, m.lengthAskNs = w, c, 0
}

func (m *Mux) closeChunk(endNs int64) {
	m.chunk.EndNs = endNs
	err := m.cur.Close()
	m.cur = nil
	if err != nil || m.err != nil {
		m.check(err) // a chunk that failed is not reported
		return
	}
	if m.hooks.Closed != nil {
		m.hooks.Closed(m.chunk)
	}
}

func (m *Mux) check(err error) {
	if err != nil && m.err == nil {
		m.err = errors.Join(errors.New("writing a chunk"), err)
	}
}

// ms rounds nanoseconds to milliseconds.
func ms(ns int64) int64 {
	return (ns + 500_000) / 1_000_000
}
