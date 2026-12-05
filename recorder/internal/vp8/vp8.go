// Package vp8 reads what the recorder needs from a VP8 frame header (RFC
// 6386, section 9.1): whether it is a keyframe, its size, and whether the
// frame is complete enough to decode.
package vp8

import "encoding/binary"

// Frame describes one VP8 frame.
type Frame struct {
	Key bool
	// Width and Height are set on keyframes only.
	Width, Height int
	// Valid is false when the frame is shorter than its header says: its
	// first partition doesn't fit. A decoder rejects such a frame ("header
	// size larger than data provided"); the SFU can forward one when it
	// switches simulcast layers mid-frame.
	Valid bool
}

// Parse reads a VP8 frame's header.
func Parse(b []byte) Frame {
	if len(b) < 3 {
		return Frame{}
	}
	tag := uint32(b[0]) | uint32(b[1])<<8 | uint32(b[2])<<16
	key := tag&0x01 == 0
	firstPartition := int(tag >> 5)
	header := 3
	f := Frame{Key: key}
	if key {
		header = 10
		if len(b) < header || b[3] != 0x9d || b[4] != 0x01 || b[5] != 0x2a {
			return Frame{Key: true}
		}
		f.Width = int(binary.LittleEndian.Uint16(b[6:8]) & 0x3fff)
		f.Height = int(binary.LittleEndian.Uint16(b[8:10]) & 0x3fff)
	}
	f.Valid = firstPartition > 0 && header+firstPartition <= len(b)
	return f
}
