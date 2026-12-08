// Package session runs one recording: it joins the room as a hidden
// subscriber, takes the sharer's video (top simulcast layer) and audio
// (plain Opus), and feeds them through the mux into chunks, reporting each
// chunk on the events stream. A VP8 share is written as received (WebM,
// VP8 and Opus); an H.264 share as Matroska, its video as received and its
// audio encoded to AAC live (package aac), so a clip of it is a pure copy.
package session

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"runtime/debug"
	"strings"
	"time"

	"github.com/livekit/protocol/auth"
	"github.com/livekit/protocol/livekit"
	lksdk "github.com/livekit/server-sdk-go/v2"
	"github.com/pion/rtcp"
	"github.com/pion/webrtc/v4"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/aac"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/framer"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/h264"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/metrics"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/mux"
)

// Why a recording stopped. Cancel the context with one of the first three
// (context.WithCancelCause); the others come from the room.
var (
	ErrStopped     = errors.New("stopped")    // the backend no longer wants it
	ErrShutdown    = errors.New("shutdown")   // this recorder is stopping
	ErrLeaseLost   = errors.New("lease lost") // another recorder owns it now
	ErrUnpublished = errors.New("unpublished")
	ErrLeft        = errors.New("left")
	// The share's codec can't be recorded (not VP8 or H.264, or its audio
	// not Opus)
	ErrUnsupportedCodec = errors.New("unsupported codec")
	// The share's video codec changed mid-recording (e.g. the SFU fell back
	// to the VP8 backup codec of an H.264 share): the recording ends rather
	// than mixing codecs in one session
	ErrCodecChanged = errors.New("codec changed")
)

// videoCodecOf is the recording codec for a video track's MIME type.
func videoCodecOf(mime string) mux.Codec {
	if strings.EqualFold(mime, webrtc.MimeTypeH264) {
		return mux.H264
	}
	return mux.VP8
}

// codecChange is ErrCodecChanged when a recording in codec `recorded` (""
// before the first video track) gets video in `mime`, else nil.
func codecChange(recorded mux.Codec, mime string) error {
	if recorded == "" || videoCodecOf(mime) == recorded {
		return nil
	}
	return fmt.Errorf("%w: %s to %s", ErrCodecChanged, recorded, mime)
}

// IdentityPrefix starts every recorder participant's identity, so the
// backend can tell them apart (they are hidden from other clients anyway).
const IdentityPrefix = "replay-recorder-"

// Config is what every recording shares.
type Config struct {
	LiveKitURL string
	APIKey     string
	APISecret  string
	OutputPath string
	ReportWait time.Duration
	// How long to wait for the sharer's video track to be subscribed
	TrackWait time.Duration
	// The AAC encoder binary (H.264 shares; see package aac)
	FFmpeg string
	// H.264: ask for a keyframe when none has come for this long (0: never)
	KeyframeEvery time.Duration
	// Record H.264 shares (off: they fail with ErrUnsupportedCodec, as
	// before H.264 recording, until the backend reads H.264 chunks)
	H264 bool
	Log  *slog.Logger
}

// Store is the part of control.Control a recording uses.
type Store interface {
	NextSeq(ctx context.Context, session string) (int, error)
	Epoch(ctx context.Context, session string, candidate int64, sync string) (int64, string, error)
	SetOpenChunk(ctx context.Context, session string, o control.OpenChunk) error
	ClearOpenChunk(ctx context.Context, session string) error
	TakeOpenChunk(ctx context.Context, session string) (*control.OpenChunk, error)
	Publish(ctx context.Context, e control.Event) error
}

// ChunkFile is a VP8 chunk's file name.
func ChunkFile(seq int) string { return fmt.Sprintf("c-%06d.webm", seq) }

// ChunkFileFor is a chunk's file name for its codec: WebM for VP8,
// Matroska for H.264.
func ChunkFileFor(seq int, codec mux.Codec) string {
	if codec == mux.H264 {
		return fmt.Sprintf("c-%06d.mkv", seq)
	}
	return ChunkFile(seq)
}

// The most audio frames held while the video codec isn't known yet.
const maxHeldAudio = 1000

type trackEvent struct {
	kind  mux.Kind
	mime  string
	fmtp  string
	clock uint32
	ssrc  webrtc.SSRC
	rp    *lksdk.RemoteParticipant
	at    time.Time
	// The top layer's size as published (video; 0 if not known)
	topW, topH int
}

type frameEvent struct {
	kind  mux.Kind
	frame framer.Frame
	at    time.Time
}

type reportEvent struct {
	kind mux.Kind
	sr   *rtcp.SenderReport
}

