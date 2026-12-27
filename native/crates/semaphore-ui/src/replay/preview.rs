//! The trimmer's picture: a snapshot of the replay, played through the window's [`Players`].
//! The controls, the drag on the picture and what lies over it are the trimmer's.
//!
//! - **Opens paused** where the clip starts.
//! - **Playing** stops at the moment it was given (the clip's end, or the replay's): positions
//!   come only every 250 ms, so a timer counts the time since the last one.
//! - **Looking around:** a drag asks the player at most every [`SCRUB_EVERY`]
//!   ([`SCRUB_EVERY_LOCAL`] for a recording on this computer), and always for where it ended.
//!   The engine shows the keyframe at once and the exact frame once nothing newer is asked, and
//!   of the seeks still waiting it runs only the last.
//! - **States:** loading (a spinner on the black box), failed ("Could not load the video
//!   preview. Please try again." and Retry), and a recording with no sound this player can
//!   decode (no audio track, or unsupported audio: only AAC-LC is decoded, docs/player.md):
//!   said under the picture. A server that ignores `Range` is said instead, with no Retry: a
//!   fresh snapshot would be refused the same way.
//! - **The source** is a snapshot of the buffer, one MP4 read in ranges
//!   (`PlaybackSource::ReplaySnapshot`).

use crate::kit::{Alert, Button, ButtonSize, MediaLoading, Severity, Variant, text};
use crate::player::model::{NO_PARTIAL_TEXT, Phase};
use crate::player::{Playback, Players, WaitSpinner};
use crate::theme::SemTheme as _;
use crate::voice::frames::Fit;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::player::{PlaybackSource, PlayerError};
use semaphore_design::LoungeIcon;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The web's error line.
pub const PREVIEW_ERROR: &str = "Could not load the video preview. Please try again.";
/// Under the controls when the preview has no sound this build plays.
pub const VIDEO_ONLY: &str = "Video only: the preview plays without sound.";

/// What the preview asks of the trimmer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewEvent {
    /// Retry: a snapshot that failed is not opened again, so the trimmer asks for a fresh one.
    Refresh,
}

/// How often a drag seeks a snapshot read from the server.
pub const SCRUB_EVERY: Duration = Duration::from_millis(150);
/// How often a drag seeks a recording on this computer.
pub const SCRUB_EVERY_LOCAL: Duration = Duration::from_millis(33);
/// Positions come every 250 ms: a stop further off than this waits for a later one, so a picture
/// that stands still is never stopped by the clock.
const NEAR_STOP: Duration = Duration::from_millis(500);
/// Positions this close to the stop count as at it.
const STOP_SLACK: Duration = Duration::from_millis(30);

pub struct TrimPreview {
    playback: Playback,
    /// `Core::replay_snapshot`'s id: its MP4, by range.
    snapshot_id: String,
    wait: WaitSpinner,
    scrub_every: Duration,
    /// Running while the drag's last seek is recent: the next waits for it.
    scrubbing: Option<Task<()>>,
    /// Where the drag has got to since, not yet asked of the player.
    scrub_to: Option<Duration>,
    /// A fresh snapshot is on its way: the spinner, whatever the player says.
    fetching: bool,
    /// The wait has gone on a while: the words say so.
    slow: bool,
    /// Why the last snapshot couldn't be made (the server's words), shown as the failure.
    snapshot_error: Option<String>,
    /// Play was asked for and nothing has stopped it.
    playing: bool,
    /// Where playing stops.
    stop: Duration,
    /// When the player last reported where it is, for the time since.
    reported: Option<(Duration, Instant)>,
    stopper: Option<Task<()>>,
    /// The picture's height, the trimmer's to say.
    height: f32,
    /// The surface of the picture before a reload, drawn until the new one has a frame.
    held: Option<String>,
    _inbox: Task<()>,
}

impl EventEmitter<PreviewEvent> for TrimPreview {}

