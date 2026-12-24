package webm

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"math/rand/v2"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"testing"
	"time"
)

var testAVCC = []byte{1, 0x42, 0xc0, 0x28, 0xff, 0xe1, 0, 4, 0x67, 0x42, 0xc0, 0x28, 1, 0, 2, 0x68, 0xcb}

type logBuf struct {
	mu sync.Mutex
	b  bytes.Buffer
}

func (l *logBuf) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.b.Write(p)
}

func (l *logBuf) warnings() int {
	l.mu.Lock()
	defer l.mu.Unlock()
	return strings.Count(l.b.String(), "level=WARN")
}

// restore puts the package's test seams back afterwards.
func restore(t *testing.T) {
	every, wait, slots, open, create := indexEvery, indexCloseWait, indexSlots, openSync, createFile
	t.Cleanup(func() {
		indexEvery, indexCloseWait, indexSlots, openSync, createFile = every, wait, slots, open, create
	})
}

func newChunk(t *testing.T) (*Writer, string, *logBuf) {
	t.Helper()
	path := filepath.Join(t.TempDir(), "c-000001.mkv")
	logs := &logBuf{}
	w, err := CreateH264(path, 640, 360, testAVCC, true, []byte{0x11, 0x90}, slog.New(slog.NewTextHandler(logs, nil)))
	if err != nil {
		t.Fatal(err)
	}
	return w, path, logs
}

// write writes seconds of 30 fps video (a keyframe every 2 s) and audio,
// each frame's bytes its own. Some audio is behind the video before it, as
// in a recording. It returns the number of frames.
func write(t *testing.T, w *Writer, seconds int) int {
	t.Helper()
	r := rand.New(rand.NewPCG(1, 2))
	frame := func(n int) []byte {
		b := make([]byte, n)
		for i := range b {
			b[i] = byte(r.Uint32())
		}
		binary.BigEndian.PutUint32(b, uint32(n-4))
		b[4] = 0x41
		return b
	}
	frames := 0
	for i := range seconds * 30 {
		ms := int64(i * 1000 / 30)
		video := frame(20 + r.IntN(3000))
		if i%60 == 0 {
			video[4] = 0x65 // an IDR slice, so ffprobe calls it a keyframe too
		}
		if err := w.WriteVideo(i%60 == 0, ms, video); err != nil {
			t.Fatal(err)
		}
		if err := w.WriteAudio(max(ms-15, 0), frame(5+r.IntN(200))); err != nil {
			t.Fatal(err)
		}
		frames += 2
	}
	return frames
}

func readIndex(t *testing.T, path string) []record {
	t.Helper()
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if len(b) < 8 || string(b[:8]) != "SRIDX\x00\x00\x01" {
		t.Fatalf("header %q", b[:min(len(b), 8)])
	}
	var rs []record
	for b = b[8:]; len(b) >= 20; b = b[20:] {
		if b[18] != 0 || b[19] != 0 {
			t.Fatal("reserved bytes set")
		}
		rs = append(rs, record{
			offset: int64(binary.LittleEndian.Uint64(b)), size: binary.LittleEndian.Uint32(b[8:]),
			ms: binary.LittleEndian.Uint32(b[12:]), track: b[16], flags: b[17],
		})
	}
	if len(b) != 0 {
		t.Fatalf("%d bytes left over", len(b))
	}
	return rs
}

