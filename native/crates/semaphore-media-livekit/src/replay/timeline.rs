//! One audio track on the clock: chunks stamped with capture times go in, 20 ms Opus packets with
//! times come out.
//!
//! The track counts samples on the clock. While a source's count stays within 40 ms of the clock,
//! its chunks are joined end to end, so callback jitter doesn't reach the sound.
//!
//! A stamp can be late (a stalled thread) but hardly early, so the clip mixer's rule applies here
//! too: the smallest offset over a window counts. A chunk stamped more than 40 ms late waits, with
//! those after it, for up to 200 ms of stamps. One of them on time shows the stamps were late, and
//! all are joined on. Otherwise there is a gap, and silence is put in. The first chunks of a track
//! wait the same way, to learn where it starts. A count more than 40 ms ahead of the clock cuts
//! chunks until the clock catches up.
//!
//! The packets' times follow the count, so the clip mixer, which places packets by their times,
//! finds nothing to move within a run.
//!
//! A person with two tracks (their mic and their soundboard) has two sources on one timeline,
//! which are summed.

use super::opus::{Encoder, FRAME};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

const RATE: i64 = 48_000;
/// 40 ms in samples.
const TOLERANCE: i64 = 1_920;
/// A silence longer than this isn't encoded: the timeline starts again after it.
const GAP: i64 = RATE;
/// How long late chunks wait, by their stamps, to show where they belong.
const WINDOW_US: i64 = 200_000;
/// How long a sample waits for another source of the same track before it is encoded: the window
/// above and 100 ms.
const HOLD: usize = 14_400;

pub(crate) struct Packet {
    pub(crate) time_us: u64,
    pub(crate) data: Vec<u8>,
}

pub(crate) struct Timeline {
    channels: usize,
    encoder: Encoder,
    origin_us: Option<i64>,
    /// Samples per channel since the origin that are encoded already.
    emitted: i64,
    /// Interleaved, from `emitted` on.
    pending: VecDeque<i32>,
    /// Where each source's next chunk goes, in samples since the origin.
    cursors: HashMap<Arc<str>, i64>,
    /// Each source's chunks still to be placed, with their stamps.
    held: HashMap<Arc<str>, Vec<(i64, Vec<i16>)>>,
}

impl Timeline {
    pub(crate) fn new(channels: usize, bitrate: i32) -> Result<Self, String> {
        Ok(Self {
            channels,
            encoder: Encoder::new(channels, bitrate)?,
            origin_us: None,
            emitted: 0,
            pending: VecDeque::new(),
            cursors: HashMap::new(),
            held: HashMap::new(),
        })
    }

    fn end(&self) -> i64 {
        self.emitted + (self.pending.len() / self.channels) as i64
    }

    /// Where the stamp `at_us` is, in samples since the origin.
    fn ideal(&self, at_us: i64) -> i64 {
        (at_us - self.origin_us.unwrap_or(at_us)) * RATE / 1_000_000
    }

    /// Puts `samples` (interleaved), captured from `at_us` on, on the timeline.
    pub(crate) fn add(
        &mut self,
        source: &Arc<str>,
        at_us: i64,
        samples: &[i16],
        out: &mut Vec<Packet>,
    ) {
        self.origin_us.get_or_insert(at_us);
        let ideal = self.ideal(at_us);
        let next = self.cursors.get(source).copied();
        let waiting = self.held.get(source);
        // What waits goes first.
        let before: i64 = waiting.map_or(0, |held| {
            held.iter()
                .map(|(_, samples)| (samples.len() / self.channels) as i64)
                .sum()
        });
        let late = next.map(|next| ideal - (next + before));
        if waiting.is_none() {
            match late {
                Some(late) if late.abs() <= TOLERANCE => {
                    let next = ideal - late;
                    self.place(source, next, samples, out);
                    return;
                }
                // Ahead of the clock: cut.
                Some(late) if late < 0 => return,
                _ => {}
            }
        }
        let held = self.held.entry(source.clone()).or_default();
        held.push((at_us, samples.to_vec()));
        let waited = at_us - held[0].0;
        if late.is_some_and(|late| late <= TOLERANCE) || waited >= WINDOW_US {
            self.resolve(source, out);
        }
    }

