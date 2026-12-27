//! The sound of a range: share sound, the user's microphone and other people, as one stereo
//! 48 kHz track.
//!
//! Positions are sample frames from the start of the range, taken from the records' clock. Each
//! track counts samples and follows the clock only where the clock holds (see [`place`]). The sound is a pure function of the position (it is rendered in fixed
//! blocks, each from its own run-up), so the preview's random reads and the clip's straight one
//! give the same samples.
//!
//! Loud moments go through a limiter with a ceiling of -1 dBFS: gain only drops around peaks
//! that would pass it, 5 ms ahead, and comes back over about 100 ms. Quiet sound is untouched
//! (no leveling, which would pump game sound up and down).

use crate::clip::{ClipError, ClipSound};
use crate::format::{FileReader, Track};
use crate::opus::{self, CHANNELS, Decoder, MAX_FRAMES, RATE};
use crate::store::Snapshot;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// -1 dBFS.
pub(crate) const CEILING: f32 = 0.891_250_9;
/// Rendered at a time.
const BLOCK: i64 = 4 * RATE as i64;
/// Rendered before each block so the limiter and the decoders have settled.
const RUN_UP: i64 = RATE as i64;
/// The limiter's look-ahead.
const AHEAD: usize = 240;
const RELEASE_SECONDS: f32 = 0.1;
/// The packets looked ahead to learn where the clock is: 1 s of 20 ms packets.
const WINDOW: usize = 50;
/// With this many of them left (200 ms), 15 ms off is enough to correct; with fewer it takes 40 ms.
const SURE: usize = 10;
const SLACK: i64 = 720;
const DRIFT: i64 = 1_920;
/// The delay the recording encoders add (their look-ahead), taken back here.
const SOURCE_DELAY: i64 = 312;
/// Decoded before the first wanted packet: 80 ms, what Opus needs to converge.
const CONVERGE: i64 = 3_840;

struct Packet {
    at: i64,
    frames: u32,
    file: u32,
    offset: u64,
    len: u32,
}

struct Source {
    track: Track,
    gain: f32,
    files: Vec<PathBuf>,
    packets: Vec<Packet>,
}

pub(crate) struct Mixer {
    sources: Vec<Source>,
    /// Which sources the snapshot still has, at the last read.
    present: Vec<bool>,
    block: Option<(i64, Vec<i16>)>,
}

/// The volume a track is mixed at, or `None` when it is not part of the sound. The one rule for
/// what is in a clip: its length comes from the same answer.
pub(crate) fn gain(track: &Track, sound: ClipSound, volumes: &HashMap<String, f32>) -> Option<f32> {
    let gain = match track {
        Track::Video => return None,
        Track::ShareSound if sound.system => 1.0,
        Track::Mic if sound.mic => 1.0,
        Track::Person(id) if sound.others => volumes.get(id).copied().unwrap_or(1.0),
        _ => return None,
    };
    (gain > 0.0).then(|| gain.min(4.0))
}

/// Where each packet goes, from its place on the clock and its length. A stamp can be late (a
/// stalled thread) but hardly early, so the smallest offset over the next second is what counts:
/// a count behind it jumps forward over silence, and one ahead of it gives back one sample a
/// packet (1000 ppm), so no stretch of recorded sound is ever laid over another.
fn place(packets: &[(i64, u32)]) -> Vec<i64> {
    let mut count = 0;
    // Each packet's clock position less the samples before it.
    let offsets: Vec<i64> = packets
        .iter()
        .map(|&(clock, frames)| {
            let offset = clock - count;
            count += i64::from(frames);
            offset
        })
        .collect();
    let (mut count, mut base) = (0, None);
    packets
        .iter()
        .enumerate()
        .map(|(i, &(_, frames))| {
            let window = &offsets[i..offsets.len().min(i + WINDOW)];
            let held = window.iter().copied().min().unwrap_or_default();
            let slack = if window.len() >= SURE { SLACK } else { DRIFT };
            let next = match base {
                Some(base) if held - base > slack => held,
                Some(base) if base - held > slack => base - 1,
                Some(base) => base,
                None => held,
            };
            base = Some(next);
            let at = count + next;
            count += i64::from(frames);
            at
        })
        .collect()
}

/// Microseconds on the records' clock to sample frames from `origin`.
fn frames_from(origin: u64, time: u64) -> i64 {
    let micros = i128::from(time) - i128::from(origin);
    let frames = micros * i128::from(RATE) / 1_000_000;
    frames.clamp(i128::from(i64::MIN / 4), i128::from(i64::MAX / 4)) as i64
}