impl TrimPreview {
    /// Opens snapshot `snapshot_id` paused at `start`.
    pub fn new(
        players: &Players,
        snapshot_id: impl Into<String>,
        start: Duration,
        cx: &mut Context<Self>,
    ) -> Self {
        let snapshot_id = snapshot_id.into();
        let mut playback = Playback::new(
            PlaybackSource::replay_snapshot(snapshot_id.clone(), start),
            players.opener(),
            Some(players.video()),
        );
        playback.autoplay = false;
        let inbox = playback.inbox.clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                inbox.next().await;
                if this.update(cx, |view, cx| view.sync(cx)).is_err() {
                    return;
                }
            }
        });
        playback.open();
        let mut preview = Self {
            playback,
            snapshot_id,
            wait: WaitSpinner::default(),
            scrub_every: SCRUB_EVERY,
            scrubbing: None,
            scrub_to: None,
            fetching: false,
            slow: false,
            snapshot_error: None,
            playing: false,
            stop: Duration::MAX,
            reported: None,
            stopper: None,
            height: 200.,
            held: None,
            _inbox: task,
        };
        preview.sync(cx);
        preview
    }

    /// A story's way in: the wait for a seek's spinner is over.
    #[cfg(feature = "stories")]
    pub(super) fn elapse_spinner_wait(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        self.wait.elapse();
        cx.notify();
    }

    /// Its loading view is up.
    pub fn loading(&self) -> bool {
        self.failure().is_none()
            && (self.held.is_none() || self.fetching)
            && (self.fetching
                || self.wait.shown(&self.playback)
                || matches!(
                    self.playback.phase,
                    Phase::Idle | Phase::Loading | Phase::Buffering
                ))
    }

    pub(super) fn set_slow(&mut self, slow: bool, cx: &mut Context<Self>) {
        if self.slow != slow {
            self.slow = slow;
            cx.notify();
        }
    }

    pub(super) fn set_height(&mut self, height: f32, cx: &mut Context<Self>) {
        if self.height != height {
            self.height = height;
            cx.notify();
        }
    }

    pub(super) fn set_scrub_every(&mut self, every: Duration) {
        self.scrub_every = every;
    }

    pub fn phase(&self) -> &Phase {
        &self.playback.phase
    }

    /// A fresh snapshot is on its way.
    pub fn set_fetching(&mut self, fetching: bool, cx: &mut Context<Self>) {
        self.fetching = fetching;
        if fetching {
            self.snapshot_error = None;
            self.pause(cx);
        }
        cx.notify();
    }

    /// The fresh snapshot couldn't be made: the failure, with `message`.
    pub fn set_snapshot_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.fetching = false;
        self.snapshot_error = Some(message);
        cx.notify();
    }

    /// A fresh snapshot came: show it at `at`.
    pub fn set_snapshot(&mut self, snapshot_id: String, at: Duration, cx: &mut Context<Self>) {
        self.fetching = false;
        self.snapshot_error = None;
        self.snapshot_id = snapshot_id;
        self.playback.phase = Phase::Idle;
        self.reopen(at, cx);
    }

    /// Failed: the player's error, or the snapshot's.
    pub fn failure(&self) -> Option<&str> {
        if self.fetching {
            return None;
        }
        match (&self.snapshot_error, &self.playback.phase) {
            (Some(message), _) => Some(message),
            (None, Phase::Failed(PlayerError::NoPartialDownloads)) => Some(NO_PARTIAL_TEXT),
            (None, Phase::Failed(_)) => Some(PREVIEW_ERROR),
            _ => None,
        }
    }

    /// The playhead as the player last had it, on the buffer's timeline.
    pub fn position(&self) -> Duration {
        self.playback.position
    }

    /// The playhead now: while playing, the time since the last report added.
    pub fn position_now(&self, now: Instant) -> Duration {
        match self.reported {
            Some((at, then)) if self.playing && self.playback.phase == Phase::Playing => {
                (at + now.saturating_duration_since(then).min(NEAR_STOP)).min(self.stop)
            }
            _ => self.playback.position,
        }
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// A frame of the buffer is on the surface.
    pub fn has_frame(&self) -> bool {
        self.playback.has_frame()
    }

    /// The preview has a sound track this build decodes.
    pub fn has_audio(&self) -> bool {
        self.playback.has_audio
    }

    /// Moves the playhead at once (a press).
    pub fn seek(&mut self, to: Duration, cx: &mut Context<Self>) {
        self.scrub_to = None;
        self.playback.seek(to);
        self.reported = None;
        self.commanded(cx);
    }

    /// Moves the playhead with a drag: the player is asked at most every [`SCRUB_EVERY`] (or the
    /// local one's), and always for where the drag ended.
    pub fn scrub(&mut self, to: Duration, cx: &mut Context<Self>) {
        self.reported = None;
        if self.scrubbing.is_some() {
            self.scrub_to = Some(to);
            self.playback.position = to;
        } else {
            self.playback.seek(to);
            self.hold_scrub(cx);
        }
        self.commanded(cx);
    }

    fn hold_scrub(&mut self, cx: &mut Context<Self>) {
        let every = self.scrub_every;
        self.scrubbing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(every).await;
            this.update(cx, |view, cx| {
                view.scrubbing = None;
                if let Some(to) = view.scrub_to.take() {
                    view.playback.seek(to);
                    view.hold_scrub(cx);
                    view.commanded(cx);
                }
            })
            .ok();
        }));
    }

    /// Plays from where the playhead is and stops at `stop`. `false` when nothing is open to
    /// play.
    pub fn play_until(&mut self, stop: Duration, cx: &mut Context<Self>) -> bool {
        if !matches!(
            self.playback.phase,
            Phase::Playing | Phase::Buffering | Phase::Paused | Phase::Ended
        ) {
            return false;
        }
        // A look still waiting is where to play from.
        if let Some(to) = self.scrub_to.take() {
            self.playback.seek(to);
        }
        self.playing = true;
        self.stop = stop;
        self.reported = None;
        self.playback.play();
        self.commanded(cx);
        true
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.playing) {
            return;
        }
        self.playback.position = self.playback.position.min(self.stop);
        self.stopper = None;
        self.reported = None;
        self.playback.pause();
        self.commanded(cx);
    }

    /// The stop is reached: pause there.
    fn stop_here(&mut self, cx: &mut Context<Self>) {
        let stop = self.stop;
        self.pause(cx);
        self.playback.seek(stop);
        self.commanded(cx);
    }

    /// Opens the snapshot again at `at`, paused.
    pub fn reopen(&mut self, at: Duration, cx: &mut Context<Self>) {
        self.playback.autoplay = false;
        self.playback.set_source(PlaybackSource::replay_snapshot(
            self.snapshot_id.clone(),
            at,
        ));
        self.playing = false;
        self.stopper = None;
        self.scrub_to = None;
        self.reported = None;
        self.playback.open();
        self.commanded(cx);
    }

    /// Opens snapshot `snapshot_id` in place of this one, at the same moment, playing or paused
    /// as it was. The picture stays until the new one has its frame.
    pub fn reload(&mut self, snapshot_id: String, cx: &mut Context<Self>) {
        let at = self
            .scrub_to
            .take()
            .unwrap_or_else(|| self.position_now(cx.background_executor().now()));
        if self.playback.has_frame() {
            // One still held is older: this one has a picture of its own.
            self.drop_held();
            self.held = Some(self.playback.key());
        }
        self.snapshot_id = snapshot_id;
        self.playback.autoplay = self.playing;
        self.playback.set_source(PlaybackSource::replay_snapshot(
            self.snapshot_id.clone(),
            at,
        ));
        self.playback.open();
        self.playback.autoplay = false;
        self.stopper = None;
        self.reported = None;
        self.commanded(cx);
    }

    fn drop_held(&mut self) {
        if let Some(key) = self.held.take()
            && let Some(frames) = self.playback.frames()
        {
            frames.end(&key);
        }
    }

    /// After a failure: ask the trimmer for a fresh snapshot.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        cx.emit(PreviewEvent::Refresh);
    }

    fn commanded(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        cx.notify();
    }

    /// Takes the player's events, then applies the stop.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let before = self.playback.position;
        let changed = self.playback.drain();
        if self.held.is_some() && self.playback.has_frame() {
            self.drop_held();
        }
        self.wait
            .update(self.playback.seeking, |view: &mut Self| &mut view.wait, cx);
        if !changed {
            return;
        }
        // An older seek's landing doesn't pull the playhead back from where the drag is.
        if let Some(to) = self.scrub_to {
            self.playback.position = to;
        }
        let position = self.playback.position;
        if self.playing {
            match self.playback.phase {
                Phase::Ended | Phase::Failed(_) => {
                    self.playing = false;
                    self.stopper = None;
                }
                Phase::Playing if position + STOP_SLACK >= self.stop => {
                    return self.stop_here(cx);
                }
                Phase::Playing if position != before || self.reported.is_none() => {
                    let now = cx.background_executor().now();
                    self.reported = Some((position, now));
                    let left = self.stop.saturating_sub(position);
                    self.stopper = (left <= NEAR_STOP).then(|| {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(left).await;
                            this.update(cx, |view, cx| view.stop_here(cx)).ok();
                        })
                    });
                }
                Phase::Buffering => {
                    self.reported = None;
                    self.stopper = None;
                }
                _ => {}
            }
        }
        cx.notify();
    }

    fn stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let frames = self.playback.frames().cloned();
        let key = match &self.held {
            Some(held) if !self.playback.has_frame() => held.clone(),
            _ => self.playback.key(),
        };
        let radius = px(10.);
        let picture = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                if let Some(frames) = &frames {
                    frames.paint(&key, bounds, radius, Fit::Contain, window, cx);
                }
            },
        )
        .absolute()
        .size_full();
        let failure = self.failure().map(str::to_owned);
        // Asking again could help, except with a server that can't send the file in ranges.
        let retry = self.snapshot_error.is_some()
            || self.playback.phase != Phase::Failed(PlayerError::NoPartialDownloads);
        let loading = self.loading();
        div()
            .id("trim-preview-video")
            .test_support()
            .role(Role::Group)
            .aria_label("Replay buffer preview")
            .relative()
            .w_full()
            .h(px(self.height))
            .rounded(radius)
            .overflow_hidden()
            .bg(black())
            .child(picture)
            .when(loading, |el| {
                el.child(loading_view("trim-preview-loading", self.slow).radius(radius))
            })
            .when_some(failure, |el, failure| {
                el.child(
                    div()
                        .id("trim-preview-error")
                        .test_support()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .m(px(8.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().min_w(px(200.)).child(Alert::new(
                            "replay-preview-alert",
                            Severity::Danger,
                            failure,
                        )))
                        .when(retry, |row| {
                            row.child(
                                Button::new("trim-preview-retry", "Retry")
                                    .primary()
                                    .size(ButtonSize::Sm)
                                    .start_icon(LoungeIcon::RefreshCw)
                                    .on_click(cx.listener(|view, _, _, cx| view.retry(cx))),
                            )
                        }),
                )
            })
    }
}

