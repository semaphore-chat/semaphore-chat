package mux

import (
	"encoding/hex"
	"testing"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/framer"
)

// libx264 baseline parameter sets: 1920x1080, 960x540 (a lower simulcast
// layer's shape) and 1600x1080 (another shape).
var (
	sps1080   = unhex("6742c028d900780227e5c044000003000400000300f03c60c920")
	sps540    = unhex("6742c01fd900f0117ef0110000030001000003003c0f183248")
	sps1600   = unhex("6742c028d900640227e5c044000003000400000300f03c60c920")
	ppsA      = unhex("68cb83cb20")
	ppsB      = unhex("68ce3c80")
	silentAAC = []byte{0x21, 0x10, 0x00, 0x00, 0x00, 0x1c}
)

func unhex(s string) []byte {
	b, err := hex.DecodeString(s)
	if err != nil {
		panic(err)
	}
	return b
}

func h264Key(sps, pps []byte) []byte {
	b := append([]byte{0, 0, 0, 1}, sps...)
	b = append(append(b, 0, 0, 0, 1), pps...)
	return append(b, 0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00)
}

func h264Delta() []byte { return []byte{0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x04} }

func h264Config(chunk time.Duration) Config {
	cfg := DefaultConfig(chunk)
	cfg.SilentAudio = silentAAC
	cfg.AudioFrame = 1024 * time.Second / 48000
	return cfg
}

// h264VideoOnly feeds H.264 frames at 30 fps, anchored by a report at frame 0.
func h264VideoOnly(t *testing.T, cfg Config, n int, frame func(i int) []byte) *rec {
	t.Helper()
	m, r := newMux(cfg)
	m.SetVideoCodec(H264)
	m.AddTrack(Video, 90000)
	for i := range n {
		m.Frame(Video, framer.Frame{Timestamp: uint32(i * 3000), Data: frame(i)}, time.Unix(0, frameNs(i)))
		if i == 0 {
			m.SenderReport(Video, 0, ntpOf(frameNs(0)))
		}
	}
	if err := m.Close(); err != nil {
		t.Fatal(err)
	}
	return r
}

func count(asks []string, reason string) int {
	n := 0
	for _, a := range asks {
		if a == reason {
			n++
		}
	}
	return n
}

func TestH264RolloverOnParameterSetChange(t *testing.T) {
	r := h264VideoOnly(t, h264Config(time.Minute), 60, func(i int) []byte {
		switch i {
		case 0, 20:
			return h264Key(sps1080, ppsA)
		case 40:
			return h264Key(sps1080, ppsB) // same size, other parameters
		}
		return h264Delta()
	})
	if len(r.opened) != 2 || r.opened[0].Codec != H264 || r.opened[1].StartNs != frameNs(40) {
		t.Fatalf("opened %+v", r.opened)
	}
	if r.opened[0].ParamHash == r.opened[1].ParamHash || r.opened[0].Width != 1920 || r.opened[0].Height != 1080 {
		t.Fatalf("chunks %+v", r.opened)
	}
	if len(r.opened[0].VideoConfig) == 0 {
		t.Fatal("no avcC")
	}
}

func TestH264LowerLayerIsLeftOut(t *testing.T) {
	r := h264VideoOnly(t, h264Config(time.Minute), 150, func(i int) []byte {
		switch i {
		case 0, 100:
			return h264Key(sps1080, ppsA) // the top layer, and its return
		case 30, 90:
			return h264Key(sps540, ppsA) // the SFU moved the recorder down
		}
		return h264Delta()
	})
	if len(r.opened) != 1 {
		t.Fatalf("a lower layer opened a chunk: %+v", r.opened)
	}
	if c := r.closed[0]; c.GapFrames != 70 || c.Frames != 80 {
		t.Fatalf("closed %+v", c)
	}
	// Frames 30-99 aren't written; asked for a keyframe every 2 s meanwhile
	for _, w := range r.writes {
		if w.kind == Video && w.ms >= 1000 && w.ms < 3300 {
			t.Fatalf("wrote a lower-layer frame at %d ms", w.ms)
		}
	}
	if n := count(r.asks, "top layer"); n < 2 {
		t.Fatalf("asks %v", r.asks)
	}
}

func TestH264SmallerForLongIsANewSize(t *testing.T) {
	cfg := h264Config(time.Minute)
	cfg.TopLayerGrace = 2 * time.Second
	r := h264VideoOnly(t, cfg, 150, func(i int) []byte {
		switch i {
		case 0:
			return h264Key(sps1080, ppsA)
		case 30, 60, 90:
			return h264Key(sps540, ppsA) // still smaller after the grace: the share shrank
		}
		return h264Delta()
	})
	if len(r.opened) != 2 || r.opened[1].StartNs != frameNs(90) || r.opened[1].Width != 960 {
		t.Fatalf("opened %+v", r.opened)
	}
	if r.closed[0].GapFrames != 60 {
		t.Fatalf("closed %+v", r.closed[0])
	}
}

func TestH264OtherShapeIsANewSizeAtOnce(t *testing.T) {
	r := h264VideoOnly(t, h264Config(time.Minute), 60, func(i int) []byte {
		switch i {
		case 0:
			return h264Key(sps1080, ppsA)
		case 30:
			return h264Key(sps1600, ppsA) // a window resize
		}
		return h264Delta()
	})
	if len(r.opened) != 2 || r.opened[1].StartNs != frameNs(30) || r.opened[1].Width != 1600 || r.closed[0].GapFrames != 0 {
		t.Fatalf("opened %+v closed %+v", r.opened, r.closed)
	}
}

