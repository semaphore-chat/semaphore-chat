// The chunk index: c-<seq>.idx, beside c-<seq>.mkv. It lists where each
// frame's bytes are in the chunk, so a reader can build an MP4 index over the
// chunk without walking it.
//
// Format (all integers little-endian):
//
//	header, 8 bytes:   "SRIDX", 0, 0, then the version, 1. The version
//	                   changes when the header or the record layout does; a
//	                   reader must ignore a version it doesn't know.
//	records, 20 bytes each, in the order of the frames in the chunk:
//	  u64 offset   of the frame's bytes in the .mkv (after the block header)
//	  u32 size     of the frame's bytes
//	  u32 ms       the frame's time from the chunk's start
//	  u8  track    1 video, 2 audio
//	  u8  flags    bit 0: keyframe
//	  u16 reserved, 0
//
// A record is appended only after the media bytes it points to have been
// synced. The index is best effort: it may be missing, or stop short of the
// end of the chunk, or end in a torn record (a reader drops a partial last
// record, and any record ending past the .mkv's size). It never changes the
// chunk, and its name doesn't depend on the chunk's .part suffix.

package webm

import (
	"encoding/binary"
	"errors"
	"io"
	"log/slog"
	"os"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
)

const (
	indexMagic      = "SRIDX\x00\x00\x01"
	indexRecordSize = 20
	indexKeyframe   = 1
)

// IndexSuffix is the extension of a chunk's index.
const IndexSuffix = ".idx"

// IndexPath is the index of the chunk at path (its final .mkv name).
func IndexPath(path string) string { return strings.TrimSuffix(path, ".mkv") + IndexSuffix }

// What the tests replace.
var (
	// How often the open chunk's new frames are synced and indexed
	indexEvery = 2 * time.Second
	// How long Close waits for the last sync and records
	indexCloseWait = 2 * time.Second
	// Indexes alive at once (see SizeIndexes). A sync that hangs keeps its
	// goroutine and files, so this bounds what hanging storage can pile up;
	// chunks beyond it are recorded without an index.
	indexSlots = make(chan struct{}, 64)
	// The chunk, opened a second time to sync it: a sync that hangs then
	// can't hold up the writer's own descriptor, or its Close
	openSync   = func(path string) (syncFile, error) { return os.Open(path) }
	createFile = func(path string) (indexFile, error) {
		return os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o664)
	}
)

type syncFile interface {
	Sync() error
	Close() error
}

type indexFile interface {
	syncFile
	io.Writer
}

// Index slots beyond one for each recording's open chunk, for those still
// waiting for storage.
const indexSpare = 16

// SizeIndexes sizes the limit on indexes for a process running at most
// maxSessions recordings at once. Call it before the first chunk.
func SizeIndexes(maxSessions int) { indexSlots = make(chan struct{}, maxSessions+indexSpare) }

// lostWrite reports whether a failed sync of the chunk means its data didn't
// reach storage. The sync consumes such an error (on NFS), so the writer's own
// Close would not see it.
func lostWrite(err error) bool {
	return errors.Is(err, syscall.EIO) || errors.Is(err, syscall.ENOSPC) || errors.Is(err, syscall.EDQUOT)
}

type record struct {
	offset int64
	size   uint32
	ms     uint32
	track  uint8
	flags  uint8
}

func (r record) appendTo(b []byte) []byte {
	b = binary.LittleEndian.AppendUint64(b, uint64(r.offset))
	b = binary.LittleEndian.AppendUint32(b, r.size)
	b = binary.LittleEndian.AppendUint32(b, r.ms)
	return append(b, r.track, r.flags, 0, 0)
}

// Matroska element ids (with their length marker).
const (
	idSegment     = 0x18538067
	idCluster     = 0x1F43B675
	idTimecode    = 0xE7
	idSimpleBlock = 0xA3
)

var errNotOurs = errors.New("unexpected data in the chunk")

