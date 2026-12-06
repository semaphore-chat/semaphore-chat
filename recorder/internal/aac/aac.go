// Package aac turns a share's Opus audio into AAC-LC while it is recorded,
// so a clip of an H.264 recording is a pure copy (AAC plays where Opus in
// MP4 doesn't: WhatsApp, iOS before 17).
//
// The encoder is a separate process, an FFmpeg built with only what this
// needs (the Ogg demuxer, its Opus decoder, its native AAC encoder and the
// ADTS muxer; see the Dockerfile). It is the only place the recorder
// encodes anything, behind the small interface here, so it can be swapped
// without touching the rest.
//
// One encoder runs for the whole share, so chunk joins have no encoder
// priming. Its input is made continuous: a gap in the RTP timestamps (lost
// packets, a muted track) is filled with silent Opus frames, and late or
// repeated packets are dropped. Its output timing is then exact without
// FFmpeg's timestamps: decoded as it is stored (no priming trimmed, as a
// player does with a Matroska or MP4 track that doesn't signal any), AAC
// frame k holds input samples from 1024*k - EncoderDelay on, so its RTP
// timestamp is the first input frame's plus 1024*k - EncoderDelay. The
// recording's clock mapping (sender reports) applies to it unchanged.
package aac

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"os/exec"
	"sync"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/clock"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/metrics"
)

// FrameSamples is the length of one AAC-LC frame in samples (48 kHz).
const FrameSamples = 1024

// FrameDuration is one AAC frame's length.
const FrameDuration = FrameSamples * time.Second / 48000

// Silence is one silent AAC-LC frame (48 kHz, stereo), as FFmpeg's encoder
// writes it: the recorder fills a chunk's audio gaps with it.
var Silence = []byte{0x21, 0x10, 0x00, 0x00, 0x00, 0x1c}

// ASC is the AudioSpecificConfig of the encoder's output: AAC-LC, 48 kHz,
// two channels.
var ASC = []byte{0x11, 0x90}

// EncoderDelay is how many samples FFmpeg's AAC encoder (8.1 and 9.1,
// through ADTS) delays its input, decoded as stored: measured by
// cross-correlation, and checked by TestEncoderTiming against the binary
// the tests run.
const EncoderDelay = 64

// Bitrate of the AAC output.
const Bitrate = 160_000

// Output is one AAC frame.
type Output struct {
	// RTP timestamp (48 kHz) of the frame's first sample
	Timestamp uint32
	Data      []byte
	// When the input it was made from arrived
	Arrival time.Time
}

// Config configures an Encoder.
type Config struct {
	// FFmpeg is the encoder binary.
	FFmpeg string
	Log    *slog.Logger
	// Emit receives the encoded frames, in order, from another goroutine.
	Emit func(Output)
}

// Encoder runs one share's encoder. Push is called from one goroutine.
type Encoder struct {
	cfg Config

	unwrap clock.Unwrapper
	proc   *process
	// The next input sample's RTP time (extended), when running
	next int64
	// After a failure: no new process before retryAt (input arrival
	// time), and the wait doubles at each failure in a row
	startedAt time.Time
	backoff   time.Duration
	retryAt   time.Time
}

// New returns an encoder; its process starts with the first frame.
func New(cfg Config) *Encoder {
	return &Encoder{cfg: cfg}
}

// Most input waiting for the process (20 ms frames: 10 s).
const inputQueue = 500

// The longest gap filled with silence. A longer one (a long mute) restarts
// the encoder at the next frame instead of encoding minutes of silence.
// The fill (120 ms frames) has its own room in the queue, so it never
// overflows it.
const maxFill = 60 * 48000

// The queue: input plus the longest fill (120 ms frames, and up to 8
// shorter ones for the rest).
const queueSize = inputQueue + maxFill/5760 + 8

// Backoff after the encoder fails to start or exits: from minBackoff,
// doubling, up to maxBackoff. A process that ran for stableAfter resets it.
const (
	minBackoff  = time.Second
	maxBackoff  = 30 * time.Second
	stableAfter = time.Minute
)

type arrival struct {
	ext int64
	at  time.Time
}

type process struct {
	cmd    *exec.Cmd
	in     chan []byte
	done   chan struct{}
	failed bool
	closed bool
	t0     int64 // RTP time (extended) of the first input sample

	mu       sync.Mutex
	arrivals []arrival
	closing  bool
}

