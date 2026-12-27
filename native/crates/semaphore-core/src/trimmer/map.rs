//! The bar over a zoomed-in timeline: the whole replay, the clip, the part in view and the
//! playhead. The part in view slides; a tap goes somewhere. It never moves the clip or the zoom.

use super::Clip;
use super::view::Window;

/// The drawn part in view is at least this wide.
pub const VIEW_MIN: f64 = 20.;
/// Room beside the drawn part that still takes hold of it.
const HOLD: f64 = 10.;
/// Room beside the clip's part that still counts as a tap on it.
const CLIP_REACH: f64 = 8.;

/// The part in view on a bar `px` wide: its left and width.
pub fn view_box(window: &Window, max: f64, px: f64) -> (f64, f64) {
    let left = (window.from / max).clamp(0., 1.) * px;
    let right = (window.to() / max).clamp(0., 1.) * px;
    let left = left.min(px - VIEW_MIN).max(0.);
    (left, (right - left).max(VIEW_MIN))
}

/// Whether a press at `x` takes hold of the part in view.
pub fn on_view(window: &Window, x: f64, max: f64, px: f64) -> bool {
    let (left, width) = view_box(window, max, px);
    x >= left - HOLD && x <= left + width + HOLD
}

/// The window slid so that its middle is at `x` (less the `grab` offset from the middle it was
/// taken by), stopping at the replay's edges.
pub fn slid(window: &Window, x: f64, grab: f64, max: f64, px: f64, track_px: f64) -> Window {
    let middle = (x - grab) / px * max;
    Window::centered(middle, window.width, max, track_px)
}

/// The press's offset from the window's middle, when it is on the window.
pub fn grab(window: &Window, x: f64, max: f64, px: f64) -> f64 {
    if on_view(window, x, max, px) {
        x - (window.from + window.width / 2.) / max * px
    } else {
        0.
    }
}

/// What a tap at `x` does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tap {
    /// Nothing: a tap on the part in view.
    Nothing,
    /// Fit the short clip.
    FitClip,
    /// Center this moment, the zoom kept.
    LookAt(f64),
}

pub fn tap(window: &Window, clip: &Clip, x: f64, px: f64) -> Tap {
    let at = x / px * clip.max;
    let reach = CLIP_REACH / px * clip.max;
    if at >= clip.start - reach && at <= clip.end + reach {
        if clip.short() {
            Tap::FitClip
        } else {
            Tap::LookAt(at.clamp(clip.start, clip.end))
        }
    } else if on_view(window, x, clip.max, px) {
        Tap::Nothing
    } else {
        Tap::LookAt(at.clamp(0., clip.max))
    }
}
