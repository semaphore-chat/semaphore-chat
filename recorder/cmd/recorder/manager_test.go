package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"os"
	"sync"
	"testing"
	"time"

	"github.com/redis/go-redis/v9"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/session"
)

// The manager against a real Redis (REDIS_ADDR; recorder/scripts/test.sh
// starts one), with a fake recording.

func redisClient(t *testing.T) (*redis.Client, string) {
	t.Helper()
	addr := os.Getenv("REDIS_ADDR")
	if addr == "" {
		if os.Getenv("REQUIRE_REDIS") == "1" {
			t.Fatal("REDIS_ADDR not set")
		}
		t.Skip("REDIS_ADDR not set")
	}
	rdb := redis.NewClient(&redis.Options{Addr: addr})
	t.Cleanup(func() { _ = rdb.Close() })
	return rdb, fmt.Sprintf("test:%s:%d:", t.Name(), time.Now().UnixNano())
}

var fast = timings{
	leaseTTL:       time.Second,
	renewEvery:     50 * time.Millisecond,
	stopAfter:      300 * time.Millisecond,
	callTimeout:    500 * time.Millisecond,
	pollEvery:      50 * time.Millisecond,
	heartbeatEvery: time.Second,
	heartbeatTTL:   2 * time.Second,
	endedKeep:      time.Minute,
	retryAfter:     200 * time.Millisecond,
	shutdownWait:   2 * time.Second,
}

// fakeRecording blocks until cancelled and records why, or returns result
// at once when set.
type fakeRecording struct {
	mu      sync.Mutex
	started int
	causes  []error
	result  []error // returned at once by the n-th call, if set
	running chan struct{}
}

func newFake() *fakeRecording { return &fakeRecording{running: make(chan struct{}, 10)} }

func (f *fakeRecording) run(ctx context.Context, _ control.Spec) error {
	f.mu.Lock()
	n := f.started
	f.started++
	f.mu.Unlock()
	if n < len(f.result) && f.result[n] != nil {
		return f.result[n]
	}
	f.running <- struct{}{}
	<-ctx.Done()
	f.mu.Lock()
	f.causes = append(f.causes, context.Cause(ctx))
	f.mu.Unlock()
	return context.Cause(ctx)
}

func (f *fakeRecording) cause(t *testing.T) error {
	t.Helper()
	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		f.mu.Lock()
		if len(f.causes) > 0 {
			c := f.causes[0]
			f.mu.Unlock()
			return c
		}
		f.mu.Unlock()
		time.Sleep(10 * time.Millisecond)
	}
	t.Fatal("the recording was not stopped")
	return nil
}

func waitRunning(t *testing.T, f *fakeRecording) {
	t.Helper()
	select {
	case <-f.running:
	case <-time.After(3 * time.Second):
		t.Fatal("the recording did not start")
	}
}

func want(t *testing.T, rdb *redis.Client, prefix, id string) {
	t.Helper()
	b, _ := json.Marshal(control.Spec{SessionID: id, Room: "r", Participant: "p", VideoTrackSid: "TR_v", Dir: "d", ChunkSeconds: 30})
	if err := rdb.HSet(context.Background(), prefix+"want", id, b).Err(); err != nil {
		t.Fatal(err)
	}
}

func eventTypes(t *testing.T, rdb *redis.Client, prefix string) []string {
	t.Helper()
	msgs, err := rdb.XRange(context.Background(), prefix+"events", "-", "+").Result()
	if err != nil {
		t.Fatal(err)
	}
	var types []string
	for _, m := range msgs {
		reason, _ := m.Values["reason"].(string)
		types = append(types, fmt.Sprint(m.Values["type"], ":", reason))
	}
	return types
}

func quietLog() *slog.Logger { return slog.New(slog.NewTextHandler(io.Discard, nil)) }

func start(t *testing.T, ctl controller, f *fakeRecording, tm timings) (*manager, context.CancelFunc) {
	t.Helper()
	m := newManager(ctl, 4, tm, quietLog(), f.run)
	loop, stopLoop := context.WithCancel(context.Background())
	go m.run(loop)
	t.Cleanup(func() { stopLoop(); m.shutdown() })
	return m, stopLoop
}

// A signal stops the reconcile loop, not the recordings; shutdown then hands
// each over (ErrShutdown, lease released) without reporting it failed.
func TestShutdownHandsRecordingsOver(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctl := control.New(rdb, prefix, "rec-a", fast.leaseTTL)
	f := newFake()
	want(t, rdb, prefix, "s1")
	m, stopLoop := start(t, ctl, f, fast)
	waitRunning(t, f)

	stopLoop() // what SIGTERM does
	time.Sleep(100 * time.Millisecond)
	f.mu.Lock()
	stoppedEarly := len(f.causes)
	f.mu.Unlock()
	if stoppedEarly != 0 {
		t.Fatal("the signal stopped the recording before shutdown")
	}
	m.shutdown()
	if c := f.cause(t); !errors.Is(c, session.ErrShutdown) {
		t.Fatalf("stopped with %v, want ErrShutdown", c)
	}
	if types := eventTypes(t, rdb, prefix); len(types) != 0 {
		t.Fatalf("events on shutdown: %v", types)
	}
	if n := rdb.Exists(context.Background(), prefix+"lease:s1").Val(); n != 0 {
		t.Fatal("lease not released")
	}
}

