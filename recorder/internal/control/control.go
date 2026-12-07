// Package control is the recorder's side of its Redis contract with the
// backend. All keys start with a prefix (default "replay:rec:"):
//
//	want                hash: session id -> Spec JSON. The backend sets an entry
//	                    to start a recording and deletes it to stop one.
//	changed             pub/sub channel: the backend publishes after changing
//	                    want, so recorders don't wait for their next poll.
//	lease:<session>     the recorder id holding the session (PX lease, renewed).
//	seq:<session>       INCR counter: chunk sequence numbers across owners.
//	epoch:<session>     the session's timeline zero, "<unix ns> <sync>", set once.
//	open:<session>      JSON of the chunk being written (to recover it after a crash).
//	events              stream of Event (XADD), read by the backend.
//
// Everything a recorder writes about a session (open chunk, events) is
// written only while it holds the session's lease, checked in the same
// script, so a recorder that lost its lease can't overwrite or delete the
// new owner's state or report a chunk that overlaps the new owner's.
//
//	node:<recorder>     heartbeat JSON {active, capacity}, with a TTL.
package control

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strconv"
	"strings"
	"time"

	"github.com/redis/go-redis/v9"
)

// Spec is what the backend asks to record.
type Spec struct {
	SessionID string `json:"sessionId"`
	Room      string `json:"room"`
	// The sharing participant and its tracks; AudioTrackSid may be empty
	Participant   string `json:"participantIdentity"`
	VideoTrackSid string `json:"videoTrackSid"`
	AudioTrackSid string `json:"audioTrackSid,omitempty"`
	// Directory for the chunks, relative to the recorder's output path
	Dir          string  `json:"dir"`
	ChunkSeconds float64 `json:"chunkSeconds"`
}

// Validate checks the fields a recording needs.
func (s Spec) Validate() error {
	switch {
	case s.SessionID == "", s.Room == "", s.Participant == "", s.VideoTrackSid == "", s.Dir == "":
		return errors.New("sessionId, room, participantIdentity, videoTrackSid and dir are required")
	case s.ChunkSeconds < 2 || s.ChunkSeconds > 600:
		return fmt.Errorf("chunkSeconds %v out of range [2, 600]", s.ChunkSeconds)
	}
	return nil
}

// Event types.
const (
	EventStarted = "started" // the first chunk opened
	EventChunk   = "chunk"   // a chunk finished (or was recovered)
	EventEnded   = "ended"   // the recording stopped for good (Reason says why)
	EventFailed  = "failed"  // the recording could not run (Error says why)
)

// Event is one entry of the events stream. Times are seconds on the
// session's timeline (from its epoch).
type Event struct {
	Type      string
	SessionID string
	Recorder  string
	// chunk
	Seq             int
	File            string // relative to the session's Dir
	StartSeconds    float64
	DurationSeconds float64 // 0 when unknown (a recovered chunk)
	Width, Height   int
	HasAudio        bool
	Sync            string // "sr" or "arrival"
	// The clock the session's epoch was taken on. When it differs from Sync
	// (another recorder took over and mapped by the other clock), this
	// chunk's StartSeconds is off by the sender's clock offset from the
	// recorder's: treat it as a discontinuity.
	EpochSync string
	Recovered bool
	// The chunk's codecs ("vp8" with "opus", or "h264" with "aac"), and for
	// H.264 a hash of its parameter sets: a chunk with another hash needs
	// another decoder configuration
	Codec      string
	AudioCodec string
	SPSHash    string
	// ended / failed
	Reason string
	Error  string
	// failed: a machine-readable reason, when there is one
	// ("unsupported_codec": the share's codec can't be recorded;
	// "codec_changed": its video codec changed mid-share)
	Code string
}

func (e Event) values() map[string]any {
	v := map[string]any{"type": e.Type, "sessionId": e.SessionID, "recorder": e.Recorder}
	switch e.Type {
	case EventChunk:
		v["seq"] = e.Seq
		v["file"] = e.File
		v["startSeconds"] = strconv.FormatFloat(e.StartSeconds, 'f', 6, 64)
		if e.DurationSeconds > 0 {
			v["durationSeconds"] = strconv.FormatFloat(e.DurationSeconds, 'f', 6, 64)
		}
		v["width"] = e.Width
		v["height"] = e.Height
		v["hasAudio"] = strconv.FormatBool(e.HasAudio)
		v["sync"] = e.Sync
		v["epochSync"] = e.EpochSync
		v["recovered"] = strconv.FormatBool(e.Recovered)
		if e.Codec != "" {
			v["codec"] = e.Codec
		}
		if e.HasAudio && e.AudioCodec != "" {
			v["audioCodec"] = e.AudioCodec
		}
		if e.SPSHash != "" {
			v["spsHash"] = e.SPSHash
		}
	case EventEnded:
		v["reason"] = e.Reason
	case EventFailed:
		v["error"] = e.Error
		if e.Code != "" {
			v["code"] = e.Code
		}
	}
	return v
}