type endEvent struct{ err error }

// ErrPanic is a recording stopped by a panic in its own code: it fails,
// and the recorder goes on with the others.
var ErrPanic = errors.New("recording panicked")

// aacEvent is a frame from the AAC encoder.
type aacEvent struct{ out aac.Output }

// Run records spec until ctx is cancelled or the share ends. It returns
// the reason (one of the Err values, or another error for a failure).
func Run(ctx context.Context, cfg Config, store Store, spec control.Spec) (runErr error) {
	log := cfg.Log.With("session", spec.SessionID)
	defer func() {
		if r := recover(); r != nil {
			log.Error("recording panicked", "panic", r, "stack", string(debug.Stack()))
			runErr = fmt.Errorf("%w: %v", ErrPanic, r)
		}
	}()
	dir := filepath.Join(cfg.OutputPath, filepath.Clean("/"+spec.Dir))
	if err := os.MkdirAll(dir, 0o775); err != nil {
		return err
	}
	sink := newChunkSink(store, spec, dir, log)
	if err := sink.recover(); err != nil {
		log.Warn("could not recover the previous owner's chunk", "err", err)
	}

	// Readers and callbacks stop when the recording does, whatever the reason
	inner, stopInner := context.WithCancel(ctx)
	defer stopInner()
	events := make(chan any, 4096)
	send := func(e any) {
		select {
		case events <- e:
		case <-inner.Done():
		}
	}
	wanted := map[string]mux.Kind{spec.VideoTrackSid: mux.Video}
	if spec.AudioTrackSid != "" {
		wanted[spec.AudioTrackSid] = mux.Audio
	}

	subscribe := func(pub *lksdk.RemoteTrackPublication, rp *lksdk.RemoteParticipant) {
		if rp.Identity() != spec.Participant {
			return
		}
		if _, ok := wanted[pub.SID()]; ok && !pub.IsSubscribed() {
			if err := pub.SetSubscribed(true); err != nil {
				log.Warn("subscribe failed", "track", pub.SID(), "err", err)
			}
		}
	}

	cb := lksdk.NewRoomCallback()
	cb.OnTrackPublished = subscribe
	cb.OnTrackSubscribed = func(tr *webrtc.TrackRemote, pub *lksdk.RemoteTrackPublication, rp *lksdk.RemoteParticipant) {
		kind, ok := wanted[pub.SID()]
		if !ok || rp.Identity() != spec.Participant {
			return
		}
		codec := tr.Codec()
		supported := strings.EqualFold(codec.MimeType, webrtc.MimeTypeOpus)
		if kind == mux.Video {
			supported = strings.EqualFold(codec.MimeType, webrtc.MimeTypeVP8) ||
				(cfg.H264 && strings.EqualFold(codec.MimeType, webrtc.MimeTypeH264))
		}
		if !supported {
			send(endEvent{fmt.Errorf("%w: %s %s", ErrUnsupportedCodec, kind, codec.MimeType)})
			return
		}
		if kind == mux.Video {
			_ = pub.SetVideoQuality(livekit.VideoQuality_HIGH)
		}
		pub.OnRTCP(func(p rtcp.Packet) {
			if sr, ok := p.(*rtcp.SenderReport); ok && sr.SSRC == uint32(tr.SSRC()) {
				send(reportEvent{kind, sr})
			}
		})
		ev := trackEvent{kind: kind, mime: codec.MimeType, fmtp: codec.SDPFmtpLine, clock: codec.ClockRate, ssrc: tr.SSRC(), rp: rp, at: time.Now()}
		if info := pub.TrackInfo(); info != nil && kind == mux.Video {
			ev.topW, ev.topH = topSize(info)
		}
		send(ev)
		go read(inner, tr, kind, send, log)
	}
	cb.OnTrackUnpublished = func(pub *lksdk.RemoteTrackPublication, rp *lksdk.RemoteParticipant) {
		if rp.Identity() == spec.Participant && pub.SID() == spec.VideoTrackSid {
			send(endEvent{ErrUnpublished})
		}
	}
	cb.OnParticipantDisconnected = func(rp *lksdk.RemoteParticipant) {
		if rp.Identity() == spec.Participant {
			send(endEvent{ErrLeft})
		}
	}
	cb.OnDisconnected = func() { send(endEvent{errors.New("disconnected from the room")}) }

	at := auth.NewAccessToken(cfg.APIKey, cfg.APISecret).
		SetIdentity(IdentityPrefix + spec.SessionID).
		SetName("Replay recorder").
		SetValidFor(24 * time.Hour).
		SetVideoGrant(&auth.VideoGrant{
			RoomJoin: true, Room: spec.Room, Hidden: true,
			CanSubscribe: boolPtr(true), CanPublish: boolPtr(false), CanPublishData: boolPtr(false),
		})
	token, err := at.ToJWT()
	if err != nil {
		return err
	}
	room, err := lksdk.ConnectToRoomWithToken(cfg.LiveKitURL, token, cb, lksdk.WithAutoSubscribe(false))
	if err != nil {
		return fmt.Errorf("joining room %s: %w", spec.Room, err)
	}
	disconnected := false
	defer func() { // also after a panic (the recover above runs after this)
		if !disconnected {
			room.Disconnect()
		}
	}()
	if rp := room.GetParticipantByIdentity(spec.Participant); rp != nil {
		for _, p := range rp.TrackPublications() {
			if pub, ok := p.(*lksdk.RemoteTrackPublication); ok {
				subscribe(pub, rp)
			}
		}
	}

	// The event loop: the mux and the chunk files are only touched here
	var (
		rp        *lksdk.RemoteParticipant
		videoSSRC webrtc.SSRC
		subAt     = map[mux.Kind]time.Time{}
		// The video codec, once its track is subscribed. Audio waits for
		// it (H.264 shares' audio goes through the AAC encoder)
		videoCodec mux.Codec
		heldAudio  []frameEvent
		encoder    *aac.Encoder
		// Until its first keyframe, an H.264 track is checked: a sender that
		// announced H.264 but sends VP8 never produces one (that is the bug
		// this watch explains in the log and ends the recording for).
		h264Seen      *h264Watch
		firstKeyframe bool
		videoFrames   uint64
		lastInfo      = time.Now()
	)
	defer func() {
		if encoder != nil {
			encoder.Close()
		}
	}()
	m := mux.New(mux.Config{
		ChunkLength:   time.Duration(spec.ChunkSeconds * float64(time.Second)),
		KeyframeWait:  2 * time.Second,
		ReportWait:    cfg.ReportWait,
		StaleTrack:    time.Second,
		MaxQueue:      3 * time.Second,
		KeyframeEvery: cfg.KeyframeEvery,
		TopLayerGrace: 15 * time.Second,
		SilentAudio:   aac.Silence,
		AudioFrame:    aac.FrameDuration,
	}, mux.Hooks{
		Open:   sink.open,
		Closed: sink.closed,
		Keyframe: func(reason string) {
			if rp != nil && videoSSRC != 0 {
				rp.WritePLI(videoSSRC)
				metrics.KeyframeRequests.WithLabelValues(reason).Inc()
			}
		},
	})

	// Both tracks are known up front, so the timeline waits for the audio
	// track's report too even if its subscription lands after the video's
	m.AddTrack(mux.Video, 90000)
	if spec.AudioTrackSid != "" {
		m.AddTrack(mux.Audio, 48000)
	}

	audio := func(e frameEvent) {
		if e.frame.Lost > 0 {
			metrics.LostPackets.WithLabelValues(e.kind.String()).Add(float64(e.frame.Lost))
		}
		if encoder != nil {
			encoder.Push(e.frame.Timestamp, e.frame.Data, e.at)
			return
		}
		m.Frame(mux.Audio, e.frame, e.at)
	}

	trackDeadline := time.NewTimer(cfg.TrackWait)
	defer trackDeadline.Stop()
	tick := time.NewTicker(250 * time.Millisecond)
	defer tick.Stop()

	var stop error
loop:
	for {
		select {
		case <-ctx.Done():
			stop = context.Cause(ctx)
			break loop
		case <-trackDeadline.C:
			if videoSSRC == 0 {
				stop = fmt.Errorf("video track %s of %s not found in room %s", spec.VideoTrackSid, spec.Participant, spec.Room)
				break loop
			}
		case now := <-tick.C:
			m.Tick(now)
			sink.retry(now)
			if h264Seen != nil && h264Seen.expired(now) {
				log.Error("H.264 share sent no H.264 keyframe",
					"wait", h264KeyframeWait, "video_frames", videoFrames)
				stop = fmt.Errorf("%w: no H.264 keyframe within %s: the announced H.264 track is not sending H.264",
					ErrCodecChanged, h264KeyframeWait)
				break loop
			}
			if now.Sub(lastInfo) >= 30*time.Second {
				log.Info("recording", "video_frames", videoFrames, "chunks", sink.reportedChunks())
				lastInfo = now
			}
		case e := <-events:
			switch e := e.(type) {
			case trackEvent:
				if (e.kind == mux.Video && e.clock != 90000) || (e.kind == mux.Audio && e.clock != 48000) {
					stop = fmt.Errorf("unexpected %s clock rate %d", e.kind, e.clock)
					break loop
				}
				if e.kind == mux.Video {
					if err := codecChange(videoCodec, e.mime); err != nil {
						stop = err
						break loop
					}
				}
				subAt[e.kind] = e.at
				if e.kind == mux.Video && videoCodec == "" {
					videoCodec = videoCodecOf(e.mime)
					if videoCodec == mux.H264 {
						h264Seen = newH264Watch(e.at)
						if spec.AudioTrackSid != "" {
							encoder = aac.New(aac.Config{FFmpeg: cfg.FFmpeg, Log: log,
								Emit: func(o aac.Output) { send(aacEvent{o}) }})
						}
					}
					m.SetVideoCodec(videoCodec)
					if videoCodec == mux.H264 {
						m.SetTopSize(e.topW, e.topH)
					}
					for _, a := range heldAudio {
						audio(a)
					}
					heldAudio = nil
				}
				if e.kind == mux.Video {
					rp, videoSSRC = e.rp, e.ssrc
					rp.WritePLI(videoSSRC)
					metrics.KeyframeRequests.WithLabelValues("subscribed").Inc()
				}
				log.Info("subscribed", "kind", e.kind.String(), "mime", e.mime, "fmtp", e.fmtp, "clock", e.clock,
					"top", fmt.Sprintf("%dx%d", e.topW, e.topH))
			case frameEvent:
				if e.kind == mux.Video {
					videoFrames++
					if h264Seen != nil && !h264Seen.saw {
						key, err := h264Seen.frame(e.frame.Data)
						if err != nil {
							log.Error("RTP on an announced H.264 track is not H.264",
								"err", err, "bytes", len(e.frame.Data))
							stop = err
							break loop
						}
						if key {
							if !firstKeyframe {
								firstKeyframe = true
								log.Info("first H.264 keyframe",
									"after", time.Since(subAt[mux.Video]).Round(time.Millisecond))
							}
						}
					}
				}
				if e.kind == mux.Audio {
					if videoCodec == "" {
						if len(heldAudio) == maxHeldAudio {
							heldAudio = heldAudio[1:]
						}
						heldAudio = append(heldAudio, e)
					} else {
						audio(e)
					}
					break
				}
				if e.frame.Lost > 0 {
					metrics.LostPackets.WithLabelValues(e.kind.String()).Add(float64(e.frame.Lost))
				}
				m.Frame(e.kind, e.frame, e.at)
			case aacEvent:
				m.Frame(mux.Audio, framer.Frame{Timestamp: e.out.Timestamp, Data: e.out.Data}, e.out.Arrival)
			case reportEvent:
				first := m.Mapping(e.kind) != nil && !m.Mapping(e.kind).Anchored()
				drift := m.SenderReport(e.kind, e.sr.RTPTime, e.sr.NTPTime)
				if mp := m.Mapping(e.kind); first && mp != nil && mp.Anchored() {
					metrics.FirstReport.WithLabelValues(e.kind.String()).Observe(time.Since(subAt[e.kind]).Seconds())
				} else if mp != nil && mp.Reports() > 1 {
					metrics.ReportDrift.WithLabelValues(e.kind.String()).Observe(drift.Abs().Seconds())
				}
			case endEvent:
				stop = e.err
				break loop
			}
		}
		if m.Err() != nil {
			break // returned by Close below
		}
	}
	// The encoder's last frames: close its input, wait for its output (it
	// is queued as events, the readers still running), and mux it
	if encoder != nil {
		encoder.Close()
		encoder = nil
	drain:
		for {
			select {
			case e := <-events:
				if a, ok := e.(aacEvent); ok {
					m.Frame(mux.Audio, framer.Frame{Timestamp: a.out.Timestamp, Data: a.out.Data}, a.out.Arrival)
				}
			default:
				break drain
			}
		}
	}
	stopInner()
	room.Disconnect()
	disconnected = true
	err = m.Close() // closes the open chunk, also after an error
	sink.abandon()  // and removes the chunks that failed
	sink.flush()    // a last try for chunks not reported yet
	if err != nil {
		metrics.WriteErrors.Inc()
		return err
	}
	return stop
}

