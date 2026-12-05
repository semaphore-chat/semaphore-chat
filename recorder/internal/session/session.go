// Package session runs one recording: it joins the room as a hidden
// subscriber, takes the sharer's video (top simulcast layer) and audio
// (plain Opus), and feeds them through the mux into WebM chunks, reporting
// each chunk on the events stream.
package session

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/livekit/protocol/auth"
	"github.com/livekit/protocol/livekit"
	lksdk "github.com/livekit/server-sdk-go/v2"
	"github.com/pion/rtcp"
	"github.com/pion/webrtc/v4"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/framer"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/metrics"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/mux"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/webm"
)

// Why a recording stopped. Cancel the context with one of the first three
// (context.WithCancelCause); the others come from the room.
var (
	ErrStopped     = errors.New("stopped")    // the backend no longer wants it
	ErrShutdown    = errors.New("shutdown")   // this recorder is stopping
	ErrLeaseLost   = errors.New("lease lost") // another recorder owns it now
	ErrUnpublished = errors.New("unpublished")
	ErrLeft        = errors.New("left")
)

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
	Log       *slog.Logger
}

// Store is the part of control.Control a recording uses.
type Store interface {
	NextSeq(ctx context.Context, session string) (int, error)
	Epoch(ctx context.Context, session string, candidate int64) (int64, error)
	SetOpenChunk(ctx context.Context, session string, o control.OpenChunk) error
	ClearOpenChunk(ctx context.Context, session string) error
	TakeOpenChunk(ctx context.Context, session string) (*control.OpenChunk, error)
	Publish(ctx context.Context, e control.Event) error
}

// ChunkFile is a chunk's file name.
func ChunkFile(seq int) string { return fmt.Sprintf("c-%06d.webm", seq) }

