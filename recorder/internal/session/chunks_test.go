package session

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/framer"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/mux"
)

// fakeStore is an in-memory Store. owner=false acts as a lost lease.
type fakeStore struct {
	owner     bool
	seq       int
	epoch     *[2]any
	open      *control.OpenChunk
	events    []control.Event
	clearOpen int
	failNext  int   // the next Publish calls failing with a Redis error
	setSeqs   []int // seq of every SetOpenChunk
}

func newStore() *fakeStore { return &fakeStore{owner: true} }

func (s *fakeStore) NextSeq(context.Context, string) (int, error) { s.seq++; return s.seq - 1, nil }

func (s *fakeStore) Epoch(_ context.Context, _ string, ns int64, sync string) (int64, string, error) {
	if s.epoch == nil {
		s.epoch = &[2]any{ns, sync}
	}
	return s.epoch[0].(int64), s.epoch[1].(string), nil
}

func (s *fakeStore) SetOpenChunk(_ context.Context, _ string, o control.OpenChunk) error {
	if !s.owner {
		return control.ErrNotOwner
	}
	s.open = &o
	s.setSeqs = append(s.setSeqs, o.Seq)
	return nil
}

func (s *fakeStore) ClearOpenChunk(context.Context, string) error {
	if !s.owner {
		return control.ErrNotOwner
	}
	s.clearOpen++
	s.open = nil
	return nil
}

func (s *fakeStore) TakeOpenChunk(context.Context, string) (*control.OpenChunk, error) {
	o := s.open
	s.open = nil
	return o, nil
}

func (s *fakeStore) Publish(_ context.Context, e control.Event) error {
	if !s.owner {
		return control.ErrNotOwner
	}
	if s.failNext > 0 {
		s.failNext--
		return errors.New("i/o timeout")
	}
	s.events = append(s.events, e)
	return nil
}

func testSpec() control.Spec {
	return control.Spec{SessionID: "s1", Room: "r", Participant: "p", VideoTrackSid: "TR_v", Dir: "d", ChunkSeconds: 30}
}

func quiet() *slog.Logger { return slog.New(slog.NewTextHandler(io.Discard, nil)) }

func files(t *testing.T, dir string) []string {
	t.Helper()
	es, err := os.ReadDir(dir)
	if err != nil {
		t.Fatal(err)
	}
	var names []string
	for _, e := range es {
		names = append(names, e.Name())
	}
	return names
}

// H.264 keyframe (SPS, PPS, IDR) and delta frame, Annex B.
func h264Key() []byte {
	sps := []byte{0x67, 0x42, 0xc0, 0x28, 0xd9, 0x00, 0x78, 0x02, 0x27, 0xe5, 0xc0, 0x44, 0x00, 0x00, 0x03, 0x00, 0x04, 0x00, 0x00, 0x03, 0x00, 0xf0, 0x3c, 0x60, 0xc9, 0x20}
	pps := []byte{0x68, 0xcb, 0x83, 0xcb, 0x20}
	b := append([]byte{0, 0, 0, 1}, sps...)
	b = append(append(b, 0, 0, 0, 1), pps...)
	return append(b, 0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00)
}

func h264Delta() []byte { return []byte{0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x04} }

// failAfter wraps a chunk writer: writes fail from the n-th on (a full disk).
type failAfter struct {
	mux.Writer
	n      int
	closed bool
}

func (w *failAfter) WriteVideo(key bool, ms int64, data []byte) error {
	if w.n--; w.n < 0 {
		return errors.New("no space left on device")
	}
	return w.Writer.WriteVideo(key, ms, data)
}

func (w *failAfter) Close() error { w.closed = true; return w.Writer.Close() }

// Drive a mux through the sink, 30 fps video, keyframe every second.
func record(sink *chunkSink, frames int, wrap func(mux.Writer) mux.Writer) error {
	m := mux.New(mux.DefaultConfig(time.Second), mux.Hooks{
		Open: func(c mux.Chunk) (mux.Writer, error) {
			w, err := sink.open(c)
			if err != nil || wrap == nil {
				return w, err
			}
			return wrap(w), nil
		},
		Closed: sink.closed,
	})
	m.SetVideoCodec(mux.H264)
	m.AddTrack(mux.Video, 90000)
	t0 := time.Unix(1_000_000, 0)
	for i := 0; i < frames; i++ {
		data := h264Delta()
		if i%30 == 0 {
			data = h264Key()
		}
		m.Frame(mux.Video, framer.Frame{Timestamp: uint32(i * 3000), Data: data}, t0.Add(time.Duration(i)*time.Second/30))
		if i == 0 {
			ntp := uint64(t0.Unix()+2_208_988_800) << 32
			m.SenderReport(mux.Video, 0, ntp)
		}
	}
	err := m.Close()
	sink.abandon()
	return err
}