impl Mixer {
    /// Index the packets of every track that sounds within `frames` samples of `origin`.
    /// Only the kinds `sound` names.
    pub(crate) fn new(
        snapshot: &Snapshot,
        origin: u64,
        frames: i64,
        sound: ClipSound,
        volumes: &HashMap<String, f32>,
    ) -> Self {
        let mut sources = Vec::new();
        for track in snapshot.tracks().into_iter().map(|t| t.track) {
            let Some(gain) = gain(&track, sound, volumes) else {
                continue;
            };
            let (files, packets) = index(snapshot, &track, origin);
            let sounds = packets
                .iter()
                .any(|p| p.at < frames && p.at + i64::from(p.frames) > 0);
            if sounds {
                sources.push(Source {
                    track,
                    gain,
                    files,
                    packets,
                });
            }
        }
        let present = vec![true; sources.len()];
        Self {
            sources,
            present,
            block: None,
        }
    }

    pub(crate) fn has_sound(&self) -> bool {
        !self.sources.is_empty()
    }

    pub(crate) fn has_voices(&self) -> bool {
        self.sources
            .iter()
            .any(|s| !matches!(s.track, Track::ShareSound))
    }

    pub(crate) fn has_others(&self) -> bool {
        self.sources
            .iter()
            .any(|s| matches!(s.track, Track::Person(_)))
    }

    /// Whether every track that was mixed is still in the snapshot (nobody was forgotten).
    pub(crate) fn all_present(&self, snapshot: &Snapshot) -> bool {
        self.sources
            .iter()
            .all(|s| !snapshot.held_files(&s.track).is_empty())
    }

    /// Fill `out` with interleaved stereo samples starting `first` frames into the range.
    pub(crate) fn read(
        &mut self,
        snapshot: &Snapshot,
        first: i64,
        out: &mut [i16],
    ) -> Result<(), ClipError> {
        let present: Vec<bool> = self
            .sources
            .iter()
            .map(|s| !snapshot.held_files(&s.track).is_empty())
            .collect();
        if present != self.present {
            // Someone was forgotten: nothing rendered with them may be given out again.
            self.present = present;
            self.block = None;
        }
        let mut done = 0;
        while done < out.len() / CHANNELS {
            let at = first + done as i64;
            let start = at.div_euclid(BLOCK) * BLOCK;
            if self.block.as_ref().is_none_or(|(s, _)| *s != start) {
                let block = self.render(start)?;
                self.block = Some((start, block));
            }
            let Some((_, block)) = &self.block else {
                return Err(ClipError::Codec);
            };
            let skip = (at - start) as usize;
            let take = (BLOCK as usize - skip).min(out.len() / CHANNELS - done);
            out[done * CHANNELS..(done + take) * CHANNELS]
                .copy_from_slice(&block[skip * CHANNELS..(skip + take) * CHANNELS]);
            done += take;
        }
        Ok(())
    }

    fn render(&self, start: i64) -> Result<Vec<i16>, ClipError> {
        let from = start - RUN_UP;
        let len = (RUN_UP + BLOCK) as usize + AHEAD;
        let mut sum = vec![0f32; len * CHANNELS];
        let mut own = vec![0f32; len * CHANNELS];
        for (source, _) in self
            .sources
            .iter()
            .zip(&self.present)
            .filter(|(_, present)| **present)
        {
            own.fill(0.0);
            decode_into(source, from, &mut own)?;
            for (sum, own) in sum.iter_mut().zip(&own) {
                *sum += own * source.gain;
            }
        }
        limit(&mut sum);
        let skip = RUN_UP as usize * CHANNELS;
        Ok(sum[skip..skip + BLOCK as usize * CHANNELS]
            .iter()
            .map(|&s| (s * 32_767.0) as i16)
            .collect())
    }
}

/// A replay's sound from a moment on, mixed as [`crate::Preview`] mixes it, without reading any
/// of the recording's pictures. It keeps the snapshot until it is dropped.
pub struct SoundReader {
    snapshot: Arc<Snapshot>,
    mixer: Mixer,
    frames: u64,
}

impl SoundReader {
    /// `length` of sound from `from_us` on the recording's clock, of the tracks `sound` names.
    pub fn new(
        snapshot: Arc<Snapshot>,
        from_us: u64,
        length: Duration,
        sound: ClipSound,
        volumes: &HashMap<String, f32>,
    ) -> Self {
        let frames = (length.as_micros() * u128::from(RATE) / 1_000_000) as u64;
        let mixer = Mixer::new(&snapshot, from_us, frames as i64, sound, volumes);
        Self {
            snapshot,
            mixer,
            frames,
        }
    }

    /// Whether anything sounds in that time.
    pub fn has_sound(&self) -> bool {
        self.mixer.has_sound()
    }

