package session

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/aac"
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
	w    *webm.Writer
}

type pendingChunk struct {
	event         control.Event
	frames        int
	audioPackets  int
	droppedFrames int
	gapFrames     int
	silentAudio   int
}

// How often reporting pending chunks is retried between chunk closes.
const retryInterval = 2 * time.Second

// chunkSink turns the mux's chunks into files and events: it is the mux's
// Open and Closed hooks, plus the clean-up of chunks that failed.
type chunkSink struct {
	store Store
	spec  control.Spec
	dir   string
	log   *slog.Logger

	chunks map[int]openChunk
	// The open chunk's record, for open:<session>
	current *control.OpenChunk
	// Finished chunks not yet reported (a Redis error), oldest first. They
	// are retried in order; while any is pending, open:<session> keeps the
	// oldest one's record, so a crash still leaves it to be recovered.
	pending   []pendingChunk
	lastRetry time.Time

	epoch     int64
	epochSync string
	haveEpoch bool
	started   bool
	// Chunks reported to the backend, for the periodic info line.
	reported int
}

// reportedChunks is how many chunks this session has reported so far.
func (s *chunkSink) reportedChunks() int { return s.reported }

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
		w, err = webm.CreateH264(filepath.Join(s.dir, file), c.Width, c.Height, c.VideoConfig, c.HasAudio, aac.ASC, s.log)
		if err == nil {
			break
		}
		if !errors.Is(err, os.ErrExist) || skips >= maxSeqSkips {
			return nil, err
		}
		s.log.Warn("chunk file exists, skipping its number", "file", file)
	}
	s.chunks[c.Index] = openChunk{seq: seq, file: file, w: w}
	rec := s.openRecord(c, seq, file)
	s.current = &rec
	if len(s.pending) == 0 {
		if err := s.store.SetOpenChunk(ctx, s.spec.SessionID, rec); err != nil {
			s.log.Warn("could not record the open chunk", "err", err)
		}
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
	s.log.Debug("chunk open", "seq", seq, "codec", c.Codec, "w", c.Width, "h", c.Height, "audio", c.HasAudio)
	return w, nil
}

func (s *chunkSink) openRecord(c mux.Chunk, seq int, file string) control.OpenChunk {
	return control.OpenChunk{
		Seq: seq, File: file, StartSeconds: seconds(c.StartNs - s.epoch),
		Width: c.Width, Height: c.Height, HasAudio: c.HasAudio, Sync: string(c.Sync), EpochSync: s.epochSync,
		Codec: string(c.Codec), SPSHash: c.ParamHash,
	}
}

func (s *chunkSink) closed(c mux.Chunk) {
	oc := s.chunks[c.Index]
	delete(s.chunks, c.Index)
	s.current = nil
	s.pending = append(s.pending, pendingChunk{
		event: control.Event{
			Type: control.EventChunk, SessionID: s.spec.SessionID, Seq: oc.seq, File: oc.file,
			StartSeconds: seconds(c.StartNs - s.epoch), DurationSeconds: seconds(c.EndNs - c.StartNs),
			Width: c.Width, Height: c.Height, HasAudio: c.HasAudio, Sync: string(c.Sync), EpochSync: s.epochSync,
			Codec: string(c.Codec), AudioCodec: "aac", SPSHash: c.ParamHash,
		},
		frames: c.Frames, audioPackets: c.AudioPackets, droppedFrames: c.DroppedFrames,
		gapFrames: c.GapFrames, silentAudio: c.SilentAudio,
	})
	s.flush()
}

// retry reports pending chunks again, at most every retryInterval (the
// session calls it on its ticks).
func (s *chunkSink) retry(now time.Time) {
	if len(s.pending) > 0 && now.Sub(s.lastRetry) >= retryInterval {
		s.flush()
	}
}

