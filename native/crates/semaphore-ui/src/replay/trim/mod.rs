//! The replay trimmer: the picture, the "Last" row, the zoom button and the bar over the
//! timeline, the timeline with its two ends and the playhead, "Start here", Play and "End here",
//! and the clip line. Its rules and geometry are core's (`semaphore_core::trimmer`).
//!
//! - **State** (here): the snapshot, the clip, the zoom and the preview. **What a person does**:
//!   `act`. **Drawing**: `render`, and `paint` for the timeline itself.
//! - **The picture** is a [`TrimPreview`] while the trimmer is shown, the buffer has something
//!   and the window has [`Players`]. Without one the timeline and its buttons still work.
//! - **The buffer** is a snapshot: shown, the trimmer asks its owner for one
//!   ([`TrimEvent::NeedSnapshot`]), and its length is the timeline's. The first chooses the last
//!   30 seconds. A later one (a "Last" press once this one is [`STALE_AFTER`] old, Retry, a
//!   renewal) keeps a clip the person set, at the same moments, and gives an untouched "Last"
//!   choice its length at the new end. The capture sends the snapshot's id with the clip
//!   ([`TrimTimeline::snapshot_id`]).
//!   - Each request has a generation: an answer to an older one (asked before the share
//!     changed, say) is dropped.
//!   - The server makes one snapshot per user at a time (429, "already being made", e.g. an
//!     earlier dialog's): the spinner stays and it asks again after [`BUSY_RETRIES`] before
//!     saying so.
//!   - A capture that finds the snapshot gone (expired, or of an earlier share) takes a fresh
//!     one ([`TrimTimeline::renew_snapshot`]).

mod act;
mod paint;
mod render;
pub(crate) mod sound;

pub use paint::{FilmStill, ReplayOverview};
pub(crate) use render::WIDE;

use super::preview::{PreviewEvent, SCRUB_EVERY, SCRUB_EVERY_LOCAL, TrimPreview};
use crate::player::Players;
use act::Drag;
use gpui_kit::prelude::*;
use gpui_kit::*;
use paint::Drawn;
use semaphore_core::model::{
    LoadState, ReplaySessionView, ReplaySnapshot, ReplaySnapshotResult, ReplayTrim,
};
use semaphore_core::trimmer::view::Window as Span;
use semaphore_core::trimmer::{Clip, DEFAULT_LAST, End};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the timeline asks of its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrimEvent {
    /// The range moved (and once when the timeline first loads, with the last minute).
    Changed(ReplayTrim),
    /// The session view failed and the user asked again: `Core::retry_failed`.
    Retry,
    /// The buffer's preview: `Core::replay_snapshot()`, answered with `set_snapshot` and this
    /// generation.
    NeedSnapshot(u64),
}

/// The waits before asking again while the server is still making another snapshot (429):
/// about 30 s in all, then its message shows.
pub const BUSY_RETRIES: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
];

/// A "Last" press takes a fresh snapshot once the one on screen is this old. The server takes 10
/// a minute from one user.
pub const STALE_AFTER: Duration = Duration::from_secs(6);