    /// Its length in sample frames at 48 kHz.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Fill `out` with interleaved stereo 48 kHz samples starting `first` frames in.
    pub fn read(&mut self, first: u64, out: &mut [i16]) -> Result<(), ClipError> {
        self.mixer.read(&self.snapshot, first as i64, out)
    }
}

/// Where every packet of a track lies. A file or record that can't be read ends that file.
fn index(snapshot: &Snapshot, track: &Track, origin: u64) -> (Vec<PathBuf>, Vec<Packet>) {
    let mut files = Vec::new();
    let mut packets = Vec::new();
    for (path, bytes, first, last) in snapshot.held_files(track) {
        let Ok(mut reader) = FileReader::open_upto(&path, bytes) else {
            continue;
        };
        let file = files.len() as u32;
        while let Some((offset, record)) = reader.next_located() {
            // A time outside what was written is damage, and an early one would move the
            // packets before it too.
            let written = (first..=last).contains(&record.time);
            let Some(frames) = opus::packet_frames(&record.data).filter(|_| written) else {
                continue;
            };
            packets.push(Packet {
                // The clock's answer, until every packet is known.
                at: frames_from(origin, record.time),
                frames: frames as u32,
                file,
                offset,
                len: record.data.len() as u32,
            });
        }
        files.push(path);
    }
    let clock: Vec<(i64, u32)> = packets.iter().map(|p| (p.at, p.frames)).collect();
    for (packet, at) in packets.iter_mut().zip(place(&clock)) {
        packet.at = at;
    }
    (files, packets)
}

/// Decode the packets around `out` (which starts at `from`). Gaps stay silent, and where a track
/// gave a sample back the later packet wins it.
fn decode_into(source: &Source, from: i64, out: &mut [f32]) -> Result<(), ClipError> {
    let to = from + (out.len() / CHANNELS) as i64;
    let mut decoder = Decoder::new().ok_or(ClipError::Codec)?;
    let mut open: Option<(u32, File)> = None;
    let mut data = Vec::new();
    let mut pcm = vec![0f32; MAX_FRAMES * CHANNELS];
    for packet in &source.packets {
        let at = packet.at - SOURCE_DELAY;
        if at >= to || at + i64::from(packet.frames) <= from - CONVERGE {
            continue;
        }
        if open.as_ref().is_none_or(|(n, _)| *n != packet.file) {
            // A file that is gone (its person forgotten just now) is silence.
            let Some(path) = source.files.get(packet.file as usize) else {
                continue;
            };
            let Ok(file) = File::open(path) else {
                continue;
            };
            open = Some((packet.file, file));
        }
        let Some((_, file)) = open.as_mut() else {
            continue;
        };
        data.resize(packet.len as usize, 0);
        if file.seek(SeekFrom::Start(packet.offset)).is_err() || file.read_exact(&mut data).is_err()
        {
            continue;
        }
        let Some(frames) = decoder.decode(&data, &mut pcm) else {
            continue;
        };
        let begin = at.max(from);
        let end = (at + frames as i64).min(to);
        if begin < end {
            let src = (begin - at) as usize * CHANNELS..(end - at) as usize * CHANNELS;
            let dst = (begin - from) as usize * CHANNELS..(end - from) as usize * CHANNELS;
            out[dst].copy_from_slice(&pcm[src]);
        }
    }
    Ok(())
}