// Removed from want: stopped, reported ended, released and forgotten.
func TestStopReportsEndedAndReleases(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctl := control.New(rdb, prefix, "rec-a", fast.leaseTTL)
	f := newFake()
	want(t, rdb, prefix, "s1")
	start(t, ctl, f, fast)
	waitRunning(t, f)
	rdb.Set(context.Background(), prefix+"seq:s1", 3, 0)
	rdb.HDel(context.Background(), prefix+"want", "s1")
	if c := f.cause(t); !errors.Is(c, session.ErrStopped) {
		t.Fatalf("stopped with %v", c)
	}
	deadline := time.Now().Add(3 * time.Second)
	for rdb.Exists(context.Background(), prefix+"lease:s1").Val() != 0 && time.Now().Before(deadline) {
		time.Sleep(10 * time.Millisecond)
	}
	if types := eventTypes(t, rdb, prefix); len(types) != 1 || types[0] != "ended:stopped" {
		t.Fatalf("events %v", types)
	}
	if n := rdb.Exists(context.Background(), prefix+"lease:s1", prefix+"seq:s1").Val(); n != 0 {
		t.Fatal("lease or sequence left behind")
	}
}

// Another recorder holds the lease now: stop at once, report nothing.
func TestLeaseTakenStopsTheRecording(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctl := control.New(rdb, prefix, "rec-a", fast.leaseTTL)
	f := newFake()
	want(t, rdb, prefix, "s1")
	start(t, ctl, f, fast)
	waitRunning(t, f)
	rdb.Set(context.Background(), prefix+"lease:s1", "rec-b", time.Minute)
	if c := f.cause(t); !errors.Is(c, session.ErrLeaseLost) {
		t.Fatalf("stopped with %v", c)
	}
	if types := eventTypes(t, rdb, prefix); len(types) != 0 {
		t.Fatalf("events %v", types)
	}
	if v := rdb.Get(context.Background(), prefix+"lease:s1").Val(); v != "rec-b" {
		t.Fatalf("the other recorder's lease was touched: %q", v)
	}
}

// renewFails makes every renewal fail, as when this recorder can't reach Redis.
type renewFails struct{ *control.Control }

func (renewFails) Renew(context.Context, string) (bool, error) {
	return false, errors.New("unreachable")
}

// When renewals fail, the recording stops before its lease can expire, so
// no other recorder can have claimed it while this one still records.
func TestFailingRenewalsStopBeforeTheLeaseExpires(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctl := renewFails{control.New(rdb, prefix, "rec-a", fast.leaseTTL)}
	f := newFake()
	want(t, rdb, prefix, "s1")
	start(t, ctl, f, fast)
	waitRunning(t, f)
	claimed := time.Now()
	if c := f.cause(t); !errors.Is(c, session.ErrLeaseLost) {
		t.Fatalf("stopped with %v", c)
	}
	if elapsed := time.Since(claimed); elapsed >= fast.leaseTTL {
		t.Fatalf("stopped %v after the claim, the lease lasts %v", elapsed, fast.leaseTTL)
	}
	if v := rdb.Get(context.Background(), prefix+"lease:s1").Val(); v != "rec-a" {
		t.Fatalf("lease %q: it expired before the recording stopped", v)
	}
}

// A failed recording is reported, released, and retried after a while.
func TestFailedRecordingIsRetried(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctl := control.New(rdb, prefix, "rec-a", fast.leaseTTL)
	f := newFake()
	f.result = []error{errors.New("track not found")}
	want(t, rdb, prefix, "s1")
	start(t, ctl, f, fast)
	waitRunning(t, f) // the second attempt
	if types := eventTypes(t, rdb, prefix); len(types) != 1 || types[0] != "failed:" {
		t.Fatalf("events %v", types)
	}
}

func TestCodecChangeFailsWithItsCode(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctl := control.New(rdb, prefix, "rec-a", fast.leaseTTL)
	f := newFake()
	f.result = []error{fmt.Errorf("%w: h264 to video/VP8", session.ErrCodecChanged)}
	want(t, rdb, prefix, "s1")
	start(t, ctl, f, fast)
	waitRunning(t, f) // the second attempt
	msgs, err := rdb.XRange(context.Background(), prefix+"events", "-", "+").Result()
	if err != nil {
		t.Fatal(err)
	}
	if len(msgs) != 1 || msgs[0].Values["type"] != "failed" || msgs[0].Values["code"] != "codec_changed" {
		t.Fatalf("events %v", msgs)
	}
}
