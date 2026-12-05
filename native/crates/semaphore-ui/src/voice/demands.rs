//! What one view (the stage, or the call surface) asked core to receive, given back while that view
//! isn't drawing.
//!
//! A view reports the tiles it painted, and core keeps receiving and decoding those pictures until
//! it is told otherwise. When the view stops drawing (the window is closed to the tray or on a
//! hidden workspace, or the view left the screen) nothing reported again, so a share kept arriving
//! at full size with nobody looking. Each view's `DemandKeeper` watches the frames that asked it to
//! draw, and gives the pictures back only on evidence that the view isn't drawing:
//!
//! - the window reports [`WindowVisibility::Hidden`] (unmapped to the tray, or suspended by the
//!   compositor on a hidden workspace);
//! - the window drew a frame since they arrived and this view wasn't in it (the off-screen case);
//! - or, as a backstop, a window that reports itself visible drew nothing for [`BACKSTOP`].
//!
//! A visible window whose paint is merely late (a long layout, a throttled frame callback) keeps
//! them. The view's next paint asks again.

use super::TileDemand;
use gpui_kit::{Window, WindowVisibility};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long a window that says it's visible may go without drawing frames that asked for a draw
/// before its view gives them back anyway.
pub const BACKSTOP: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub struct DemandKeeper {
    /// What this view last sent core. `None` while another view asks instead.
    sent: Option<Vec<TileDemand>>,
    /// Frames that asked this view to draw, since its last paint.
    waiting: Option<Wait>,
}

#[derive(Debug, Clone, Copy)]
struct Wait {
    since: Instant,
    /// The window drew a frame since the wait began.
    window_drew: bool,
}

impl DemandKeeper {
    /// The view painted, with `visible` on screen. What to send core, when that changed.
    pub fn painted(&mut self, mut visible: Vec<TileDemand>) -> Option<Vec<TileDemand>> {
        self.waiting = None;
        visible.sort_by(|a, b| a.track_sid.cmp(&b.track_sid));
        if self.sent.as_ref() == Some(&visible) {
            return None;
        }
        self.sent = Some(visible.clone());
        Some(visible)
    }

    /// Frames came in, and the view was asked to draw them. True when that starts a wait: the caller
    /// then has the window report its next frame ([`Self::window_drew`]). Nothing waits while this
    /// view has nothing to give back.
    pub fn frames_arrived(&mut self, now: Instant) -> bool {
        if self.waiting.is_some() || !self.asks() {
            return false;
        }
        self.waiting = Some(Wait {
            since: now,
            window_drew: false,
        });
        true
    }

    /// The window began a frame. If this view is in it, its paint ends the wait.
    pub fn window_drew(&mut self) {
        if let Some(wait) = &mut self.waiting {
            wait.window_drew = true;
        }
    }

    /// An empty list to send core, once there's evidence this view isn't drawing what it asked
    /// for (see the module docs). Its next paint asks for them again.
    pub fn check(&mut self, now: Instant, window: WindowVisibility) -> Option<Vec<TileDemand>> {
        let wait = self.waiting?;
        let not_drawing = window == WindowVisibility::Hidden
            || wait.window_drew
            || now.saturating_duration_since(wait.since) >= BACKSTOP;
        if !not_drawing {
            return None;
        }
        self.waiting = None;
        if !self.asks() {
            return None;
        }
        self.sent = Some(Vec::new());
        Some(Vec::new())
    }

    /// Another view asks for its own pictures now. This one asks again when it next paints.
    pub fn forget(&mut self) {
        self.sent = None;
        self.waiting = None;
    }

    /// What this view last sent core, while it's this view's to send.
    pub fn sent(&self) -> Option<&[TileDemand]> {
        self.sent.as_deref()
    }

    fn asks(&self) -> bool {
        self.sent.as_ref().is_some_and(|sent| !sent.is_empty())
    }
}

/// One turn of a view's redraw loop, in `window`: `arrived` says frames for it came in (and the
/// view was notified). Returns the empty list to send core when the view should give its pictures
/// back. A wait that begins here has the window report its next frame, once.
pub fn watch(
    keeper: &Rc<RefCell<DemandKeeper>>,
    arrived: bool,
    now: Instant,
    window: &Window,
) -> Option<Vec<TileDemand>> {
    if arrived && keeper.borrow_mut().frames_arrived(now) {
        let keeper = keeper.clone();
        window.on_next_frame(move |_, _| keeper.borrow_mut().window_drew());
    }
    keeper.borrow_mut().check(now, window.visibility())
}

#[cfg(test)]
mod tests {
    use super::*;
    use WindowVisibility::{Hidden, Visible};
    use std::prelude::rust_2024::test;

