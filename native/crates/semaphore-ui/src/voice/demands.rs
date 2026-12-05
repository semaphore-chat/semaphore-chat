//! What one view (the stage, or the call surface) asked core to receive, given back while that view
//! isn't drawing.
//!
//! A view reports the tiles it painted, and core keeps receiving and decoding those pictures until
//! it is told otherwise. When the view stops drawing (the window is closed to the tray or on a
//! hidden workspace, or the view left the screen) nothing reported again, so a share kept arriving
//! at full size with nobody looking. Each view's `DemandKeeper` sees that: frames came in and asked
//! the view to draw, and [`STALL`] later it still hadn't. Then it asks for nothing, and its next
//! paint asks again.

use super::TileDemand;
use std::time::{Duration, Instant};

/// How long a view may go without painting after frames asked it to draw. A drawing window paints
/// within a frame or two; a hidden one never does.
pub const STALL: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct DemandKeeper {
    /// What this view last sent core. `None` while another view asks instead.
    sent: Option<Vec<TileDemand>>,
    /// When frames first asked this view to draw since its last paint.
    waiting_since: Option<Instant>,
}

impl DemandKeeper {
    /// The view painted, with `visible` on screen. What to send core, when that changed.
    pub fn painted(&mut self, mut visible: Vec<TileDemand>) -> Option<Vec<TileDemand>> {
        self.waiting_since = None;
        visible.sort_by(|a, b| a.track_sid.cmp(&b.track_sid));
        if self.sent.as_ref() == Some(&visible) {
            return None;
        }
        self.sent = Some(visible.clone());
        Some(visible)
    }

    /// Frames came in, and the view was asked to draw them.
    pub fn frames_arrived(&mut self, now: Instant) {
        self.waiting_since.get_or_insert(now);
    }

    /// An empty list to send core, once frames have waited [`STALL`] for a paint that never came
    /// while this view's pictures are what core receives. Its next paint asks for them again.
    pub fn check(&mut self, now: Instant) -> Option<Vec<TileDemand>> {
        let since = self.waiting_since?;
        if now.saturating_duration_since(since) < STALL {
            return None;
        }
        self.waiting_since = None;
        match &self.sent {
            Some(sent) if !sent.is_empty() => {
                self.sent = Some(Vec::new());
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// Another view asks for its own pictures now. This one asks again when it next paints.
    pub fn forget(&mut self) {
        self.sent = None;
        self.waiting_since = None;
    }

    /// What this view last sent core, while it's this view's to send.
    pub fn sent(&self) -> Option<&[TileDemand]> {
        self.sent.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    fn demand(sid: &str) -> TileDemand {
        TileDemand {
            track_sid: sid.to_owned(),
            width_px: 640,
            height_px: 360,
            focused: false,
        }
    }

    #[test]
    fn a_paint_sends_what_it_shows_once_and_sorted() {
        let mut keeper = DemandKeeper::default();
        assert_eq!(
            keeper.painted(vec![demand("b"), demand("a")]),
            Some(vec![demand("a"), demand("b")])
        );
        assert_eq!(keeper.painted(vec![demand("a"), demand("b")]), None);
        assert_eq!(keeper.painted(vec![demand("a")]), Some(vec![demand("a")]));
    }

    #[test]
    fn a_view_that_stops_drawing_gives_its_pictures_back() {
        let mut keeper = DemandKeeper::default();
        let start = Instant::now();
        keeper.painted(vec![demand("share")]);
        keeper.frames_arrived(start);
        // More frames don't restart the wait.
        keeper.frames_arrived(start + STALL / 2);
        assert_eq!(keeper.check(start + STALL / 2), None);
        assert_eq!(keeper.check(start + STALL), Some(Vec::new()));
        assert_eq!(keeper.sent(), Some(&[][..]));
        // Once is enough: frames still in flight don't send it again.
        keeper.frames_arrived(start + STALL * 2);
        assert_eq!(keeper.check(start + STALL * 4), None);
    }

    #[test]
    fn drawing_again_asks_for_them_again() {
        let mut keeper = DemandKeeper::default();
        let start = Instant::now();
        keeper.painted(vec![demand("share")]);
        keeper.frames_arrived(start);
        assert_eq!(keeper.check(start + STALL), Some(Vec::new()));
        assert_eq!(
            keeper.painted(vec![demand("share")]),
            Some(vec![demand("share")])
        );
    }

    #[test]
    fn a_view_that_draws_its_frames_keeps_them() {
        let mut keeper = DemandKeeper::default();
        let start = Instant::now();
        keeper.painted(vec![demand("share")]);
        for frame in 0..100u32 {
            let now = start + Duration::from_millis(33) * frame;
            keeper.frames_arrived(now);
            assert_eq!(keeper.check(now), None);
            keeper.painted(vec![demand("share")]);
        }
        assert_eq!(keeper.check(start + STALL * 10), None);
    }

    #[test]
    fn a_stalled_stream_on_a_drawing_view_keeps_its_pictures() {
        // No frames, no redraw asked for: a paused share isn't a hidden window.
        let mut keeper = DemandKeeper::default();
        let start = Instant::now();
        keeper.painted(vec![demand("share")]);
        assert_eq!(keeper.check(start + STALL * 10), None);
    }

    #[test]
    fn a_view_that_asks_for_nothing_or_was_forgotten_sends_nothing() {
        let mut keeper = DemandKeeper::default();
        let start = Instant::now();
        keeper.frames_arrived(start);
        assert_eq!(keeper.check(start + STALL), None, "never painted");
        keeper.painted(Vec::new());
        keeper.frames_arrived(start);
        assert_eq!(
            keeper.check(start + STALL),
            None,
            "asks for nothing already"
        );
        keeper.painted(vec![demand("share")]);
        keeper.forget();
        keeper.frames_arrived(start);
        assert_eq!(
            keeper.check(start + STALL),
            None,
            "another view asks now: not this one's to give back"
        );
        assert_eq!(keeper.sent(), None);
        assert_eq!(
            keeper.painted(vec![demand("share")]),
            Some(vec![demand("share")]),
            "a forgotten view asks again when it next paints"
        );
    }
}