func TestH264KeyframeCadence(t *testing.T) {
	cfg := h264Config(time.Hour)
	cfg.KeyframeEvery = 2 * time.Second
	r := h264VideoOnly(t, cfg, 150, func(i int) []byte {
		if i == 0 || i == 75 { // the sender answers the request at 2.5 s
			return h264Key(sps1080, ppsA)
		}
		return h264Delta()
	})
	// Asked at 2 s (frame 60), again 1 s later if none came (not needed:
	// one came at 2.5 s), then at 4.5 s
	if n := count(r.asks, "cadence"); n != 2 {
		t.Fatalf("asks %v", r.asks)
	}
	vp8 := videoOnly(t, cfg, 150, func(i int) []byte {
		if i == 0 {
			return keyframe(3440, 1440)
		}
		return interframe()
	})
	if n := count(vp8.asks, "cadence"); n != 0 {
		t.Fatalf("VP8 asks %v", vp8.asks)
	}
}

func TestH264AudioGapsAreFilled(t *testing.T) {
	cfg := h264Config(time.Minute)
	m, r := newMux(cfg)
	m.SetVideoCodec(H264)
	m.AddTrack(Video, 90000)
	m.AddTrack(Audio, 48000)
	// Audio (1024-sample frames) for the first second, a muted stretch to
	// 2 s, then audio again until 3 s
	type ev struct {
		at   int64
		kind Kind
		f    framer.Frame
	}
	var evs []ev
	for i := range 90 {
		data := h264Delta()
		if i == 0 {
			data = h264Key(sps1080, ppsA)
		}
		evs = append(evs, ev{frameNs(i), Video, framer.Frame{Timestamp: uint32(i * 3000), Data: data}})
	}
	for k := 0; k*1024 < 3*48000; k++ {
		if k*1024 >= 48000 && k*1024 < 2*48000 {
			continue
		}
		evs = append(evs, ev{t0.UnixNano() + int64(k)*1024*int64(time.Second)/48000, Audio,
			framer.Frame{Timestamp: uint32(k * 1024), Data: []byte{0x21, 0x1a}}})
	}
	// In arrival order
	for i := 1; i < len(evs); i++ {
		for j := i; j > 0 && evs[j].at < evs[j-1].at; j-- {
			evs[j], evs[j-1] = evs[j-1], evs[j]
		}
	}
	for i, e := range evs {
		m.Frame(e.kind, e.f, time.Unix(0, e.at))
		if i == 1 { // both tracks have media
			m.SenderReport(Video, 0, ntpOf(t0.UnixNano()))
			m.SenderReport(Audio, 0, ntpOf(t0.UnixNano()))
		}
	}
	if err := m.Close(); err != nil {
		t.Fatal(err)
	}
	c := r.closed[0]
	if !c.HasAudio || c.SilentAudio < 45 || c.SilentAudio > 48 {
		t.Fatalf("closed %+v", c)
	}
	// The audio covers the chunk without a hole longer than one frame
	var last int64 = -1
	for _, w := range r.writes {
		if w.kind != Audio {
			continue
		}
		if last >= 0 && w.ms-last > 22 {
			t.Fatalf("audio hole from %d to %d ms", last, w.ms)
		}
		last = w.ms
	}
	if end := (c.EndNs - c.StartNs) / int64(time.Millisecond); end-last > 22 {
		t.Fatalf("audio ends at %d ms of %d", last, end)
	}
}

func TestH264LowerLayerBeforeTheFirstChunk(t *testing.T) {
	for _, c := range []struct {
		name       string
		grace      time.Duration
		top        [2]int
		start      int64 // the first chunk's first frame
		w, lead    int
		openedSize int
	}{
		// The SFU starts the recorder on a lower layer, then moves it up
		{"moved up", time.Minute, [2]int{1920, 1080}, frameNs(60), 1920, 60, 1},
		// No top layer ever comes (the published size was wrong): after
		// the grace the smaller one is the share
		{"never", 1500 * time.Millisecond, [2]int{3840, 2160}, frameNs(60), 960, 60, 1},
		// Without a published size the first keyframe starts the recording
		{"unknown", time.Minute, [2]int{0, 0}, frameNs(0), 960, 0, 2},
	} {
		t.Run(c.name, func(t *testing.T) {
			cfg := h264Config(time.Minute)
			cfg.TopLayerGrace = c.grace
			m, r := newMux(cfg)
			m.SetVideoCodec(H264)
			m.SetTopSize(c.top[0], c.top[1])
			m.AddTrack(Video, 90000)
			for i := range 120 {
				data := h264Delta()
				switch {
				case i == 0 || i == 30:
					data = h264Key(sps540, ppsA)
				case i == 60 && c.name == "never":
					data = h264Key(sps540, ppsA)
				case i == 60:
					data = h264Key(sps1080, ppsA)
				}
				m.Frame(Video, framer.Frame{Timestamp: uint32(i * 3000), Data: data}, time.Unix(0, frameNs(i)))
				if i == 0 {
					m.SenderReport(Video, 0, ntpOf(frameNs(0)))
				}
			}
			if err := m.Close(); err != nil {
				t.Fatal(err)
			}
			if len(r.opened) != c.openedSize || r.opened[0].StartNs != c.start || r.opened[0].Width != c.w ||
				r.closed[0].GapFrames != c.lead {
				t.Fatalf("opened %+v closed %+v", r.opened, r.closed)
			}
		})
	}
}