pub struct TrimTimeline {
    session: ReplaySessionView,
    clip: Option<Clip>,
    /// The window zoomed in to; `None` shows the whole replay.
    zoom: Option<Span>,
    /// A glide under way: where from, and when it began.
    tween: Option<(Span, Instant)>,
    drag: Option<Drag>,
    /// The preview was playing when last looked at.
    was_playing: bool,
    /// The drawn timeline's width, as last laid out.
    width: Rc<Cell<f32>>,
    /// The timeline's and the bar's places, as last laid out.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    map_bounds: Rc<Cell<Bounds<Pixels>>>,
    head_focus: FocusHandle,
    start_focus: FocusHandle,
    end_focus: FocusHandle,
    /// The end slider that had the focus at the last frame.
    focused_end: Option<End>,
    /// The first clip has been drawn: it gave the timeline the focus, so the keys work at once,
    /// unless a text field had it.
    focused_once: bool,
    /// The picture's words about the end that had to move.
    note: Option<&'static str>,
    /// The picture was dragged: its tip is gone.
    looked: bool,
    /// The large time over the picture, and the task that takes it away.
    flash: bool,
    flash_task: Option<Task<()>>,
    /// The buttons whose time just changed.
    popped: (bool, bool),
    pop_task: Option<Task<()>>,
    /// The "Last" length picked latest, in seconds.
    last_picked: u32,
    /// An end was set by hand since the latest "Last" choice.
    by_hand: bool,
    /// Where the clip's times count from: its snapshot's `start_ms`.
    origin_ms: Option<i64>,
    /// When the snapshot came.
    taken_at: Option<Instant>,
    scrub_every: Duration,
    /// Bytes a second of the replay, for the clip's size; `None` says no size.
    rate: Option<u64>,
    overview: Arc<Drawn>,
    /// The window's players: `None` in a build without them (no picture).
    players: Option<Players>,
    /// The recording session, whose buffer the preview plays: a new one forgets the snapshot of
    /// an earlier share.
    session_id: Option<String>,
    /// The trimmer is on screen: only then is a preview open.
    shown: bool,
    preview: Option<(Entity<TrimPreview>, [Subscription; 2])>,
    /// The buffer's snapshot, which the clip and the preview are of.
    snapshot: Option<ReplaySnapshot>,
    /// A snapshot is on its way.
    fetching: bool,
    /// Why the last snapshot couldn't be made.
    snapshot_error: Option<String>,
    /// The latest snapshot request's: only its answer counts.
    generation: u64,
    /// Busy answers to this request so far, and the wait before the next ask.
    busy_tries: usize,
    busy_wait: Option<Task<()>>,
    /// The wait for the picture has gone on a while; `slow_timer` runs from when it began.
    slow: bool,
    slow_timer: Option<Task<()>>,
}

impl EventEmitter<TrimEvent> for TrimTimeline {}

impl TrimTimeline {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // The film's pictures go with the timeline.
        cx.on_release(|trim, cx| {
            for image in trim.overview.gone(&Drawn::default()) {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            session: ReplaySessionView::default(),
            clip: None,
            zoom: None,
            tween: None,
            drag: None,
            was_playing: false,
            width: Rc::new(Cell::new(600.)),
            bounds: Rc::default(),
            map_bounds: Rc::default(),
            head_focus: cx.focus_handle().tab_stop(true),
            start_focus: cx.focus_handle().tab_stop(true),
            end_focus: cx.focus_handle().tab_stop(true),
            focused_end: None,
            focused_once: false,
            note: None,
            looked: false,
            flash: false,
            flash_task: None,
            popped: (false, false),
            pop_task: None,
            last_picked: DEFAULT_LAST,
            by_hand: false,
            origin_ms: None,
            taken_at: None,
            scrub_every: SCRUB_EVERY,
            rate: None,
            overview: Arc::default(),
            players: None,
            session_id: None,
            shown: false,
            preview: None,
            snapshot: None,
            fetching: false,
            snapshot_error: None,
            generation: 0,
            busy_tries: 0,
            busy_wait: None,
            slow: false,
            slow_timer: None,
        }
    }

    /// The recording is on this computer: a drag may seek it far more often.
    pub fn set_local(&mut self, cx: &mut Context<Self>) {
        self.scrub_every = SCRUB_EVERY_LOCAL;
        if let Some((preview, _)) = &self.preview {
            preview.update(cx, |preview, _| preview.set_scrub_every(SCRUB_EVERY_LOCAL));
        }
    }

    /// What a second of the replay takes, in bytes.
    pub fn set_rate(&mut self, rate: Option<u64>, cx: &mut Context<Self>) {
        if self.rate != rate {
            self.rate = rate;
            cx.notify();
        }
    }

    /// The film strip and loudness; `None` draws a plain strip and flat bars.
    pub fn set_overview(&mut self, overview: Option<ReplayOverview>, cx: &mut Context<Self>) {
        let drawn = overview
            .map(|overview| Drawn::new(overview, &self.overview))
            .unwrap_or_default();
        let gone = self.overview.gone(&drawn);
        self.overview = Arc::new(drawn);
        if !gone.is_empty() {
            // Once the window being updated is back in the app's list, so its copy goes too.
            cx.defer(move |cx| {
                for image in gone {
                    cx.drop_image(image, None);
                }
            });
        }
        cx.notify();
    }

    /// How many stills and loudness values are drawn (rigs and tests).
    pub fn overview_counts(&self) -> (usize, usize) {
        self.overview.counts()
    }

    /// The clip now, once there is a snapshot of the buffer.
    pub fn clip(&self) -> Option<Clip> {
        self.clip
    }

    /// The clip as a capture sends it.
    pub fn trim(&self) -> Option<ReplayTrim> {
        self.clip.as_ref().map(trim_of)
    }

    /// The "Last" length picked latest, in seconds: what is taken when there is no snapshot.
    pub fn last_picked(&self) -> u32 {
        self.last_picked
    }

    /// The snapshot the range is of, sent with the trim.
    pub fn snapshot_id(&self) -> Option<&str> {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.snapshot_id.as_str())
    }

