package session

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"os"
	"path/filepath"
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
	m.AddTrack(mux.Video, 90000)
	t0 := time.Unix(1_000_000, 0)
	for i := 0; i < frames; i++ {
		data := vp8Inter()
		if i%30 == 0 {
			data = vp8Key(640, 360)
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
	if got := files(t, dir); len(got) != 3 || got[0] != "c-000000.webm" || got[2] != "c-000002.webm" {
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
	if got := files(t, dir); len(got) != 1 || got[0] != "c-000000.webm" {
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
	if got := files(t, dir); len(got) != 1 || got[0] != "c-000000.webm" {
		t.Fatalf("files %v", got)
	}
}

// Sequence numbers whose files exist are skipped, never overwritten.
func TestExistingChunkFilesAreSkipped(t *testing.T) {
	dir := t.TempDir()
	for _, f := range []string{"c-000000.webm", "c-000001.webm.part"} {
		if err := os.WriteFile(filepath.Join(dir, f), []byte("old"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	st := newStore()
	sink := newChunkSink(st, testSpec(), dir, quiet())
	if err := record(sink, 20, nil); err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(filepath.Join(dir, "c-000000.webm")); string(b) != "old" {
		t.Fatal("an old chunk was overwritten")
	}
	if len(st.events) != 2 || st.events[1].Seq != 2 || st.events[1].File != "c-000002.webm" {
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
