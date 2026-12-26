//! The replay trimmer's rules, with no toolkit in it, so the desktop and Android draw the same
//! behaviour: the clip and the playhead ([`Clip`]), the part of the replay the timeline shows
//! ([`view`]), the bar over it ([`map`]) and the words ([`words`]).
//!
//! Times are seconds from the replay's start; x is in logical px from the drawn timeline's left.

pub mod map;
pub mod view;
pub mod words;

#[cfg(test)]
mod tests;

/// The shortest clip, in seconds.
pub const MIN_CLIP: f64 = 1.;
/// The "Last" row, in seconds.
pub const LAST: [u32; 3] = [30, 60, 300];
/// What a fresh trimmer chooses, in seconds.
pub const DEFAULT_LAST: u32 = LAST[0];
/// What one pixel of a drag on the picture looks around, in seconds.
pub const PICTURE_SECONDS_PER_PX: f64 = 0.12;

/// Which end of the clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Start,
    End,
}

/// What "Start here" or "End here" had to do to the other end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// Only the end pressed.
    One,
    /// The old end came before the new start: the clip runs to the replay's end.
    RanToEnd,
    /// The old start came after the new end: the clip starts at 0:00.
    FromStart,
}

/// Ends move in tenths of a second.
pub fn tenth(seconds: f64) -> f64 {
    (seconds * 10.).round() / 10.
}

/// The replay's length, the clip in it and the playhead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    pub max: f64,
    pub start: f64,
    pub end: f64,
    pub head: f64,
}

impl Clip {
    /// The last `seconds` of a replay `max` long (all of a shorter one), the playhead at its
    /// start.
    pub fn last(max: f64, seconds: f64) -> Self {
        let start = max - max.min(seconds);
        Self {
            max,
            start,
            end: max,
            head: start,
        }
    }

    pub fn length(&self) -> f64 {
        tenth(self.end - self.start)
    }

    /// The clip is under a quarter of the replay.
    pub fn short(&self) -> bool {
        self.end - self.start < self.max / 4.
    }

    pub fn contains(&self, at: f64) -> bool {
        at >= self.start - 0.05 && at <= self.end + 0.05
    }

    /// Whether the clip is exactly the last `seconds` (the "Last" row's choice).
    pub fn is_last(&self, seconds: f64) -> bool {
        (self.end - self.max).abs() < 0.05 && (self.end - self.start - seconds).abs() < 0.05
    }

    pub fn at(&self, end: End) -> f64 {
        match end {
            End::Start => self.start,
            End::End => self.end,
        }
    }

    pub fn set_head(&mut self, at: f64) {
        self.head = at.clamp(0., self.max);
    }

    /// Moves one end, never closer than [`MIN_CLIP`] to the other; the playhead goes with it.
    pub fn set_end(&mut self, end: End, at: f64) {
        let at = tenth(at);
        match end {
            End::Start => {
                self.start = at.min(self.end - MIN_CLIP).max(0.);
                self.head = self.start;
            }
            End::End => {
                self.end = at.max(self.start + MIN_CLIP).min(self.max);
                self.head = self.end;
            }
        }
    }

    /// "Start here" moves the start and nothing else, "End here" the end and nothing else. Only
    /// when that is impossible, because the other end is on the wrong side, the other end opens
    /// up to the replay's own end.
    pub fn here(&mut self, end: End) -> Moved {
        let at = tenth(self.head);
        let mut moved = Moved::One;
        match end {
            End::Start => {
                self.start = at.min(self.max - MIN_CLIP).max(0.);
                if at >= self.end && self.end < self.max {
                    self.end = self.max;
                    moved = Moved::RanToEnd;
                } else {
                    self.end = self.end.max(tenth(self.start + MIN_CLIP));
                }
            }
            End::End if at < self.start => {
                self.end = at.max(MIN_CLIP);
                self.start = 0.;
                moved = Moved::FromStart;
            }
            End::End => {
                self.end = at.max(tenth(self.start + MIN_CLIP)).min(self.max);
            }
        }
        moved
    }

    /// The same moments in a fresh copy of the replay, `max` long, which holds them `by` seconds
    /// later than this one did (earlier when negative). What the copy no longer holds is cut off.
    pub fn moved(&self, by: f64, max: f64) -> Self {
        let start = tenth(self.start + by).min(max - MIN_CLIP).max(0.);
        Self {
            max,
            start,
            end: tenth(self.end + by).max(start + MIN_CLIP).min(max),
            head: (self.head + by).clamp(0., max),
        }
    }

    /// The clip in milliseconds from the replay's start.
    pub fn millis(&self) -> (u32, u32) {
        let ms = |seconds: f64| (seconds * 1000.).round().max(0.) as u32;
        (ms(self.start), ms(self.end))
    }
}
