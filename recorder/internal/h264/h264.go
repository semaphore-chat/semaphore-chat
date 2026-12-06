// Package h264 reads what the recorder needs from H.264 access units as the
// RTP depacketizer hands them over (Annex B): whether a frame is a keyframe
// (IDR), its size from the sequence parameter set, a hash of the parameter
// sets (a change starts a new chunk), and the frame in the length-prefixed
// (AVCC) form Matroska and MP4 store, with the avcC record a chunk's track
// needs.
package h264

import (
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"errors"
)

// NAL unit types (ITU-T H.264 table 7-1).
const (
	NALSlice  = 1
	NALIDR    = 5
	NALSEI    = 6
	NALSPS    = 7
	NALPPS    = 8
	NALAUD    = 9
	NALFiller = 12
)

// SplitAnnexB returns the NAL units of an Annex B stream, without their
// start codes (3 or 4 bytes).
func SplitAnnexB(b []byte) [][]byte {
	var (
		out   [][]byte
		start = -1
	)
	i := 0
	for i+2 < len(b) {
		if b[i] == 0 && b[i+1] == 0 && b[i+2] == 1 {
			if start >= 0 {
				end := i
				if end > start && b[end-1] == 0 { // a 4-byte start code
					end--
				}
				if end > start {
					out = append(out, b[start:end])
				}
			}
			i += 3
			start = i
			continue
		}
		i++
	}
	if start >= 0 && start < len(b) {
		out = append(out, b[start:])
	}
	return out
}

// SPS is what the recorder reads from a sequence parameter set.
type SPS struct {
	Profile, Constraints, Level byte
	Width, Height               int
}

type bitReader struct {
	b   []byte
	pos int // in bits
}

var errShort = errors.New("h264: SPS too short")

func (r *bitReader) bit() (uint, error) {
	if r.pos >= len(r.b)*8 {
		return 0, errShort
	}
	v := uint(r.b[r.pos/8]>>(7-uint(r.pos%8))) & 1
	r.pos++
	return v, nil
}

func (r *bitReader) bits(n int) (uint, error) {
	var v uint
	for range n {
		b, err := r.bit()
		if err != nil {
			return 0, err
		}
		v = v<<1 | b
	}
	return v, nil
}

// ue reads an unsigned Exp-Golomb code.
func (r *bitReader) ue() (uint, error) {
	zeros := 0
	for {
		b, err := r.bit()
		if err != nil {
			return 0, err
		}
		if b == 1 {
			break
		}
		zeros++
		if zeros > 31 {
			return 0, errors.New("h264: bad Exp-Golomb code")
		}
	}
	rest, err := r.bits(zeros)
	if err != nil {
		return 0, err
	}
	return (1<<uint(zeros) - 1) + rest, nil
}

func (r *bitReader) se() (int, error) {
	v, err := r.ue()
	if err != nil {
		return 0, err
	}
	if v%2 == 1 {
		return int(v+1) / 2, nil
	}
	return -int(v / 2), nil
}

// unescape removes the emulation prevention bytes (00 00 03 -> 00 00).
func unescape(b []byte) []byte {
	out := make([]byte, 0, len(b))
	zeros := 0
	for _, c := range b {
		if zeros >= 2 && c == 3 {
			zeros = 0
			continue
		}
		if c == 0 {
			zeros++
		} else {
			zeros = 0
		}
		out = append(out, c)
	}
	return out
}

func skipScalingList(r *bitReader, size int) error {
	last, next := 8, 8
	for range size {
		if next != 0 {
			d, err := r.se()
			if err != nil {
				return err
			}
			next = (last + d + 256) % 256
		}
		if next != 0 {
			last = next
		}
	}
	return nil
}

