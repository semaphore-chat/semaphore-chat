//! The math of a zoomable trim timeline: which part of the buffer the track shows (zoom, pan,
//! keeping a second in view), snapping a pointer to a second, scrolling at the track's ends,
//! the handles' places and the ruler's marks. No GPUI here. Times are seconds from the buffer's
//! start; the view moves in fractions of a second (so zooming and panning are smooth), the clip
//! in whole seconds: the server's `startSeconds`/`endSeconds` and the local clip writer take no
//! less.

use super::model::{Handle, MIN_TRIM, TrimRange, ruler_marks};

/// The closest zoom: this many seconds across (the whole buffer when it is shorter).
pub const MIN_SPAN: f64 = 10.;
/// A handle's width: it sits outside the selected range, the start before it, the end after.
pub const HANDLE_WIDTH: f32 = 12.;
/// How far past a handle's outer edge a press still takes it.
const REACH_OUT: f32 = HANDLE_WIDTH + 4.;
/// How far into the selection, when it is wide enough for both handles to have it.
const REACH_IN: f32 = 4.;
/// "Fit clip" leaves this much of the clip's length around it, both sides together.
const FIT_ROOM: f64 = 0.25;
/// The least room between two ruler labels, in px.
const LABEL_ROOM: f32 = 52.;
/// What the ruler can count in when zoomed.
const MARK_STEPS: [u32; 10] = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600];
/// The share of the view one tick of the edge's scrolling moves, at least and at most.
const EDGE_SLOWEST: f32 = 0.015;
const EDGE_FASTEST: f32 = 0.08;

/// The second a handle is at.
fn at(range: TrimRange, handle: Handle) -> u32 {
    match handle {
        Handle::Start => range.start,
        Handle::End => range.end,
    }
}