// OpenChunk is the chunk being written, kept in Redis so that another
// recorder can finish it (rename and report it) after a crash.
type OpenChunk struct {
	Seq          int     `json:"seq"`
	File         string  `json:"file"`
	StartSeconds float64 `json:"startSeconds"`
	Width        int     `json:"width"`
	Height       int     `json:"height"`
	HasAudio     bool    `json:"hasAudio"`
	Sync         string  `json:"sync"`
	EpochSync    string  `json:"epochSync"`
	// The video codec ("vp8" when absent: records from before H.264)
	Codec   string `json:"codec,omitempty"`
	SPSHash string `json:"spsHash,omitempty"`
}

// Control talks to Redis for one recorder.
type Control struct {
	rdb      redis.UniversalClient
	prefix   string
	id       string
	leaseTTL time.Duration
	// Events stream length cap (approximate)
	maxEvents int64
}

// New returns a Control for recorder id.
func New(rdb redis.UniversalClient, prefix, id string, leaseTTL time.Duration) *Control {
	return &Control{rdb: rdb, prefix: prefix, id: id, leaseTTL: leaseTTL, maxEvents: 10000}
}

// ID returns the recorder id.
func (c *Control) ID() string { return c.id }

func (c *Control) key(parts ...string) string {
	k := c.prefix
	for i, p := range parts {
		if i > 0 {
			k += ":"
		}
		k += p
	}
	return k
}

// Ping checks the connection.
func (c *Control) Ping(ctx context.Context) error { return c.rdb.Ping(ctx).Err() }

// Wanted returns the sessions the backend wants recorded. Entries that don't
// parse are returned in bad.
func (c *Control) Wanted(ctx context.Context) (specs map[string]Spec, bad map[string]error, err error) {
	raw, err := c.rdb.HGetAll(ctx, c.key("want")).Result()
	if err != nil {
		return nil, nil, err
	}
	specs, bad = map[string]Spec{}, map[string]error{}
	for id, v := range raw {
		var s Spec
		if err := json.Unmarshal([]byte(v), &s); err != nil {
			bad[id] = err
			continue
		}
		if s.SessionID != id {
			bad[id] = fmt.Errorf("sessionId %q under key %q", s.SessionID, id)
			continue
		}
		if err := s.Validate(); err != nil {
			bad[id] = err
			continue
		}
		specs[id] = s
	}
	return specs, bad, nil
}

// IsWanted reports whether a session is still wanted.
func (c *Control) IsWanted(ctx context.Context, session string) (bool, error) {
	return c.rdb.HExists(ctx, c.key("want"), session).Result()
}

// Changes returns a channel that receives when the backend signals a change
// to want. Close the context to stop it.
func (c *Control) Changes(ctx context.Context) <-chan struct{} {
	out := make(chan struct{}, 1)
	sub := c.rdb.Subscribe(ctx, c.key("changed"))
	go func() {
		defer func() { _ = sub.Close() }()
		ch := sub.Channel()
		for {
			select {
			case <-ctx.Done():
				return
			case _, ok := <-ch:
				if !ok {
					return
				}
				select {
				case out <- struct{}{}:
				default:
				}
			}
		}
	}()
	return out
}

// Claim takes a session's lease if nobody holds it.
func (c *Control) Claim(ctx context.Context, session string) (bool, error) {
	return c.rdb.SetNX(ctx, c.key("lease", session), c.id, c.leaseTTL).Result()
}

var renewScript = redis.NewScript(`
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("PEXPIRE", KEYS[1], ARGV[2])
end
return 0`)

var releaseScript = redis.NewScript(`
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("DEL", KEYS[1])
end
return 0`)

// Renew extends the lease; false means it is no longer ours.
func (c *Control) Renew(ctx context.Context, session string) (bool, error) {
	n, err := renewScript.Run(ctx, c.rdb, []string{c.key("lease", session)}, c.id, c.leaseTTL.Milliseconds()).Int()
	return n == 1, err
}

// Release gives the lease up if it is ours.
func (c *Control) Release(ctx context.Context, session string) error {
	return releaseScript.Run(ctx, c.rdb, []string{c.key("lease", session)}, c.id).Err()
}

var endScript = redis.NewScript(`
if redis.call("GET", KEYS[1]) == ARGV[1] then
  redis.call("SET", KEYS[1], "ended", "PX", ARGV[2])
  for i = 2, #KEYS do redis.call("PEXPIRE", KEYS[i], ARGV[2]) end
  return 1
end
return 0`)

// MarkEnded marks a recording that ended on its own (the share stopped)
// while the backend still wants it: the lease becomes a tombstone that no
// recorder can claim, and the session's state expires, all after keep.
func (c *Control) MarkEnded(ctx context.Context, session string, keep time.Duration) error {
	return endScript.Run(ctx, c.rdb, []string{c.key("lease", session), c.key("seq", session),
		c.key("epoch", session), c.key("open", session)}, c.id, keep.Milliseconds()).Err()
}