func TestChunksAreWrittenAndReported(t *testing.T) {
	dir := t.TempDir()
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	if err := record(sink, 75, nil); err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(files(t, dir), " "); got !=
		"c-000000.idx c-000000.mkv c-000001.idx c-000001.mkv c-000002.idx c-000002.mkv" {
		t.Fatalf("files %v", got)
	}
	if len(st.events) != 4 || st.events[0].Type != control.EventStarted || st.events[3].Seq != 2 ||
		st.events[1].DurationSeconds != 1 || st.events[2].StartSeconds != 1 || st.events[1].EpochSync != "sr" {
		t.Fatalf("events %+v", st.events)
	}
	if st.open != nil {
		t.Fatalf("open chunk left recorded: %+v", st.open)
	}
}

// A write error: the chunk's writer is closed, its file removed, its open
// record cleared, and it isn't reported.
func TestWriteErrorCleansUpTheChunk(t *testing.T) {
	dir := t.TempDir()
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	var w *failAfter
	opens := 0
	err := record(sink, 75, func(inner mux.Writer) mux.Writer {
		if opens++; opens != 2 {
			return inner
		}
		w = &failAfter{Writer: inner, n: 10} // chunk 1 fails at frame 40
		return w
	})
	if err == nil {
		t.Fatal("no error")
	}
	// Chunk 0 (frames 0-29) finished; chunk 1 failed and is gone
	if got := strings.Join(files(t, dir), " "); got != "c-000000.idx c-000000.mkv" {
		t.Fatalf("files %v", got)
	}
	if !w.closed {
		t.Fatal("the failed chunk's writer was not closed")
	}
	if st.open != nil || len(st.events) != 2 || st.events[1].Seq != 0 {
		t.Fatalf("open %+v, events %+v", st.open, st.events)
	}
}

// A recorder that lost its lease doesn't report its last chunk, and drops
// the file: the new owner records that stretch.
func TestLostLeaseDropsTheLastChunk(t *testing.T) {
	dir := t.TempDir()
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	err := record(sink, 45, func(inner mux.Writer) mux.Writer {
		st.owner = len(st.events) < 2 // the lease is lost during chunk 1
		return inner
	})
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(files(t, dir), " "); got != "c-000000.idx c-000000.mkv" {
		t.Fatalf("files %v", got)
	}
}

