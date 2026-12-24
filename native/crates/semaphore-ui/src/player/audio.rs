//! The audio attachment: one compact card with the file's name and size, play or pause, the
//! scrubber, the time and the volume, and the same states as the video player.

use super::PlayerViewEvent;
use super::controls::{self, Ink, PlayerView, Scrub, SpeedMenu};
use super::model::{self, Failure, KeyCommand, MainButton, Phase};
use super::session::{Playback, PlayerOpener};
use crate::kit::{Button, Icon, IconButton, Spinner, Variant, text};
use crate::theme::SemTheme as _;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::player::AttachmentSource;
use semaphore_design::LoungeIcon;
use std::rc::Rc;

/// Narrower windows drop the volume slider.
const PHONE_WIDTH: f32 = 600.;

pub struct AudioPlayer {
    source: AttachmentSource,
    playback: Playback,
    scrub: Scrub,
    speed: SpeedMenu,
    focus: FocusHandle,
    /// The speed menu went with a failure: focus the player at the next frame.
    refocus: bool,
    volume: Entity<SliderState>,
    /// Drawn in an attachment tile, which shows the file's name: only the controls, no card.
    in_tile: bool,
    _inbox: Task<()>,
    _volume_events: Subscription,
}

impl EventEmitter<PlayerViewEvent> for AudioPlayer {}

impl AudioPlayer {
    /// Draws only the controls, for a kit `AttachmentTile` that shows the name and size.
    pub fn set_in_tile(&mut self, in_tile: bool) {
        self.in_tile = in_tile;
    }

    /// A row for `source`, opened through `opener` on the first play (with no surface).
    pub fn new(
        source: AttachmentSource,
        opener: Rc<dyn PlayerOpener>,
        cx: &mut Context<Self>,
    ) -> Self {
        let playback = Playback::new(source.clone().into(), opener, None);
        let inbox = playback.inbox.clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                inbox.next().await;
                if this.update(cx, |view, cx| view.sync(cx)).is_err() {
                    return;
                }
            }
        });
        let volume = controls::volume_state(cx);
        let volume_events = cx.subscribe(&volume, |view: &mut Self, _, event, cx| {
            let (SliderEvent::Change(SliderValue::Single(value))
            | SliderEvent::Release(SliderValue::Single(value))) = *event
            else {
                return;
            };
            let volume = (value / 100.).clamp(0., 1.);
            if (view.playback.volume - volume).abs() > f32::EPSILON {
                view.playback.set_volume(volume);
                view.commanded(cx);
            }
        });
        Self {
            source,
            playback,
            in_tile: false,
            scrub: Scrub::default(),
            speed: SpeedMenu::default(),
            focus: cx.focus_handle(),
            refocus: false,
            volume,
            _inbox: task,
            _volume_events: volume_events,
        }
    }

    pub fn phase(&self) -> &Phase {
        &self.playback.phase
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// The attachment this plays.
    pub fn source(&self) -> &AttachmentSource {
        &self.source
    }

    /// A story's way in: at `speed`, with the speed menu open.
    #[cfg(feature = "stories")]
    pub(super) fn show_speed_menu(&mut self, speed: f32, cx: &mut Context<Self>) {
        self.playback.set_speed(speed);
        self.speed.open = true;
        cx.notify();
    }

    /// Stops for good and frees the file (a sign-out); the next play opens it again.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.speed.open = false;
        self.playback.close();
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn playback_state(&self) -> &Playback {
        &self.playback
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.playback.toggle();
        self.commanded(cx);
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        if self.playback.drain() {
            // Failed: the row with the speed pill and its menu is gone.
            if self.speed.open && !self.menu_drawn() {
                self.speed.open = false;
                self.refocus = true;
            }
            cx.notify();
        }
    }

    fn menu_drawn(&self) -> bool {
        model::audio_shown(&self.playback.phase).1.is_none()
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The speed menu's keys are its own, while it is drawn.
        if self.speed.open {
            if self.menu_drawn() {
                return;
            }
            self.speed.open = false;
        }
        let Some(command) = model::key_command(&event.keystroke.key, false) else {
            return;
        };
        cx.stop_propagation();
        match command {
            KeyCommand::Toggle => self.playback.toggle(),
            KeyCommand::Seek { forward } => self.playback.seek_by(forward),
            KeyCommand::Volume { up } => {
                let volume = model::step_volume(self.playback.volume, up);
                self.playback.set_volume(volume);
                self.volume
                    .update(cx, |state, cx| state.set_value(volume * 100., window, cx));
            }
            KeyCommand::Mute => self.playback.toggle_mute(),
            KeyCommand::Expand | KeyCommand::Collapse => {}
        }
        self.commanded(cx);
    }

    fn emit_for_file(&self, cx: &mut Context<Self>, make: fn(String) -> PlayerViewEvent) {
        cx.emit(make(self.source.file_id.clone()));
    }

    fn main_button(&self, button: MainButton, ink: Ink, cx: &mut Context<Self>) -> AnyElement {
        if button == MainButton::Spinner {
            return div()
                .id("player-spinner")
                .test_support()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(40.))
                .child(Spinner::new("player-spinner-icon").size(crate::kit::IconSize::Xl))
                .into_any_element();
        }
        let (icon, label) = match button {
            MainButton::Pause => (LoungeIcon::Pause, "Pause"),
            MainButton::Replay => (LoungeIcon::RotateCcw, "Replay"),
            _ => (LoungeIcon::Play, "Play"),
        };
        IconButton::new("player-play", icon, label)
            .color(ink.played)
            .disabled(matches!(self.playback.phase, Phase::Failed(_)))
            .on_click(cx.listener(|view, _, window, cx| {
                window.focus(&view.focus, cx);
                view.toggle(cx);
            }))
            .into_any_element()
    }

    /// The error and what to do about it. At phone width the action takes its own line, pulled
    /// left by the button's inner padding so its icon lines up with the error's.
    fn failure_line(
        &self,
        failure: Failure,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let error = cx.sem().role.danger;
        let (message, id) = match failure {
            Failure::Unsupported => ("Can't play this here", "player-unsupported"),
            Failure::Retryable => ("Couldn't play this file", "player-error"),
            Failure::NoPartialDownloads => (
                "This server doesn't support partial downloads",
                "player-no-range",
            ),
        };
        let action = match failure {
            Failure::Unsupported | Failure::NoPartialDownloads => {
                Button::new("player-open-external", "Open externally")
                    .text()
                    .start_icon(LoungeIcon::ExternalLink)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.emit_for_file(cx, |file_id| PlayerViewEvent::OpenExternally {
                            file_id,
                        })
                    }))
            }
            Failure::Retryable => Button::new("player-retry", "Retry")
                .text()
                .start_icon(LoungeIcon::RefreshCw)
                .on_click(cx.listener(|view, _, window, cx| {
                    // This button goes with the failure.
                    window.focus(&view.focus, cx);
                    view.playback.retry();
                    view.commanded(cx);
                })),
        };
        let action = div()
            .when(narrow, |el| el.ml(px(-BUTTON_PADDING_X)))
            .child(action);
        div()
            .id(id)
            .test_support()
            .flex()
            .when(narrow, |el| el.flex_col().items_start().gap(px(2.)))
            .when(!narrow, |el| el.flex_wrap().items_center().gap(px(8.)))
            .child(
                div()
                    .id("player-failure-message")
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    // A long message wraps in the text column, never under the download button.
                    .max_w_full()
                    .min_w_0()
                    .text_color(error)
                    .child(
                        div()
                            .flex_none()
                            .child(Icon::new(LoungeIcon::CircleAlert).size(18.).color(error)),
                    )
                    .child(div().min_w_0().child(text(Variant::Body2, message))),
            )
            .child(action)
    }
}

