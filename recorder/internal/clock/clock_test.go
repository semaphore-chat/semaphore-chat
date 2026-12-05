package clock

import (
	"testing"
	"time"
)

// ntpOf builds a 32.32 NTP timestamp for Unix nanoseconds.
func ntpOf(unixNs int64) uint64 {
	ns := unixNs + ntpToUnix
	sec := uint64(ns / int64(time.Second))
	frac := (uint64(ns%int64(time.Second)) << 32) / uint64(time.Second)
	return sec<<32 | frac
}

func TestNTPToUnixNano(t *testing.T) {
	want := time.Date(2026, 12, 5, 12, 0, 0, 250_000_000, time.UTC).UnixNano()
	got := NTPToUnixNano(ntpOf(want))
	if d := got - want; d < -1 || d > 1 {
		t.Fatalf("got %d, want %d", got, want)
	}
}

func TestUnwrapperAcrossWraparound(t *testing.T) {
	var u Unwrapper
	start := uint32(0xffff_ff00)
	if got := u.Extend(start); got != int64(start) {
		t.Fatalf("first: got %d", got)
	}
	// 0x200 later wraps past zero
	if got := u.Extend(start + 0x200); got != int64(start)+0x200 {
		t.Fatalf("after wrap: got %d, want %d", got, int64(start)+0x200)
	}
	// A late timestamp from before the wrap stays before it
	if got := u.Extend(start + 0x100); got != int64(start)+0x100 {
		t.Fatalf("late: got %d", got)
	}
	// ...and does not move the reference back
	if got := u.Peek(start + 0x300); got != int64(start)+0x300 {
		t.Fatalf("peek: got %d", got)
	}
	// A second wrap
	ts := start + 0x200
	ext := int64(start) + 0x200
	for i := 0; i < 3; i++ {
		ts += 0x7000_0000
		ext += 0x7000_0000
		if got := u.Extend(ts); got != ext {
			t.Fatalf("step %d: got %d, want %d", i, got, ext)
		}
	}
}

func TestMappingAnchorsOnFirstReportAndMeasuresDrift(t *testing.T) {
	m := NewMapping(90000)
	base := time.Date(2026, 12, 5, 12, 0, 0, 0, time.UTC).UnixNano()
	var u Unwrapper
	rtp0 := uint32(0xffff_0000) // wraps 0.73 s in

	if _, first := m.OnSenderReport(u.Extend(rtp0), ntpOf(base)); !first || !m.Anchored() {
		t.Fatal("first report should anchor")
	}
	if m.Sync() != SyncReport {
		t.Fatalf("sync %q", m.Sync())
	}
	// 2 s later, across the wrap: 180000 ticks
	ext := u.Extend(rtp0 + 180000)
	if got, want := m.Time(ext), base+2*int64(time.Second); got != want {
		t.Fatalf("time: got %d, want %d", got, want)
	}
	// A later report 1.5 ms off the anchored mapping: measured, not applied
	drift, first := m.OnSenderReport(u.Extend(rtp0+270000), ntpOf(base+3*int64(time.Second)+1_500_000))
	if first {
		t.Fatal("second report must not re-anchor")
	}
	if drift < 1_499_000 || drift > 1_501_000 {
		t.Fatalf("drift %v", drift)
	}
	if m.MaxDrift() != drift.Abs() || m.Reports() != 2 {
		t.Fatalf("max drift %v reports %d", m.MaxDrift(), m.Reports())
	}
	if got, want := m.Time(ext), base+2*int64(time.Second); got != want {
		t.Fatalf("time moved after a later report: got %d, want %d", got, want)
	}
}

func TestMappingLongSessionNoOverflow(t *testing.T) {
	m := NewMapping(90000)
	m.OnSenderReport(0, ntpOf(0))
	ten := int64(90000) * 3600 * 24 * 10 // ten days of ticks
	if got, want := m.Time(ten), int64(10*24*time.Hour); got != want {
		t.Fatalf("got %d, want %d", got, want)
	}
	if got, want := m.Time(-90000), -int64(time.Second); got != want {
		t.Fatalf("before the anchor: got %d, want %d", got, want)
	}
}

func TestMappingArrivalFallback(t *testing.T) {
	m := NewMapping(48000)
	at := time.Unix(1000, 0)
	m.AnchorArrival(4800, at)
	if m.Sync() != SyncArrival {
		t.Fatalf("sync %q", m.Sync())
	}
	if got, want := m.Time(4800+48000), at.UnixNano()+int64(time.Second); got != want {
		t.Fatalf("got %d, want %d", got, want)
	}
	// A late report doesn't move an arrival-anchored mapping
	m.OnSenderReport(0, ntpOf(0))
	if got, want := m.Time(4800), at.UnixNano(); got != want {
		t.Fatalf("report moved the mapping: got %d", got)
	}
}