// flush reports the pending chunks in order. It stops at a Redis error
// (they stay pending) and drops them all if the lease is lost. Once none is
// pending, open:<session> holds the open chunk again (or nothing).
func (s *chunkSink) flush() {
	if len(s.pending) == 0 {
		return
	}
	s.lastRetry = time.Now()
	ctx, cancel := rctx()
	defer cancel()
	for len(s.pending) > 0 {
		pc := s.pending[0]
		err := s.store.Publish(ctx, pc.event)
		if errors.Is(err, control.ErrNotOwner) {
			// Another recorder owns the session now and records from where
			// it took over; these chunks can't be reported any more
			for _, p := range s.pending {
				s.log.Warn("lease lost: dropping an unreported chunk", "file", p.event.File)
				removeChunk(filepath.Join(s.dir, p.event.File))
			}
			s.pending = nil
			return
		}
		if err != nil {
			s.log.Error("could not report a chunk, will retry", "seq", pc.event.Seq, "pending", len(s.pending), "err", err)
			return
		}
		s.pending = s.pending[1:]
		s.reported++
		metrics.Chunks.Inc()
		metrics.DroppedFrames.Add(float64(pc.droppedFrames))
		metrics.LayerGapFrames.Add(float64(pc.gapFrames))
		metrics.SilentAudioFrames.Add(float64(pc.silentAudio))
		s.log.Info("chunk", "seq", pc.event.Seq, "codec", pc.event.Codec, "seconds", pc.event.DurationSeconds,
			"w", pc.event.Width, "h", pc.event.Height, "frames", pc.frames, "audio_packets", pc.audioPackets,
			"dropped", pc.droppedFrames, "gap_frames", pc.gapFrames, "silent_audio", pc.silentAudio)
	}
	var err error
	if s.current != nil {
		err = s.store.SetOpenChunk(ctx, s.spec.SessionID, *s.current)
	} else {
		err = s.store.ClearOpenChunk(ctx, s.spec.SessionID)
	}
	if err != nil {
		s.log.Warn("could not update the open chunk", "err", err)
	}
}

// release frees what chunks that were never closed hold (after a panic).
// Their files stay as they are.
func (s *chunkSink) release() {
	for _, oc := range s.chunks {
		oc.w.Abort()
	}
}

// removeChunk removes a chunk and its index.
func removeChunk(path string) {
	_ = os.Remove(path)
	_ = os.Remove(webm.IndexPath(path))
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
		removeChunk(path) // its writer may have closed cleanly after the error
		delete(s.chunks, i)
	}
	s.current = nil
	if len(s.pending) > 0 {
		return // open:<session> holds the oldest unreported chunk
	}
	if err := s.store.ClearOpenChunk(ctx, s.spec.SessionID); err != nil && !errors.Is(err, control.ErrNotOwner) {
		s.log.Warn("could not clear the open chunk", "err", err)
	}
}

// recover finishes a chunk an earlier owner left open (it crashed): the
// .part file is renamed and reported without a duration, which the backend
// reads from the file. Its index keeps its name; it may stop short of the
// chunk's end.
func (s *chunkSink) recover() error {
	ctx, cancel := rctx()
	defer cancel()
	o, err := s.store.TakeOpenChunk(ctx, s.spec.SessionID)
	if err != nil || o == nil {
		return err
	}
	// The name comes from Redis: accept only what a recorder writes, so it
	// can't point outside the session's directory
	codec := o.Codec
	if codec == "" {
		codec = string(mux.H264)
	}
	if codec != string(mux.H264) || o.File != ChunkFile(o.Seq) {
		return fmt.Errorf("open chunk with an unexpected codec or file name %q (seq %d)", o.File, o.Seq)
	}
	path := filepath.Join(s.dir, o.File)
	_, finalErr := os.Lstat(path)
	_, partErr := os.Lstat(path + webm.PartSuffix)
	switch {
	case partErr == nil && finalErr == nil:
		return fmt.Errorf("open chunk %s: both %s and the finished file exist", o.File, webm.PartSuffix)
	case partErr == nil: // being written when its recorder stopped
		if err := os.Rename(path+webm.PartSuffix, path); err != nil {
			return err
		}
	case finalErr == nil: // finished, but its report never got through
	default:
		_ = os.Remove(webm.IndexPath(path))
		return nil // nothing was written
	}
	s.log.Info("recovered an unreported chunk", "file", o.File)
	return s.store.Publish(ctx, control.Event{
		Type: control.EventChunk, SessionID: s.spec.SessionID, Seq: o.Seq, File: o.File,
		StartSeconds: o.StartSeconds, Width: o.Width, Height: o.Height, HasAudio: o.HasAudio,
		Sync: o.Sync, EpochSync: o.EpochSync, Recovered: true,
		Codec: codec, AudioCodec: "aac", SPSHash: o.SPSHash,
	})
}
