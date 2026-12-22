//! The app's zoom: the steps it offers and how one percentage moves between them. Drawing at a
//! step is `Window::set_ui_zoom` (the vendored GPUI's UI zoom patch).

/// The steps offered, in percent: Discord's slider and Chromium's presets.
use gpui_kit::Window;

pub const ZOOM_STEPS: [u16; 11] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200];
pub const DEFAULT_ZOOM: u16 = 100;

/// Whether `window`'s zoom is no longer the one `seen` holds (never on the first look), which it
/// then does. For what keeps a position in UI px: the point is somewhere else after a zoom.
pub fn changed(seen: &mut Option<f32>, window: &Window) -> bool {
    let zoom = window.ui_zoom();
    seen.replace(zoom).is_some_and(|before| before != zoom)
}

/// The step closest to `percent`; a tie takes the smaller.
pub fn nearest(percent: u16) -> u16 {
    ZOOM_STEPS
        .into_iter()
        .min_by_key(|step| step.abs_diff(percent))
        .unwrap_or(DEFAULT_ZOOM)
}

/// The next step up; the largest stays.
pub fn step_in(percent: u16) -> u16 {
    ZOOM_STEPS
        .into_iter()
        .find(|step| *step > percent)
        .unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
}

/// The next step down; the smallest stays.
pub fn step_out(percent: u16) -> u16 {
    ZOOM_STEPS
        .into_iter()
        .rev()
        .find(|step| *step < percent)
        .unwrap_or(ZOOM_STEPS[0])
}

/// What `Window::set_ui_zoom` takes for `percent`.
pub fn factor(percent: u16) -> f32 {
    f32::from(nearest(percent)) / 100.
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn stepping_goes_through_every_step_and_stops_at_the_ends() {
        let mut up = vec![50];
        for _ in 1..ZOOM_STEPS.len() {
            up.push(step_in(up[up.len() - 1]));
        }
        assert_eq!(up, ZOOM_STEPS);
        assert_eq!(step_in(200), 200);
        let mut down = vec![200];
        for _ in 1..ZOOM_STEPS.len() {
            down.push(step_out(down[down.len() - 1]));
        }
        down.reverse();
        assert_eq!(down, ZOOM_STEPS);
        assert_eq!(step_out(50), 50);
    }

    #[test]
    fn nearest_snaps_and_takes_the_smaller_of_a_tie() {
        assert_eq!(nearest(0), 50);
        assert_eq!(nearest(99), 100);
        assert_eq!(nearest(1000), 200);
        // 95 is as far from 90 as from 100, 105 from 100 as from 110.
        assert_eq!(nearest(95), 90);
        assert_eq!(nearest(105), 100);
        assert_eq!(factor(150), 1.5);
        assert_eq!(factor(103), 1.0);
    }
}
