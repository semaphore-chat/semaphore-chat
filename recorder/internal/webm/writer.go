// Package webm writes one recording chunk: H.264 video and AAC audio, as
// received, in a Matroska file. The file is written as <name>.part and
// renamed when it closes, so a finished chunk is never seen half-written; a
// .part left by a crash still reads up to its last cluster. Beside each chunk
// goes an index of its frames (index.go).
package webm

import (
	"fmt"
	"log/slog"
	"os"
	"sync"
	"sync/atomic"

	"github.com/at-wat/ebml-go/mkvcore"
	"github.com/at-wat/ebml-go/webm"
)

// PartSuffix marks a chunk that is still being written.
const PartSuffix = ".part"

// Track numbers in a chunk.
const (
	videoTrack = 1
	audioTrack = 2
)

// Writer writes one chunk.
type Writer struct {
	path  string
	file  *stickyFile
	video webm.BlockWriteCloser
	audio webm.BlockWriteCloser
	index *chunkIndex
}

// stickyFile keeps the first write error and then discards writes. The
// muxer library stops its writer goroutine on an error, after which its
// Write and Close block for good; it never sees one this way, and the error
// is reported by Writer instead.
type stickyFile struct {
	f   *os.File
	mu  sync.Mutex
	err error
	// A failed sync of the chunk (index.go). Not under mu: the index's
	// goroutine must never wait for a write
	syncErr atomic.Pointer[error]
	// Sees every byte that was written
	index *chunkIndex
}

func (s *stickyFile) Write(p []byte) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.err == nil {
		if _, s.err = s.f.Write(p); s.err == nil {
			s.index.feed(p)
		}
	}
	return len(p), nil
}

func (s *stickyFile) WriteAt(p []byte, off int64) (int, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.err == nil {
		_, s.err = s.f.WriteAt(p, off)
	}
	return len(p), nil
}

func (s *stickyFile) Close() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := s.f.Close(); s.err == nil {
		s.err = err
	}
	return nil
}

func (s *stickyFile) syncFailed(err error) { s.syncErr.CompareAndSwap(nil, &err) }

func (s *stickyFile) Err() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if p := s.syncErr.Load(); p != nil && s.err == nil {
		s.err = *p
	}
	return s.err
}

// CreateH264 starts a Matroska chunk at path (written to path+PartSuffix)
// with an H.264 track of the given size (avcC: its decoder configuration;
// frames are length-prefixed NAL units) and, if audio, an AAC track
// (asc: its AudioSpecificConfig). The chunk's index goes to IndexPath(path);
// log gets a warning if it can't be written.
func CreateH264(path string, width, height int, avcC []byte, audio bool, asc []byte, log *slog.Logger) (*Writer, error) {
	tracks := []webm.TrackEntry{{
		Name: "video", TrackNumber: videoTrack, TrackUID: videoTrack, CodecID: "V_MPEG4/ISO/AVC", TrackType: 1,
		CodecPrivate: avcC,
		Video:        &webm.Video{PixelWidth: uint64(width), PixelHeight: uint64(height)},
	}}
	if audio {
		tracks = append(tracks, webm.TrackEntry{
			Name: "audio", TrackNumber: audioTrack, TrackUID: audioTrack, CodecID: "A_AAC", TrackType: 2,
			CodecPrivate: asc,
			Audio:        &webm.Audio{SamplingFrequency: 48000, Channels: 2},
		})
	}
	header := *webm.DefaultEBMLHeader // a copy: the default is shared
	header.DocType = "matroska"
	return create(path, tracks, log, mkvcore.WithEBMLHeader(&header))
}

func create(path string, tracks []webm.TrackEntry, log *slog.Logger, opts ...mkvcore.BlockWriterOption) (*Writer, error) {
	// Never overwrite a chunk, finished or not (an error wrapping
	// os.ErrExist if one is there)
	if _, err := os.Lstat(path); err == nil {
		return nil, fmt.Errorf("creating %s: %w", path, os.ErrExist)
	}
	f, err := os.OpenFile(path+PartSuffix, os.O_RDWR|os.O_CREATE|os.O_EXCL, 0o664)
	if err != nil {
		return nil, err
	}
	idx := &chunkIndex{path: IndexPath(path), log: log}
	sf := &stickyFile{f: f, index: idx}
	idx.failMedia = sf.syncFailed
	ws, err := webm.NewSimpleBlockWriter(sf, tracks, append([]mkvcore.BlockWriterOption{
		// Frames arrive in order already: no reordering buffer
		mkvcore.WithBlockInterceptor(nil),
		// A cluster per video keyframe, and at least every 5 s
		mkvcore.WithMinMaxClusterDuration(videoTrack, 0, 5000),
	}, opts...)...)
	if err != nil {
		_ = f.Close()
		_ = os.Remove(path + PartSuffix)
		return nil, fmt.Errorf("starting %s: %w", path, err)
	}
	if err := sf.Err(); err != nil {
		return nil, fmt.Errorf("starting %s: %w", path, err)
	}
	idx.start(path + PartSuffix)
	w := &Writer{path: path, file: sf, video: ws[0], index: idx}
	if len(tracks) > 1 {
		w.audio = ws[1]
	}
	return w, nil
}

// WriteVideo writes a video frame at ms from the chunk's start.
func (w *Writer) WriteVideo(key bool, ms int64, data []byte) error {
	if err := w.file.Err(); err != nil {
		return err
	}
	_, err := w.video.Write(key, ms, data)
	return err
}

// WriteAudio writes an audio frame at ms from the chunk's start.
func (w *Writer) WriteAudio(ms int64, data []byte) error {
	if w.audio == nil {
		return nil
	}
	if err := w.file.Err(); err != nil {
		return err
	}
	_, err := w.audio.Write(true, ms, data)
	return err
}

// Abort releases the index of a writer that will never be closed (after a
// panic). The chunk keeps its .part name.
func (w *Writer) Abort() { w.index.close(false) }

// Close finishes the file and its index, and renames the file to its final
// name.
func (w *Writer) Close() error {
	var err error
	if w.audio != nil {
		err = w.audio.Close()
	}
	if e := w.video.Close(); err == nil {
		err = e
	}
	if err == nil {
		err = w.file.Err()
	}
	if err != nil {
		w.index.close(false)
		return fmt.Errorf("writing %s: %w", w.path, err)
	}
	if _, err := os.Lstat(w.path); err == nil {
		w.index.close(false)
		return fmt.Errorf("finishing %s: %w", w.path, os.ErrExist)
	}
	// Before the chunk gets its final name, so a finished chunk's index is
	// complete
	w.index.close(true)
	// The last sync may be the one that learns of a lost write
	if err := w.file.Err(); err != nil {
		return fmt.Errorf("writing %s: %w", w.path, err)
	}
	return os.Rename(w.path+PartSuffix, w.path)
}
