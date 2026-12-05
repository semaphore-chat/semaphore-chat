package session

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/metrics"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/mux"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/webm"
)

// How many taken sequence numbers a chunk skips at most (see open).
const maxSeqSkips = 1000

type openChunk struct {
	seq  int
	file string
}

// chunkSink turns the mux's chunks into files and events: it is the mux's
// Open and Closed hooks, plus the clean-up of chunks that failed.
type chunkSink struct {
	store Store
	spec  control.Spec
	dir   string
	log   *slog.Logger

	chunks    map[int]openChunk
	epoch     int64
	epochSync string
	haveEpoch bool
	started   bool
}

func newChunkSink(store Store, spec control.Spec, dir string, log *slog.Logger) *chunkSink {
	return &chunkSink{store: store, spec: spec, dir: dir, log: log, chunks: map[int]openChunk{}}
}

// rctx is the deadline for one Redis call. It doesn't derive from the
// recording's context: the last chunk is still reported while the
// recording is being cancelled.
func rctx() (context.Context, context.CancelFunc) {
	return context.WithTimeout(context.Background(), 5*time.Second)
}

func (s *chunkSink) open(c mux.Chunk) (mux.Writer, error) {
	ctx, cancel := rctx()
	defer cancel()
	if !s.haveEpoch {
		e, clk, err := s.store.Epoch(ctx, s.spec.SessionID, c.StartNs, string(c.Sync))
		if err != nil {
			return nil, err
		}
		s.epoch, s.epochSync, s.haveEpoch = e, clk, true
		if clk != string(c.Sync) {
			s.log.Warn("the session's epoch is on another clock: chunk times are a discontinuity",
				"epoch_sync", clk, "sync", c.Sync)
		}
	}
	// A chunk never overwrites a file: if a sequence number's file exists
	// (the session was recorded before, and its counter has since been
	// reset), take the next number
	var (
		seq  int
		file string
		w    *webm.Writer
	)
	for skips := 0; ; skips++ {
		n, err := s.store.NextSeq(ctx, s.spec.SessionID)
		if err != nil {
			return nil, err
		}
		seq, file = n, ChunkFile(n)
		w, err = webm.Create(filepath.Join(s.dir, file), c.Width, c.Height, c.HasAudio)
		if err == nil {
			break
		}
		if !errors.Is(err, os.ErrExist) || skips >= maxSeqSkips {
			return nil, err
		}
		s.log.Warn("chunk file exists, skipping its number", "file", file)
	}
	s.chunks[c.Index] = openChunk{seq: seq, file: file}
	if err := s.store.SetOpenChunk(ctx, s.spec.SessionID, s.openRecord(c, seq, file)); err != nil {
		s.log.Warn("could not record the open chunk", "err", err)
	}
	if !s.started {
		s.started = true
		if c.Sync == "arrival" {
			metrics.ArrivalSync.Inc()
			s.log.Warn("no sender report for every track: mapping by arrival time")
		}
		if err := s.store.Publish(ctx, control.Event{Type: control.EventStarted, SessionID: s.spec.SessionID}); err != nil {
			s.log.Warn("could not report the start", "err", err)
		}
	}
	s.log.Debug("chunk open", "seq", seq, "w", c.Width, "h", c.Height, "audio", c.HasAudio)
	return w, nil
}

func (s *chunkSink) openRecord(c mux.Chunk, seq int, file string) control.OpenChunk {
	return control.OpenChunk{
		Seq: seq, File: file, StartSeconds: seconds(c.StartNs - s.epoch),
		Width: c.Width, Height: c.Height, HasAudio: c.HasAudio, Sync: string(c.Sync), EpochSync: s.epochSync,
	}
}

func (s *chunkSink) closed(c mux.Chunk) {
	ctx, cancel := rctx()
	defer cancel()
	oc := s.chunks[c.Index]
	delete(s.chunks, c.Index)
	err := s.store.Publish(ctx, control.Event{
		Type: control.EventChunk, SessionID: s.spec.SessionID, Seq: oc.seq, File: oc.file,
		StartSeconds: seconds(c.StartNs - s.epoch), DurationSeconds: seconds(c.EndNs - c.StartNs),
		Width: c.Width, Height: c.Height, HasAudio: c.HasAudio, Sync: string(c.Sync), EpochSync: s.epochSync,
	})
	switch {
	case errors.Is(err, control.ErrNotOwner):
		// Another recorder owns the session now and records this stretch
		// itself: an unreported chunk would only be clutter
		s.log.Warn("lease lost: dropping the last chunk", "file", oc.file)
		_ = os.Remove(filepath.Join(s.dir, oc.file))
		return
	case err != nil:
		// Left on disk and in open:<session>: the next owner reports it
		s.log.Error("could not report a chunk", "seq", oc.seq, "err", err)
		return
	}
	metrics.Chunks.Inc()
	metrics.DroppedFrames.Add(float64(c.DroppedFrames))
	if err := s.store.ClearOpenChunk(ctx, s.spec.SessionID); err != nil {
		s.log.Warn("could not clear the open chunk", "err", err)
	}
	s.log.Info("chunk", "seq", oc.seq, "seconds", seconds(c.EndNs-c.StartNs), "frames", c.Frames,
		"audio_packets", c.AudioPackets, "dropped", c.DroppedFrames)
}

// abandon removes the chunks that failed (a write or close error; the mux
// has closed their writers): their files, and their open record, so they
// aren't recovered as chunks later.
func (s *chunkSink) abandon() {
	if len(s.chunks) == 0 {
		return
	}
	ctx, cancel := rctx()
	defer cancel()
	for i, oc := range s.chunks {
		s.log.Warn("removing a failed chunk", "file", oc.file)
		path := filepath.Join(s.dir, oc.file)
		_ = os.Remove(path + webm.PartSuffix)
		_ = os.Remove(path) // its writer may have closed cleanly after the error
		delete(s.chunks, i)
	}
	if err := s.store.ClearOpenChunk(ctx, s.spec.SessionID); err != nil && !errors.Is(err, control.ErrNotOwner) {
		s.log.Warn("could not clear the open chunk", "err", err)
	}
}

// recover finishes a chunk an earlier owner left open (it crashed): the
// .part file is renamed and reported without a duration, which the backend
// reads from the file.
func (s *chunkSink) recover() error {
	ctx, cancel := rctx()
	defer cancel()
	o, err := s.store.TakeOpenChunk(ctx, s.spec.SessionID)
	if err != nil || o == nil {
		return err
	}
	// The name comes from Redis: accept only what a recorder writes, so it
	// can't point outside the session's directory
	if o.File != ChunkFile(o.Seq) {
		return fmt.Errorf("open chunk with an unexpected file name %q (seq %d)", o.File, o.Seq)
	}
	path := filepath.Join(s.dir, o.File)
	if _, err := os.Lstat(path); err == nil {
		return fmt.Errorf("open chunk %s: the file already exists", o.File)
	}
	if err := os.Rename(path+webm.PartSuffix, path); err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	s.log.Info("recovered an unfinished chunk", "file", o.File)
	return s.store.Publish(ctx, control.Event{
		Type: control.EventChunk, SessionID: s.spec.SessionID, Seq: o.Seq, File: o.File,
		StartSeconds: o.StartSeconds, Width: o.Width, Height: o.Height, HasAudio: o.HasAudio,
		Sync: o.Sync, EpochSync: o.EpochSync, Recovered: true,
	})
}