type trackEvent struct {
	kind  mux.Kind
	mime  string
	fmtp  string
	clock uint32
	ssrc  webrtc.SSRC
	rp    *lksdk.RemoteParticipant
	at    time.Time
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

type openChunk struct {
	seq  int
	file string
	w    *webm.Writer
}

// Run records spec until ctx is cancelled or the share ends. It returns
// the reason (one of the Err values, or another error for a failure).
func Run(ctx context.Context, cfg Config, store Store, spec control.Spec) error {
	log := cfg.Log.With("session", spec.SessionID)
	dir := filepath.Join(cfg.OutputPath, filepath.Clean("/"+spec.Dir))
	if err := os.MkdirAll(dir, 0o775); err != nil {
		return err
	}
	// Redis calls get their own deadline, not ctx: the last chunk is still
	// reported while the recording is being cancelled
	rctx := func() (context.Context, context.CancelFunc) {
		return context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
	}
	if err := recoverChunk(rctx, store, spec, dir, log); err != nil {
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
		want := webrtc.MimeTypeVP8
		if kind == mux.Audio {
			want = webrtc.MimeTypeOpus
		}
		if !strings.EqualFold(codec.MimeType, want) {
			send(endEvent{fmt.Errorf("unsupported %s codec %s", kind, codec.MimeType)})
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
		send(trackEvent{kind: kind, mime: codec.MimeType, fmtp: codec.SDPFmtpLine, clock: codec.ClockRate, ssrc: tr.SSRC(), rp: rp, at: time.Now()})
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
		chunks    = map[int]openChunk{}
		epoch     int64
		haveEpoch bool
		started   bool
		subAt     = map[mux.Kind]time.Time{}
	)
	m := mux.New(mux.Config{
		ChunkLength:  time.Duration(spec.ChunkSeconds * float64(time.Second)),
		KeyframeWait: 2 * time.Second,
		ReportWait:   cfg.ReportWait,
		StaleTrack:   time.Second,
		MaxQueue:     3 * time.Second,
	}, mux.Hooks{
		Open: func(c mux.Chunk) (mux.Writer, error) {
			ctx, cancel := rctx()
			defer cancel()
			if !haveEpoch {
				e, err := store.Epoch(ctx, spec.SessionID, c.StartNs)
				if err != nil {
					return nil, err
				}
				epoch, haveEpoch = e, true
			}
			seq, err := store.NextSeq(ctx, spec.SessionID)
			if err != nil {
				return nil, err
			}
			file := ChunkFile(seq)
			w, err := webm.Create(filepath.Join(dir, file), c.Width, c.Height, c.HasAudio)
			if err != nil {
				return nil, err
			}
			chunks[c.Index] = openChunk{seq: seq, file: file, w: w}
			if err := store.SetOpenChunk(ctx, spec.SessionID, control.OpenChunk{
				Seq: seq, File: file, StartSeconds: seconds(c.StartNs - epoch),
				Width: c.Width, Height: c.Height, HasAudio: c.HasAudio, Sync: string(c.Sync),
			}); err != nil {
				log.Warn("could not record the open chunk", "err", err)
			}
			if !started {
				started = true
				if c.Sync == "arrival" {
					metrics.ArrivalSync.Inc()
					log.Warn("no sender report for every track: mapping by arrival time")
				}
				_ = store.Publish(ctx, control.Event{Type: control.EventStarted, SessionID: spec.SessionID})
			}
			log.Debug("chunk open", "seq", seq, "w", c.Width, "h", c.Height, "audio", c.HasAudio)
			return w, nil
		},
		Closed: func(c mux.Chunk) {
			ctx, cancel := rctx()
			defer cancel()
			oc := chunks[c.Index]
			delete(chunks, c.Index)
			metrics.Chunks.Inc()
			metrics.DroppedFrames.Add(float64(c.DroppedFrames))
			if err := store.Publish(ctx, control.Event{
				Type: control.EventChunk, SessionID: spec.SessionID, Seq: oc.seq, File: oc.file,
				StartSeconds: seconds(c.StartNs - epoch), DurationSeconds: seconds(c.EndNs - c.StartNs),
				Width: c.Width, Height: c.Height, HasAudio: c.HasAudio, Sync: string(c.Sync),
			}); err != nil {
				log.Error("could not report a chunk", "seq", oc.seq, "err", err)
			}
			_ = store.ClearOpenChunk(ctx, spec.SessionID)
			log.Info("chunk", "seq", oc.seq, "seconds", seconds(c.EndNs-c.StartNs), "frames", c.Frames,
				"audio_packets", c.AudioPackets, "dropped", c.DroppedFrames)
		},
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
		case e := <-events:
			switch e := e.(type) {
			case trackEvent:
				if (e.kind == mux.Video && e.clock != 90000) || (e.kind == mux.Audio && e.clock != 48000) {
					stop = fmt.Errorf("unexpected %s clock rate %d", e.kind, e.clock)
					break loop
				}
				subAt[e.kind] = e.at
				if e.kind == mux.Video {
					rp, videoSSRC = e.rp, e.ssrc
					rp.WritePLI(videoSSRC)
					metrics.KeyframeRequests.WithLabelValues("subscribed").Inc()
				}
				log.Info("subscribed", "kind", e.kind.String(), "mime", e.mime, "fmtp", e.fmtp, "clock", e.clock)
			case frameEvent:
				if e.frame.Lost > 0 {
					metrics.LostPackets.WithLabelValues(e.kind.String()).Add(float64(e.frame.Lost))
				}
				m.Frame(e.kind, e.frame, e.at)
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
		if err := m.Err(); err != nil {
			metrics.WriteErrors.Inc()
			stop = err
			break
		}
	}
	stopInner()
	room.Disconnect()
	if err := m.Close(); err != nil {
		return err
	}
	for _, oc := range chunks { // a chunk whose close failed: its .part stays
		log.Warn("chunk left unfinished", "file", oc.file)
	}
	return stop
}

// read turns a track's packets into frames for the event loop.
func read(ctx context.Context, tr *webrtc.TrackRemote, kind mux.Kind, send func(any), log *slog.Logger) {
	var f *framer.Framer
	if kind == mux.Video {
		f = framer.NewVideo(tr.Codec().ClockRate, time.Second)
	} else {
		f = framer.NewAudio(tr.Codec().ClockRate, 300*time.Millisecond)
	}
	for ctx.Err() == nil {
		p, _, err := tr.ReadRTP()
		if err != nil {
			log.Debug("track ended", "kind", kind.String(), "err", err)
			return
		}
		now := time.Now()
		for _, fr := range f.Push(p) {
			send(frameEvent{kind: kind, frame: fr, at: now})
		}
	}
}

// recoverChunk finishes a chunk an earlier owner left open (it crashed):
// the .part file is renamed and reported without a duration, which the
// backend reads from the file.
func recoverChunk(rctx func() (context.Context, context.CancelFunc), store Store, spec control.Spec, dir string, log *slog.Logger) error {
	ctx, cancel := rctx()
	defer cancel()
	o, err := store.TakeOpenChunk(ctx, spec.SessionID)
	if err != nil || o == nil {
		return err
	}
	path := filepath.Join(dir, o.File)
	if err := os.Rename(path+webm.PartSuffix, path); err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	log.Info("recovered an unfinished chunk", "file", o.File)
	return store.Publish(ctx, control.Event{
		Type: control.EventChunk, SessionID: spec.SessionID, Seq: o.Seq, File: o.File,
		StartSeconds: o.StartSeconds, Width: o.Width, Height: o.Height, HasAudio: o.HasAudio,
		Sync: o.Sync, Recovered: true,
	})
}

func seconds(ns int64) float64 { return float64(ns) / 1e9 }

func boolPtr(b bool) *bool { return &b }