    /// A snapshot is on its way.
    pub fn fetching(&self) -> bool {
        self.fetching
    }

    /// The generation of the snapshot request on its way, if one is.
    pub fn pending_snapshot(&self) -> Option<u64> {
        self.fetching.then_some(self.generation)
    }

    /// Asks for a snapshot when one is wanted: shown, recording, none yet, none asked for and
    /// none failed (a failure waits for Retry).
    fn want_snapshot(&mut self, cx: &mut Context<Self>) {
        if self.shown
            && self.session.active
            // Nothing recorded yet: there is no picture to copy.
            && self.session.total_seconds > 0
            && self.session_id.is_some()
            && self.snapshot.is_none()
            && !self.fetching
            && self.snapshot_error.is_none()
        {
            self.request_snapshot(cx);
        }
    }

    /// A new snapshot request (the first, Refresh, Retry, a renewal).
    fn request_snapshot(&mut self, cx: &mut Context<Self>) {
        self.busy_tries = 0;
        self.busy_wait = None;
        self.ask(cx);
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        self.fetching = true;
        self.snapshot_error = None;
        self.generation += 1;
        if let Some((preview, _)) = &self.preview {
            preview.update(cx, |preview, cx| preview.set_fetching(true, cx));
        }
        cx.emit(TrimEvent::NeedSnapshot(self.generation));
        cx.notify();
    }

    /// The capture found the snapshot gone (expired, or of an earlier share): take a fresh one,
    /// keeping the selection's length, as Refresh does.
    pub fn renew_snapshot(&mut self, cx: &mut Context<Self>) {
        self.snapshot = None;
        self.request_snapshot(cx);
    }

    /// The same snapshot under another id, its sound changed: the preview opens it where it
    /// is. A capture sends this id from here on.
    pub fn reload_preview(&mut self, snapshot_id: String, cx: &mut Context<Self>) {
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        snapshot.snapshot_id = snapshot_id.clone();
        // One on its way brings its own.
        if !self.fetching
            && let Some((preview, _)) = &self.preview
        {
            preview.update(cx, |preview, cx| preview.reload(snapshot_id, cx));
        }
        cx.notify();
    }

