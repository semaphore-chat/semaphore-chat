package aac

import (
	"encoding/binary"
	"io"
)

// oggWriter writes an Ogg Opus stream (RFC 7845): the two header pages,
// then one page per packet.
type oggWriter struct {
	w       io.Writer
	seq     uint32
	granule uint64
}

const oggSerial = 0x5345_4d41

func newOggWriter(w io.Writer) *oggWriter { return &oggWriter{w: w} }

// header writes OpusHead (two channels, no pre-skip: RTP Opus has none, so
// decoded sample i is RTP time first+i, 48 kHz) and OpusTags.
func (o *oggWriter) header() error {
	head := []byte("OpusHead")
	head = append(head, 1, 2)
	head = binary.LittleEndian.AppendUint16(head, 0)
	head = binary.LittleEndian.AppendUint32(head, 48000)
	head = append(head, 0, 0, 0)
	if err := o.page(head, 0x02, 0); err != nil {
		return err
	}
	vendor := "semaphore-recorder"
	tags := []byte("OpusTags")
	tags = binary.LittleEndian.AppendUint32(tags, uint32(len(vendor)))
	tags = append(tags, vendor...)
	tags = binary.LittleEndian.AppendUint32(tags, 0)
	return o.page(tags, 0, 0)
}

// packet writes one Opus packet of `samples` samples.
func (o *oggWriter) packet(p []byte, samples uint64) error {
	o.granule += samples
	return o.page(p, 0, o.granule)
}

func (o *oggWriter) page(p []byte, flags byte, granule uint64) error {
	var lacing []byte
	n := len(p)
	for n >= 255 {
		lacing = append(lacing, 255)
		n -= 255
	}
	lacing = append(lacing, byte(n))
	h := make([]byte, 0, 27+len(lacing)+len(p))
	h = append(h, "OggS"...)
	h = append(h, 0, flags)
	h = binary.LittleEndian.AppendUint64(h, granule)
	h = binary.LittleEndian.AppendUint32(h, oggSerial)
	h = binary.LittleEndian.AppendUint32(h, o.seq)
	h = append(h, 0, 0, 0, 0) // CRC, below
	h = append(h, byte(len(lacing)))
	h = append(h, lacing...)
	h = append(h, p...)
	binary.LittleEndian.PutUint32(h[22:], oggCRC(h))
	o.seq++
	_, err := o.w.Write(h)
	return err
}

var oggTable = func() (t [256]uint32) {
	for i := range t {
		r := uint32(i) << 24 //nolint:gosec // i < 256
		for range 8 {
			if r&0x80000000 != 0 {
				r = r<<1 ^ 0x04c11db7
			} else {
				r <<= 1
			}
		}
		t[i] = r
	}
	return t
}()

func oggCRC(b []byte) uint32 {
	var c uint32
	for _, x := range b {
		c = c<<8 ^ oggTable[byte(c>>24)^x]
	}
	return c
}