// NextSeq returns the session's next chunk sequence number (from 0).
func (c *Control) NextSeq(ctx context.Context, session string) (int, error) {
	n, err := c.rdb.Incr(ctx, c.key("seq", session)).Result()
	return int(n - 1), err
}

// Epoch returns the session's timeline zero (Unix ns) and the clock it was
// taken on ("sr" or "arrival"), setting them to the candidates if they
// aren't set yet.
func (c *Control) Epoch(ctx context.Context, session string, candidate int64, sync string) (int64, string, error) {
	k := c.key("epoch", session)
	if err := c.rdb.SetNX(ctx, k, fmt.Sprintf("%d %s", candidate, sync), 0).Err(); err != nil {
		return 0, "", err
	}
	v, err := c.rdb.Get(ctx, k).Result()
	if err != nil {
		return 0, "", err
	}
	ns, clk, _ := strings.Cut(v, " ")
	n, err := strconv.ParseInt(ns, 10, 64)
	if err != nil {
		return 0, "", fmt.Errorf("epoch %q: %w", v, err)
	}
	return n, clk, nil
}

// ErrNotOwner means the recorder no longer holds the session's lease, so
// nothing was written.
var ErrNotOwner = errors.New("not the lease holder")

var setIfOwnerScript = redis.NewScript(`
if redis.call("GET", KEYS[1]) ~= ARGV[1] then return 0 end
redis.call("SET", KEYS[2], ARGV[2])
return 1`)

var delIfOwnerScript = redis.NewScript(`
if redis.call("GET", KEYS[1]) ~= ARGV[1] then return 0 end
redis.call("DEL", KEYS[2])
return 1`)

var takeIfOwnerScript = redis.NewScript(`
if redis.call("GET", KEYS[1]) ~= ARGV[1] then return {0} end
local v = redis.call("GET", KEYS[2])
redis.call("DEL", KEYS[2])
if v then return {1, v} end
return {1}`)

var publishIfOwnerScript = redis.NewScript(`
if redis.call("GET", KEYS[1]) ~= ARGV[1] then return 0 end
redis.call("XADD", KEYS[2], "MAXLEN", "~", ARGV[2], "*", unpack(ARGV, 3))
return 1`)

func (c *Control) ownerScript(ctx context.Context, s *redis.Script, session string, keys []string, args ...any) error {
	n, err := s.Run(ctx, c.rdb, append([]string{c.key("lease", session)}, keys...), append([]any{c.id}, args...)...).Int()
	if err != nil {
		return err
	}
	if n != 1 {
		return ErrNotOwner
	}
	return nil
}

// SetOpenChunk records the chunk being written (ErrNotOwner without the lease).
func (c *Control) SetOpenChunk(ctx context.Context, session string, o OpenChunk) error {
	b, _ := json.Marshal(o)
	return c.ownerScript(ctx, setIfOwnerScript, session, []string{c.key("open", session)}, string(b))
}

// ClearOpenChunk forgets the chunk being written (ErrNotOwner without the lease).
func (c *Control) ClearOpenChunk(ctx context.Context, session string) error {
	return c.ownerScript(ctx, delIfOwnerScript, session, []string{c.key("open", session)})
}

// TakeOpenChunk returns and forgets a chunk left open by an earlier owner
// (ErrNotOwner without the lease).
func (c *Control) TakeOpenChunk(ctx context.Context, session string) (*OpenChunk, error) {
	res, err := takeIfOwnerScript.Run(ctx, c.rdb, []string{c.key("lease", session), c.key("open", session)}, c.id).Slice()
	if err != nil {
		return nil, err
	}
	if len(res) == 0 || res[0] != int64(1) {
		return nil, ErrNotOwner
	}
	if len(res) < 2 {
		return nil, nil
	}
	b := []byte(fmt.Sprint(res[1]))
	var o OpenChunk
	if err := json.Unmarshal(b, &o); err != nil {
		return nil, err
	}
	return &o, nil
}

// Forget deletes a session's state (sequence, epoch, open chunk), once the
// recording has ended and the backend no longer wants it.
func (c *Control) Forget(ctx context.Context, session string) error {
	return c.rdb.Del(ctx, c.key("seq", session), c.key("epoch", session), c.key("open", session)).Err()
}

// Publish appends an event to the events stream, only while holding the
// session's lease (ErrNotOwner otherwise).
func (c *Control) Publish(ctx context.Context, e Event) error {
	e.Recorder = c.id
	args := []any{c.maxEvents}
	for k, v := range e.values() {
		args = append(args, k, fmt.Sprint(v))
	}
	return c.ownerScript(ctx, publishIfOwnerScript, e.SessionID, []string{c.key("events")}, args...)
}

// Heartbeat advertises this recorder and its free capacity for ttl.
func (c *Control) Heartbeat(ctx context.Context, active, capacity int, ttl time.Duration) error {
	b, _ := json.Marshal(map[string]any{"active": active, "capacity": capacity, "at": time.Now().UTC()})
	return c.rdb.Set(ctx, c.key("node", c.id), b, ttl).Err()
}
