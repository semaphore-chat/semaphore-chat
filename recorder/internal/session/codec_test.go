package session

import (
	"errors"
	"testing"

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