// read turns a track's packets into frames for the event loop.
func read(ctx context.Context, tr *webrtc.TrackRemote, kind mux.Kind, send func(any), log *slog.Logger) {
	defer func() {
		if r := recover(); r != nil {
			log.Error("track reader panicked", "kind", kind.String(), "panic", r, "stack", string(debug.Stack()))
			send(endEvent{fmt.Errorf("%w: reading %s: %v", ErrPanic, kind, r)})
		}
	}()
	var f *framer.Framer
	switch {
	case kind == mux.Video && strings.EqualFold(tr.Codec().MimeType, webrtc.MimeTypeH264):
		f = framer.NewH264(tr.Codec().ClockRate, time.Second)
	case kind == mux.Video:
		f = framer.NewVideo(tr.Codec().ClockRate, time.Second)
	default:
		f = framer.NewAudio(tr.Codec().ClockRate, 300*time.Millisecond)
	}
	watch := newCodecWatch(tr.PayloadType(), tr.Codec().MimeType)
	isH264 := kind == mux.Video && strings.EqualFold(tr.Codec().MimeType, webrtc.MimeTypeH264)
	for ctx.Err() == nil {
		p, _, err := tr.ReadRTP()
		if err != nil {
			log.Debug("track ended", "kind", kind.String(), "err", err)
			return
		}
		if kind == mux.Video {
			if err := watch.check(p.PayloadType, func() string { return tr.Codec().MimeType }); err != nil {
				send(endEvent{err})
				return
			}
		}
		now := time.Now()
		for _, fr := range f.Push(p) {
			if isH264 && len(fr.Data) > 0 && !bytes.Contains(fr.Data, []byte{0, 0, 1}) {
				err := fmt.Errorf("%w: an access unit on the announced H.264 track has no H.264 start code (the sender is probably sending VP8)",
					ErrCodecChanged)
				log.Error("ending the recording", "err", err, "bytes", len(fr.Data))
				send(endEvent{err})
				return
			}
			send(frameEvent{kind: kind, frame: fr, at: now})
		}
	}
}

