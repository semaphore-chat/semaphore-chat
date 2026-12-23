//! Playback speed that keeps the pitch: waveform-similarity overlap-add (WSOLA) over interleaved
//! 48 kHz `f32`, streaming. The output is stitched from 30 ms Hann-windowed pieces of the input,
//! half overlapping; each piece is taken where the speed says, moved by up to 10 ms to where it
//! best continues the one before, so a voice keeps its pitch and doesn't warble. Speed 1.0 passes
//! through untouched.
//!
//! [`Timeline`] maps what the output device has played back to the media's own time, across speed
//! changes.

/// One piece: 30 ms.
const WINDOW: usize = 1440;
/// How far the output moves per piece: half of it, where two Hann windows add to one.
const HOP: usize = WINDOW / 2;
/// How far a piece may move to line up: 10 ms, a pitch period down to 100 Hz either way.
const SEARCH: usize = 480;
/// Every this many frames are compared when lining up.
const STRIDE: usize = 3;

pub struct Tempo {
    channels: usize,
    speed: f64,
    /// Input not yet used up, interleaved.
    input: Vec<f32>,
    /// The mono mix of `input`, what pieces are lined up by.
    mono: Vec<f32>,
    /// Where the next piece belongs, in frames from the start of `input`.
    ideal: f64,
    /// Where the piece before would have gone on: what the next one should sound like.
    natural: Option<usize>,
    /// The second half of the last piece, windowed, waiting for the next one's first.
    tail: Vec<f32>,
    /// Frames taken in and given out, so that the total comes out at exactly `taken / speed`.
    taken: u64,
    given: u64,
}

impl Tempo {
    pub fn new(channels: usize, speed: f32) -> Self {
        let channels = channels.max(1);
        Self {
            channels,
            speed: f64::from(speed).clamp(0.5, 2.0),
            input: Vec::new(),
            mono: Vec::new(),
            ideal: 0.0,
            natural: None,
            tail: vec![0.0; HOP * channels],
            taken: 0,
            given: 0,
        }
    }

    /// Appends the stretched frames of `input` (interleaved) to `out`. Some of it stays inside
    /// until more arrives, or [`Self::finish`].
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.speed == 1.0 {
            out.extend_from_slice(input);
            return;
        }
        self.taken += (input.len() / self.channels) as u64;
        self.push(input);
        while self.step(out) {}
    }

    /// Gives out what is still inside, so that everything taken has come out at its speed, and
    /// starts afresh.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.speed == 1.0 || self.taken == 0 {
            return;
        }
        let expected = (self.taken as f64 / self.speed).round() as u64;
        let silence = vec![0.0; HOP * self.channels];
        while self.given < expected {
            if !self.step(out) {
                self.push(&silence);
            }
        }
        // The last piece overshoots: cut it back to the length the speed gives.
        let extra = (self.given - expected) as usize * self.channels;
        out.truncate(out.len().saturating_sub(extra));
        *self = Self::new(self.channels, self.speed as f32);
    }

    fn push(&mut self, input: &[f32]) {
        self.input.extend_from_slice(input);
        let channels = self.channels;
        self.mono.extend(
            input
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
    }

    /// One more piece, if the input reaches far enough.
    fn step(&mut self, out: &mut Vec<f32>) -> bool {
        let ideal = self.ideal.round() as usize;
        let frames = self.mono.len();
        let needed = (ideal + SEARCH + WINDOW).max(self.natural.map_or(0, |at| at + HOP));
        if frames < needed {
            return false;
        }
        let at = match self.natural {
            Some(natural) => self.best(natural, ideal),
            None => ideal,
        };
        let channels = self.channels;
        for i in 0..HOP {
            let rise = window(i);
            for c in 0..channels {
                let sample = self.input[(at + i) * channels + c];
                // The very first piece has nothing to fade from.
                out.push(match self.natural {
                    Some(_) => self.tail[i * channels + c] + sample * rise,
                    None => sample,
                });
                self.tail[i * channels + c] =
                    self.input[(at + HOP + i) * channels + c] * window(HOP + i);
            }
        }
        self.given += HOP as u64;
        self.ideal += HOP as f64 * self.speed;
        let natural = at + HOP;
        // Drop what neither the next comparison nor the next search reaches.
        let drop = natural.min((self.ideal as usize).saturating_sub(SEARCH));
        let drop = drop.min(self.mono.len());
        self.input.drain(..drop * channels);
        self.mono.drain(..drop);
        self.ideal -= drop as f64;
        self.natural = Some(natural - drop);
        true
    }

    /// Where within [`SEARCH`] of `ideal` a piece sounds most like the one at `natural`.
    fn best(&self, natural: usize, ideal: usize) -> usize {
        let want = &self.mono[natural..natural + HOP];
        let score = |at: usize| {
            let (mut dot, mut energy) = (0.0f32, 0.0f32);
            let have = &self.mono[at..at + HOP];
            for i in (0..HOP).step_by(STRIDE) {
                dot += want[i] * have[i];
                energy += have[i] * have[i];
            }
            dot / (energy + 1e-9).sqrt()
        };
        let mut best = (ideal, score(ideal));
        for at in ideal.saturating_sub(SEARCH)..=ideal + SEARCH {
            let found = score(at);
            if found > best.1 {
                best = (at, found);
            }
        }
        best.0
    }
}

/// The periodic Hann window: `window(i) + window(i + HOP) == 1`.
fn window(i: usize) -> f32 {
    0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()
}

/// Output frames to media frames: a straight line per speed.
#[derive(Debug, Clone)]
pub struct Timeline {
    /// `(first output frame, the media frame it plays, speed)`, in order.
    marks: Vec<(u64, f64, f64)>,
}

