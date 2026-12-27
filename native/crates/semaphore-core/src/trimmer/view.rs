//! Which part of the replay the timeline shows: zoomed out (all of it) or zoomed in, how it gets
//! from one to the other, and how it scrolls on while an end is held at a side.

use super::{Clip, End};

/// Room at both sides where the ends stand at 0:00 and at the newest moment.
pub const GUTTER: f64 = 28.;
/// Room the clip keeps from the sides after a zoom.
pub const EDGE: f64 = 56.;
/// An end's pressed width, all of it outside the clip.
pub const END_HIT: f64 = 44.;
/// An end's drawn width.
pub const END_WIDTH: f64 = 22.;
/// The zoom's glide.
pub const GLIDE_MS: u64 = 260;
/// This close to a side of the drawn timeline, a held end scrolls on.
pub const SCROLL_ZONE: f64 = 14.;

/// The closest zoom around a short clip, in seconds across.
const FIT_MIN: f64 = 15.;
/// A short clip is fitted with this much of its length across.
const FIT: f64 = 2.2;
/// A long clip's window is this share of the replay.
const LONG: f64 = 10.;
/// A clip under this share of the window is reframed after a drag.
const SMALL: f64 = 0.3;

/// The seconds `from..from + width` across a timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub from: f64,
    pub width: f64,
}

impl Window {
    pub fn to(&self) -> f64 {
        self.from + self.width
    }

    /// The time at `x` on a timeline `px` wide.
    pub fn time_at(&self, x: f64, px: f64) -> f64 {
        self.from + x / px * self.width
    }

    pub fn x_of(&self, at: f64, px: f64) -> f64 {
        (at - self.from) / self.width * px
    }

    pub fn contains(&self, at: f64) -> bool {
        at >= self.from - 1e-6 && at <= self.to() + 1e-6
    }

    /// The whole replay, with [`GUTTER`] px at each side.
    pub fn whole(max: f64, px: f64) -> Self {
        let width = max * px / (px - 2. * GUTTER).max(1.);
        Self {
            from: -GUTTER / px * width,
            width,
        }
    }

    /// `from` kept within the replay and the gutters.
    fn bound(from: f64, width: f64, max: f64, px: f64) -> f64 {
        let room = GUTTER / px * width;
        from.min(max + room - width).max(-room)
    }

    /// The window that fits a short clip.
    pub fn fit(clip: &Clip) -> Self {
        let width = FIT_MIN.max((clip.end - clip.start) * FIT);
        Self {
            from: (clip.start + clip.end - width) / 2.,
            width,
        }
    }

    /// The width a zoom takes for this clip.
    fn zoom_width(clip: &Clip) -> f64 {
        if clip.short() {
            Self::fit(clip).width
        } else {
            clip.max / LONG
        }
    }

    /// A window of `width` around `at`.
    pub fn centered(at: f64, width: f64, max: f64, px: f64) -> Self {
        Self {
            from: Self::bound(at - width / 2., width, max, px),
            width,
        }
    }

    /// Zooms toward `at` with that moment staying where it is on screen (seen in `self`), as far
    /// as the sides and a short clip allow.
    pub fn around(&self, at: f64, clip: &Clip, px: f64) -> Self {
        let width = Self::zoom_width(clip);
        let edge = EDGE / px * width;
        let x = self.x_of(at, px).min(px - EDGE).max(EDGE);
        let mut from = Self::bound(at - x / px * width, width, clip.max, px);
        if clip.short() {
            // A clip too long for both margins keeps the start's.
            from = from.max(clip.end + edge - width).min(clip.start - edge);
        }
        Self { from, width }
    }

    /// The zoom button: the short clip if the playhead is at it, else around the playhead.
    pub fn zoom_in(clip: &Clip, px: f64) -> Self {
        let fit = Self::fit(clip);
        if clip.short() && fit.contains(clip.head) {
            return fit;
        }
        Self::centered(clip.head, Self::zoom_width(clip), clip.max, px)
    }

    /// After an end was let go, zoomed in: a new window toward that end if the clip has become
    /// too small or too near a side; else `None`, the view is kept.
    pub fn reframe(&self, end: End, clip: &Clip, px: f64) -> Option<Self> {
        if !clip.short() {
            return None;
        }
        let small = (clip.end - clip.start) / self.width < SMALL && self.width > FIT_MIN;
        let near =
            self.x_of(clip.start, px) < EDGE - 0.5 || self.x_of(clip.end, px) > px - EDGE + 0.5;
        (small || near).then(|| self.around(clip.at(end), clip, px))
    }

    /// Where the glide from `self` to `to` is, `k` of the way (0..=1): ease out, the width
    /// geometrically and `from` by the same share of the width's change, so a moment at the same
    /// x before and after never moves.
    pub fn glide(&self, to: &Self, k: f64) -> Self {
        let eased = 1. - (1. - k.clamp(0., 1.)).powi(3);
        let width = self.width * (to.width / self.width).powf(eased);
        let share = if (to.width - self.width).abs() < 1e-6 {
            eased
        } else {
            (width - self.width) / (to.width - self.width)
        };
        Self {
            from: self.from + (to.from - self.from) * share,
            width,
        }
    }

    /// One frame of an end held at a side: `x` is the pointer, `direction` the side it scrolls
    /// toward and `held` the seconds it has been there. The window keeps its width and stops at
    /// the replay's edges.
    pub fn scrolled(&self, direction: Side, x: f64, held: f64, dt: f64, max: f64, px: f64) -> Self {
        let beyond = match direction {
            Side::Left => SCROLL_ZONE - x,
            Side::Right => x - (px - SCROLL_ZONE),
        };
        let speed = self.width * (0.35 + 0.5 * (beyond / 24.).clamp(0., 1.)) * held.min(2.2).exp();
        let step = speed * dt;
        let room = GUTTER / px * self.width;
        let from = match direction {
            Side::Left => (self.from - step).max(self.from.min(-room)),
            Side::Right => (self.from + step).min(self.from.max(max + room - self.width)),
        };
        Self {
            from,
            width: self.width,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The side a held end scrolls toward: the pointer is in a side's zone, has moved that way since
/// the press at `pressed`, and the end can still go there.
pub fn scroll_side(end: End, x: f64, pressed: f64, clip: &Clip, px: f64) -> Option<Side> {
    let side = if x < SCROLL_ZONE {
        Side::Left
    } else if x > px - SCROLL_ZONE {
        Side::Right
    } else {
        return None;
    };
    let toward = match side {
        Side::Left => x < pressed,
        Side::Right => x > pressed,
    };
    let at = clip.at(end);
    let can = match (end, side) {
        (End::Start, Side::Left) => at > 0.,
        (End::Start, Side::Right) => at < clip.end - super::MIN_CLIP,
        (End::End, Side::Left) => at > clip.start + super::MIN_CLIP,
        (End::End, Side::Right) => at < clip.max,
    };
    (toward && can).then_some(side)
}
