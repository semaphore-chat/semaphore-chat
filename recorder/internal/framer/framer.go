// Package framer rebuilds media frames from RTP packets: reordered packets
// are put back in order, and a frame that can't be completed in time is
// dropped and reported as a loss on the next frame.
package framer

import (
	"time"

	"github.com/pion/rtp"
	"github.com/pion/rtp/codecs"
	"github.com/pion/webrtc/v4/pkg/media/samplebuilder"
)

// Frame is one complete media frame.
type Frame struct {
	// RTP timestamp of the frame
	Timestamp uint32
	Data      []byte
	// Packets lost (given up on) just before this frame
	Lost uint16
	// H.264: a fragmented NAL unit in it was cut off by another one (an
	// SFU layer switch mid-frame), and left out: the frame may mix layers
	Cut bool
}

// Framer turns one track's RTP packets into frames.
type Framer struct {
	sb   *samplebuilder.SampleBuilder
	h264 *h264Depacketizer // H.264 only
	// The window (in packets) padding positions are kept for: as far back
	// as the sample builder waits for a packet
	window int64

	seqStarted bool
	highest    int64 // the highest unwrapped sequence number seen
	// Unwrapped sequence numbers of padding-only packets within the window,
	// ascending, and how many older ones were let go
	padding    []int64
	oldPadding int64
}

// Packets kept waiting for a missing one, by kind. Video at the bitrates
// of a large screen share is up to about 1000 packets a second.
const (
	videoMaxLatePackets = 4000
	audioMaxLatePackets = 100
)

// NewVideo returns a framer for VP8 that waits up to maxDelay (of RTP time)
// for a missing packet, e.g. a NACK retransmission.
func NewVideo(clockRate uint32, maxDelay time.Duration) *Framer {
	return &Framer{window: videoMaxLatePackets, sb: samplebuilder.New(videoMaxLatePackets, &codecs.VP8Packet{}, clockRate,
		samplebuilder.WithMaxTimeDelay(maxDelay))}
}

// NewH264 returns a framer for H.264 (Annex B access units) that waits up to
// maxDelay (of RTP time) for a missing packet.
func NewH264(clockRate uint32, maxDelay time.Duration) *Framer {
	d := &h264Depacketizer{}
	return &Framer{window: videoMaxLatePackets, h264: d, sb: samplebuilder.New(videoMaxLatePackets, d, clockRate,
		samplebuilder.WithMaxTimeDelay(maxDelay))}
}

// h264Depacketizer is pion's H.264 depacketizer with FU-A fragments kept
// apart: pion appends every FU-A fragment to one buffer until an end
// fragment, so an unfinished NAL unit (when the SFU switches simulcast
// layers mid-frame, the old layer's fragments stop and the new layer's
// start, at the same RTP timestamp, with no packet lost) was glued onto
// the next one: the new layer's IDR began with the old layer's slice data
// and decoded to garbage. Here a start fragment, or an unfragmented packet,
// drops an unfinished NAL unit, a fragment without its start is dropped,
// and each drop is counted (cuts).
type h264Depacketizer struct {
	codecs.H264Packet
	inFU bool
	cuts int
}

const naluTypeFUA = 28

func (d *h264Depacketizer) Unmarshal(payload []byte) ([]byte, error) {
	if len(payload) >= 2 && payload[0]&0x1f == naluTypeFUA {
		start, end := payload[1]&0x80 != 0, payload[1]&0x40 != 0
		switch {
		case start:
			if d.inFU {
				d.cuts++
			}
			d.H264Packet = codecs.H264Packet{} // drops the unfinished one
			d.inFU = !end
		case !d.inFU:
			d.cuts++
			return []byte{}, nil // its start went with another frame or layer
		case end:
			d.inFU = false
		}
		return d.H264Packet.Unmarshal(payload)
	}
	if d.inFU {
		d.cuts++
		d.H264Packet = codecs.H264Packet{}
		d.inFU = false
	}
	return d.H264Packet.Unmarshal(payload)
}

// NewAudio returns a framer for Opus (one packet per frame).
func NewAudio(clockRate uint32, maxDelay time.Duration) *Framer {
	return &Framer{window: audioMaxLatePackets, sb: samplebuilder.New(audioMaxLatePackets, &codecs.OpusPacket{}, clockRate,
		samplebuilder.WithMaxTimeDelay(maxDelay))}
}

// unwrap extends a sequence number to 64 bits around the highest seen.
func (f *Framer) unwrap(seq uint16) int64 {
	if !f.seqStarted {
		f.seqStarted, f.highest = true, int64(seq)
		return f.highest
	}
	ext := f.highest + int64(int16(seq-uint16(f.highest)))
	f.highest = max(f.highest, ext)
	return ext
}

// paddingBefore counts the padding packets older than ext.
func (f *Framer) paddingBefore(ext int64) int64 {
	n := f.oldPadding
	for _, p := range f.padding {
		if p >= ext {
			break
		}
		n++
	}
	return n
}

// Push adds a packet and returns the frames it completes, in order.
//
// Padding-only packets (no payload: the SFU's bandwidth probes) are dropped
// and each media packet's sequence number is shifted down by the number of
// padding packets older than it, closing the gaps: the sample builder would
// count padding as lost and drop the frame after it. The shift depends on
// the packet's own position, so a retransmission of a packet sent before a
// padding burst lands in its own slot. (A padding packet that arrives after
// newer media packets were already shifted leaves those one slot off; the
// SFU sends padding in order between frames, so that is rare.)
func (f *Framer) Push(p *rtp.Packet) []Frame {
	ext := f.unwrap(p.SequenceNumber)
	if len(p.Payload) == 0 {
		k := len(f.padding)
		for k > 0 && f.padding[k-1] >= ext {
			k--
		}
		if k == len(f.padding) || f.padding[k] != ext { // not a duplicate
			f.padding = append(f.padding, 0)
			copy(f.padding[k+1:], f.padding[k:])
			f.padding[k] = ext
		}
		// Let go of positions older than the window: every packet that
		// still matters is newer than them
		for len(f.padding) > 0 && f.padding[0] < f.highest-f.window {
			f.padding = f.padding[1:]
			f.oldPadding++
		}
		return nil
	}
	if shift := f.paddingBefore(ext); shift != 0 {
		q := *p
		q.SequenceNumber = uint16(ext - shift)
		p = &q
	}
	f.sb.Push(p)
	var out []Frame
	for {
		cuts := 0
		if f.h264 != nil {
			cuts = f.h264.cuts
		}
		s := f.sb.Pop() // depacketizes the frame it returns
		if s == nil {
			return out
		}
		fr := Frame{Timestamp: s.PacketTimestamp, Data: s.Data, Lost: s.PrevDroppedPackets}
		if f.h264 != nil && f.h264.cuts != cuts {
			fr.Cut = true
			if f.h264.inFU { // a frame doesn't end inside a NAL unit
				f.h264.H264Packet, f.h264.inFU = codecs.H264Packet{}, false
			}
		}
		out = append(out, fr)
	}
}