// Sequence numbers whose files exist are skipped, never overwritten.
func TestExistingChunkFilesAreSkipped(t *testing.T) {
	dir := t.TempDir()
	for _, f := range []string{"c-000000.mkv", "c-000001.mkv.part"} {
		if err := os.WriteFile(filepath.Join(dir, f), []byte("old"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	if err := record(sink, 20, nil); err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(filepath.Join(dir, "c-000000.mkv")); string(b) != "old" {
		t.Fatal("an old chunk was overwritten")
	}
	if len(st.events) != 2 || st.events[1].Seq != 2 || st.events[1].File != "c-000002.mkv" {
		t.Fatalf("events %+v", st.events)
	}
}

// Chunks after a takeover on another clock say so (epochSync != sync).
func TestEpochOnAnotherClockIsFlagged(t *testing.T) {
	st := newStore()
	st.epoch = &[2]any{int64(0), "arrival"}
	sink := newChunkSink(st, testSpec(), t.TempDir(), quiet())
	if err := record(sink, 20, nil); err != nil {
		t.Fatal(err)
	}
	if e := st.events[1]; e.Sync != "sr" || e.EpochSync != "arrival" {
		t.Fatalf("event %+v", e)
	}
}

func TestRecoverOnlyAcceptsChunkNames(t *testing.T) {
	root := t.TempDir()
	dir := filepath.Join(root, "s", "d")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		t.Fatal(err)
	}
	outside := filepath.Join(root, "victim")
	if err := os.WriteFile(outside+".part", nil, 0o600); err != nil {
		t.Fatal(err)
	}
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	st.open = &control.OpenChunk{Seq: 4, File: "../../victim"}
	if err := sink.recover(); err == nil {
		t.Fatal("a path outside the session was accepted")
	}
	if _, err := os.Stat(outside + ".part"); err != nil {
		t.Fatal("the file outside was renamed")
	}

	if err := os.WriteFile(filepath.Join(dir, ChunkFile(4)+".part"), nil, 0o600); err != nil {
		t.Fatal(err)
	}
	st.open = &control.OpenChunk{Seq: 4, File: ChunkFile(4), Sync: "sr", EpochSync: "sr"}
	if err := sink.recover(); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(dir, ChunkFile(4))); err != nil {
		t.Fatal("not renamed")
	}
	if len(st.events) != 1 || !st.events[0].Recovered || st.events[0].DurationSeconds != 0 {
		t.Fatalf("events %+v", st.events)
	}
}

// A chunk whose report fails with a Redis error stays pending and is
// reported later, in order; meanwhile open:<session> keeps its record.
func TestUnreportedChunkIsRetriedInOrder(t *testing.T) {
	dir := t.TempDir()
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	opens := 0
	err := record(sink, 75, func(inner mux.Writer) mux.Writer {
		if opens++; opens == 1 {
			st.failNext = 1 // chunk 0's report fails
		}
		return inner
	})
	if err != nil {
		t.Fatal(err)
	}
	var seqs []int
	for _, e := range st.events[1:] {
		seqs = append(seqs, e.Seq)
	}
	if len(seqs) != 3 || seqs[0] != 0 || seqs[1] != 1 || seqs[2] != 2 {
		t.Fatalf("reported %v", seqs)
	}
	// Chunk 1 opened while chunk 0 was pending: its record didn't replace
	// chunk 0's; chunk 2 opened after both were reported
	if len(st.setSeqs) != 2 || st.setSeqs[0] != 0 || st.setSeqs[1] != 2 || st.open != nil {
		t.Fatalf("open records %v, left %+v", st.setSeqs, st.open)
	}
	if len(sink.pending) != 0 {
		t.Fatalf("%d still pending", len(sink.pending))
	}
}

// Without another chunk close, the session's ticks retry the report.
func TestPendingChunkIsRetriedOnTicks(t *testing.T) {
	st := newStore()
	sink := newChunkSink(st, testSpec(), t.TempDir(), quiet())
	opens := 0
	if err := record(sink, 20, func(inner mux.Writer) mux.Writer {
		if opens++; opens == 1 {
			st.failNext = 3 // the report and the last try at the end fail
		}
		return inner
	}); err != nil {
		t.Fatal(err)
	}
	if len(sink.pending) != 1 || st.open == nil || st.open.Seq != 0 {
		t.Fatalf("pending %d, open %+v", len(sink.pending), st.open)
	}
	now := time.Now()
	sink.retry(now) // too soon after the last try
	if len(sink.pending) != 1 {
		t.Fatal("retried before the interval")
	}
	for i := 1; len(sink.pending) > 0 && i < 5; i++ {
		sink.retry(now.Add(time.Duration(i) * retryInterval))
	}
	if len(sink.pending) != 0 || len(st.events) != 2 || st.events[1].Seq != 0 || st.open != nil {
		t.Fatalf("pending %d, events %+v, open %+v", len(sink.pending), st.events, st.open)
	}
}

// A chunk finished but never reported (its recorder stopped while the
// report was pending) is recovered from open:<session>.
func TestRecoverAFinishedUnreportedChunk(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, ChunkFile(2)), []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	st := newStore()
	st.open = &control.OpenChunk{Seq: 2, File: ChunkFile(2), Sync: "sr", EpochSync: "sr"}
	if err := newChunkSink(st, testSpec(), dir, quiet()).recover(); err != nil {
		t.Fatal(err)
	}
	if len(st.events) != 1 || st.events[0].Seq != 2 || !st.events[0].Recovered {
		t.Fatalf("events %+v", st.events)
	}
}

// Recovery renames the .part only: its index keeps its name and stays valid.
// With nothing written, a leftover index goes.
func TestRecoveryKeepsTheIndex(t *testing.T) {
	dir := t.TempDir()
	for _, f := range []string{"c-000003.mkv.part", "c-000003.idx", "c-000005.idx"} {
		if err := os.WriteFile(filepath.Join(dir, f), []byte("x"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	for _, seq := range []int{3, 5} {
		st.open = &control.OpenChunk{Seq: seq, File: ChunkFile(seq)}
		if err := sink.recover(); err != nil {
			t.Fatal(err)
		}
	}
	if got := strings.Join(files(t, dir), " "); got != "c-000003.idx c-000003.mkv" {
		t.Fatalf("files %v", got)
	}
}

type panickingStore struct{ *fakeStore }

func (panickingStore) SetOpenChunk(context.Context, string, control.OpenChunk) error { panic("boom") }

// indexing reports whether an index's goroutine is running.
func indexing() bool {
	b := make([]byte, 1<<20)
	return strings.Contains(string(b[:runtime.Stack(b, true)]), "webm.(*chunkIndex).run")
}

func TestReleaseAfterAPanicEndsTheIndex(t *testing.T) {
	dir := t.TempDir()
	sink := newChunkSink(panickingStore{newStore()}, testSpec(), dir, quiet())
	var recovered any
	func() {
		defer func() { recovered = recover() }()
		defer sink.release() // as Run does
		_ = record(sink, 90, nil)
	}()
	if recovered != "boom" {
		t.Fatalf("panic %v", recovered)
	}
	// The goroutine closes its done channel just before it returns
	for i := 0; indexing(); i++ {
		if i == 5000 {
			t.Fatal("the index is still running")
		}
		<-time.After(time.Millisecond)
	}
	for _, f := range files(t, dir) {
		if strings.HasSuffix(f, ".mkv") {
			t.Fatalf("renamed: %s", f)
		}
	}
}
