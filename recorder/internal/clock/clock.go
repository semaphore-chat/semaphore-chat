// Package clock maps a track's RTP timestamps to the sender's wall clock
// using RTCP sender reports, so every track of one sender lands on one
// timeline.
package clock

import "time"

// ntpToUnix is the offset between the NTP epoch (1900) and the Unix epoch.
const ntpToUnix = 2_208_988_800 * int64(time.Second)

// NTPToUnixNano converts a 32.32 fixed-point NTP timestamp to Unix
// nanoseconds.
func NTPToUnixNano(ntp uint64) int64 {
	sec := int64(ntp >> 32)
	frac := ntp & 0xffffffff
	return sec*int64(time.Second) + int64((frac*uint64(time.Second))>>32) - ntpToUnix
}

// Unwrapper extends 32-bit RTP timestamps to 64 bits across wraparound.
// Timestamps are taken relative to the newest one seen, so a late
// (reordered) timestamp maps just before it rather than a whole cycle later.
type Unwrapper struct {
	have bool
	last uint32
	ext  int64
}

// Extend returns ts extended to 64 bits, and moves forward if it is newer.
func (u *Unwrapper) Extend(ts uint32) int64 {
	e := u.Peek(ts)
	if !u.have || e > u.ext {
		u.have, u.last, u.ext = true, ts, e
	}
	return e
}

// Peek returns ts extended to 64 bits without moving forward.
func (u *Unwrapper) Peek(ts uint32) int64 {
	if !u.have {
		return int64(ts)
	}
	return u.ext + int64(int32(ts-u.last))
}

// Started reports whether any timestamp has been seen.
func (u *Unwrapper) Started() bool { return u.have }

// Sync says where a mapping came from.
type Sync string

const (
	// SyncReport: anchored on an RTCP sender report (the sender's clock).
	SyncReport Sync = "sr"
	// SyncArrival: anchored on the receive time of a packet (no report came).
	SyncArrival Sync = "arrival"
)

// Mapping turns extended RTP timestamps into Unix nanoseconds. It is fixed
// at its anchor (the first sender report, or an arrival time as a fallback);
// later reports are only measured against it (Drift), never applied, so the
// timeline has no jumps.
type Mapping struct {
	ClockRate int64

	anchored  bool
	sync      Sync
	anchorNs  int64
	anchorExt int64
	reports   int
	maxDrift  time.Duration
}

// NewMapping returns an unanchored mapping for a clock rate (e.g. 90000).
func NewMapping(clockRate uint32) *Mapping {
	return &Mapping{ClockRate: int64(clockRate)}
}

// Anchored reports whether the mapping can convert timestamps.
func (m *Mapping) Anchored() bool { return m.anchored }

// Sync returns how the mapping was anchored ("" before it is).
func (m *Mapping) Sync() Sync { return m.sync }

// Reports returns the number of sender reports seen.
func (m *Mapping) Reports() int { return m.reports }

// MaxDrift returns the largest disagreement of a later report with the anchor.
func (m *Mapping) MaxDrift() time.Duration { return m.maxDrift }

// OnSenderReport takes a report whose RTP time is extended to ext. The first
// one anchors the mapping (first is true); later ones return how far the
// report's time is from the anchored mapping's.
func (m *Mapping) OnSenderReport(ext int64, ntp uint64) (drift time.Duration, first bool) {
	m.reports++
	ns := NTPToUnixNano(ntp)
	if !m.anchored {
		m.anchored, m.sync, m.anchorNs, m.anchorExt = true, SyncReport, ns, ext
		return 0, true
	}
	if m.sync != SyncReport {
		return 0, false
	}
	drift = time.Duration(ns - m.Time(ext))
	if a := drift.Abs(); a > m.maxDrift {
		m.maxDrift = a
	}
	return drift, false
}

// AnchorArrival anchors an unanchored mapping on a packet's receive time.
func (m *Mapping) AnchorArrival(ext int64, arrival time.Time) {
	if m.anchored {
		return
	}
	m.anchored, m.sync, m.anchorNs, m.anchorExt = true, SyncArrival, arrival.UnixNano(), ext
}

// Time returns the Unix nanoseconds of an extended RTP timestamp.
func (m *Mapping) Time(ext int64) int64 {
	d := ext - m.anchorExt
	// Split to avoid overflow on long sessions: whole seconds, then the rest
	sec := d / m.ClockRate
	rest := d % m.ClockRate
	return m.anchorNs + sec*int64(time.Second) + rest*int64(time.Second)/m.ClockRate
}