    /// `Core::replay_snapshot()`'s answer to [`TrimEvent::NeedSnapshot`] of `generation`, or why
    /// it failed. An answer to an older request is dropped.
    pub fn set_snapshot(
        &mut self,
        generation: u64,
        result: Result<ReplaySnapshotResult, String>,
        cx: &mut Context<Self>,
    ) {
        if !self.fetching || generation != self.generation {
            return;
        }
        let snapshot = match result {
            Ok(ReplaySnapshotResult::Busy { message }) => {
                return self.busy(message, cx);
            }
            Ok(ReplaySnapshotResult::Ready { snapshot }) => snapshot,
            Err(message) => {
                self.fetching = false;
                return self.snapshot_failed(message, cx);
            }
        };
        self.fetching = false;
        if snapshot.duration_seconds == 0 {
            return self.snapshot_failed(super::PREVIEW_ERROR.to_owned(), cx);
        }
        let max = f64::from(snapshot.duration_seconds);
        // How much later the new copy holds a moment than the old one did.
        let by = self
            .origin_ms
            .map_or(0., |old| (old - snapshot.start_ms) as f64 / 1000.);
        let clip = match self.clip {
            Some(clip) if self.by_hand => clip.moved(by, max),
            old => {
                let mut next = Clip::last(max, f64::from(self.last_picked));
                // A playhead taken somewhere stays on that moment.
                if let Some(old) = old.filter(|old| old.head != old.start) {
                    next.set_head(old.head + by);
                }
                next
            }
        };
        // Other times under the same places: all of it in view again, and no drag goes on.
        if self.clip.is_some_and(|old| old.max != max || by != 0.) {
            self.zoom = None;
            self.tween = None;
            self.drag = None;
        }
        self.clip = Some(clip);
        self.origin_ms = Some(snapshot.start_ms);
        self.taken_at = Some(cx.background_executor().now());
        let snapshot_id = snapshot.snapshot_id.clone();
        self.snapshot = Some(snapshot);
        cx.emit(TrimEvent::Changed(trim_of(&clip)));
        if let Some((preview, _)) = &self.preview {
            preview.update(cx, |preview, cx| {
                preview.set_snapshot(snapshot_id, secs(clip.head), cx);
            });
        }
        self.sync_preview(cx);
        cx.notify();
    }