// scanner reads the Matroska stream as it is written, however the writes are
// split, and collects a record for each SimpleBlock.
type scanner struct {
	pos     int64    // bytes fed
	skip    int64    // bytes of the current element still to pass over
	head    [24]byte // the element header being collected
	n       int
	cluster int64 // the current cluster's time, ms
	records []record
	err     error
}

func (s *scanner) feed(p []byte) {
	for len(p) > 0 && s.err == nil {
		if s.skip > 0 {
			n := min(s.skip, int64(len(p)))
			s.skip -= n
			s.pos += n
			p = p[n:]
			continue
		}
		s.head[s.n] = p[0]
		s.n++
		s.pos++
		p = p[1:]
		s.element()
	}
}

// vint is an EBML variable-length integer at the start of b: its length (0 if
// b doesn't hold all of it, -1 if it isn't one) and value, with the length
// marker removed unless keep is set. unknown: all value bits set.
func vint(b []byte, keep bool) (n int, v uint64, unknown bool) {
	if len(b) == 0 {
		return 0, 0, false
	}
	n = 1
	for mask := byte(0x80); b[0]&mask == 0; mask >>= 1 {
		if n++; n > 8 {
			return -1, 0, false
		}
	}
	if len(b) < n {
		return 0, 0, false
	}
	v = uint64(b[0])
	if !keep {
		v &= 0xff >> n
	}
	for _, c := range b[1:n] {
		v = v<<8 | uint64(c)
	}
	return n, v, !keep && v == 1<<(7*n)-1
}

// element handles the header collected so far, once it is complete.
func (s *scanner) element() {
	b := s.head[:s.n]
	idLen, id, _ := vint(b, true)
	if idLen == 0 {
		return
	}
	if idLen < 0 || idLen > 4 {
		s.err = errNotOurs
		return
	}
	sizeLen, size, unknown := vint(b[idLen:], false)
	if sizeLen == 0 {
		return
	}
	if sizeLen < 0 {
		s.err = errNotOurs
		return
	}
	h := idLen + sizeLen
	switch {
	case id == idSegment || id == idCluster: // go into it
		s.n = 0
	case unknown || size > 1<<40:
		s.err = errNotOurs
	case id == idTimecode:
		if size > 8 {
			s.err = errNotOurs
			return
		}
		if s.n < h+int(size) {
			return
		}
		var t uint64
		for _, c := range b[h:] {
			t = t<<8 | uint64(c)
		}
		s.cluster, s.n = int64(t), 0
	case id == idSimpleBlock:
		// Track number (one byte here), int16 time in the cluster, flags
		if size < 4 {
			s.err = errNotOurs
			return
		}
		if s.n < h+4 {
			return
		}
		track, flags := b[h]&0x7f, b[h+3]
		if b[h]&0x80 == 0 || (track != videoTrack && track != audioTrack) || flags&0x06 != 0 { // no lacing
			s.err = errNotOurs
			return
		}
		ms := s.cluster + int64(int16(binary.BigEndian.Uint16(b[h+1:])))
		r := record{offset: s.pos, size: uint32(size - 4), ms: uint32(max(ms, 0)), track: track}
		if flags&0x80 != 0 {
			r.flags = indexKeyframe
		}
		s.records = append(s.records, r)
		s.skip, s.n = int64(size-4), 0
	default:
		s.skip, s.n = int64(size), 0
	}
}

// complete takes the records whose frames have been fed in full.
func (s *scanner) complete() []record {
	n := len(s.records)
	for n > 0 && s.records[n-1].offset+int64(s.records[n-1].size) > s.pos {
		n--
	}
	done := s.records[:n:n]
	s.records = s.records[n:]
	return done
}