/// The limiter: see the module docs. No sample leaves above [`CEILING`].
pub(crate) fn limit(samples: &mut [f32]) {
    let frames = samples.len() / CHANNELS;
    let need: Vec<f32> = samples
        .as_chunks::<CHANNELS>()
        .0
        .iter()
        .map(|frame| {
            let peak = frame.iter().fold(0f32, |m, s| m.max(s.abs()));
            if peak > CEILING { CEILING / peak } else { 1.0 }
        })
        .collect();
    if need.iter().all(|&n| n >= 1.0) {
        return;
    }
    // The lowest gain needed within the look-ahead (a sliding minimum).
    let mut held = vec![1.0f32; frames];
    let mut queue = std::collections::VecDeque::new();
    for i in (0..frames).rev() {
        while queue.back().is_some_and(|&j: &usize| need[j] >= need[i]) {
            queue.pop_back();
        }
        queue.push_back(i);
        while queue.front().is_some_and(|&j| j >= i + AHEAD) {
            queue.pop_front();
        }
        held[i] = queue.front().map_or(1.0, |&j| need[j]);
    }
    // Slow back up, then averaged over the look-ahead so the way down has no step.
    let back = 1.0 - (-1.0 / (RELEASE_SECONDS * RATE as f32)).exp();
    let mut gain = 1.0f32;
    for value in &mut held {
        gain = value.min(gain + (1.0 - gain) * back);
        *value = gain;
    }
    let mut sum = 0f64;
    for (i, frame) in samples.as_chunks_mut::<CHANNELS>().0.iter_mut().enumerate() {
        sum += f64::from(held[i]);
        if i >= AHEAD {
            sum -= f64::from(held[i - AHEAD]);
        }
        let gain = (sum / (i + 1).min(AHEAD) as f64) as f32;
        for sample in frame {
            *sample = (*sample * gain).clamp(-CEILING, CEILING);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_sound_is_untouched() {
        let mut samples: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.1).sin() * 0.8).collect();
        let before = samples.clone();
        limit(&mut samples);
        assert_eq!(samples, before);
    }

    #[test]
    fn loud_sound_stays_under_the_ceiling_without_hard_clipping() {
        let mut samples = vec![0f32; 48_000 * 2];
        for (i, frame) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let loud = if (10_000..11_000).contains(&i) {
                5.0
            } else {
                0.5
            };
            frame.fill((i as f32 * 0.07).sin() * loud);
        }
        limit(&mut samples);
        assert!(samples.iter().all(|s| s.abs() <= CEILING + 1e-6));
        // In the loud part the wave keeps its shape: few samples sit at the ceiling.
        let flat = samples[20_100..21_900]
            .iter()
            .filter(|s| s.abs() > CEILING - 1e-4)
            .count();
        assert!(flat < 400, "{flat}");
        // Half a second later the gain is back.
        let i = 40_000;
        assert!((samples[2 * i] - (i as f32 * 0.07).sin() * 0.5).abs() < 0.01);
    }

    /// `count` 20 ms packets with their true places, and stamps made from those.
    fn placed(count: i64, stamp: impl Fn(i64) -> i64) -> Vec<i64> {
        let packets: Vec<(i64, u32)> = (0..count).map(|n| (stamp(n), 960)).collect();
        place(&packets)
    }

    fn even(count: i64) -> Vec<i64> {
        (0..count).map(|n| n * 960).collect()
    }

    #[test]
    fn late_stamps_move_nothing() {
        // The thread stalls 80 ms and hands over four packets with one stamp.
        let burst = |n: i64| if (50..54).contains(&n) { 54 } else { n } * 960;
        assert_eq!(placed(200, burst), even(200));
        // The same as the first thing it records.
        let first = |n: i64| if n < 4 { 4 } else { n } * 960;
        assert_eq!(placed(200, first), even(200));
        // Jitter either way stays inside the slack.
        let jitter = |n: i64| n * 960 + [0, 600, -100, 300][n as usize % 4];
        let at = placed(200, jitter);
        assert!(at.iter().zip(even(200)).all(|(a, b)| (a - b).abs() <= 100));
    }

    #[test]
    fn lost_packets_and_pauses_are_silence() {
        // One and two lost packets, and half a second of nothing.
        for lost in [1, 2, 25] {
            let stamp = |n: i64| if n < 50 { n } else { n + lost } * 960;
            let want: Vec<i64> = (0..200).map(stamp).collect();
            assert_eq!(placed(200, stamp), want, "{lost}");
        }
        // Speech of three packets after a pause, at the very end.
        let stamp = |n: i64| if n < 50 { n } else { n + 100 } * 960;
        assert_eq!(placed(53, stamp), (0..53).map(stamp).collect::<Vec<_>>());
    }

    #[test]
    fn a_drifting_clock_stays_within_40_ms_without_overlapping_sound() {
        // Ten minutes, a sound clock 200 ppm off either way.
        for ppm in [200.0f64, -200.0] {
            let stamp = |n: i64| (n as f64 * 960.0 * (1.0 + ppm / 1e6)) as i64;
            let at = placed(30_000, stamp);
            for (n, pair) in at.windows(2).enumerate() {
                assert!(pair[1] - pair[0] >= 959, "{ppm} at {n}");
            }
            let worst = (0..30_000).map(|n| (at[n as usize] - stamp(n)).abs()).max();
            assert!(worst.unwrap() <= DRIFT, "{ppm}: {worst:?}");
        }
        // A stall longer than the window moves the track; coming back overlaps one sample.
        let stall = |n: i64| if (50..150).contains(&n) { 150 } else { n } * 960;
        let at = placed(400, stall);
        assert!(at.windows(2).all(|pair| pair[1] - pair[0] >= 959));
    }

    #[test]
    fn clock_positions() {
        assert_eq!(frames_from(1_000_000, 1_000_000), 0);
        assert_eq!(frames_from(1_000_000, 1_020_000), 960);
        assert_eq!(frames_from(1_000_000, 0), -48_000);
        assert!(frames_from(0, u64::MAX) > 0);
    }
}