    /// Places a source's waiting chunks: each moves on by the smallest offset from it to the end
    /// of them, when that is more than the tolerance.
    fn resolve(&mut self, source: &Arc<str>, out: &mut Vec<Packet>) {
        let Some(held) = self.held.remove(source) else {
            return;
        };
        let cursor = self.cursors.get(source).copied();
        let base = cursor.unwrap_or_else(|| held.first().map_or(0, |&(at, _)| self.ideal(at)));
        let mut count = 0;
        let mut ahead: Vec<i64> = held
            .iter()
            .map(|(at, samples)| {
                let offset = self.ideal(*at) - (base + count);
                count += (samples.len() / self.channels) as i64;
                offset
            })
            .collect();
        for i in (1..ahead.len()).rev() {
            ahead[i - 1] = ahead[i - 1].min(ahead[i]);
        }
        // A source's start goes to its smallest offset, earlier than its first stamp too.
        let mut shift = match cursor {
            Some(_) => 0,
            None => ahead.first().copied().unwrap_or_default(),
        };
        if shift < 0 && self.emitted == 0 && self.pending.is_empty() && self.cursors.is_empty() {
            // Nothing is placed yet: the track starts there.
            self.origin_us = self.origin_us.map(|at| at + shift * 1_000_000 / RATE);
            for offset in &mut ahead {
                *offset -= shift;
            }
            shift = 0;
        }
        let mut position = base + shift;
        for ((_, samples), smallest) in held.iter().zip(ahead) {
            if smallest - shift > TOLERANCE {
                position += smallest - shift;
                shift = smallest;
            }
            self.place(source, position, samples, out);
            // Where the count goes on, also when `place` started the timeline again.
            position = self.cursors.get(source).copied().unwrap_or(position);
        }
    }

    fn place(&mut self, source: &Arc<str>, at: i64, samples: &[i16], out: &mut Vec<Packet>) {
        let mut position = at;
        if position - self.end() > GAP {
            self.drain(out);
            self.origin_us = self.origin_us.map(|at| at + position * 1_000_000 / RATE);
            self.emitted = 0;
            self.cursors.clear();
            position = 0;
        }
        let count = (samples.len() / self.channels) as i64;
        self.cursors.insert(source.clone(), position + count);
        // What is encoded already can't change.
        let skip = (self.emitted - position).clamp(0, count);
        let offset = (position + skip - self.emitted).max(0) as usize * self.channels;
        let samples = &samples[skip as usize * self.channels..];
        if self.pending.len() < offset + samples.len() {
            self.pending.resize(offset + samples.len(), 0);
        }
        for (mixed, sample) in self.pending.range_mut(offset..).zip(samples) {
            *mixed += i32::from(*sample);
        }
        while self.pending.len() >= (FRAME + HOLD) * self.channels {
            self.emit(out);
        }
    }

    /// Places and encodes everything that waits, the last frame filled up with silence.
    pub(crate) fn flush(&mut self, out: &mut Vec<Packet>) {
        let waiting: Vec<Arc<str>> = self.held.keys().cloned().collect();
        for source in waiting {
            self.resolve(&source, out);
        }
        self.drain(out);
    }

    /// Encodes every whole packet waiting, without the wait for another source. For a track
    /// with one source: nothing is filled up, moved or placed early, so the packets are the
    /// same ones that would have come later.
    pub(crate) fn write_whole_packets(&mut self, out: &mut Vec<Packet>) {
        while self.pending.len() >= FRAME * self.channels {
            self.emit(out);
        }
    }