// codecWatch notices a track's codec changing under the same subscription:
// a renegotiation moves the packets to another payload type, and the track's
// codec follows it.
type codecWatch struct {
	pt   webrtc.PayloadType
	mime string
}

func newCodecWatch(pt webrtc.PayloadType, mime string) *codecWatch {
	return &codecWatch{pt: pt, mime: mime}
}

// check is ErrCodecChanged once a packet's payload type maps to another
// codec than the one the track started with. mimeNow is read only when the
// payload type differs.
func (w *codecWatch) check(pt uint8, mimeNow func() string) error {
	if webrtc.PayloadType(pt) == w.pt {
		return nil
	}
	mime := mimeNow()
	w.pt = webrtc.PayloadType(pt)
	return codecChange(videoCodecOf(w.mime), mime)
}

// h264KeyframeWait is how long an H.264 track may go without a keyframe
// before the recording ends. A sender that announced H.264 but whose encoder
// failed sends the VP8 backup under the H.264 payload type: nothing in it is
// an H.264 keyframe, so the mux never gets a chunk and the clip is useless.
const h264KeyframeWait = 10 * time.Second

// h264Watch reads the first access units of a track that announced H.264:
// a payload without an Annex B start code is not H.264 at all, and an H.264
// stream with no keyframe within h264KeyframeWait is not recordable.
type h264Watch struct {
	parser   h264.Parser
	deadline time.Time
	saw      bool // a keyframe arrived
}

