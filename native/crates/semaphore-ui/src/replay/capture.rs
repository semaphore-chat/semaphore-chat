//! The capture dialog, after `CaptureReplayModal.tsx`: how much (a preset or a custom trim),
//! where it goes (library, a channel, a DM, or a download only), and the buffer's state.
//!
//! A passthrough recording's clip is made after the request returns (`capture-async`): the
//! dialog then says so ([`CaptureReplayDialog::set_processing`]) until the clip's ready or failed
//! event, and Cancel closes it while the clip is still made (the owner says when it's saved).

use super::model::{self, BufferStatus, Choices, DEFAULT_PRESET, PRESETS};
use super::picker::{Picker, confirmed};
use super::trim::{TrimEvent, TrimTimeline};
use super::{CaptureEvent, CaptureTarget, DestinationKind};
use crate::kit::{Alert, Button, Dialog, Radio, Severity, Spinner, Variant, text};
use crate::panel::common::is_phone;
use crate::theme::SemTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    CaptureRequest, ClipDestination, LoadState, ReplayMinutes, ReplaySessionView, ReplayState,
};
use semaphore_design::LoungeIcon;
use std::time::{Duration, Instant};

/// After a capture found its snapshot expired or of an earlier share, and a fresh one was asked.
pub const SNAPSHOT_RENEWED: &str =
    "The replay preview was out of date, so it was made again. Check the trim and capture again.";

/// While a queued clip is made, as the web's snackbar says it.
pub const PROCESSING: &str = "Making your clip. We'll let you know when it's saved.";