// The index against ffprobe's own walk of the file: every packet's track,
// time, size, keyframe flag and bytes.
func TestIndexMatchesAFullWalkOfTheChunk(t *testing.T) {
	w, path, logs := newChunk(t)
	frames := write(t, w, 13)
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	var probe struct {
		Packets []struct {
			Stream int    `json:"stream_index"`
			PTS    int64  `json:"pts"`
			Size   string `json:"size"`
			Flags  string `json:"flags"`
			Hash   string `json:"data_hash"`
		} `json:"packets"`
	}
	out := ffprobe(t, "-v", "quiet", "-show_packets", "-show_data_hash", "sha256", "-of", "json", path)
	if err := json.Unmarshal(out, &probe); err != nil {
		t.Fatal(err)
	}
	rs := readIndex(t, IndexPath(path))
	if len(rs) != frames || len(probe.Packets) != frames {
		t.Fatalf("%d records, %d packets, %d frames", len(rs), len(probe.Packets), frames)
	}
	file, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	for i, p := range probe.Packets {
		r := rs[i]
		size, _ := strconv.Atoi(p.Size)
		sum := fmt.Sprintf("SHA256:%x", sha256.Sum256(file[r.offset:r.offset+int64(r.size)]))
		key := strings.HasPrefix(p.Flags, "K")
		if int(r.track) != p.Stream+1 || int64(r.ms) != p.PTS || int(r.size) != size ||
			(r.flags == 1) != key || !strings.EqualFold(sum, p.Hash) {
			t.Fatalf("packet %d: record %+v, ffprobe %+v", i, r, p)
		}
	}
	if logs.warnings() != 0 {
		t.Fatal("warnings")
	}

	// However the writes are split, the records are the same
	for _, step := range []func() int{func() int { return 1 }, func() int { return 1 + rand.IntN(5000) }} {
		var s scanner
		var got []record
		for rest := file; len(rest) > 0; {
			n := min(step(), len(rest))
			s.feed(rest[:n])
			rest = rest[n:]
			for _, r := range s.complete() {
				if r.offset+int64(r.size) > s.pos {
					t.Fatal("a record before its frame")
				}
				got = append(got, r)
			}
		}
		if s.err != nil || fmt.Sprint(got) != fmt.Sprint(rs) {
			t.Fatalf("split feed: %v, %d records", s.err, len(got))
		}
	}
}

func TestScannerStopsAtDataItDoesNotKnow(t *testing.T) {
	for name, data := range map[string][]byte{
		"no id":                {0, 0, 0},
		"long id":              {0x08, 1, 2, 3, 4, 0x80},
		"no size":              {0x81, 0},
		"unknown size":         {0xAB, 0xff},
		"huge timecode":        {0xE7, 0x89},
		"short block":          {0xA3, 0x82, 0x81, 0},
		"other track":          {0xA3, 0x85, 0x83, 0, 0, 0, 0},
		"laced block":          {0xA3, 0x85, 0x81, 0, 0, 0x02, 0},
		"after a good element": {0xEC, 0x81, 0, 0},
	} {
		var s scanner
		s.feed(data)
		if s.err == nil || len(s.records) != 0 {
			t.Errorf("%s: err %v, records %v", name, s.err, s.records)
		}
	}
}

// eventually polls cond, for up to 5 s.
func eventually(t *testing.T, what string, cond func() bool) {
	t.Helper()
	for range 5000 {
		if cond() {
			return
		}
		<-time.After(time.Millisecond)
	}
	t.Fatalf("timed out waiting for %s", what)
}

func size(path string) int64 {
	st, err := os.Stat(path)
	if err != nil {
		return -1
	}
	return st.Size()
}

// fakeSync stands in for the chunk's second descriptor.
type fakeSync struct {
	sync  func() error
	close func()
}

func (f fakeSync) Sync() error { return f.sync() }
func (f fakeSync) Close() error {
	if f.close != nil {
		f.close()
	}
	return nil
}

type checkedFile struct {
	indexFile
	write func([]byte) error
}

func (c checkedFile) Write(p []byte) (int, error) {
	if err := c.write(p); err != nil {
		return 0, err
	}
	return c.indexFile.Write(p)
}

// wrapIndexWrites runs check on every write to an index; an error fails it.
func wrapIndexWrites(t *testing.T, check func([]byte) error) {
	create := createFile
	createFile = func(path string) (indexFile, error) {
		f, err := create(path)
		return checkedFile{f, check}, err
	}
}

