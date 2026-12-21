//! The three width ranges (`frontend/src/kit/layout/breakpoints.ts`), from the breakpoint tokens.

use gpui_kit::{Pixels, Size, Window};
use semaphore_design::lounge::{BREAKPOINT_DOCKED, BREAKPOINT_PHONE, BREAKPOINT_PHONE_HEIGHT};

/// The width range a layout is in.
/// - `Phone`: below `breakpoint.phone` wide, or below `breakpoint.phoneHeight` high.
/// - `Compact`: from `breakpoint.phone` up to, not including, `breakpoint.docked`, and at least
///   `breakpoint.phoneHeight` high.
/// - `Wide`: `breakpoint.docked` and above, and at least `breakpoint.phoneHeight` high.
///
/// Each range is half-open, so a fractional size falls in exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidthRange {
    Phone,
    Compact,
    Wide,
}

impl WidthRange {
    /// The range a size is in. A size whose width or height is not a number counts as a phone's.
    pub fn of(size: Size<Pixels>) -> Self {
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        if height.is_nan() || height < BREAKPOINT_PHONE_HEIGHT {
            WidthRange::Phone
        } else if width >= BREAKPOINT_DOCKED {
            WidthRange::Wide
        } else if width >= BREAKPOINT_PHONE {
            WidthRange::Compact
        } else {
            WidthRange::Phone
        }
    }

    /// The range of the window being drawn: the web reads the viewport, so does this.
    pub fn current(window: &Window) -> Self {
        Self::of(window.viewport_size())
    }

    pub fn is_phone(self) -> bool {
        self == WidthRange::Phone
    }

    pub fn is_wide(self) -> bool {
        self == WidthRange::Wide
    }
}
