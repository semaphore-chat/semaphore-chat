package session

import (
	"encoding/hex"
	"errors"
	"testing"
	"time"

	"github.com/pion/webrtc/v4"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/mux"
)

func TestCodecChangeEndsAnH264RecordingThatTurnsVP8(t *testing.T) {
	if err := codecChange("", webrtc.MimeTypeVP8); err != nil {
		t.Fatalf("first video track: %v", err)
	}
	if err := codecChange(mux.H264, "video/h264"); err != nil {
		t.Fatalf("same codec (case aside): %v", err)
	}
	err := codecChange(mux.H264, webrtc.MimeTypeVP8)
	if !errors.Is(err, ErrCodecChanged) {
		t.Fatalf("H.264 to VP8: got %v, want ErrCodecChanged", err)
	}
	if !errors.Is(codecChange(mux.VP8, webrtc.MimeTypeH264), ErrCodecChanged) {
		t.Fatal("VP8 to H.264 must end the recording too")
	}
}

func TestCodecWatchNoticesAPayloadTypeMovingToAnotherCodec(t *testing.T) {
	mime := webrtc.MimeTypeH264
	reads := 0
	now := func() string { reads++; return mime }
	w := newCodecWatch(102, webrtc.MimeTypeH264)

	if err := w.check(102, now); err != nil || reads != 0 {
		t.Fatalf("same payload type: err=%v, codec read %d times (want 0)", err, reads)
	}
	// Another H.264 payload type (e.g. another profile): still H.264
	if err := w.check(108, now); err != nil {
		t.Fatalf("another H.264 payload type: %v", err)
	}
	// The SFU falls back to the VP8 backup codec
	mime = webrtc.MimeTypeVP8
	if err := w.check(96, now); !errors.Is(err, ErrCodecChanged) {
		t.Fatalf("H.264 to VP8: got %v, want ErrCodecChanged", err)
	}
}

// Parameter sets and an IDR from libx264 (baseline), as the depacketizer
// hands them over: Annex B, start codes included.
func h264TestAnnexB(nals ...[]byte) []byte {
	var b []byte
	for i, n := range nals {
		if i%2 == 0 {
			b = append(b, 0, 0, 0, 1)
		} else {
			b = append(b, 0, 0, 1)
		}
		b = append(b, n...)
	}
	return b
}

func h264TestHex(t *testing.T, s string) []byte {
	t.Helper()
	b, err := hex.DecodeString(s)
	if err != nil {
		t.Fatal(err)
	}
	return b
}

func TestH264WatchEndsOnAPayloadThatIsNotH264(t *testing.T) {
	w := newH264Watch(time.Now())
	// A VP8 frame: its payload descriptor, with no Annex B start code.
	_, err := w.frame([]byte{0x10, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x01, 0xf0})
	if !errors.Is(err, ErrCodecChanged) {
		t.Fatalf("a VP8 payload on an H.264 track: got %v, want ErrCodecChanged", err)
	}
}

func TestH264WatchSeesTheFirstKeyframe(t *testing.T) {
	sps := h264TestHex(t, "6742c028d900780227e5c044000003000400000300f03c60c920")
	pps := h264TestHex(t, "68cb83cb20")
	idr := []byte{0x65, 0x88, 0x84, 0x00, 0x33}
	now := time.Now()
	w := newH264Watch(now)
	key, err := w.frame(h264TestAnnexB(sps, pps, idr))
	if err != nil {
		t.Fatal(err)
	}
	if !key || !w.saw {
		t.Fatalf("keyframe not seen: key=%t saw=%t", key, w.saw)
	}
	if w.expired(now.Add(h264KeyframeWait + time.Second)) {
		t.Fatal("a watcher that saw a keyframe expired")
	}
}

func TestH264WatchExpiresWithoutAKeyframe(t *testing.T) {
	now := time.Now()
	w := newH264Watch(now)
	slice := []byte{0x41, 0x9a, 0x02, 0x04}
	key, err := w.frame(h264TestAnnexB(slice))
	if err != nil {
		t.Fatal(err)
	}
	if key {
		t.Fatal("a P slice was taken for a keyframe")
	}
	if w.expired(now.Add(h264KeyframeWait - time.Second)) {
		t.Fatal("expired before the wait was over")
	}
	if !w.expired(now.Add(h264KeyframeWait + time.Second)) {
		t.Fatal("did not expire after the wait")
	}
}
