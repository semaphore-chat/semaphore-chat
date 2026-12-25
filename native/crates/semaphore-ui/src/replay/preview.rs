//! The trim preview, after `TrimPreview.tsx`: the replay buffer's video, played through the
//! window's [`Players`], and the web's controls under it: jump to the selection's start, play or pause, play the
//! selection from its start, jump to its end (end less 1 s), Loop (off at first) and Refresh.
//!
//! - **Opens paused** at the selection's start, as the web seeks there once the snapshot opens.
//! - **The selection's end** is core's rule ([`selection_step`]): at each position while playing,
//!   within 0.1 s of the end, loop back to the start or pause.
//! - **States:** loading (a spinner on the black box), failed (the web's "Could not load the video
//!   preview. Please try again." and Retry), and a recording with no sound this player can decode
//!   (no audio track, or unsupported audio: only AAC-LC is decoded, docs/player.md): video only,
//!   said under the controls. A server that ignores `Range` is said instead, with no Retry: a
//!   fresh snapshot would be refused the same way.
//! - **Refresh** is the timeline's: a snapshot is fixed, so it asks for a fresh one and reopens
//!   here at the playhead. Retry asks for a fresh one too, and while it comes the spinner shows.
//! - **The source** is a snapshot of the buffer, one MP4 read in ranges
//!   (`PlaybackSource::ReplaySnapshot`).

use crate::kit::IconButtonVariant;
use crate::kit::{Alert, Button, ButtonSize, IconButton, MediaLoading, Severity, Variant, text};
use crate::panel::common::is_phone;
use crate::player::model::{NO_PARTIAL_TEXT, Phase};
use crate::player::{Playback, Players, WaitSpinner};
use crate::theme::SemTheme as _;
use crate::voice::frames::Fit;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::player::{
    PlaybackSource, PlayerError, SELECTION_END_SLACK, SelectionAction, selection_step,
};
use semaphore_design::LoungeIcon;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The web's error line.
pub const PREVIEW_ERROR: &str = "Could not load the video preview. Please try again.";
/// Under the controls when the preview has no sound this build plays.
pub const VIDEO_ONLY: &str = "Video only: the preview plays without sound.";
/// Jump to end lands this far before the selection's end.
const BEFORE_END: Duration = Duration::from_secs(1);

/// What the preview asks of the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewEvent {
    /// Refresh: the timeline asks for a fresh snapshot, then reopens the preview. Retry asks
    /// this too: a snapshot that failed is not opened again.
    Refresh,
}

/// How often a dragged handle seeks the preview.
pub const SCRUB_EVERY: Duration = Duration::from_millis(150);

pub struct TrimPreview {
    playback: Playback,
    /// `Core::replay_snapshot`'s id: its MP4, by range.
    snapshot_id: String,
    wait: WaitSpinner,
    /// Running while the drag's last seek is recent: the next waits for it.
    scrubbing: Option<Task<()>>,
    /// Where the drag has got to since, not yet asked of the player.
    scrub_to: Option<Duration>,
    /// A fresh snapshot is on its way: the spinner, whatever the player says.
    fetching: bool,
    /// The wait has gone on a while: the words say so (the trim keeps the time).
    slow: bool,
    /// Why the last snapshot couldn't be made (the server's words), shown as the failure.
    snapshot_error: Option<String>,
    start: Duration,
    end: Duration,
    looping: bool,
    /// A loop's seek back is on its way: positions at the end until it lands don't seek again.
    wrapping: bool,
    /// A pause was asked for and the player hasn't reported it yet: its position events still say
    /// playing, and looping on them would undo the pause.
    pause_asked: bool,
    _inbox: Task<()>,
}

impl EventEmitter<PreviewEvent> for TrimPreview {}