// The open chunk is indexed while it is written, and only with frames that
// were synced first.
func TestRecordsFollowTheSyncOfTheirBytes(t *testing.T) {
	restore(t)
	indexEvery = time.Millisecond
	var synced, appended atomic.Int64
	openSync = func(path string) (syncFile, error) {
		return fakeSync{sync: func() error { synced.Store(size(path)); return nil }}, nil
	}
	wrapIndexWrites(t, func(p []byte) error {
		if len(p)%20 != 0 {
			return nil // the header
		}
		for ; len(p) > 0; p = p[20:] {
			end := int64(binary.LittleEndian.Uint64(p)) + int64(binary.LittleEndian.Uint32(p[8:]))
			if end > synced.Load() {
				t.Errorf("record ending at %d appended with %d synced", end, synced.Load())
			}
			appended.Add(1)
		}
		return nil
	})
	w, path, _ := newChunk(t)
	frames := write(t, w, 8)
	// The muxer may hold the last frame; the rest is indexed while open
	eventually(t, "the open chunk's records", func() bool { return appended.Load() >= int64(frames-1) })
	if _, err := os.Stat(path + PartSuffix); err != nil {
		t.Fatal(err)
	}
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	if got := len(readIndex(t, IndexPath(path))); got != frames {
		t.Fatalf("%d records of %d", got, frames)
	}
}

// Close appends what is left before the chunk gets its final name, waiting
// for a slow sync.
func TestIndexIsCompleteBeforeTheRename(t *testing.T) {
	restore(t)
	indexEvery = time.Hour
	var path string
	openSync = func(string) (syncFile, error) {
		return fakeSync{sync: func() error {
			<-time.After(50 * time.Millisecond)
			if _, err := os.Stat(path); err == nil {
				t.Error("renamed before the index was written")
			}
			return nil
		}}, nil
	}
	var records atomic.Int64
	wrapIndexWrites(t, func(p []byte) error {
		if _, err := os.Stat(path); err == nil {
			t.Error("renamed before the index was written")
		}
		if len(p)%20 == 0 {
			records.Add(int64(len(p) / 20))
		}
		return nil
	})
	w, p, _ := newChunk(t)
	path = p
	frames := write(t, w, 1)
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	if records.Load() != int64(frames) {
		t.Fatalf("%d records of %d", records.Load(), frames)
	}
}

// Storage whose sync hangs: writing goes on, Close gives up after its bound
// and finishes the chunk, no more goroutines than slots are left behind, and
// nothing is appended when the storage comes back.
func TestHangingSync(t *testing.T) {
	restore(t)
	indexEvery, indexCloseWait = time.Millisecond, 50*time.Millisecond
	indexSlots = make(chan struct{}, 3)
	release := make(chan struct{})
	var hung, closed atomic.Int64
	openSync = func(string) (syncFile, error) {
		return fakeSync{
			sync:  func() error { hung.Add(1); <-release; return nil },
			close: func() { closed.Add(1) },
		}, nil
	}
	before := runtime.NumGoroutine()
	var paths []string
	var allLogs []*logBuf
	for i := range 10 {
		w, path, logs := newChunk(t)
		start := time.Now()
		write(t, w, 2)
		if i < 3 {
			eventually(t, "the sync to hang", func() bool { return hung.Load() == int64(i+1) })
		}
		write(t, w, 2) // while it hangs
		if err := w.Close(); err != nil {
			t.Fatal(err)
		}
		if took := time.Since(start); took > 3*time.Second {
			t.Fatalf("chunk took %v", took)
		}
		if logs.warnings() != 1 {
			t.Fatalf("chunk %d: %d warnings", i, logs.warnings())
		}
		paths, allLogs = append(paths, path), append(allLogs, logs)
	}
	if n := runtime.NumGoroutine() - before; n > 3 {
		t.Fatalf("%d goroutines left", n)
	}
	for i, path := range paths {
		if size(path) <= 0 {
			t.Fatalf("chunk %d not finished", i)
		}
		if i >= 3 && size(IndexPath(path)) != -1 {
			t.Fatalf("chunk %d has an index", i)
		}
	}
	close(release)
	eventually(t, "the goroutines to end", func() bool { return closed.Load() == 3 && len(indexSlots) == 0 })
	for i, logs := range allLogs {
		if logs.warnings() != 1 {
			t.Fatalf("chunk %d warned %d times", i, logs.warnings())
		}
	}
	for _, path := range paths[:3] {
		if got := size(IndexPath(path)); got != 8 {
			t.Fatalf("appended late: %d bytes", got)
		}
	}
}