    fn drain(&mut self, out: &mut Vec<Packet>) {
        while !self.pending.is_empty() {
            self.emit(out);
        }
    }

    fn emit(&mut self, out: &mut Vec<Packet>) {
        let size = FRAME * self.channels;
        if self.pending.len() < size {
            self.pending.resize(size, 0);
        }
        let pcm: Vec<i16> = self
            .pending
            .drain(..size)
            .map(|sample| sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16)
            .collect();
        let time = self.origin_us.unwrap_or_default() + self.emitted * 1_000_000 / RATE;
        self.emitted += FRAME as i64;
        if let Some(data) = self.encoder.encode(&pcm) {
            out.push(Packet {
                time_us: time.max(0) as u64,
                data,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(name: &str) -> Arc<str> {
        Arc::from(name)
    }

    fn times(packets: &[Packet]) -> Vec<u64> {
        packets.iter().map(|p| p.time_us).collect()
    }

    /// Chunks of 10 ms whose stamps jitter by up to 30 ms are one unbroken run of 20 ms packets.
    #[test]
    fn jitter_within_40_ms_does_not_break_the_run() {
        let mut line = Timeline::new(1, 48_000).unwrap();
        let mic = source("");
        let mut out = Vec::new();
        for i in 0..100i64 {
            let jitter = if i % 2 == 0 { 0 } else { 30_000 };
            line.add(&mic, 1_000_000 + i * 10_000 + jitter, &[100; 480], &mut out);
        }
        line.flush(&mut out);
        let expected: Vec<u64> = (0..50).map(|i| 1_000_000 + i * 20_000).collect();
        assert_eq!(times(&out), expected);
    }

    #[test]
    fn a_count_behind_the_clock_is_filled_with_silence() {
        let mut line = Timeline::new(1, 48_000).unwrap();
        let mic = source("");
        let mut out = Vec::new();
        line.add(&mic, 0, &[100; 960], &mut out);
        // 200 ms later than the count says.
        line.add(&mic, 220_000, &[100; 960], &mut out);
        line.flush(&mut out);
        assert_eq!(times(&out).last(), Some(&220_000));
        assert_eq!(out.len(), 12);
    }

    #[test]
    fn a_count_ahead_of_the_clock_is_cut() {
        let mut line = Timeline::new(1, 48_000).unwrap();
        let mic = source("");
        let mut out = Vec::new();
        // A second of sound that arrives in half a second.
        for i in 0..100i64 {
            line.add(&mic, i * 5_000, &[100; 480], &mut out);
        }
        line.flush(&mut out);
        let last = *times(&out).last().unwrap();
        assert!((460_000..=560_000).contains(&last), "{last}");
    }

    #[test]
    fn a_long_silence_is_not_encoded() {
        let mut line = Timeline::new(1, 48_000).unwrap();
        let mic = source("");
        let mut out = Vec::new();
        line.add(&mic, 0, &[100; 960], &mut out);
        line.add(&mic, 60_000_000, &[100; 960], &mut out);
        line.flush(&mut out);
        assert_eq!(times(&out), [0, 60_000_000]);
    }

    #[test]
    fn two_sources_of_one_person_share_the_time() {
        let mut line = Timeline::new(1, 48_000).unwrap();
        let (mic, board) = (source("mic"), source("board"));
        let mut out = Vec::new();
        for i in 0..100i64 {
            line.add(&mic, i * 10_000, &[100; 480], &mut out);
            line.add(&board, i * 10_000 + 3_000, &[100; 480], &mut out);
        }
        line.flush(&mut out);
        assert_eq!(out.len(), 51, "a second, not two");
    }

    /// Feeds 3 s of 10 ms chunks, those captured in `stalled` stamped together at its end.
    fn with_a_stall(stalled: std::ops::Range<i64>) -> Vec<u64> {
        let mut line = Timeline::new(1, 48_000).unwrap();
        let mic = source("");
        let mut out = Vec::new();
        for i in 0..300i64 {
            let stamp = if stalled.contains(&i) {
                stalled.end - 1
            } else {
                i
            };
            line.add(&mic, 1_000_000 + stamp * 10_000, &[100; 480], &mut out);
        }
        line.flush(&mut out);
        times(&out)
    }

    fn unbroken(from: u64, packets: u64) -> Vec<u64> {
        (0..packets).map(|i| from + i * 20_000).collect()
    }

    /// Late stamps put in no silence and cut no sound, in the middle of a run or at its start.
    #[test]
    fn a_burst_after_a_stall_is_joined_on() {
        for chunks in [5, 6, 8, 10, 15, 50] {
            let want = unbroken(1_000_000, 150);
            assert_eq!(with_a_stall(100..100 + chunks), want, "{chunks}");
            assert_eq!(with_a_stall(0..chunks), want, "{chunks} at the start");
        }
    }

    /// Chunks that stay late are after a gap, and keep their places.
    #[test]
    fn two_gaps_close_together_keep_their_places() {
        let mut line = Timeline::new(1, 48_000).unwrap();
        let mic = source("");
        let mut out = Vec::new();
        let at = |i: i64| match i {
            0..50 => i * 10_000,
            50..60 => i * 10_000 + 200_000,
            _ => i * 10_000 + 500_000,
        };
        for i in 0..150i64 {
            line.add(&mic, at(i), &[100; 480], &mut out);
        }
        line.flush(&mut out);
        // 1.5 s of sound, and 500 ms of silence between.
        assert_eq!(times(&out), unbroken(0, 100));
    }

    #[test]
    fn the_bitrate_is_what_was_asked() {
        let noise: Vec<i16> = (0..96_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 17) as i16)
            .collect();
        for (channels, bitrate) in [(1usize, 48_000), (2, 128_000)] {
            let mut line = Timeline::new(channels, bitrate).unwrap();
            let mut out = Vec::new();
            for (i, chunk) in noise.chunks(960).enumerate() {
                let at = i as i64 * 960 / channels as i64 * 1_000_000 / RATE;
                line.add(&source(""), at, chunk, &mut out);
            }
            line.flush(&mut out);
            let bytes: usize = out.iter().map(|p| p.data.len()).sum();
            let seconds = out.len() as f64 * 0.02;
            let got = bytes as f64 * 8.0 / seconds;
            assert!(
                (got / f64::from(bitrate) - 1.0).abs() < 0.25,
                "{channels}ch: {got}"
            );
        }
    }

    /// An open capture dialog takes snapshots while the sound runs: the sound must come out as if
    /// it had not.
    #[test]
    fn whole_packets_written_while_sound_runs_change_nothing() {
        let record = |snapshot_every: Option<i64>| {
            let mut line = Timeline::new(2, 128_000).unwrap();
            let share = source("");
            let mut out = Vec::new();
            let mut next = 0;
            // 10 ms chunks of a ramp, so a sample moved or dropped changes the packets.
            for i in 0..600i64 {
                let chunk: Vec<i16> = (0..960).map(|n| ((i * 960 + n) % 4_000) as i16).collect();
                line.add(&share, i * 10_000, &chunk, &mut out);
                if let Some(every) = snapshot_every
                    && i * 10_000 >= next
                {
                    next = i * 10_000 + every;
                    line.write_whole_packets(&mut out);
                    // Less than a packet is left behind.
                    assert!(line.pending.len() < FRAME * 2);
                }
            }
            line.flush(&mut out);
            out.into_iter()
                .map(|packet| (packet.time_us, packet.data))
                .collect::<Vec<_>>()
        };
        let untouched = record(None);
        assert_eq!(untouched.len(), 300);
        assert!(
            record(Some(503_000)) == untouched,
            "the snapshots changed the sound"
        );
    }
}
