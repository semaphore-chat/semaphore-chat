//! One audio track on the clock: chunks stamped with capture times go in, 20 ms Opus packets with
//! times come out.
//!
//! The track counts samples from its first stamp. While a source's count stays within 40 ms of the
//! clock, its chunks are joined end to end, so callback jitter doesn't reach the sound. Further
//! behind the clock, silence is put in; further ahead, chunks are cut until the clock catches up.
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
/// How long a sample waits for another source of the same track before it is encoded.
const HOLD: usize = 4_800;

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
        })
    }

    fn end(&self) -> i64 {
        self.emitted + (self.pending.len() / self.channels) as i64
    }

    /// Puts `samples` (interleaved), captured from `at_us` on, on the timeline.
    pub(crate) fn add(
        &mut self,
        source: &Arc<str>,
        at_us: i64,
        samples: &[i16],
        out: &mut Vec<Packet>,
    ) {
        let origin = *self.origin_us.get_or_insert(at_us);
        let mut ideal = (at_us - origin) * RATE / 1_000_000;
        if ideal - self.end() > GAP {
            self.flush(out);
            self.origin_us = Some(at_us);
            self.emitted = 0;
            self.cursors.clear();
            ideal = 0;
        }
        let position = match self.cursors.get(source) {
            Some(&next) if (ideal - next).abs() <= TOLERANCE => next,
            // Ahead of the clock: cut.
            Some(&next) if ideal < next => return,
            _ => ideal,
        };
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

    /// Encodes everything that waits, the last frame filled up with silence.
    pub(crate) fn flush(&mut self, out: &mut Vec<Packet>) {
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
}