// Push passes one Opus packet with its RTP timestamp and arrival time.
func (e *Encoder) Push(ts uint32, data []byte, at time.Time) {
	if len(data) == 0 {
		return
	}
	ext := e.unwrap.Extend(ts)
	dur := int64(OpusSamples(data))
	if dur == 0 {
		return // not an Opus packet the decoder takes
	}
	if e.proc != nil && e.proc.dead() {
		e.proc.close()
		e.proc = nil
		e.failed(at, "the AAC encoder stopped", nil)
	}
	if e.proc != nil {
		gap := ext - e.next
		switch {
		case gap < -dur/2:
			return // late or repeated
		case gap > maxFill:
			e.cfg.Log.Info("long audio gap, restarting the AAC encoder", "seconds", gap/48000)
			e.proc.close()
			e.proc = nil
		case gap >= 120:
			for _, f := range silenceFrames(gap) {
				if !e.proc.write(f.packet) {
					break
				}
				e.next += f.samples
			}
		}
	}
	if e.proc == nil {
		if at.Before(e.retryAt) {
			return // backed off: the audio is dropped (the mux fills the chunk's with silence)
		}
		p, err := start(e.cfg, ext)
		if err != nil {
			metrics.AACEncoderFailures.Inc()
			e.failed(at, "could not start the AAC encoder", err)
			return
		}
		e.proc, e.next, e.startedAt = p, ext, at
	}
	e.proc.mu.Lock()
	e.proc.arrivals = append(e.proc.arrivals, arrival{ext: ext, at: at})
	e.proc.mu.Unlock()
	if e.proc.write(data) {
		e.next += dur
	}
}

// failed backs off after a failure, and logs it with the wait (once per
// step).
func (e *Encoder) failed(at time.Time, msg string, err error) {
	if !e.startedAt.IsZero() && at.Sub(e.startedAt) >= stableAfter {
		e.backoff = 0 // it had been running fine
	}
	e.backoff = min(max(2*e.backoff, minBackoff), maxBackoff)
	e.retryAt = at.Add(e.backoff)
	e.startedAt = time.Time{}
	e.cfg.Log.Warn(msg+", retrying later; audio is dropped until then", "retry_in", e.backoff, "err", err)
}

// Close stops the encoder: its input is closed, and the output for it is
// emitted before Close returns (unless the process takes over 2 s to end).
func (e *Encoder) Close() {
	if e.proc != nil {
		e.proc.close()
		e.proc = nil
	}
}

func start(cfg Config, t0 int64) (*process, error) {
	cmd := exec.Command(cfg.FFmpeg, //nolint:gosec // the binary is the recorder's own configuration
		"-hide_banner", "-nostdin", "-loglevel", "error",
		"-probesize", "32", "-analyzeduration", "0", "-fflags", "+nobuffer",
		"-f", "ogg", "-i", "pipe:0",
		"-map", "0:a:0", "-c:a", "aac", "-b:a", fmt.Sprint(Bitrate), "-ac", "2",
		"-flush_packets", "1", "-f", "adts", "pipe:1")
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	stderr := &tail{}
	cmd.Stderr = stderr
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	metrics.AACEncoderStarts.Inc()
	p := &process{cmd: cmd, in: make(chan []byte, queueSize), done: make(chan struct{}), t0: t0}
	go p.feed(stdin, cfg.Log)
	go func() {
		defer close(p.done)
		func() {
			defer func() {
				if r := recover(); r != nil { // the process fails, not the recorder
					cfg.Log.Error("AAC encoder output reader panicked", "panic", r)
					_ = cmd.Process.Kill()
				}
			}()
			p.read(stdout, cfg)
		}()
		err := cmd.Wait()
		p.mu.Lock()
		closing := p.closing
		p.mu.Unlock()
		if !closing {
			metrics.AACEncoderFailures.Inc()
			cfg.Log.Error("the AAC encoder exited", "err", err, "stderr", stderr.String())
		}
	}()
	return p, nil
}

func (p *process) dead() bool {
	select {
	case <-p.done:
		return true
	default:
		return p.failed
	}
}

// write queues one Opus packet for the process; false if it can't take it.
func (p *process) write(packet []byte) bool {
	select {
	case p.in <- packet:
		return true
	default:
		p.failed = true // stuck: restart it rather than block the recording
		return false
	}
}

func (p *process) close() {
	p.mu.Lock()
	p.closing = true
	p.mu.Unlock()
	if !p.closed {
		p.closed = true
		close(p.in)
	}
	select {
	case <-p.done:
	case <-time.After(2 * time.Second):
		_ = p.cmd.Process.Kill()
	}
}

// feed writes the Ogg Opus stream to the process.
func (p *process) feed(w io.WriteCloser, log *slog.Logger) {
	defer func() { _ = w.Close() }()
	ogg := newOggWriter(w)
	if err := ogg.header(); err != nil {
		return
	}
	for packet := range p.in {
		if err := ogg.packet(packet, uint64(OpusSamples(packet))); err != nil {
			log.Debug("AAC encoder input closed", "err", err)
			// Drain, so writers never block on a dead process
			for range p.in { //nolint:revive // draining
			}
			return
		}
	}
}