// A failing sync or index write (a full disk) ends the index, with one
// warning; the chunk is recorded in full.
func TestIndexFailuresDoNotStopTheRecording(t *testing.T) {
	full := errors.New("no space left on device")
	for name, inject := range map[string]func(*testing.T){
		"create": func(*testing.T) {
			createFile = func(string) (indexFile, error) { return nil, full }
		},
		"header": func(t *testing.T) {
			wrapIndexWrites(t, func([]byte) error { return full })
		},
		"open for sync": func(*testing.T) {
			openSync = func(string) (syncFile, error) { return nil, full }
		},
		// Sync errors that don't mean lost data
		"sync unsupported": func(*testing.T) { failMediaSync(syscall.EINVAL) },
		"sync missing":     func(*testing.T) { failMediaSync(syscall.ENOSYS) },
		"append": func(t *testing.T) {
			wrapIndexWrites(t, func(p []byte) error {
				if len(p)%20 == 0 {
					return full
				}
				return nil
			})
		},
	} {
		t.Run(name, func(t *testing.T) {
			restore(t)
			indexEvery = time.Millisecond
			inject(t)
			w, path, logs := newChunk(t)
			write(t, w, 2)
			<-time.After(20 * time.Millisecond)
			write(t, w, 2)
			if err := w.Close(); err != nil {
				t.Fatal(err)
			}
			if size(path) <= 0 || size(IndexPath(path)) > 8 {
				t.Fatalf("chunk %d bytes, index %d", size(path), size(IndexPath(path)))
			}
			if logs.warnings() != 1 || len(indexSlots) != 0 {
				t.Fatalf("%d warnings, %d slots held", logs.warnings(), len(indexSlots))
			}
		})
	}
}

func failMediaSync(err error) {
	openSync = func(path string) (syncFile, error) {
		return fakeSync{sync: func() error { return &os.PathError{Op: "sync", Path: path, Err: err} }}, nil
	}
}

// A sync of the chunk that reports lost data fails the chunk, whether it
// happens while the chunk is open or as it closes.
func TestLostWriteAtSyncFailsTheChunk(t *testing.T) {
	for _, errno := range []syscall.Errno{syscall.EIO, syscall.ENOSPC, syscall.EDQUOT} {
		for _, when := range []string{"open", "closing"} {
			t.Run(fmt.Sprintf("%d %s", errno, when), func(t *testing.T) {
				restore(t)
				indexEvery = time.Hour
				if when == "open" {
					indexEvery = time.Millisecond
				}
				failMediaSync(errno)
				// Not before the frames are written
				written := make(chan struct{})
				open := openSync
				openSync = func(path string) (syncFile, error) {
					f, err := open(path)
					return fakeSync{sync: func() error { <-written; return f.Sync() }}, err
				}
				w, path, _ := newChunk(t)
				write(t, w, 2)
				close(written)
				if when == "open" {
					eventually(t, "the writer to fail", func() bool { return w.file.Err() != nil })
					if err := w.WriteVideo(false, 3000, []byte{0, 0, 0, 1, 0x41}); !errors.Is(err, errno) {
						t.Fatalf("write: %v", err)
					}
				}
				if err := w.Close(); !errors.Is(err, errno) {
					t.Fatalf("close: %v", err)
				}
				if size(path) != -1 || size(path+PartSuffix) <= 0 || len(indexSlots) != 0 {
					t.Fatalf("chunk %d, part %d, slots %d", size(path), size(path+PartSuffix), len(indexSlots))
				}
			})
		}
	}
}

type syncedIndex struct {
	indexFile
	sync func() error
}

func (s syncedIndex) Sync() error { return s.sync() }

// wrapIndexSync replaces the sync of every index with sync, given its path.
func wrapIndexSync(sync func(string) error) {
	create := createFile
	createFile = func(path string) (indexFile, error) {
		f, err := create(path)
		return syncedIndex{f, func() error { return sync(path) }}, err
	}
}

