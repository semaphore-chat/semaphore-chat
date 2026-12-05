package framer

import (
	"bytes"
	"testing"
	"time"

	"github.com/pion/rtp"
)

// vp8Packets splits a frame into RTP packets with a 1-byte VP8 payload
// descriptor (S bit on the first), the marker on the last.
func vp8Packets(seq uint16, ts uint32, data []byte, size int) []*rtp.Packet {
	var out []*rtp.Packet
	for i := 0; i < len(data); i += size {
		end := min(i+size, len(data))
		desc := byte(0x00)
		if i == 0 {
			desc = 0x10
		}
		out = append(out, &rtp.Packet{
			Header:  rtp.Header{Version: 2, SequenceNumber: seq, Timestamp: ts, Marker: end == len(data), PayloadType: 96},
			Payload: append([]byte{desc}, data[i:end]...),
		})
		seq++
	}
	return out
}

func frameData(n int, fill byte) []byte { return bytes.Repeat([]byte{fill}, n) }

func pushAll(f *Framer, ps []*rtp.Packet) []Frame {
	var out []Frame
	for _, p := range ps {
		out = append(out, f.Push(p)...)
	}
	return out
}

func TestVideoReorder(t *testing.T) {
	f := NewVideo(90000, time.Second)
	var ps []*rtp.Packet
	seq := uint16(65530) // wraps
	for i := 0; i < 5; i++ {
		fp := vp8Packets(seq, uint32(i*3000), frameData(250, byte(i+1)), 100)
		seq += uint16(len(fp))
		ps = append(ps, fp...)
	}
	// Swap neighbours after the first packet (the stream starts with it)
	for i := 1; i+1 < len(ps); i += 2 {
		ps[i], ps[i+1] = ps[i+1], ps[i]
	}
	got := pushAll(f, ps)
	// The last frame is held until the next one starts
	if len(got) != 4 {
		t.Fatalf("got %d frames, want 4", len(got))
	}
	for i, fr := range got {
		if fr.Timestamp != uint32(i*3000) || !bytes.Equal(fr.Data, frameData(250, byte(i+1))) || fr.Lost != 0 {
			t.Fatalf("frame %d: ts %d, %d bytes, lost %d", i, fr.Timestamp, len(fr.Data), fr.Lost)
		}
	}
}

func TestVideoLossDropsTheFrameAndReportsIt(t *testing.T) {
	f := NewVideo(90000, 100*time.Millisecond)
	var ps []*rtp.Packet
	seq := uint16(100)
	for i := 0; i < 12; i++ {
		fp := vp8Packets(seq, uint32(i*3000), frameData(250, byte(i+1)), 100)
		seq += uint16(len(fp))
		ps = append(ps, fp...)
	}
	// Lose the middle packet of frame 2 for good
	lost := ps[7]
	var kept []*rtp.Packet
	for _, p := range ps {
		if p != lost {
			kept = append(kept, p)
		}
	}
	got := pushAll(f, kept)
	// The incomplete frame is never emitted (the builder may give up on
	// frames queued behind it too; the mux drops those until a keyframe
	// anyway), the loss is reported on the first frame after the gap, and
	// frames continue after it
	if len(got) < 5 || got[0].Timestamp != 0 || got[1].Timestamp != 3000 || got[0].Lost+got[1].Lost != 0 {
		t.Fatalf("frames before the loss: %+v", got)
	}
	if got[2].Lost == 0 || got[2].Timestamp <= 2*3000 {
		t.Fatalf("loss reported as %d on ts %d", got[2].Lost, got[2].Timestamp)
	}
	for i, fr := range got[2:] {
		if !bytes.Equal(fr.Data, frameData(250, byte(fr.Timestamp/3000+1))) || (i > 0 && fr.Lost != 0) {
			t.Fatalf("frame ts %d: %d bytes, lost %d", fr.Timestamp, len(fr.Data), fr.Lost)
		}
	}
	if last := got[len(got)-1].Timestamp; last != 10*3000 {
		t.Fatalf("last frame ts %d", last)
	}
}

func TestAudioOnePacketPerFrame(t *testing.T) {
	f := NewAudio(48000, 300*time.Millisecond)
	var got []Frame
	order := []int{0, 2, 1, 3, 4, 5}
	for _, i := range order {
		got = append(got, f.Push(&rtp.Packet{
			Header:  rtp.Header{Version: 2, SequenceNumber: uint16(10 + i), Timestamp: uint32(960 * i), Marker: i == 0},
			Payload: []byte{0xfc, byte(i)},
		})...)
	}
	if len(got) != 5 {
		t.Fatalf("got %d frames", len(got))
	}
	for i, fr := range got {
		if fr.Timestamp != uint32(960*i) || fr.Data[1] != byte(i) {
			t.Fatalf("frame %d: ts %d data %v", i, fr.Timestamp, fr.Data)
		}
	}
}

// Padding-only packets (bandwidth probes) between frames are neither frames
// nor losses.
func TestVideoPaddingIsNotLoss(t *testing.T) {
	f := NewVideo(90000, 100*time.Millisecond)
	var ps []*rtp.Packet
	seq := uint16(65533) // and across the wrap
	for i := 0; i < 8; i++ {
		fp := vp8Packets(seq, uint32(i*3000), frameData(250, byte(i+1)), 100)
		seq += uint16(len(fp))
		ps = append(ps, fp...)
		if i == 1 || i == 4 {
			for k := 0; k < 3; k++ { // probes carry the last frame's timestamp
				ps = append(ps, &rtp.Packet{Header: rtp.Header{Version: 2, Padding: true, SequenceNumber: seq,
					Timestamp: uint32(i * 3000), PayloadType: 96}, PaddingSize: 255})
				seq++
			}
		}
	}
	got := pushAll(f, ps)
	if len(got) != 7 { // the last frame waits for the next one
		t.Fatalf("got %d frames", len(got))
	}
	for i, fr := range got {
		if fr.Timestamp != uint32(i*3000) || fr.Lost != 0 || !bytes.Equal(fr.Data, frameData(250, byte(i+1))) {
			t.Fatalf("frame %d: ts %d lost %d", i, fr.Timestamp, fr.Lost)
		}
	}
}