/// `range` with a handle put at `second` (a playhead). A start set past the end, or an end set
/// before the start, takes the other handle along, keeping the clip's length as far as the
/// buffer allows.
pub fn set_here(mut range: TrimRange, handle: Handle, second: u32) -> TrimRange {
    let length = range.duration();
    match handle {
        Handle::Start if second >= range.end => {
            let start = second.min(range.max.saturating_sub(MIN_TRIM));
            range.end = start.saturating_add(length).min(range.max);
            range.start = start;
        }
        Handle::End if second <= range.start => {
            let end = second.clamp(MIN_TRIM.min(range.max), range.max);
            range.start = end.saturating_sub(length);
            range.end = end;
        }
        _ => range.set(handle, second),
    }
    range
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrimView {
    /// The buffer's length.
    max: u32,
    /// The second at the track's left edge.
    from: f64,
    /// The seconds across the track.
    span: f64,
}

impl TrimView {
    /// The whole buffer.
    pub fn full(max: u32) -> Self {
        Self {
            max,
            from: 0.,
            span: f64::from(max.max(1)),
        }
    }

    pub fn from(&self) -> f64 {
        self.from
    }

    pub fn span(&self) -> f64 {
        self.span
    }

    pub fn to(&self) -> f64 {
        self.from + self.span
    }

    fn whole(&self) -> f64 {
        f64::from(self.max.max(1))
    }

    fn min_span(&self) -> f64 {
        MIN_SPAN.min(self.whole())
    }

    pub fn zoomed(&self) -> bool {
        self.span < self.whole() - 1e-6
    }

    pub fn can_zoom_in(&self) -> bool {
        self.span > self.min_span() + 1e-6
    }

    fn clamped(&self, from: f64, span: f64) -> Self {
        let span = if span.is_finite() {
            span.clamp(self.min_span(), self.whole())
        } else {
            self.span
        };
        let from = if from.is_finite() { from } else { self.from };
        Self {
            max: self.max,
            from: from.clamp(0., (self.whole() - span).max(0.)),
            span,
        }
    }

    /// Scales the span by `factor` (below 1 is closer), the second at `anchor` (a fraction of
    /// the track) staying where it is.
    pub fn zoom(&mut self, factor: f64, anchor: f64) {
        if !(factor.is_finite() && factor > 0.) {
            return;
        }
        let anchor = anchor.clamp(0., 1.);
        let at = self.from + anchor * self.span;
        let span = (self.span * factor).clamp(self.min_span(), self.whole());
        *self = self.clamped(at - anchor * span, span);
    }

    /// Moves the view later (or earlier, negative) by `seconds`.
    pub fn pan(&mut self, seconds: f64) {
        *self = self.clamped(self.from + seconds, self.span);
    }

    /// Puts `second` in the middle, as far as the buffer's ends allow.
    pub fn center(&mut self, second: f64) {
        *self = self.clamped(second - self.span / 2., self.span);
    }

    pub fn contains(&self, second: f64) -> bool {
        second >= self.from - 1e-6 && second <= self.to() + 1e-6
    }

    /// Moves just enough for `second` to be a tenth of the track inside it.
    pub fn reveal(&mut self, second: f64) {
        if self.contains(second) {
            return;
        }
        let room = self.span * 0.1;
        let from = if second < self.from {
            second - room
        } else {
            second + room - self.span
        };
        *self = self.clamped(from, self.span);
    }

    /// Keeps a playing playhead on screen: once it is off the view, the view starts just before
    /// it.
    pub fn follow(&mut self, playhead: f64) {
        if !self.contains(playhead) {
            *self = self.clamped(playhead - self.span * 0.1, self.span);
        }
    }

    /// Zooms to the clip with a little room around it.
    pub fn fit(&mut self, range: TrimRange) {
        let length = f64::from(range.duration());
        let span = (length * (1. + FIT_ROOM)).clamp(self.min_span(), self.whole());
        let middle = f64::from(range.start) + length / 2.;
        *self = self.clamped(middle - span / 2., span);
    }

    /// A new snapshot: the buffer is `max` long and what was at second `s` is now at
    /// `s + shift`. The whole buffer stays whole.
    pub fn follow_buffer(&mut self, max: u32, shift: f64) {
        if !self.zoomed() {
            *self = Self::full(max);
            return;
        }
        let next = Self {
            max,
            from: self.from,
            span: self.span,
        };
        *self = next.clamped(self.from + shift, self.span);
    }

    /// Where `second` is on the track, as a fraction of it: below 0 or above 1 when off view.
    pub fn fraction_of(&self, second: f64) -> f32 {
        ((second - self.from) / self.span) as f32
    }

    /// The second at a fraction of the track, which may lie past either end of it.
    pub fn time_at(&self, fraction: f32) -> f64 {
        self.from + f64::from(fraction) * self.span
    }

    /// The whole second a handle goes to at `fraction`, kept inside the view and the buffer.
    pub fn second_at(&self, fraction: f32) -> u32 {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0., 1.)
        } else {
            0.
        };
        self.time_at(fraction)
            .round()
            .clamp(0., f64::from(self.max)) as u32
    }

    /// How far to scroll, in seconds, on one tick of a handle held at `fraction` past an end of
    /// the track: faster the further past it, negative towards the start. 0 on the track.
    pub fn edge_pan(&self, fraction: f32) -> f64 {
        let past = if fraction < 0. {
            fraction
        } else if fraction > 1. {
            fraction - 1.
        } else {
            return 0.;
        };
        f64::from(past.abs().clamp(EDGE_SLOWEST, EDGE_FASTEST) * past.signum()) * self.span
    }

    /// The x of a handle's edge of the selection, from the track's left.
    pub fn x_of(&self, range: TrimRange, handle: Handle, width: f32) -> f32 {
        self.fraction_of(f64::from(at(range, handle))) * width
    }

    /// The handle a press at `x` takes, each handle lying outside the selection. Handles off the
    /// view are not on the track. `None` away from both.
    pub fn handle_at(&self, range: TrimRange, x: f32, width: f32) -> Option<Handle> {
        if width <= 0. {
            return None;
        }
        let start = self.x_of(range, Handle::Start, width);
        let end = self.x_of(range, Handle::End, width);
        let inside = REACH_IN.min((end - start).max(0.) / 2.);
        let on_start =
            self.contains(f64::from(range.start)) && x >= start - REACH_OUT && x <= start + inside;
        let on_end =
            self.contains(f64::from(range.end)) && x >= end - inside && x <= end + REACH_OUT;
        match (on_start, on_end) {
            (true, true) if x <= (start + end) / 2. => Some(Handle::Start),
            (_, true) => Some(Handle::End),
            (true, false) => Some(Handle::Start),
            (false, false) => None,
        }
    }

    /// The ruler's labelled seconds for a track `width` px wide: the whole buffer as the web
    /// marks it (fewer on a phone), a zoomed view in the closest steps its labels have room for.
    pub fn marks(&self, width: f32, phone: bool) -> Vec<u32> {
        // The labels sit on the marks, so this many steps fit across.
        let room = ((width / LABEL_ROOM).floor() as usize).max(1);
        if !self.zoomed() {
            return ruler_marks(self.max, room.min(if phone { 5 } else { 13 }));
        }
        let every = MARK_STEPS
            .into_iter()
            .find(|every| self.span / f64::from(*every) <= room as f64)
            .unwrap_or(600);
        let first = (self.from / f64::from(every) - 1e-6).ceil().max(0.) as u32;
        (first..)
            .map(|step| step * every)
            .take_while(|mark| f64::from(*mark) <= self.to() + 1e-6 && *mark <= self.max)
            .collect()
    }
}
