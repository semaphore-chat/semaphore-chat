package control

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"testing"
	"time"

	"github.com/redis/go-redis/v9"
)

// redisClient connects to REDIS_ADDR (a throwaway Redis: scripts/test.sh
// starts one in Docker) or skips the test.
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
	if err := rdb.Ping(context.Background()).Err(); err != nil {
		t.Fatalf("redis: %v", err)
	}
	// A prefix per test keeps runs apart
	return rdb, fmt.Sprintf("test:%s:%d:", t.Name(), time.Now().UnixNano())
}

func spec(id string) Spec {
	return Spec{SessionID: id, Room: "room", Participant: "user", VideoTrackSid: "TR_v", Dir: "s/" + id, ChunkSeconds: 30}
}

func TestLeaseIsExclusiveAndExpires(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctx := context.Background()
	a := New(rdb, prefix, "rec-a", 300*time.Millisecond)
	b := New(rdb, prefix, "rec-b", 300*time.Millisecond)

	if ok, err := a.Claim(ctx, "s1"); err != nil || !ok {
		t.Fatalf("a claim: %v %v", ok, err)
	}
	if ok, _ := b.Claim(ctx, "s1"); ok {
		t.Fatal("b claimed a held lease")
	}
	if ok, _ := b.Renew(ctx, "s1"); ok {
		t.Fatal("b renewed a's lease")
	}
	if err := b.Release(ctx, "s1"); err != nil {
		t.Fatal(err)
	}
	if ok, _ := a.Renew(ctx, "s1"); !ok {
		t.Fatal("b's release removed a's lease")
	}
	// a stops renewing (a crash): the lease expires and b takes over
	deadline := time.Now().Add(3 * time.Second)
	for {
		ok, err := b.Claim(ctx, "s1")
		if err != nil {
			t.Fatal(err)
		}
		if ok {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("the lease never expired")
		}
		time.Sleep(50 * time.Millisecond)
	}
	if ok, _ := a.Renew(ctx, "s1"); ok {
		t.Fatal("a renewed b's lease after losing it")
	}
	// A release by the owner frees it at once
	if err := b.Release(ctx, "s1"); err != nil {
		t.Fatal(err)
	}
	if ok, _ := a.Claim(ctx, "s1"); !ok {
		t.Fatal("released lease not claimable")
	}
}

