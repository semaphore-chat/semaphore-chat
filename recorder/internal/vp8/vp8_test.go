package vp8

import "testing"

// Frame builds a VP8 frame: a keyframe with a size, or an interframe, with a
// first partition of `part` bytes and `total` bytes in all.
func frame(key bool, w, h, part, total int) []byte {
	tag := uint32(part) << 5
	tag |= 1 << 4 // show_frame
	if !key {
		tag |= 1
	}
	b := []byte{byte(tag), byte(tag >> 8), byte(tag >> 16)}
	if key {
		b = append(b, 0x9d, 0x01, 0x2a, byte(w), byte(w>>8), byte(h), byte(h>>8))
	}
	for len(b) < total {
		b = append(b, 0)
	}
	return b
}

func TestParse(t *testing.T) {
	cases := []struct {
		name string
		b    []byte
		want Frame
	}{
		{"keyframe", frame(true, 3440, 1440, 100, 500), Frame{Key: true, Width: 3440, Height: 1440, Valid: true}},
		{"keyframe, partition exactly fits", frame(true, 1720, 720, 90, 100), Frame{Key: true, Width: 1720, Height: 720, Valid: true}},
		{"truncated keyframe", frame(true, 3440, 1440, 20000, 1200), Frame{Key: true, Width: 3440, Height: 1440}},
		{"interframe", frame(false, 0, 0, 50, 80), Frame{Valid: true}},
		{"truncated interframe", frame(false, 0, 0, 500, 80), Frame{}},
		{"keyframe without start code", append([]byte{0x10, 0x02, 0x00}, make([]byte, 20)...), Frame{Key: true}},
		{"too short", []byte{0x00}, Frame{}},
	}
	for _, c := range cases {
		if got := Parse(c.b); got != c.want {
			t.Errorf("%s: got %+v, want %+v", c.name, got, c.want)
		}
	}
}