func newH264Watch(now time.Time) *h264Watch {
	return &h264Watch{deadline: now.Add(h264KeyframeWait)}
}

// frame parses one access unit and reports whether it is a keyframe. A frame
// without a start code is an error: it never was H.264.
func (w *h264Watch) frame(data []byte) (bool, error) {
	if len(h264.SplitAnnexB(data)) == 0 {
		return false, fmt.Errorf("%w: an access unit on the announced H.264 track is not H.264", ErrCodecChanged)
	}
	key := w.parser.Parse(data).Key
	if key {
		w.saw = true
	}
	return key, nil
}

// expired reports whether the wait for a keyframe has ended.
func (w *h264Watch) expired(now time.Time) bool {
	return !w.saw && now.After(w.deadline)
}

func seconds(ns int64) float64 { return float64(ns) / 1e9 }

func boolPtr(b bool) *bool { return &b }

// topSize returns the largest simulcast layer's size of a published video
// track (over its codecs' layers), or the track's own size without layers.
func topSize(info *livekit.TrackInfo) (w, h int) {
	w, h = int(info.GetWidth()), int(info.GetHeight())
	for _, c := range info.GetCodecs() {
		for _, l := range c.GetLayers() {
			if lw, lh := int(l.GetWidth()), int(l.GetHeight()); lw*lh > w*h {
				w, h = lw, lh
			}
		}
	}
	return w, h
}