    fn demand(sid: &str) -> TileDemand {
        TileDemand {
            track_sid: sid.to_owned(),
            width_px: 640,
            height_px: 360,
            focused: false,
        }
    }

    fn asking() -> DemandKeeper {
        let mut keeper = DemandKeeper::default();
        keeper.painted(vec![demand("share")]);
        keeper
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
    fn a_visible_window_whose_paint_is_late_keeps_its_pictures() {
        let mut keeper = asking();
        let start = Instant::now();
        assert!(keeper.frames_arrived(start));
        // A long layout or a throttled frame callback: 1.5 s and no frame yet.
        let late = start + Duration::from_millis(1500);
        assert!(!keeper.frames_arrived(late), "one wait at a time");
        assert_eq!(keeper.check(late, Visible), None);
        // Then the frame comes, and the view paints in it.
        keeper.window_drew();
        assert_eq!(keeper.painted(vec![demand("share")]), None);
        assert_eq!(keeper.check(late, Visible), None);
        assert_eq!(keeper.sent(), Some(&[demand("share")][..]));
    }

    #[test]
    fn a_hidden_window_gives_its_pictures_back() {
        let mut keeper = asking();
        let start = Instant::now();
        assert!(keeper.frames_arrived(start));
        assert_eq!(keeper.check(start, Hidden), Some(Vec::new()));
        assert_eq!(keeper.sent(), Some(&[][..]));
        // Once is enough: frames still in flight start no wait and send nothing.
        assert!(!keeper.frames_arrived(start + BACKSTOP));
        assert_eq!(keeper.check(start + BACKSTOP * 2, Hidden), None);
    }

    #[test]
    fn a_view_not_painted_while_its_window_draws_gives_them_back() {
        let mut keeper = asking();
        let start = Instant::now();
        assert!(keeper.frames_arrived(start));
        assert_eq!(keeper.check(start, Visible), None);
        // The window drew a frame without this view in it.
        keeper.window_drew();
        assert_eq!(
            keeper.check(start + Duration::from_millis(16), Visible),
            Some(Vec::new())
        );
    }

    #[test]
    fn a_visible_window_that_never_draws_gives_them_back_after_the_backstop() {
        let mut keeper = asking();
        let start = Instant::now();
        assert!(keeper.frames_arrived(start));
        assert_eq!(
            keeper.check(start + BACKSTOP - Duration::from_millis(1), Visible),
            None
        );
        assert_eq!(keeper.check(start + BACKSTOP, Visible), Some(Vec::new()));
    }

    #[test]
    fn drawing_again_asks_for_them_again() {
        let mut keeper = asking();
        let start = Instant::now();
        keeper.frames_arrived(start);
        assert_eq!(keeper.check(start, Hidden), Some(Vec::new()));
        assert_eq!(
            keeper.painted(vec![demand("share")]),
            Some(vec![demand("share")])
        );
    }

    #[test]
    fn a_view_that_draws_its_frames_keeps_them() {
        let mut keeper = asking();
        let start = Instant::now();
        for frame in 0..300u32 {
            let now = start + Duration::from_millis(33) * frame;
            keeper.frames_arrived(now);
            assert_eq!(keeper.check(now, Visible), None);
            // A frame begins, and this view paints in it.
            keeper.window_drew();
            keeper.painted(vec![demand("share")]);
        }
        assert_eq!(keeper.check(start + BACKSTOP * 10, Visible), None);
    }

    #[test]
    fn a_frame_reported_before_the_wait_doesnt_count() {
        let mut keeper = asking();
        let start = Instant::now();
        keeper.window_drew();
        assert!(keeper.frames_arrived(start));
        assert_eq!(keeper.check(start, Visible), None);
    }

    #[test]
    fn a_stalled_stream_keeps_its_pictures() {
        // No frames, no draw asked for: a paused share isn't a view that stopped drawing.
        let mut keeper = asking();
        let start = Instant::now();
        assert_eq!(keeper.check(start + BACKSTOP * 10, Visible), None);
        assert_eq!(keeper.check(start + BACKSTOP * 10, Hidden), None);
    }

    #[test]
    fn a_view_that_asks_for_nothing_or_was_forgotten_sends_nothing() {
        let mut keeper = DemandKeeper::default();
        let start = Instant::now();
        assert!(!keeper.frames_arrived(start), "never painted");
        assert_eq!(keeper.check(start, Hidden), None);
        keeper.painted(Vec::new());
        assert!(!keeper.frames_arrived(start), "asks for nothing already");
        assert_eq!(keeper.check(start, Hidden), None);
        keeper.painted(vec![demand("share")]);
        assert!(keeper.frames_arrived(start));
        keeper.forget();
        assert_eq!(
            keeper.check(start, Hidden),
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