pub struct CaptureReplayDialog {
    state: ReplayState,
    session: ReplaySessionView,
    minutes: ReplayMinutes,
    trim_on: bool,
    trim: Entity<TrimTimeline>,
    target: CaptureTarget,
    channels: Picker,
    dms: Picker,
    busy: bool,
    /// A queued clip is being made: the dialog waits for its event.
    processing: bool,
    failed: Option<String>,
    /// Said, not failed: the snapshot was made again ([`SNAPSHOT_RENEWED`]).
    notice: Option<String>,
    /// The share is VP8, so the server can't replay it without an encode: why it wasn't H.264.
    screen_note: Option<String>,
    /// A replay request got a busy (503) answer: the server's words while core waits to retry.
    busy_note: Option<String>,
    /// The buffered seconds the session view last gave and when: the status line counts from them.
    buffered: Option<(u32, Instant)>,
    /// Ticks the status line once a second while recording.
    ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CaptureEvent> for CaptureReplayDialog {}

impl CaptureReplayDialog {
    /// A fresh dialog: 5 minutes to the library, as the web opens it. Make one per opening.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let trim = cx.new(TrimTimeline::new);
        let channels = Picker::new(window, cx);
        let dms = Picker::new(window, cx);
        let subscriptions = vec![
            cx.subscribe(&trim, |_, _, event: &TrimEvent, cx| match event {
                TrimEvent::Changed(_) => cx.notify(),
                TrimEvent::Retry => cx.emit(CaptureEvent::Retry),
                TrimEvent::NeedSnapshot(generation) => {
                    cx.emit(CaptureEvent::NeedSnapshot(*generation))
                }
            }),
            cx.subscribe(&channels.state, |dialog, _, event, cx| {
                if confirmed(&mut dialog.channels, event, cx) {
                    dialog.failed = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&dms.state, |dialog, _, event, cx| {
                if confirmed(&mut dialog.dms, event, cx) {
                    dialog.failed = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            state: ReplayState::Off,
            session: ReplaySessionView::default(),
            minutes: DEFAULT_PRESET,
            trim_on: false,
            trim,
            target: CaptureTarget::Library,
            channels,
            dms,
            busy: false,
            processing: false,
            failed: None,
            notice: None,
            screen_note: None,
            busy_note: None,
            buffered: None,
            ticker: None,
            _subscriptions: subscriptions,
        }
    }

    /// `VoiceView::replay` and `Core::replay_session()`, whenever either changes.
    pub fn set_state(
        &mut self,
        state: ReplayState,
        session: ReplaySessionView,
        cx: &mut Context<Self>,
    ) {
        let session_id = match &state {
            ReplayState::Recording { session_id } => Some(session_id.clone()),
            _ => None,
        };
        let now = cx.background_executor().now();
        self.state = state;
        self.session = session.clone();
        self.buffered = match &self.state {
            ReplayState::Recording { .. }
                if self.session.state == LoadState::Ready && self.session.total_seconds > 0 =>
            {
                match self.buffered {
                    Some((seconds, at)) if seconds == self.session.total_seconds => {
                        Some((seconds, at))
                    }
                    _ => Some((self.session.total_seconds, now)),
                }
            }
            _ => None,
        };
        self.trim.update(cx, |trim, cx| {
            trim.set_session(session, cx);
            trim.set_session_id(session_id, cx);
        });
        self.tick(cx);
        cx.notify();
    }

    /// The current community's text channels, as `#name`; `None` while they load.
    pub fn set_channels(&mut self, choices: Choices, window: &mut Window, cx: &mut Context<Self>) {
        self.channels.set(choices, window, cx);
        cx.notify();
    }

    /// My DM conversations, named by their members; `None` while they load.
    pub fn set_dms(&mut self, choices: Choices, window: &mut Window, cx: &mut Context<Self>) {
        self.dms.set(choices, window, cx);
        cx.notify();
    }

    /// A capture or download is on its way: the controls wait.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    /// Why the last capture failed, shown above the actions; `None` clears it.
    pub fn set_failed(&mut self, message: Option<String>, cx: &mut Context<Self>) {
        self.failed = message;
        cx.notify();
    }

    /// The share went out as VP8 rather than H.264, so replay can't copy it: the reason from
    /// `ShareVp8Reason::replay_note`, or `None` when it is H.264 or no share is running.
    pub fn set_screen_replay_note(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        self.screen_note = note;
        cx.notify();
    }

    /// Core got the server's busy (503) answer and is waiting to try once more.
    pub fn set_replay_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy_note = busy.then(|| semaphore_core::model::REPLAY_BUSY_MESSAGE.to_owned());
        cx.notify();
    }

    /// A queued clip (`Core::queue_replay_capture`) is being made: the dialog says so and waits;
    /// `false` when its failure came back (with `set_failed`).
    pub fn set_processing(&mut self, processing: bool, cx: &mut Context<Self>) {
        self.processing = processing;
        if processing {
            self.busy = false;
            self.failed = None;
        }
        cx.notify();
    }

    pub fn processing(&self) -> bool {
        self.processing
    }

    /// The trim's snapshot came, or failed (`CaptureEvent::NeedSnapshot` of `generation`).
    pub fn set_snapshot(
        &mut self,
        generation: u64,
        result: Result<semaphore_core::model::ReplaySnapshotResult, String>,
        cx: &mut Context<Self>,
    ) {
        self.trim
            .update(cx, |trim, cx| trim.set_snapshot(generation, result, cx));
    }

    /// The capture found its snapshot gone (`QueuedCapture::SnapshotGone`): the trim takes a fresh
    /// one, and the dialog says to capture again.
    pub fn snapshot_gone(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        self.failed = None;
        self.notice = Some(SNAPSHOT_RENEWED.to_owned());
        self.trim.update(cx, |trim, cx| trim.renew_snapshot(cx));
        cx.notify();
    }

    /// The controls wait: a capture on its way or a clip being made.
    fn waiting(&self) -> bool {
        self.busy || self.processing
    }

    pub fn trim(&self) -> &Entity<TrimTimeline> {
        &self.trim
    }

    pub fn status(&self, cx: &App) -> BufferStatus {
        let elapsed = self.buffered.map_or(Duration::ZERO, |(_, at)| {
            cx.background_executor().now().saturating_duration_since(at)
        });
        model::buffer_status(&self.state, &self.session, elapsed)
    }

    /// Whether the status line counts up: recording, with a known buffer length above zero.
    fn counting(&self) -> bool {
        matches!(self.state, ReplayState::Recording { .. })
            && self.session.state == LoadState::Ready
            && self.session.total_seconds > 0
    }

    /// Re-renders once a second while the line counts: a new server value resets the base.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() || !self.counting() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let going = this.update(cx, |dialog, cx| {
                    cx.notify();
                    dialog.counting()
                });
                if !matches!(going, Ok(true)) {
                    this.update(cx, |dialog, _| dialog.ticker = None).ok();
                    break;
                }
            }
        }));
    }

    pub fn set_minutes(&mut self, minutes: ReplayMinutes, cx: &mut Context<Self>) {
        self.minutes = minutes;
        self.set_trim_on(false, cx);
    }

    pub fn set_trim_on(&mut self, on: bool, cx: &mut Context<Self>) {
        self.trim_on = on;
        self.trim.update(cx, |trim, cx| trim.set_shown(on, cx));
        cx.notify();
    }

    /// The window's players, for the trim's preview (`None`: a build without them).
    pub fn set_players(&mut self, players: Option<crate::player::Players>, cx: &mut Context<Self>) {
        self.trim
            .update(cx, |trim, cx| trim.set_players(players, cx));
    }

    /// Picks where the clip goes. The first pick of a channel or DM asks the owner for the list.
    pub fn set_target(&mut self, target: CaptureTarget, cx: &mut Context<Self>) {
        if self.target == target {
            return;
        }
        self.target = target;
        self.failed = None;
        match target {
            CaptureTarget::Channel if self.channels.choices.is_none() => {
                cx.emit(CaptureEvent::NeedDestinations(DestinationKind::Channel))
            }
            CaptureTarget::Dm if self.dms.choices.is_none() => {
                cx.emit(CaptureEvent::NeedDestinations(DestinationKind::Dm))
            }
            _ => {}
        }
        cx.notify();
    }

    /// Picks a channel or DM by id (stories and tests).
    pub fn pick(&mut self, target: CaptureTarget, id: &str, window: &mut Window, cx: &mut App) {
        match target {
            CaptureTarget::Channel => self.channels.pick(id, window, cx),
            CaptureTarget::Dm => self.dms.pick(id, window, cx),
            _ => {}
        }
    }

    /// Capture: what the choices ask for, or why not.
    pub fn capture(&mut self, cx: &mut Context<Self>) {
        if self.waiting() || !self.status(cx).can_capture() {
            return;
        }
        self.notice = None;
        let destination = match self.target {
            CaptureTarget::Download => {
                let trim = if self.trim_on {
                    // The stream endpoint cuts the same range a capture would.
                    let trim = self.trim.read(cx).range().map(|range| range.trim());
                    if trim.is_none() {
                        return self.refuse("There's nothing to trim yet", cx);
                    }
                    trim
                } else {
                    None
                };
                cx.emit(CaptureEvent::DownloadOnly {
                    minutes: self.minutes,
                    trim,
                });
                return;
            }
            CaptureTarget::Library => ClipDestination::Library,
            CaptureTarget::Channel => match &self.channels.picked {
                Some(channel_id) => ClipDestination::Channel {
                    channel_id: channel_id.clone(),
                },
                None => return self.refuse("Please select a channel", cx),
            },
            CaptureTarget::Dm => match &self.dms.picked {
                Some(dm_group_id) => ClipDestination::Dm {
                    dm_group_id: dm_group_id.clone(),
                },
                None => return self.refuse("Please select a DM conversation", cx),
            },
        };
        let (trim, snapshot_id) = if self.trim_on {
            let timeline = self.trim.read(cx);
            if timeline.snapshot_mode() && timeline.snapshot_id().is_none() {
                return self.refuse("The replay preview is still loading", cx);
            }
            match timeline.range() {
                // A snapshot's range counts from the snapshot's start: its id goes with it.
                Some(range) => (
                    Some(range.trim()),
                    timeline.snapshot_id().map(str::to_owned),
                ),
                None => return self.refuse("There's nothing to trim yet", cx),
            }
        } else {
            (None, None)
        };
        cx.emit(CaptureEvent::Capture(CaptureRequest {
            minutes: self.minutes,
            trim,
            destination,
            snapshot_id,
        }));
    }

    fn refuse(&mut self, message: &str, cx: &mut Context<Self>) {
        self.failed = Some(message.to_owned());
        cx.notify();
    }

    fn presets(&self, phone: bool, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem();
        let columns = if phone { 2 } else { 4 };
        let tile = |minutes: ReplayMinutes| {
            let selected = !self.trim_on && self.minutes == minutes;
            let (bg, border, fg) = if selected {
                (sem.role.accent, sem.role.accent, sem.role.on_accent)
            } else {
                (transparent_black(), sem.role.hairline, sem.role.accent)
            };
            div()
                .id(SharedString::from(format!(
                    "capture-preset-{}",
                    minutes.minutes()
                )))
                .test_support()
                .role(Role::RadioButton)
                .aria_label(SharedString::from(model::preset_label(minutes)))
                .aria_selected(selected)
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_center()
                .py(px(if phone { 10. } else { 14. }))
                .rounded(px(4.))
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_color(fg)
                .when(!self.waiting(), |tile| {
                    tile.cursor_pointer()
                        .hover(|style| {
                            style.bg(if selected {
                                bg
                            } else {
                                sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER)
                            })
                        })
                        .on_click(
                            cx.listener(move |dialog, _, _, cx| dialog.set_minutes(minutes, cx)),
                        )
                })
                .child(text(
                    if phone { Variant::Body1 } else { Variant::H6 },
                    model::preset_label(minutes),
                ))
                .child(text(Variant::Caption, model::preset_size(minutes)).mt(px(2.)))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(PRESETS.chunks(columns).map(|row| {
                div()
                    .flex()
                    .gap(px(8.))
                    .children(row.iter().map(|minutes| tile(*minutes)))
            }))
    }

    fn target_row(
        &self,
        target: CaptureTarget,
        title: &'static str,
        caption: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        div().flex().flex_col().child(
            Radio::new(
                SharedString::from(format!("capture-target-{}", target.key())),
                title,
                self.target == target,
            )
            .description(caption)
            .disabled(self.waiting())
            .on_select({
                let view = cx.weak_entity();
                move |_, cx| {
                    view.update(cx, |dialog, cx| dialog.set_target(target, cx))
                        .ok();
                }
            }),
        )
    }

    fn status_line(&self, cx: &App) -> Option<AnyElement> {
        let status = self.status(cx);
        // With the trim open, the timeline says it's warming up or not recording itself.
        if self.trim_on && matches!(status, BufferStatus::WarmingUp | BufferStatus::NotRecording) {
            return None;
        }
        let line = status.line();
        Some(match status {
            BufferStatus::Recording { .. } => {
                let sem = cx.sem();
                div()
                    .id("capture-status")
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(8.)).rounded_full().bg(sem.role.positive))
                    .child(text(Variant::Body2, line).text_color(sem.role.text_secondary))
                    .into_any_element()
            }
            BufferStatus::Failed { .. } | BufferStatus::CantRecord { .. } => {
                Alert::new("replay-capture-alert-1", Severity::Danger, line).into_any_element()
            }
            BufferStatus::WarmingUp | BufferStatus::Starting => {
                Alert::new("replay-capture-alert-2", Severity::Info, line).into_any_element()
            }
            BufferStatus::NotRecording => {
                Alert::new("replay-capture-alert-3", Severity::Warning, line).into_any_element()
            }
        })
    }
}