// read splits the process's ADTS output into frames and emits them.
func (p *process) read(r io.Reader, cfg Config) {
	br := bufio.NewReaderSize(r, 64<<10)
	var k int64
	hdr := make([]byte, 7)
	for {
		if _, err := io.ReadFull(br, hdr); err != nil {
			return
		}
		if hdr[0] != 0xff || hdr[1]&0xf0 != 0xf0 {
			cfg.Log.Error("AAC encoder output is not ADTS")
			_ = p.cmd.Process.Kill()
			return
		}
		size := int(hdr[3]&3)<<11 | int(hdr[4])<<3 | int(hdr[5])>>5
		headerLen := 7
		if hdr[1]&1 == 0 {
			headerLen = 9 // with a CRC
		}
		if size < headerLen {
			cfg.Log.Error("bad ADTS frame from the AAC encoder")
			_ = p.cmd.Process.Kill()
			return
		}
		rest := make([]byte, size-7)
		if _, err := io.ReadFull(br, rest); err != nil {
			return
		}
		ext := p.t0 - EncoderDelay + k*FrameSamples
		k++
		cfg.Emit(Output{
			Timestamp: uint32(ext), //nolint:gosec // RTP timestamps wrap at 32 bits
			Data:      rest[headerLen-7:],
			Arrival:   p.arrivalFor(ext + FrameSamples),
		})
	}
}

// arrivalFor is when the input holding sample `ext` arrived (the latest
// input that starts at or before it).
func (p *process) arrivalFor(ext int64) time.Time {
	p.mu.Lock()
	defer p.mu.Unlock()
	var at time.Time
	i := 0
	for ; i < len(p.arrivals) && p.arrivals[i].ext <= ext; i++ {
		at = p.arrivals[i].at
	}
	if i > 1 {
		p.arrivals = p.arrivals[i-1:]
	}
	if at.IsZero() && len(p.arrivals) > 0 {
		at = p.arrivals[0].at
	}
	if at.IsZero() {
		at = time.Now()
	}
	return at
}

// tail keeps the end of a process's stderr.
type tail struct {
	mu sync.Mutex
	b  []byte
}

func (t *tail) Write(p []byte) (int, error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.b = append(t.b, p...)
	if len(t.b) > 2000 {
		t.b = t.b[len(t.b)-2000:]
	}
	return len(p), nil
}

func (t *tail) String() string {
	t.mu.Lock()
	defer t.mu.Unlock()
	return string(t.b)
}

// OpusSamples is the length of an Opus packet in 48 kHz samples, from its
// TOC byte (RFC 6716, section 3.1); 0 if it can't be read.
func OpusSamples(p []byte) int {
	if len(p) == 0 {
		return 0
	}
	toc := p[0]
	config := int(toc >> 3)
	var size int // samples per frame at 48 kHz
	switch {
	case config < 12: // SILK: 10, 20, 40, 60 ms
		size = []int{480, 960, 1920, 2880}[config%4]
	case config < 16: // hybrid: 10, 20 ms
		size = []int{480, 960}[config%2]
	default: // CELT: 2.5, 5, 10, 20 ms
		size = []int{120, 240, 480, 960}[config%4]
	}
	var frames int
	switch toc & 3 {
	case 0:
		frames = 1
	case 1, 2:
		frames = 2
	default:
		if len(p) < 2 {
			return 0
		}
		frames = int(p[1] & 0x3f)
	}
	if n := size * frames; n > 0 && n <= 5760 { // at most 120 ms
		return n
	}
	return 0
}

type silentFrame struct {
	packet  []byte
	samples int64
}

// Silent CELT frames (fullband, mono: the decoder plays them on both
// channels), by length.
var silentOpus = []silentFrame{
	{[]byte{31<<3 | 3, 6, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfe}, 5760}, // 6 x 20 ms
	{[]byte{31 << 3, 0xff, 0xfe}, 960},
	{[]byte{30 << 3, 0xff, 0xfe}, 480},
	{[]byte{29 << 3, 0xff, 0xfe}, 240},
	{[]byte{28 << 3, 0xff, 0xfe}, 120},
}

// silenceFrames covers `samples` with silent Opus frames, to 2.5 ms.
func silenceFrames(samples int64) []silentFrame {
	var out []silentFrame
	for _, f := range silentOpus {
		for samples >= f.samples {
			out = append(out, f)
			samples -= f.samples
		}
	}
	return out
}

// ErrNoEncoder is returned by Check when the encoder binary can't run.
var ErrNoEncoder = errors.New("aac: the encoder can't run")

// Check runs the encoder binary once (-version), so a recorder without one
// says so at start rather than at the first H.264 share.
func Check(ctx context.Context, ffmpeg string) error {
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	if out, err := exec.CommandContext(ctx, ffmpeg, "-hide_banner", "-version").CombinedOutput(); err != nil { //nolint:gosec // configuration
		return fmt.Errorf("%w: %s: %w: %s", ErrNoEncoder, ffmpeg, err, out)
	}
	return nil
}