impl TrimPreview {
    /// Opens snapshot `snapshot_id` paused at `start`, the selection `start..end`.
    pub fn new(
        players: &Players,
        snapshot_id: impl Into<String>,
        start: Duration,
        end: Duration,
        cx: &mut Context<Self>,
    ) -> Self {
        let snapshot_id = snapshot_id.into();
        let mut playback = Playback::new(
            PlaybackSource::replay_snapshot(snapshot_id.clone(), start),
            players.opener(),
            Some(players.frames()),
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
            scrubbing: None,
            scrub_to: None,
            fetching: false,
            slow: false,
            snapshot_error: None,
            start,
            end,
            looping: false,
            wrapping: false,
            pause_asked: false,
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

    pub fn phase(&self) -> &Phase {
        &self.playback.phase
    }

    /// A fresh snapshot is on its way.
    pub fn set_fetching(&mut self, fetching: bool, cx: &mut Context<Self>) {
        self.fetching = fetching;
        if fetching {
            self.snapshot_error = None;
            self.playback.pause();
        }
        cx.notify();
    }

    /// The fresh snapshot couldn't be made: the failure, with `message`.
    pub fn set_snapshot_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.fetching = false;
        self.snapshot_error = Some(message);
        cx.notify();
    }

    /// A fresh snapshot came: play it from `at`, as the playhead was (paused unless playing).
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

    /// The playhead, on the buffer's timeline.
    pub fn position(&self) -> Duration {
        self.playback.position
    }

    pub fn looping(&self) -> bool {
        self.looping
    }

    /// A frame of the buffer is on the surface.
    pub fn has_frame(&self) -> bool {
        self.playback.has_frame()
    }

    /// The preview has a sound track this build decodes.
    pub fn has_audio(&self) -> bool {
        self.playback.has_audio
    }

    /// The selection, from the timeline's handles.
    pub fn set_selection(&mut self, start: Duration, end: Duration, cx: &mut Context<Self>) {
        self.start = start;
        self.end = end;
        cx.notify();
    }

    pub fn set_looping(&mut self, looping: bool, cx: &mut Context<Self>) {
        self.looping = looping;
        cx.notify();
    }

    /// Moves the playhead (a click on the timeline, a jump button).
    pub fn seek(&mut self, to: Duration, cx: &mut Context<Self>) {
        self.seek_now(to);
        self.commanded(cx);
    }

    /// Moves the playhead with a dragged handle: the player is asked at most every
    /// [`SCRUB_EVERY`], and always for where the drag ended.
    pub fn scrub(&mut self, to: Duration, cx: &mut Context<Self>) {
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
        self.scrubbing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SCRUB_EVERY).await;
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

    /// Seeks at once; a drag's seek still waiting is outdated.
    fn seek_now(&mut self, to: Duration) {
        self.scrub_to = None;
        self.playback.seek(to);
    }

    pub fn jump_to_start(&mut self, cx: &mut Context<Self>) {
        self.seek(self.start, cx);
    }

    /// End less a second, never before the start (the web's `handleJumpToEnd`).
    pub fn jump_to_end(&mut self, cx: &mut Context<Self>) {
        let to = self.end.saturating_sub(BEFORE_END).max(self.start);
        self.seek(to, cx);
    }

    /// Play or pause. Play at the selection's end starts it again, rather than stopping at once.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        match self.playback.phase {
            Phase::Playing | Phase::Buffering => {
                self.pause_asked = true;
                self.playback.pause();
            }
            Phase::Paused | Phase::Ended => {
                self.pause_asked = false;
                if self.playback.position + SELECTION_END_SLACK >= self.end {
                    self.seek_now(self.start);
                }
                self.playback.play();
            }
            Phase::Idle | Phase::Loading | Phase::Failed(_) => return,
        }
        self.commanded(cx);
    }

    /// From the selection's start.
    pub fn play_selection(&mut self, cx: &mut Context<Self>) {
        if !self.playback.phase.is_open() {
            return;
        }
        self.pause_asked = false;
        self.seek_now(self.start);
        self.playback.play();
        self.commanded(cx);
    }

    /// Opens the snapshot again at `at`; plays on if it was playing.
    pub fn reopen(&mut self, at: Duration, cx: &mut Context<Self>) {
        self.playback.autoplay = self.playback.phase.is_playing();
        self.playback.set_source(PlaybackSource::replay_snapshot(
            self.snapshot_id.clone(),
            at,
        ));
        self.wrapping = false;
        self.pause_asked = false;
        self.scrub_to = None;
        self.playback.open();
        self.commanded(cx);
    }

    /// Refresh's half here: the snapshot's new length, at the playhead.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let at = self.playback.position;
        self.reopen(at, cx);
    }

    /// After a failure: ask the timeline for a fresh snapshot, as the web does.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        cx.emit(PreviewEvent::Refresh);
    }

    fn commanded(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        cx.notify();
    }

    /// Takes the player's events, then applies the selection's end.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let changed = self.playback.drain();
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
        if position + SELECTION_END_SLACK < self.end {
            self.wrapping = false;
        }
        if self.playback.phase.is_playing() {
            if self.pause_asked {
                cx.notify();
                return;
            }
            match selection_step(position, self.start, self.end, self.looping) {
                Some(SelectionAction::SeekTo(start)) if !self.wrapping => {
                    self.wrapping = true;
                    self.seek_now(start);
                    // The player may have reached the end before the seek landed: play on.
                    self.playback.play();
                }
                Some(SelectionAction::Pause) => self.playback.pause(),
                _ => {}
            }
        } else if self.playback.phase == Phase::Ended
            && self.looping
            && !self.wrapping
            && !self.pause_asked
        {
            // The buffer ended before a position reached the selection's end (positions come
            // every 250 ms): the end all the same, and the player stopped there, so play on.
            self.wrapping = true;
            let start = self.start;
            self.seek_now(start);
            self.playback.play();
        }
        // The player says it isn't playing: the pause landed.
        if !self.playback.phase.is_playing() {
            self.pause_asked = false;
        }
        cx.notify();
    }

    fn controls(&self, phone: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let playing = self.playback.phase.is_playing();
        div()
            .id("trim-preview-controls")
            .test_support()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            // A phone fits the six in one row only this close.
            .gap(px(if phone { 0. } else { 8. }))
            .child(
                IconButton::new(
                    "trim-jump-start",
                    LoungeIcon::SkipBack,
                    "Jump to start of selection",
                )
                .small()
                .on_click(cx.listener(|view, _, _, cx| view.jump_to_start(cx)))
                .tip(Some("Jump to start")),
            )
            .child(
                if playing {
                    IconButton::new("trim-play", LoungeIcon::Pause, "Pause playback")
                } else {
                    IconButton::new("trim-play", LoungeIcon::Play, "Play video")
                }
                .small()
                .on_click(cx.listener(|view, _, _, cx| view.toggle(cx)))
                .tip(Some(if playing { "Pause" } else { "Play" })),
            )
            .child(
                IconButton::new(
                    "trim-play-selection",
                    LoungeIcon::RotateCcw,
                    "Play selection from start",
                )
                .variant(IconButtonVariant::Soft)
                .on_click(cx.listener(|view, _, _, cx| view.play_selection(cx)))
                .tip(Some("Play selection from start")),
            )
            .child(
                IconButton::new(
                    "trim-jump-end",
                    LoungeIcon::SkipForward,
                    "Jump to end of selection",
                )
                .small()
                .on_click(cx.listener(|view, _, _, cx| view.jump_to_end(cx)))
                .tip(Some("Jump to end")),
            )
            .child({
                let loop_button = Button::new(
                    "trim-loop",
                    if self.looping { "Loop ON" } else { "Loop OFF" },
                )
                .text()
                .size(ButtonSize::Sm)
                .on_click(cx.listener(|view, _, _, cx| {
                    let looping = !view.looping;
                    view.set_looping(looping, cx);
                }));
                div()
                    .mx(px(if phone { 4. } else { 8. }))
                    .child(if self.looping {
                        loop_button.primary()
                    } else {
                        loop_button.soft()
                    })
            })
            .child(
                IconButton::new("trim-refresh", LoungeIcon::RefreshCw, "Refresh preview")
                    .small()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Refresh))),
            )
    }

    fn stage(&self, phone: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frames = self.playback.frames().cloned();
        let key = self.playback.key();
        let radius = px(4.);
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
            .h(px(stage_height(phone, window)))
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

/// The height of the picture's box: as wide as the dialog, a third of the window tall (the
/// picture letterboxed in it), so the controls and the timeline stay on screen under it.
pub(super) fn stage_height(phone: bool, window: &Window) -> f32 {
    let viewport = f32::from(window.viewport_size().height);
    (viewport * if phone { 0.28 } else { 0.32 }).clamp(160., 420.)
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
        let phone = is_phone(window);
        let sem = cx.sem().clone();
        let video_only = self.playback.phase.is_open() && !self.playback.has_audio;
        div()
            .id("trim-preview")
            .test_support()
            .flex()
            .flex_col()
            .gap(px(12.))
            .mb(px(16.))
            .child(self.stage(phone, window, cx))
            .child(self.controls(phone, cx))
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