impl CaptureTarget {
    fn key(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::Channel => "channel",
            Self::Dm => "dm",
            Self::Download => "download",
        }
    }
}

impl Render for CaptureReplayDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phone = is_phone(window);
        let viewport = window.viewport_size();
        let width = if phone {
            f32::from(viewport.width)
        } else if self.trim_on {
            (f32::from(viewport.width) * 0.9).min(1000.)
        } else {
            600.
        };
        let body_max = (f32::from(viewport.height) - 200.).max(240.);
        let sem = cx.sem().clone();
        let can_capture = self.status(cx).can_capture();
        let view = cx.weak_entity();
        let close = {
            let view = view.clone();
            move |cx: &mut App| {
                view.update(cx, |_, cx| cx.emit(CaptureEvent::Close)).ok();
            }
        };
        let heading = |line: &'static str| {
            text(Variant::Body2, line)
                .text_color(sem.role.text_secondary)
                .mb(px(8.))
        };
        let trim_button = Button::new(
            "capture-trim",
            if self.trim_on {
                "Custom Trim (Active)"
            } else {
                "Custom Trim"
            },
        )
        .text()
        .start_icon(LoungeIcon::Scissors)
        .full_width()
        .disabled(self.waiting())
        .on_click(cx.listener(|dialog, _, _, cx| {
            let on = !dialog.trim_on;
            dialog.set_trim_on(on, cx);
        }));
        let trim_button = if self.trim_on {
            trim_button.primary()
        } else {
            trim_button.soft()
        };
        let picker = match self.target {
            CaptureTarget::Channel => Some(self.channels.field(
                "capture-channel",
                "Select Channel",
                "This community has no text channels.",
                self.waiting(),
                cx,
            )),
            CaptureTarget::Dm => Some(self.dms.field(
                "capture-dm",
                "Select DM",
                "You have no conversations yet.",
                self.waiting(),
                cx,
            )),
            _ => None,
        };
        let note = (!self.trim_on).then(|| {
            div()
                .mt(px(16.))
                .p(px(16.))
                .rounded(px(4.))
                .bg(sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER))
                .child(
                    text(
                        Variant::Body2,
                        format!(
                            "Note: The replay will be captured from your current screen share \
                             buffer. Make sure you've been sharing your screen for at least {} \
                             to capture the full duration.",
                            model::preset_label(self.minutes)
                        ),
                    )
                    .text_color(sem.role.text_secondary),
                )
        });
        let body = div()
            .id("capture-body")
            .test_support()
            .flex()
            .flex_col()
            .pt(px(8.))
            .max_h(px(body_max))
            .overflow_y_scroll()
            .children(
                self.status_line(cx)
                    .map(|line| div().mb(px(16.)).child(line)),
            )
            .when(self.processing, |body| {
                body.child(
                    div()
                        .id("capture-processing")
                        .test_support()
                        .mb(px(16.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(Spinner::new("capture-processing-spinner"))
                        .child(div().flex_1().min_w_0().child(
                            text(Variant::Body2, PROCESSING).text_color(sem.role.text_secondary),
                        )),
                )
            })
            .child(heading("How much time would you like to capture?"))
            .child(self.presets(phone, cx))
            .child(div().mt(px(8.)).child(trim_button))
            .when(self.trim_on, |body| {
                body.child(div().mt(px(16.)).child(self.trim.clone()))
            })
            .child(
                div()
                    .mt(px(24.))
                    .child(heading("What would you like to do with the clip?")),
            )
            .child(self.target_row(
                CaptureTarget::Library,
                "Save to my library",
                "Access later from your profile",
                cx,
            ))
            .child(self.target_row(
                CaptureTarget::Channel,
                "Share to channel",
                "Post in a channel and save to your library",
                cx,
            ))
            .child(self.target_row(
                CaptureTarget::Dm,
                "Share to DM",
                "Send to a conversation and save to your library",
                cx,
            ))
            .child(self.target_row(
                CaptureTarget::Download,
                "Download only",
                "Download to your device without saving to server",
                cx,
            ))
            .children(picker.map(|picker| div().mt(px(12.)).child(picker)))
            .children(note)
            .children(self.notice.clone().map(|message| {
                div()
                    .id("capture-notice")
                    .test_support()
                    .mt(px(16.))
                    .child(Alert::new(
                        "replay-capture-alert-5",
                        Severity::Info,
                        message,
                    ))
            }))
            .children(self.screen_note.clone().map(|message| {
                div()
                    .id("capture-screen-note")
                    .test_support()
                    .mt(px(16.))
                    .child(Alert::new("replay-capture-vp8", Severity::Info, message))
            }))
            .children(self.busy_note.clone().map(|message| {
                div()
                    .id("capture-busy-note")
                    .test_support()
                    .mt(px(16.))
                    .child(Alert::new("replay-capture-busy", Severity::Info, message))
            }))
            .children(self.failed.clone().map(|message| {
                div().mt(px(16.)).child(Alert::new(
                    "replay-capture-alert-4",
                    Severity::Danger,
                    message,
                ))
            }));
        let label = match (self.busy, self.target) {
            _ if self.processing => "Making clip...",
            (true, CaptureTarget::Download) => "Downloading...",
            (true, _) => "Capturing...",
            _ => "Capture",
        };
        Dialog::new("capture-replay-dialog", "Capture Replay")
            .width(width)
            .on_close({
                let close = close.clone();
                move |_, cx| close(cx)
            })
            .body(body)
            .action(
                Button::new("capture-cancel", "Cancel")
                    .ghost()
                    .disabled(self.busy)
                    .on_click(move |_, _, cx| close(cx)),
            )
            .action(
                // The actions row is padded 8 px, the body 24: on desktop the button ends where
                // the body does instead of past it (a phone keeps the row's own edge).
                div().when(!phone, |end| end.mr(px(16.))).child(
                    Button::new("capture-go", label)
                        .primary()
                        .start_icon(LoungeIcon::Video)
                        .disabled(!can_capture)
                        .loading(self.waiting())
                        .on_click(move |_, _, cx| {
                            view.update(cx, |dialog, cx| dialog.capture(cx)).ok();
                        }),
                ),
            )
    }
}
