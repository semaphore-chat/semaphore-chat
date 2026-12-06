package framer

import (
	"bytes"
	"testing"
	"time"

	"github.com/pion/rtp"
)

func fuA(nalHeader byte, start, end bool, data ...byte) []byte {
	fu := nalHeader & 0x1f
	if start {
		fu |= 0x80
	}
	if end {
		fu |= 0x40
	}
	return append([]byte{nalHeader&0xe0 | 28, fu}, data...)
}

// An SFU layer switch mid-frame: the old layer's IDR fragments stop
// without an end, and the new layer's start, same timestamp, no loss. The
// new IDR must not begin with the old one's data, and the frame is marked.
func TestH264CutFragmentIsDropped(t *testing.T) {
	f := NewH264(90000, time.Second)
	payloads := [][]byte{
		{0x67, 0x42, 1},                     // old layer's SPS (single NAL)
		fuA(0x65, true, false, 0xaa, 0xaa),  // old layer's IDR, start
		fuA(0x65, false, false, 0xaa, 0xaa), // ... cut here
		{0x67, 0x42, 2},                     // new layer's SPS
		fuA(0x65, true, false, 0xbb),        // new layer's IDR
		fuA(0x65, false, true, 0xbb, 0xbb),  // ... end
		{0x41, 0x9a},                        // the next frame
	}
	var out []Frame
	for i, p := range payloads {
		ts, marker := uint32(1000), i == 5
		if i == 6 {
			ts, marker = 4000, true
		}
		out = append(out, f.Push(&rtp.Packet{Header: rtp.Header{SequenceNumber: uint16(100 + i), Timestamp: ts, Marker: marker}, Payload: p})...)
	}
	if len(out) != 1 {
		t.Fatalf("%d frames", len(out))
	}
	want := []byte{0, 0, 0, 1, 0x67, 0x42, 1, 0, 0, 0, 1, 0x67, 0x42, 2, 0, 0, 0, 1, 0x65, 0xbb, 0xbb, 0xbb}
	if !out[0].Cut || !bytes.Equal(out[0].Data, want) {
		t.Fatalf("got cut=%v %x", out[0].Cut, out[0].Data)
	}

	// A whole frame of fragments is not cut
	f = NewH264(90000, time.Second)
	out = nil
	for i, p := range [][]byte{fuA(0x65, true, false, 1), fuA(0x65, false, false, 2), fuA(0x65, false, true, 3), {0x41, 9}} {
		out = append(out, f.Push(&rtp.Packet{Header: rtp.Header{SequenceNumber: uint16(i), Timestamp: uint32(i / 3 * 3000), Marker: i == 2}, Payload: p})...)
	}
	if len(out) != 1 || out[0].Cut || !bytes.Equal(out[0].Data, []byte{0, 0, 0, 1, 0x65, 1, 2, 3}) {
		t.Fatalf("got %+v", out)
	}
}