func TestWantedParsesAndValidates(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctx := context.Background()
	c := New(rdb, prefix, "rec", time.Second)
	good, _ := json.Marshal(spec("s1"))
	bad := spec("s2")
	bad.ChunkSeconds = 0
	badJSON, _ := json.Marshal(bad)
	rdb.HSet(ctx, prefix+"want", "s1", good, "s2", badJSON, "s3", "{not json", "s4", good)
	specs, errs, err := c.Wanted(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if len(specs) != 1 || specs["s1"].VideoTrackSid != "TR_v" {
		t.Fatalf("specs %+v", specs)
	}
	if len(errs) != 3 || errs["s2"] == nil || errs["s3"] == nil || errs["s4"] == nil {
		t.Fatalf("errors %v", errs)
	}
	if ok, _ := c.IsWanted(ctx, "s1"); !ok {
		t.Fatal("s1 not wanted")
	}
	rdb.HDel(ctx, prefix+"want", "s1")
	if ok, _ := c.IsWanted(ctx, "s1"); ok {
		t.Fatal("s1 still wanted")
	}
}

func TestSequenceEpochOpenChunkAndEvents(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctx := context.Background()
	a := New(rdb, prefix, "rec-a", time.Second)
	b := New(rdb, prefix, "rec-b", time.Second)

	// Sequence numbers continue across owners
	for want, c := range []*Control{a, a, b, a} {
		if n, err := c.NextSeq(ctx, "s1"); err != nil || n != want {
			t.Fatalf("seq %d: got %d %v", want, n, err)
		}
	}
	// The first epoch wins, with its clock
	if e, clk, _ := a.Epoch(ctx, "s1", 1000, "sr"); e != 1000 || clk != "sr" {
		t.Fatalf("epoch %d %s", e, clk)
	}
	if e, clk, _ := b.Epoch(ctx, "s1", 2000, "arrival"); e != 1000 || clk != "sr" {
		t.Fatalf("epoch after a second set %d %s", e, clk)
	}
	// An open chunk is handed over once, to the next lease holder
	if ok, _ := a.Claim(ctx, "s1"); !ok {
		t.Fatal("claim")
	}
	o := OpenChunk{Seq: 3, File: "c-000003.webm", StartSeconds: 90.5, Width: 3440, Height: 1440, HasAudio: true, Sync: "sr", EpochSync: "sr"}
	if err := a.SetOpenChunk(ctx, "s1", o); err != nil {
		t.Fatal(err)
	}
	if err := a.Release(ctx, "s1"); err != nil {
		t.Fatal(err)
	}
	if ok, _ := b.Claim(ctx, "s1"); !ok {
		t.Fatal("claim by b")
	}
	got, err := b.TakeOpenChunk(ctx, "s1")
	if err != nil || got == nil || *got != o {
		t.Fatalf("took %+v %v", got, err)
	}
	if again, _ := b.TakeOpenChunk(ctx, "s1"); again != nil {
		t.Fatal("open chunk taken twice")
	}

	if err := b.Release(ctx, "s1"); err != nil {
		t.Fatal(err)
	}
	if ok, _ := a.Claim(ctx, "s1"); !ok {
		t.Fatal("claim by a")
	}
	if err := a.Publish(ctx, Event{Type: EventChunk, SessionID: "s1", Seq: 3, File: "c-000003.webm",
		StartSeconds: 90.5, DurationSeconds: 30.033, Width: 3440, Height: 1440, HasAudio: true, Sync: "sr", EpochSync: "sr"}); err != nil {
		t.Fatal(err)
	}
	_ = a.Release(ctx, "s1")
	if ok, _ := b.Claim(ctx, "s1"); !ok {
		t.Fatal("claim by b")
	}
	if err := b.Publish(ctx, Event{Type: EventEnded, SessionID: "s1", Reason: "stopped"}); err != nil {
		t.Fatal(err)
	}
	msgs, err := rdb.XRange(ctx, prefix+"events", "-", "+").Result()
	if err != nil || len(msgs) != 2 {
		t.Fatalf("events %v %v", msgs, err)
	}
	m := msgs[0].Values
	if m["type"] != "chunk" || m["seq"] != "3" || m["startSeconds"] != "90.500000" ||
		m["durationSeconds"] != "30.033000" || m["recorder"] != "rec-a" || m["sync"] != "sr" || m["hasAudio"] != "true" ||
		m["epochSync"] != "sr" {
		t.Fatalf("chunk event %v", m)
	}
	if e := msgs[1].Values; e["type"] != "ended" || e["reason"] != "stopped" || e["recorder"] != "rec-b" {
		t.Fatalf("ended event %v", e)
	}

	if err := a.Forget(ctx, "s1"); err != nil {
		t.Fatal(err)
	}
	if n, _ := a.NextSeq(ctx, "s1"); n != 0 {
		t.Fatalf("seq after forget %d", n)
	}
}

func TestChangesAndHeartbeat(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	c := New(rdb, prefix, "rec", time.Second)
	ch := c.Changes(ctx)
	// The subscription is asynchronous: publish until it is heard
	deadline := time.Now().Add(3 * time.Second)
	heard := false
	for !heard && time.Now().Before(deadline) {
		rdb.Publish(ctx, prefix+"changed", "1")
		select {
		case <-ch:
			heard = true
		case <-time.After(100 * time.Millisecond):
		}
	}
	if !heard {
		t.Fatal("change not delivered")
	}
	if err := c.Heartbeat(ctx, 2, 8, time.Second); err != nil {
		t.Fatal(err)
	}
	ttl := rdb.PTTL(ctx, prefix+"node:rec").Val()
	if ttl <= 0 || ttl > time.Second {
		t.Fatalf("heartbeat ttl %v", ttl)
	}
}

func TestMarkEndedBlocksClaims(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctx := context.Background()
	a := New(rdb, prefix, "rec-a", time.Second)
	b := New(rdb, prefix, "rec-b", time.Second)
	if ok, _ := a.Claim(ctx, "s1"); !ok {
		t.Fatal("claim")
	}
	_, _ = a.NextSeq(ctx, "s1")
	if err := a.MarkEnded(ctx, "s1", time.Hour); err != nil {
		t.Fatal(err)
	}
	if ok, _ := b.Claim(ctx, "s1"); ok {
		t.Fatal("claimed an ended session")
	}
	if ttl := rdb.PTTL(ctx, prefix+"seq:s1").Val(); ttl <= 0 {
		t.Fatalf("session state does not expire: %v", ttl)
	}
	// Only the owner can mark it
	if ok, _ := b.Claim(ctx, "s2"); !ok {
		t.Fatal("claim s2")
	}
	if err := a.MarkEnded(ctx, "s2", time.Hour); err != nil {
		t.Fatal(err)
	}
	if v := rdb.Get(ctx, prefix+"lease:s2").Val(); v != "rec-b" {
		t.Fatalf("lease s2 = %q", v)
	}
}

// A recorder that lost its lease writes nothing about the session: it can't
// overwrite or delete the new owner's open chunk, take it, or report events.
func TestOnlyTheLeaseHolderWritesSessionState(t *testing.T) {
	rdb, prefix := redisClient(t)
	ctx := context.Background()
	old := New(rdb, prefix, "rec-old", 200*time.Millisecond)
	cur := New(rdb, prefix, "rec-new", time.Minute)
	if ok, _ := old.Claim(ctx, "s1"); !ok {
		t.Fatal("claim")
	}
	// old stops renewing; its lease expires and cur takes the session
	deadline := time.Now().Add(3 * time.Second)
	for ok := false; !ok; {
		if time.Now().After(deadline) {
			t.Fatal("lease never expired")
		}
		ok, _ = cur.Claim(ctx, "s1")
	}
	mine := OpenChunk{Seq: 7, File: "c-000007.webm", Sync: "sr", EpochSync: "sr"}
	if err := cur.SetOpenChunk(ctx, "s1", mine); err != nil {
		t.Fatal(err)
	}
	for name, err := range map[string]error{
		"set":     old.SetOpenChunk(ctx, "s1", OpenChunk{Seq: 6, File: "c-000006.webm"}),
		"clear":   old.ClearOpenChunk(ctx, "s1"),
		"publish": old.Publish(ctx, Event{Type: EventChunk, SessionID: "s1", Seq: 6, File: "c-000006.webm"}),
	} {
		if !errors.Is(err, ErrNotOwner) {
			t.Fatalf("%s by the old owner: %v", name, err)
		}
	}
	if _, err := old.TakeOpenChunk(ctx, "s1"); !errors.Is(err, ErrNotOwner) {
		t.Fatalf("take by the old owner: %v", err)
	}
	if n := rdb.XLen(ctx, prefix+"events").Val(); n != 0 {
		t.Fatalf("%d events from the old owner", n)
	}
	got, err := cur.TakeOpenChunk(ctx, "s1")
	if err != nil || got == nil || *got != mine {
		t.Fatalf("new owner's open chunk: %+v %v", got, err)
	}
}