// chunkIndex writes one chunk's index from its own goroutine, so that neither
// a sync nor an index write ever holds up the media writer.
type chunkIndex struct {
	path string
	log  *slog.Logger
	// Fails the chunk itself (a lostWrite); it must not block
	failMedia func(error)

	mu   sync.Mutex
	scan scanner
	off  bool // no index (any more): nothing is collected

	started bool
	finish  chan struct{}
	done    chan struct{}
	quit    atomic.Bool // write no more records
}

// feed takes the bytes just written to the chunk.
func (x *chunkIndex) feed(p []byte) {
	x.mu.Lock()
	defer x.mu.Unlock()
	if !x.off {
		x.scan.feed(p)
	}
}

// disable stops collecting records: false if that was already so.
func (x *chunkIndex) disable() bool {
	x.mu.Lock()
	defer x.mu.Unlock()
	first := !x.off
	x.off, x.scan.records = true, nil
	return first
}

// fail ends the index, warning the first time.
func (x *chunkIndex) fail(err error) {
	if x.disable() {
		x.log.Warn("chunk recorded without a complete index", "file", x.path, "err", err)
	}
}

// start creates the index of the chunk being written to media.
func (x *chunkIndex) start(media string) {
	slots := indexSlots
	select {
	case slots <- struct{}{}:
	default:
		x.fail(errors.New("too many indexes still waiting for storage"))
		return
	}
	// One left without its chunk (which the caller has checked)
	if err := os.Remove(x.path); err != nil && !errors.Is(err, os.ErrNotExist) {
		x.fail(err)
		<-slots
		return
	}
	out, err := createFile(x.path)
	if err != nil {
		x.fail(err)
		<-slots
		return
	}
	if _, err = out.Write([]byte(indexMagic)); err == nil {
		var f syncFile
		if f, err = openSync(media); err == nil {
			x.started, x.finish, x.done = true, make(chan struct{}), make(chan struct{})
			go x.run(f, out, slots, indexEvery)
			return
		}
	}
	x.fail(err)
	_ = out.Close()
	<-slots
}

func (x *chunkIndex) run(media syncFile, out indexFile, slots chan struct{}, every time.Duration) {
	defer close(x.done)
	defer func() { <-slots }()
	defer func() { _ = media.Close() }()
	defer func() {
		if err := out.Close(); err != nil {
			x.fail(err)
		}
	}()
	tick := time.NewTicker(every)
	defer tick.Stop()
	for last := false; !last; {
		select {
		case <-tick.C:
		case <-x.finish:
			last = true
		}
		if err := x.flush(media, out); err != nil {
			x.fail(err)
			return
		}
	}
}

// flush syncs the chunk, then appends the records of what it held before the
// sync, and syncs the index, so that other hosts see them.
func (x *chunkIndex) flush(media syncFile, out indexFile) error {
	if x.quit.Load() {
		return nil
	}
	x.mu.Lock()
	records, scanErr := x.scan.complete(), x.scan.err
	x.mu.Unlock()
	if len(records) > 0 {
		if err := media.Sync(); err != nil {
			if lostWrite(err) {
				x.failMedia(err)
			}
			return err
		}
		if x.quit.Load() {
			return nil
		}
		b := make([]byte, 0, len(records)*indexRecordSize)
		for _, r := range records {
			b = r.appendTo(b)
		}
		if _, err := out.Write(b); err != nil {
			return err
		}
		if err := out.Sync(); err != nil {
			return err
		}
	}
	return scanErr
}

// close ends the index, appending the rest of the records if complete is set.
// It waits at most indexCloseWait: after that nothing more is appended, and
// the goroutine ends when the storage lets it.
func (x *chunkIndex) close(complete bool) {
	if !x.started {
		return
	}
	x.started = false
	if !complete {
		x.quit.Store(true)
	}
	close(x.finish)
	t := time.NewTimer(indexCloseWait)
	defer t.Stop()
	select {
	case <-x.done:
	case <-t.C:
		x.quit.Store(true)
		x.fail(errors.New("the storage did not answer in time"))
	}
}