// ParseSPS reads a sequence parameter set NAL unit (with its header byte).
func ParseSPS(nal []byte) (SPS, error) {
	if len(nal) < 4 || nal[0]&0x1f != NALSPS {
		return SPS{}, errors.New("h264: not an SPS")
	}
	b := unescape(nal[1:]) // can be shorter than nal[1:] (00 00 03)
	if len(b) < 3 {
		return SPS{}, errShort
	}
	s := SPS{Profile: b[0], Constraints: b[1], Level: b[2]}
	r := &bitReader{b: b, pos: 24}
	if _, err := r.ue(); err != nil { // seq_parameter_set_id
		return s, err
	}
	chromaFormat := uint(1)
	switch s.Profile {
	case 100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135:
		var err error
		if chromaFormat, err = r.ue(); err != nil {
			return s, err
		}
		if chromaFormat == 3 {
			if _, err := r.bit(); err != nil { // separate_colour_plane_flag
				return s, err
			}
		}
		for range 2 { // bit_depth_luma/chroma_minus8
			if _, err := r.ue(); err != nil {
				return s, err
			}
		}
		if _, err := r.bit(); err != nil { // qpprime_y_zero_transform_bypass_flag
			return s, err
		}
		present, err := r.bit()
		if err != nil {
			return s, err
		}
		if present == 1 {
			n := 8
			if chromaFormat == 3 {
				n = 12
			}
			for i := range n {
				p, err := r.bit()
				if err != nil {
					return s, err
				}
				if p == 1 {
					size := 16
					if i >= 6 {
						size = 64
					}
					if err := skipScalingList(r, size); err != nil {
						return s, err
					}
				}
			}
		}
	}
	if _, err := r.ue(); err != nil { // log2_max_frame_num_minus4
		return s, err
	}
	pocType, err := r.ue()
	if err != nil {
		return s, err
	}
	switch pocType {
	case 0:
		if _, err := r.ue(); err != nil {
			return s, err
		}
	case 1:
		if _, err := r.bit(); err != nil {
			return s, err
		}
		for range 2 {
			if _, err := r.se(); err != nil {
				return s, err
			}
		}
		n, err := r.ue()
		if err != nil {
			return s, err
		}
		for range n {
			if _, err := r.se(); err != nil {
				return s, err
			}
		}
	}
	if _, err := r.ue(); err != nil { // max_num_ref_frames
		return s, err
	}
	if _, err := r.bit(); err != nil { // gaps_in_frame_num_value_allowed_flag
		return s, err
	}
	wMbs, err := r.ue()
	if err != nil {
		return s, err
	}
	hMapUnits, err := r.ue()
	if err != nil {
		return s, err
	}
	frameMbsOnly, err := r.bit()
	if err != nil {
		return s, err
	}
	if frameMbsOnly == 0 {
		if _, err := r.bit(); err != nil { // mb_adaptive_frame_field_flag
			return s, err
		}
	}
	if _, err := r.bit(); err != nil { // direct_8x8_inference_flag
		return s, err
	}
	width := int(wMbs+1) * 16
	height := int(2-frameMbsOnly) * int(hMapUnits+1) * 16
	crop, err := r.bit()
	if err != nil {
		return s, err
	}
	if crop == 1 {
		var c [4]uint
		for i := range c {
			if c[i], err = r.ue(); err != nil {
				return s, err
			}
		}
		cropX, cropY := 1, 2-int(frameMbsOnly)
		switch chromaFormat {
		case 1:
			cropX, cropY = 2, 2*(2-int(frameMbsOnly))
		case 2:
			cropX, cropY = 2, 2-int(frameMbsOnly)
		}
		width -= cropX * int(c[0]+c[1])
		height -= cropY * int(c[2]+c[3])
	}
	if width <= 0 || height <= 0 {
		return s, errors.New("h264: bad SPS size")
	}
	s.Width, s.Height = width, height
	return s, nil
}

// Frame describes one access unit, in the AVCC form.
type Frame struct {
	// Key is true for an IDR access unit.
	Key bool
	// Valid is false when the frame can't be decoded on its own terms: a
	// keyframe without its SPS and PPS, or no slice at all.
	Valid bool
	// Width and Height (from the SPS), ParamHash and Config are set on
	// keyframes only.
	Width, Height int
	// ParamHash identifies the SPS and PPS the keyframe uses.
	ParamHash string
	// Config is the avcC record (AVCDecoderConfigurationRecord).
	Config []byte
	// Data is the access unit's NAL units, each with a 4-byte length.
	// Keyframes always carry their SPS and PPS in-band, so chunks that
	// follow one another can be joined into one track.
	Data []byte
}