/// The words of the trim's wait.
pub(super) fn loading_words(slow: bool) -> &'static str {
    if slow {
        semaphore_core::model::REPLAY_SLOW_MESSAGE
    } else {
        semaphore_core::model::REPLAY_LOADING_MESSAGE
    }
}

/// The loading view over the picture's box. The trim announces it, once, for the box before the
/// player and the player's alike.
pub(super) fn loading_view(id: &'static str, slow: bool) -> MediaLoading {
    MediaLoading::new(id, loading_words(slow)).silent()
}

impl Drop for TrimPreview {
    fn drop(&mut self) {
        self.drop_held();
    }
}

impl Render for TrimPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Frames write their textures off-thread; while video plays, draw every frame.
        let animating = self.playback.phase == Phase::Playing && self.playback.has_video;
        self.playback
            .inbox
            .animating
            .store(animating, Ordering::Release);
        if animating {
            window.request_animation_frame();
        }
        let sem = cx.sem().clone();
        let video_only = self.playback.phase.is_open() && !self.playback.has_audio;
        div()
            .id("trim-preview")
            .test_support()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.stage(cx))
            .when(video_only, |el| {
                el.child(
                    div()
                        .id("trim-preview-video-only")
                        .test_support()
                        .flex()
                        .justify_center()
                        .text_color(sem.role.text_secondary)
                        .child(text(Variant::Caption, VIDEO_ONLY)),
                )
            })
    }
}