    /// The server is making another snapshot: wait and ask again, the spinner kept, until the
    /// waits run out.
    fn busy(&mut self, message: String, cx: &mut Context<Self>) {
        let Some(wait) = BUSY_RETRIES.get(self.busy_tries).copied() else {
            self.fetching = false;
            return self.snapshot_failed(message, cx);
        };
        self.busy_tries += 1;
        let generation = self.generation;
        self.busy_wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |trim, cx| {
                trim.busy_wait = None;
                if trim.fetching && trim.generation == generation {
                    trim.ask(cx);
                }
            })
            .ok();
        }));
    }

    fn snapshot_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.snapshot_error = Some(message.clone());
        if let Some((preview, _)) = &self.preview {
            preview.update(cx, |preview, cx| preview.set_snapshot_error(message, cx));
        }
        cx.notify();
    }

    /// Why the last snapshot couldn't be made, until another is asked for.
    pub fn snapshot_error(&self) -> Option<&str> {
        self.snapshot_error.as_deref()
    }

    /// The window's players, for the preview; `None` keeps the timeline without one.
    pub fn set_players(&mut self, players: Option<Players>, cx: &mut Context<Self>) {
        self.players = players;
        self.sync_preview(cx);
    }

    /// The buffer's recording session (`ReplayState::Recording`), or `None` when not recording.
    pub fn set_session_id(&mut self, session_id: Option<String>, cx: &mut Context<Self>) {
        if self.session_id != session_id {
            self.session_id = session_id;
            self.preview = None;
            // A snapshot of an earlier share is no use for this one.
            self.forget_snapshot();
        }
        self.sync_preview(cx);
        self.want_snapshot(cx);
    }

    /// Drops the snapshot and its range; an answer still on its way is for nothing now.
    fn forget_snapshot(&mut self) {
        self.snapshot = None;
        self.snapshot_error = None;
        self.fetching = false;
        self.clip = None;
        self.by_hand = false;
        self.origin_ms = None;
        self.taken_at = None;
        self.zoom = None;
        self.tween = None;
        self.drag = None;
        self.generation += 1;
        self.busy_tries = 0;
        self.busy_wait = None;
    }

    /// Whether the timeline is on screen. Hidden, the preview closes and frees its player.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        self.sync_preview(cx);
        self.want_snapshot(cx);
    }

    /// Opens the preview when it can play, closes it when it can't.
    fn sync_preview(&mut self, cx: &mut Context<Self>) {
        let snapshot = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.snapshot_id.clone());
        let wanted = self.shown && self.clip.is_some() && snapshot.is_some();
        match (&self.players, wanted, &self.preview) {
            (Some(players), true, None) => {
                let (Some(clip), Some(snapshot_id)) = (self.clip, snapshot) else {
                    return;
                };
                let players = players.clone();
                let fetching = self.fetching;
                let every = self.scrub_every;
                let preview = cx.new(|cx| {
                    let mut preview = TrimPreview::new(&players, snapshot_id, secs(clip.head), cx);
                    preview.set_scrub_every(every);
                    if fetching {
                        preview.set_fetching(true, cx);
                    }
                    preview
                });
                let subscriptions = [
                    cx.observe(&preview, |view, preview, cx| {
                        view.follow_preview(preview, cx)
                    }),
                    cx.subscribe(&preview, |view, _, event: &PreviewEvent, cx| match event {
                        PreviewEvent::Refresh => view.refresh(cx),
                    }),
                ];
                self.preview = Some((preview, subscriptions));
            }
            (None, _, Some(_)) | (_, false, Some(_)) => self.preview = None,
            _ => {}
        }
        cx.notify();
    }

    /// The preview, while one is open.
    pub fn preview_entity(&self) -> Option<&Entity<TrimPreview>> {
        self.preview.as_ref().map(|(preview, _)| preview)
    }

    /// Core's `replay_session()`. The clip comes with the snapshot; the replay's length holds
    /// still until a "Last" length takes a fresh copy.
    pub fn set_session(&mut self, session: ReplaySessionView, cx: &mut Context<Self>) {
        if !session.active && session.state == LoadState::Ready {
            self.forget_snapshot();
        }
        self.session = session;
        self.sync_preview(cx);
        self.want_snapshot(cx);
        cx.notify();
    }

    /// No timeline yet, and one is on its way.
    fn awaited(&self) -> bool {
        if self.clip.is_some() {
            return false;
        }
        if self.fetching {
            return true;
        }
        self.snapshot_error.is_none()
            && match self.session.state {
                LoadState::Loading => true,
                // Recorded already, and the snapshot about to be asked for.
                LoadState::Ready => {
                    self.session.active
                        && self.session.total_seconds > 0
                        && self.session_id.is_some()
                }
                LoadState::Failed { .. } => false,
            }
    }

    /// Times the wait on screen, and says once that it has gone on a while.
    fn watch_wait(&mut self, cx: &mut Context<Self>) -> bool {
        let waiting = self.awaited()
            || self
                .preview_entity()
                .is_some_and(|preview| preview.read(cx).loading());
        if !waiting {
            self.slow = false;
            self.slow_timer = None;
        } else if self.slow_timer.is_none() {
            self.slow_timer = Some(cx.spawn(async move |this, cx| {
                let after = Duration::from_millis(semaphore_core::model::REPLAY_SLOW_AFTER_MS);
                cx.background_executor().timer(after).await;
                this.update(cx, |trim, cx| {
                    trim.slow = true;
                    cx.notify();
                })
                .ok();
            }));
        }
        if let Some((preview, _)) = &self.preview {
            let slow = self.slow;
            preview.update(cx, |preview, cx| preview.set_slow(slow, cx));
        }
        waiting
    }

    /// A story's way in: the wait has gone on a while.
    #[cfg(feature = "stories")]
    pub(super) fn elapse_slow_wait(&mut self, cx: &mut Context<Self>) {
        self.slow = true;
        self.slow_timer = Some(Task::ready(()));
        cx.notify();
    }

    /// How much of the replay there is, in whole seconds; 0 while not known.
    fn held(&self) -> u32 {
        let shown = self
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.duration_seconds);
        shown.max(self.session.total_seconds)
    }

    /// The snapshot on screen is old enough to take anew.
    fn stale(&self, now: Instant) -> bool {
        self.snapshot.is_some()
            && self
                .taken_at
                .is_some_and(|at| now.saturating_duration_since(at) >= STALE_AFTER)
    }

    /// Refresh: ask for a snapshot of the buffer as it is now, and reopen the preview with it at
    /// the playhead.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.fetching && self.session.active {
            self.request_snapshot(cx);
        }
    }
}

/// A clip as core's trim, in milliseconds from the buffer's start.
fn trim_of(clip: &Clip) -> ReplayTrim {
    let (start_ms, end_ms) = clip.millis();
    ReplayTrim { start_ms, end_ms }
}

fn secs(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds.max(0.))
}