// Parser reads one track's access units in order.
//
// A keyframe must bring its own SPS and PPS in the same access unit (as
// WebRTC senders do): parameter sets are never carried over from an earlier
// one. Every simulcast layer has its own, under the same ids, and the SFU
// can splice layers, so an IDR given the last parameter sets seen may be
// another layer's (seen in testing: a lower layer's parameter sets, then
// the next layer's IDR as its own frame); such a frame decodes to garbage.
// A bare IDR is not Valid, which makes the mux ask for a keyframe.
type Parser struct {
	sps, pps []byte
	info     SPS
}

func appendNAL(dst, nal []byte) []byte {
	dst = binary.BigEndian.AppendUint32(dst, uint32(len(nal))) //nolint:gosec // a NAL unit is far below 4 GiB
	return append(dst, nal...)
}

// Parse reads one access unit (Annex B).
func (p *Parser) Parse(annexB []byte) Frame {
	nals := SplitAnnexB(annexB)
	var (
		f            Frame
		hasSPS       bool
		hasPPS       bool
		body         [][]byte
		spsBad       bool
		haveAnySlice bool
	)
	for _, n := range nals {
		if len(n) == 0 {
			continue
		}
		switch n[0] & 0x1f {
		case NALSPS:
			info, err := ParseSPS(n)
			if err != nil {
				spsBad = true
				continue
			}
			p.sps, p.info, hasSPS = append([]byte(nil), n...), info, true
		case NALPPS:
			p.pps, hasPPS = append([]byte(nil), n...), true
		case NALAUD, NALFiller:
			// Not stored: MP4 has no use for them
		case NALIDR:
			f.Key = true
			haveAnySlice = true
			body = append(body, n)
		case NALSlice:
			haveAnySlice = true
			body = append(body, n)
		default:
			body = append(body, n)
		}
	}
	if !haveAnySlice {
		return Frame{}
	}
	if f.Key {
		if !hasSPS || !hasPPS || spsBad {
			return Frame{Key: true}
		}
		f.Width, f.Height = p.info.Width, p.info.Height
		f.ParamHash = paramHash(p.sps, p.pps)
		f.Config = AVCDecoderConfig(p.sps, p.pps)
		// The parameter sets first, in-band
		f.Data = appendNAL(f.Data, p.sps)
		f.Data = appendNAL(f.Data, p.pps)
	} else if hasSPS || hasPPS {
		// Parameter sets outside a keyframe: keep them in place
		if hasSPS {
			f.Data = appendNAL(f.Data, p.sps)
		}
		if hasPPS {
			f.Data = appendNAL(f.Data, p.pps)
		}
	}
	for _, n := range body {
		f.Data = appendNAL(f.Data, n)
	}
	f.Valid = true
	return f
}

func paramHash(sps, pps []byte) string {
	h := sha256.New()
	h.Write(sps)
	h.Write([]byte{0})
	h.Write(pps)
	return hex.EncodeToString(h.Sum(nil)[:8])
}

// AVCDecoderConfig builds the avcC record for one SPS and one PPS (ISO/IEC
// 14496-15), with 4-byte NAL lengths.
func AVCDecoderConfig(sps, pps []byte) []byte {
	b := []byte{1, sps[1], sps[2], sps[3], 0xfc | 3, 0xe0 | 1}
	b = binary.BigEndian.AppendUint16(b, uint16(len(sps))) //nolint:gosec // an SPS is tiny
	b = append(b, sps...)
	b = append(b, 1)
	b = binary.BigEndian.AppendUint16(b, uint16(len(pps))) //nolint:gosec // a PPS is tiny
	b = append(b, pps...)
	switch sps[1] {
	case 100, 110, 122, 144:
		// High profiles: chroma format 4:2:0, 8-bit, no SPS extensions
		b = append(b, 0xfc|1, 0xf8, 0xf8, 0)
	}
	return b
}