impl Timeline {
    pub fn new(speed: f32) -> Self {
        Self {
            marks: vec![(0, 0.0, f64::from(speed))],
        }
    }

    /// Output frames from `output` on play at `speed`.
    pub fn change(&mut self, output: u64, speed: f32) {
        let media = self.media(output);
        self.marks.retain(|mark| mark.0 < output);
        self.marks.push((output, media, f64::from(speed)));
    }

    /// The media frame the output frame `output` plays.
    pub fn media(&self, output: u64) -> f64 {
        let &(from, media, speed) = self
            .marks
            .iter()
            .rev()
            .find(|mark| mark.0 <= output)
            .unwrap_or(&self.marks[0]);
        media + output.saturating_sub(from) as f64 * speed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const RATE: usize = 48_000;
    const SPEEDS: [f32; 4] = [0.5, 1.25, 1.5, 2.0];

    fn tone(frames: usize, hz: f64) -> Vec<f32> {
        (0..frames)
            .map(|i| (2.0 * PI * hz * i as f64 / RATE as f64).sin() as f32 * 0.5)
            .collect()
    }

    fn run(input: &[f32], channels: usize, speed: f32, chunk: usize) -> Vec<f32> {
        let mut tempo = Tempo::new(channels, speed);
        let mut out = Vec::new();
        for piece in input.chunks(chunk * channels) {
            tempo.process(piece, &mut out);
        }
        tempo.finish(&mut out);
        out
    }

    /// Cycles a second, from the upward crossings of the middle of the signal.
    fn pitch(samples: &[f32]) -> f64 {
        let up = samples
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        up as f64 * RATE as f64 / samples.len() as f64
    }

    #[test]
    fn the_length_follows_the_speed_exactly() {
        let input = tone(RATE, 220.0);
        for speed in SPEEDS {
            let out = run(&input, 1, speed, 1024);
            let expected = (RATE as f64 / f64::from(speed)).round() as usize;
            assert_eq!(out.len(), expected, "at {speed}");
        }
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_level_at_every_speed() {
        for hz in [110.0, 220.0, 440.0, 1000.0] {
            let input = tone(RATE * 2, hz);
            for speed in SPEEDS {
                let out = run(&input, 1, speed, 1024);
                let middle = &out[2000..out.len() - 2000];
                let got = pitch(middle);
                assert!(
                    (got - hz).abs() < hz * 0.02 + 1.0,
                    "{hz} Hz at {speed}: {got}"
                );
                // No dropouts where the pieces join: every 10 ms reaches the tone's level.
                for (i, part) in middle.as_chunks::<480>().0.iter().enumerate() {
                    let peak = part.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                    assert!(peak > 0.4 && peak < 0.55, "{hz} Hz at {speed}, {i}: {peak}");
                }
            }
        }
    }

    #[test]
    fn normal_speed_is_untouched() {
        let input = tone(5000, 440.0);
        assert_eq!(run(&input, 1, 1.0, 777), input);
    }

    #[test]
    fn the_chunking_makes_no_difference() {
        let input = tone(RATE / 2, 300.0);
        for speed in SPEEDS {
            let whole = run(&input, 1, speed, input.len());
            for chunk in [1, 7, 480, 4096] {
                assert_eq!(run(&input, 1, speed, chunk), whole, "{chunk} at {speed}");
            }
        }
    }

    #[test]
    fn stereo_channels_stay_apart() {
        let left = tone(RATE / 2, 300.0);
        let input: Vec<f32> = left.iter().flat_map(|s| [*s, 0.0]).collect();
        let out = run(&input, 2, 1.5, 512);
        assert_eq!(out.len(), 2 * (left.len() as f64 / 1.5).round() as usize);
        assert!(out.iter().skip(1).step_by(2).all(|s| *s == 0.0));
        assert!(out.iter().step_by(2).any(|s| s.abs() > 0.4));
    }

    #[test]
    fn silence_stays_silent_and_nothing_gives_nothing() {
        let out = run(&vec![0.0; RATE], 1, 2.0, 960);
        assert_eq!(out.len(), RATE / 2);
        assert!(out.iter().all(|s| *s == 0.0));
        assert!(run(&[], 1, 1.5, 480).is_empty());
    }

    #[test]
    fn less_than_one_piece_still_comes_out() {
        for frames in [1, 100, WINDOW - 1] {
            let input = tone(frames, 440.0);
            let out = run(&input, 1, 2.0, 64);
            assert_eq!(out.len(), (frames as f64 / 2.0).round() as usize);
        }
    }

    #[test]
    fn a_finished_stretcher_starts_afresh() {
        let input = tone(RATE / 4, 440.0);
        let mut tempo = Tempo::new(1, 1.5);
        let (mut first, mut second) = (Vec::new(), Vec::new());
        tempo.process(&input, &mut first);
        tempo.finish(&mut first);
        tempo.process(&input, &mut second);
        tempo.finish(&mut second);
        assert_eq!(first, second);
    }

    #[test]
    fn the_timeline_keeps_what_was_already_queued_at_its_own_speed() {
        let mut timeline = Timeline::new(1.0);
        assert_eq!(timeline.media(1000), 1000.0);
        timeline.change(1000, 2.0);
        assert_eq!(timeline.media(500), 500.0, "queued before the change");
        assert_eq!(timeline.media(1500), 2000.0);
        timeline.change(1500, 0.5);
        assert_eq!(timeline.media(1700), 2100.0);
        assert_eq!(timeline.media(1200), 1400.0);
        // A second change at the same place replaces the first.
        timeline.change(1500, 1.0);
        assert_eq!(timeline.media(1700), 2200.0);
        let fast = Timeline::new(1.5);
        assert_eq!(fast.media(100), 150.0);
    }
}