func TestAppendedRecordsAreSynced(t *testing.T) {
	restore(t)
	indexEvery = time.Millisecond
	var synced atomic.Int64
	wrapIndexSync(func(path string) error { synced.Store(size(path)); return nil })
	w, path, _ := newChunk(t)
	frames := write(t, w, 2)
	eventually(t, "the records to be synced", func() bool { return synced.Load() >= int64(8+20*(frames-1)) })
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	if synced.Load() != size(IndexPath(path)) {
		t.Fatalf("%d bytes synced of %d", synced.Load(), size(IndexPath(path)))
	}
}

// A failed sync of the index, even one reporting lost data, ends the index
// and nothing else.
func TestIndexSyncFailureDoesNotStopTheRecording(t *testing.T) {
	restore(t)
	indexEvery = time.Millisecond
	wrapIndexSync(func(string) error { return syscall.EIO })
	w, path, logs := newChunk(t)
	write(t, w, 2)
	eventually(t, "the index to fail", func() bool { return logs.warnings() == 1 })
	write(t, w, 2)
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	if size(path) <= 0 || len(indexSlots) != 0 {
		t.Fatalf("chunk %d bytes, %d slots held", size(path), len(indexSlots))
	}
}

func TestAbortReleasesTheIndex(t *testing.T) {
	restore(t)
	indexEvery = time.Millisecond
	var closed atomic.Int64
	openSync = func(string) (syncFile, error) {
		return fakeSync{sync: func() error { return nil }, close: func() { closed.Add(1) }}, nil
	}
	w, path, _ := newChunk(t)
	write(t, w, 1)
	w.Abort()
	w.Abort()
	if closed.Load() != 1 || len(indexSlots) != 0 || size(path) != -1 || size(path+PartSuffix) <= 0 {
		t.Fatalf("closed %d, slots %d, chunk %d", closed.Load(), len(indexSlots), size(path))
	}
}

// Every recording's open chunk gets an index, however many are configured.
func TestIndexesAreSizedForTheSessions(t *testing.T) {
	restore(t)
	const sessions = 100
	SizeIndexes(sessions)
	for range sessions {
		w, _, logs := newChunk(t)
		defer func() { _ = w.Close() }()
		if logs.warnings() != 0 {
			t.Fatal("a session's chunk has no index")
		}
	}
}

// An index is never overwritten while its chunk exists; one without its
// chunk is replaced.
func TestLeftoverIndex(t *testing.T) {
	for _, chunk := range []string{"c-000001.mkv", "c-000001.mkv.part", ""} {
		dir := t.TempDir()
		path := filepath.Join(dir, "c-000001.mkv")
		for _, f := range []string{chunk, "c-000001.idx"} {
			if f == "" {
				continue
			}
			if err := os.WriteFile(filepath.Join(dir, f), []byte("old"), 0o600); err != nil {
				t.Fatal(err)
			}
		}
		w, err := CreateH264(path, 640, 360, testAVCC, false, nil, slog.Default())
		if chunk != "" {
			if !errors.Is(err, os.ErrExist) || size(IndexPath(path)) != 3 {
				t.Fatalf("%s: %v, index %d bytes", chunk, err, size(IndexPath(path)))
			}
			continue
		}
		if err != nil {
			t.Fatal(err)
		}
		if err := w.WriteVideo(true, 0, []byte{0, 0, 0, 1, 0x65}); err != nil {
			t.Fatal(err)
		}
		if err := w.Close(); err != nil {
			t.Fatal(err)
		}
		if got := readIndex(t, IndexPath(path)); len(got) != 1 {
			t.Fatalf("records %v", got)
		}
	}
}

// A chunk whose media failed to write is not renamed, and its index stops.
func TestWriteErrorEndsTheIndex(t *testing.T) {
	restore(t)
	indexEvery = time.Hour
	w, path, _ := newChunk(t)
	write(t, w, 1)
	w.file.mu.Lock()
	w.file.err = errors.New("no space left on device")
	w.file.mu.Unlock()
	if err := w.Close(); err == nil {
		t.Fatal("no error")
	}
	if size(path) != -1 || size(IndexPath(path)) != 8 || len(indexSlots) != 0 {
		t.Fatalf("chunk %d, index %d, slots %d", size(path), size(IndexPath(path)), len(indexSlots))
	}
}
