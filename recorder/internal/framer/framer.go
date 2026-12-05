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
}

// Framer turns one track's RTP packets into frames.
type Framer struct {
	sb *samplebuilder.SampleBuilder
	// Padding-only packets seen so far: later sequence numbers are shifted
	// down by this many
	padding uint16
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
	return &Framer{sb: samplebuilder.New(videoMaxLatePackets, &codecs.VP8Packet{}, clockRate,
		samplebuilder.WithMaxTimeDelay(maxDelay))}
}

// NewAudio returns a framer for Opus (one packet per frame).
func NewAudio(clockRate uint32, maxDelay time.Duration) *Framer {
	return &Framer{sb: samplebuilder.New(audioMaxLatePackets, &codecs.OpusPacket{}, clockRate,
		samplebuilder.WithMaxTimeDelay(maxDelay))}
}

// Push adds a packet and returns the frames it completes, in order.
//
// Padding-only packets (no payload: the SFU's bandwidth probes) are dropped
// and the sequence numbers after them shifted down to close the gap, since
// the sample builder would count them as lost and so drop the frame after
// them. A media packet reordered across a padding packet would be shifted
// one too far; the SFU sends padding between frames, so that is rare, and
// it costs at most that frame.
func (f *Framer) Push(p *rtp.Packet) []Frame {
	if len(p.Payload) == 0 {
		f.padding++
		return nil
	}
	if f.padding != 0 {
		q := *p
		q.SequenceNumber -= f.padding
		p = &q
	}
	f.sb.Push(p)
	var out []Frame
	for s := f.sb.Pop(); s != nil; s = f.sb.Pop() {
		out = append(out, Frame{Timestamp: s.PacketTimestamp, Data: s.Data, Lost: s.PrevDroppedPackets})
	}
	return out
}
