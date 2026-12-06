package h264

import (
	"bytes"
	"encoding/binary"
	"encoding/hex"
	"testing"
)

// Parameter sets from libx264 (baseline): 1920x1080 and 960x540 (both
// cropped from whole macroblocks), and 1600x1080.
var (
	sps1080 = mustHex("6742c028d900780227e5c044000003000400000300f03c60c920")
	sps540  = mustHex("6742c01fd900f0117ef0110000030001000003003c0f183248")
	sps1600 = mustHex("6742c028d900640227e5c044000003000400000300f03c60c920")
	pps     = mustHex("68cb83cb20")
	idr     = []byte{0x65, 0x88, 0x84, 0x00, 0x33}
	slice   = []byte{0x41, 0x9a, 0x02, 0x04}
	aud     = []byte{0x09, 0xf0}
)

func mustHex(s string) []byte {
	b, err := hex.DecodeString(s)
	if err != nil {
		panic(err)
	}
	return b
}

func annexB(nals ...[]byte) []byte {
	var b []byte
	for i, n := range nals {
		if i%2 == 0 {
			b = append(b, 0, 0, 0, 1)
		} else {
			b = append(b, 0, 0, 1) // both start code lengths
		}
		b = append(b, n...)
	}
	return b
}

func avcc(nals ...[]byte) []byte {
	var b []byte
	for _, n := range nals {
		b = binary.BigEndian.AppendUint32(b, uint32(len(n)))
		b = append(b, n...)
	}
	return b
}

func TestSplitAnnexB(t *testing.T) {
	got := SplitAnnexB(annexB(sps1080, pps, idr))
	if len(got) != 3 || !bytes.Equal(got[0], sps1080) || !bytes.Equal(got[1], pps) || !bytes.Equal(got[2], idr) {
		t.Fatalf("got %x", got)
	}
}

func TestParseSPS(t *testing.T) {
	for _, c := range []struct {
		sps  []byte
		w, h int
	}{{sps1080, 1920, 1080}, {sps540, 960, 540}, {sps1600, 1600, 1080}} {
		s, err := ParseSPS(c.sps)
		if err != nil {
			t.Fatal(err)
		}
		if s.Width != c.w || s.Height != c.h || s.Profile != 66 {
			t.Fatalf("%x: got %+v, want %dx%d baseline", c.sps, s, c.w, c.h)
		}
	}
	if _, err := ParseSPS(pps); err == nil {
		t.Fatal("a PPS parsed as an SPS")
	}
	if _, err := ParseSPS(sps1080[:6]); err == nil {
		t.Fatal("a truncated SPS parsed")
	}
}

func TestParserKeyframeCarriesItsParameterSets(t *testing.T) {
	var p Parser
	f := p.Parse(annexB(aud, sps1080, pps, idr))
	if !f.Key || !f.Valid || f.Width != 1920 || f.Height != 1080 || f.ParamHash == "" {
		t.Fatalf("got %+v", f)
	}
	if !bytes.Equal(f.Data, avcc(sps1080, pps, idr)) {
		t.Fatalf("data %x (the AUD is dropped, the rest length-prefixed)", f.Data)
	}
	want := append([]byte{1, 0x42, 0xc0, 0x28, 0xff, 0xe1, 0, byte(len(sps1080))}, sps1080...)
	want = append(append(want, 1, 0, byte(len(pps))), pps...)
	if !bytes.Equal(f.Config, want) {
		t.Fatalf("avcC %x, want %x", f.Config, want)
	}

	d := p.Parse(annexB(slice))
	if d.Key || !d.Valid || d.ParamHash != "" || !bytes.Equal(d.Data, avcc(slice)) {
		t.Fatalf("delta %+v", d)
	}

	// An IDR without its own parameter sets isn't given the last ones: they
	// may be another simulcast layer's
	if k := p.Parse(annexB(idr)); !k.Key || k.Valid {
		t.Fatalf("bare IDR %+v", k)
	}
	if k := p.Parse(annexB(sps1080, idr)); k.Valid {
		t.Fatalf("IDR with an SPS only %+v", k)
	}

	// Other parameter sets: another hash and size
	o := p.Parse(annexB(sps540, pps, idr))
	if o.ParamHash == f.ParamHash || o.Width != 960 || o.Height != 540 {
		t.Fatalf("new SPS %+v", o)
	}
}

func TestParserInvalidFrames(t *testing.T) {
	var p Parser
	if f := p.Parse(annexB(idr)); !f.Key || f.Valid {
		t.Fatalf("an IDR with no parameter sets known: %+v", f)
	}
	if f := p.Parse(annexB(sps1080, pps)); f.Valid {
		t.Fatalf("no slice: %+v", f)
	}
	if f := p.Parse(nil); f.Valid {
		t.Fatalf("empty: %+v", f)
	}
}

func TestParseSPSShortAfterUnescaping(t *testing.T) {
	// Four bytes, but two after the emulation prevention byte goes: this
	// panicked (index out of range)
	for _, b := range [][]byte{{0x67, 0, 0, 3}, {0x67, 0, 0, 3, 0}, {0x67, 0x42, 0, 0, 3}} {
		if _, err := ParseSPS(b); err == nil {
			t.Fatalf("%x parsed", b)
		}
	}
	var p Parser
	if f := p.Parse(annexB([]byte{0x67, 0, 0, 3}, pps, idr)); f.Valid {
		t.Fatalf("got %+v", f)
	}
}

func FuzzParseSPS(f *testing.F) {
	for _, s := range [][]byte{sps1080, sps540, sps1600, {0x67, 0, 0, 3}, {0x67, 0x64, 0, 0x28, 0xac}} {
		f.Add(s)
	}
	f.Fuzz(func(t *testing.T, b []byte) {
		s, err := ParseSPS(b)
		if err == nil && (s.Width <= 0 || s.Height <= 0) {
			t.Fatalf("%x: %+v without an error", b, s)
		}
	})
}

func FuzzParse(f *testing.F) {
	f.Add(annexB(aud, sps1080, pps, idr), annexB(slice))
	f.Add(annexB(sps540, pps, idr), annexB(idr))
	f.Add([]byte{0, 0, 1, 0x67, 0, 0, 3, 0, 0, 1, 0x68, 0, 0, 1, 0x65}, []byte{0, 0, 1})
	f.Fuzz(func(t *testing.T, a, b []byte) {
		var p Parser
		for _, au := range [][]byte{a, b, a} {
			fr := p.Parse(au)
			if fr.Key && fr.Valid {
				if len(fr.Config) < 7 || fr.ParamHash == "" || fr.Width <= 0 || fr.Height <= 0 {
					t.Fatalf("keyframe %+v", fr)
				}
			}
		}
	})
}