/// A medium text button's inner padding (`kit::Button`).
const BUTTON_PADDING_X: f32 = 16.;

impl PlayerView for AudioPlayer {
    fn playback(&mut self) -> &mut Playback {
        &mut self.playback
    }

    fn scrub(&mut self) -> &mut Scrub {
        &mut self.scrub
    }

    fn speed_menu(&mut self) -> &mut SpeedMenu {
        &mut self.speed
    }

    fn keys(&self) -> &FocusHandle {
        &self.focus
    }

    fn commanded(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        cx.notify();
    }
}

impl Render for AudioPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        // At phone width the scrubber needs the room; mute, and up and down, still work.
        let narrow = window.viewport_size().width < px(PHONE_WIDTH);
        let sem = cx.sem();
        let (divider, paper, primary) = (sem.role.hairline, sem.role.surface, sem.role.accent);
        let (text_primary, text_secondary) = (sem.role.text, sem.role.text_secondary);
        let ink = Ink::on_card(cx);
        let (button, failure) = model::audio_shown(&self.playback.phase);
        let source = &self.source;
        let name = div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .min_w_0()
            .child(
                div()
                    .id("player-file-name")
                    .test_support()
                    .min_w_0()
                    .truncate()
                    .text_color(text_primary)
                    .child(
                        text(Variant::Body2, source.filename.clone())
                            .font_weight(FontWeight::MEDIUM),
                    ),
            )
            .child(div().flex_none().text_color(text_secondary).child(text(
                Variant::Caption,
                crate::format::file_size(source.size),
            )));
        let lower =
            match failure {
                Some(failure) => self.failure_line(failure, narrow, cx).into_any_element(),
                None => div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    // The thumb overhangs the track's end by its radius; keep it off the time.
                    .child(div().flex().flex_1().min_w(px(40.)).pr(px(6.)).child(
                        controls::scrubber(
                            &self.playback,
                            &self.scrub,
                            ink,
                            controls::TipAt::Below,
                            cx,
                        ),
                    ))
                    .when(self.playback.phase == Phase::Buffering, |row| {
                        row.child(div().id("player-spinner").test_support().flex_none().child(
                            Spinner::new("player-spinner-icon").size(crate::kit::IconSize::Xs),
                        ))
                    })
                    .child(controls::time::<Self>(&self.playback, ink))
                    .child(controls::mute_button(&self.playback, ink, cx))
                    .when(!narrow, |row| {
                        row.child(controls::volume_slider(&self.volume))
                    })
                    .child(controls::speed_control(
                        self.playback.speed,
                        self.speed.open,
                        cx,
                    ))
                    .into_any_element(),
            };
        let in_tile = self.in_tile;
        div()
            .id(("audio-player", cx.entity_id()))
            .track_focus(&self.focus)
            .key_context("AudioPlayer")
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .items_center()
            .gap(px(8.))
            .max_w_full()
            .min_w_0()
            .map(|player| {
                if in_tile {
                    player.w_full()
                } else {
                    player
                        .w(px(model::AUDIO_MAX_WIDTH))
                        .pl(px(4.))
                        .pr(px(8.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(divider)
                        .bg(paper)
                }
            })
            .child(self.main_button(button, ink, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .when(!in_tile, |column| column.child(name))
                    .child(lower),
            )
            .child(
                IconButton::new("player-download", LoungeIcon::Download, "Download")
                    .small()
                    .color(primary)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.emit_for_file(cx, |file_id| PlayerViewEvent::Download { file_id })
                    })),
            )
    }
}
