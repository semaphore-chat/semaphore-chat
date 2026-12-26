//! The video attachment: a poster with a big play button, then frames with a control bar, full
//! screen, and the loading, buffering, ended and failed states.
//!
//! Full screen is an overlay filling the window, with the window itself full screen while the
//! overlay is drawn ([`FullscreenHold`], [`super::fullscreen`]).

use super::PlayerViewEvent;
use super::controls::{self, Ink, PlayerView, Scrub, SpeedMenu};
use super::fullscreen;
use super::model::{self, Center, KeyCommand, Phase, Picture};
use super::session::{Playback, PlayerOpener, WaitSpinner};
use crate::kit::surface::{Surface, stand_out_fill};
use crate::kit::{Button, ButtonSize, Icon, IconButton, MediaLoading, Variant, text};
use crate::theme::SemTheme as _;
use crate::voice::VideoFrames;
use crate::voice::frames::Fit;
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::player::AttachmentSource;
use semaphore_core::servers::ServerId;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{CONTROL_LG, ICON_LG, RADIUS_MD};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// The overlay's claim on the window's full screen: it lives in the element state of the frame,
/// so it goes when the overlay closes, when the player goes, and when nothing draws it any more
/// (another channel, a sign-out).
struct FullscreenHold;

impl FullscreenHold {
    fn take(window: &mut Window, player: WeakEntity<VideoPlayer>, cx: &mut Context<Self>) -> Self {
        window.defer(cx, fullscreen::hold);
        let handle = window.window_handle();
        cx.on_release(move |_, cx| {
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| fullscreen::release(window, cx))
                    .ok();
                player
                    .update(cx, |player, cx| player.full_screen_gone(cx))
                    .ok();
            });
        })
        .detach();
        Self
    }
}

pub struct VideoPlayer {
    source: AttachmentSource,
    playback: Playback,
    wait: WaitSpinner,
    scrub: Scrub,
    speed: SpeedMenu,
    poster: Option<ImageSource>,
    size: (f32, f32),
    /// The width its container leaves it, when narrower than `size` may be ([`Self::set_room`]).
    room: Option<f32>,
    expanded: bool,
    /// The pointer moved within `HIDE_AFTER`: the controls show while playing.
    awake: bool,
    hide: Option<Task<()>>,
    /// The control bar was drawn last frame.
    had_bar: bool,
    /// Something that had the keys has gone: focus the player at the next frame.
    refocus: bool,
    focus: FocusHandle,
    volume: Entity<SliderState>,
    _inbox: Task<()>,
    _volume_events: Subscription,
}

impl EventEmitter<PlayerViewEvent> for VideoPlayer {}

impl VideoPlayer {
    /// A player for `source`, opened through `opener` on the first play, drawing into `frames`
    /// (the window's, as the call tiles use) under `player:<file_id>`. Sized from the
    /// attachment's dimensions ([`model::video_box`]); give it [`Self::set_poster`] for the
    /// thumbnail.
    pub fn new(
        source: AttachmentSource,
        dimensions: (Option<u32>, Option<u32>),
        opener: Rc<dyn PlayerOpener>,
        server: ServerId,
        frames: Arc<VideoFrames>,
        cx: &mut Context<Self>,
    ) -> Self {
        let playback = Playback::new(source.clone().into(), opener, Some((server, frames)));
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
            wait: WaitSpinner::default(),
            scrub: Scrub::default(),
            speed: SpeedMenu::default(),
            poster: None,
            size: model::video_box(dimensions.0, dimensions.1),
            room: None,
            expanded: false,
            awake: true,
            hide: None,
            had_bar: false,
            refocus: false,
            focus: cx.focus_handle(),
            volume,
            _inbox: task,
            _volume_events: volume_events,
        }
    }

    /// The thumbnail (`/file/{id}/thumbnail`, loaded by the owner), or `None` for a plain box.
    pub fn set_poster(&mut self, poster: Option<ImageSource>, cx: &mut Context<Self>) {
        self.poster = poster;
        cx.notify();
    }

    pub fn has_poster(&self) -> bool {
        self.poster.is_some()
    }

    pub fn phase(&self) -> &Phase {
        &self.playback.phase
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn controls_visible(&self) -> bool {
        self.shown().controls
    }

    /// The box this player takes inline, in px, before the row's `max_w_full`.
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Takes the box of the kit `AttachmentTile` it is drawn in.
    pub fn set_size(&mut self, size: (f32, f32)) {
        self.size = size;
    }

    /// The width its container leaves it: the player is never wider, and its bar shows only the
    /// controls that fit. Call it where the player sits in a box that can be narrower than
    /// [`Self::size`], or the controls on the right are cut off.
    pub fn set_room(&mut self, width: f32) {
        self.room = Some(width);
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
        self.full_screen_gone(cx);
        self.speed.open = false;
        self.playback.close();
        cx.notify();
    }

    fn shown(&self) -> model::Shown {
        model::video_shown(
            &self.playback.phase,
            self.playback.has_frame(),
            self.awake,
            self.wait.shown(&self.playback),
        )
    }

    /// A story's way in: the wait for a seek's spinner is over.
    #[cfg(feature = "stories")]
    pub(super) fn elapse_spinner_wait(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        self.wait.elapse();
        cx.notify();
    }

    /// A frame of this player's video is on its surface.
    pub fn has_frame(&self) -> bool {
        self.playback.has_frame()
    }

    /// Whether the last frame asked for the next: only while video plays.
    #[cfg(test)]
    pub(super) fn animating(&self) -> bool {
        self.playback.inbox.animating.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn playback_state(&self) -> &Playback {
        &self.playback
    }

    /// Play or pause, as a click on the button does.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.playback.toggle();
        self.commanded(cx);
    }

    pub fn set_expanded(&mut self, expanded: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.expanded != expanded {
            self.expanded = expanded;
            self.speed.open = false;
            window.focus(&self.focus, cx);
            cx.emit(PlayerViewEvent::Expanded(expanded));
            self.wake(cx);
        }
    }

    /// The overlay stopped being drawn without being closed.
    fn full_screen_gone(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.expanded) {
            self.speed.open = false;
            cx.emit(PlayerViewEvent::Expanded(false));
            cx.notify();
        }
    }

    /// Takes the player's events. Called by the inbox's task, and after every command.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let was_playing = self.playback.phase == Phase::Playing;
        let changed = self.playback.drain();
        self.wait
            .update(self.playback.seeking, |view: &mut Self| &mut view.wait, cx);
        if changed {
            let playing = self.playback.phase == Phase::Playing;
            if playing && !was_playing {
                self.wake(cx);
            } else if !playing {
                self.awake = true;
                self.hide = None;
            }
            // Failed: the bar and its menu are gone.
            if self.speed.open && !self.controls_visible() {
                self.speed.open = false;
                self.refocus = true;
            }
            cx.notify();
        }
    }

    /// The pointer moved: show the controls, and hide them again after `HIDE_AFTER` if still
    /// playing then.
    pub(super) fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.awake {
            self.awake = true;
            cx.notify();
        }
        if self.playback.phase != Phase::Playing {
            self.hide = None;
            return;
        }
        self.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(model::HIDE_AFTER).await;
            this.update(cx, |view, cx| {
                if view.playback.phase == Phase::Playing
                    && view.scrub.drag.is_none()
                    && !view.speed.open
                {
                    view.awake = false;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The speed menu's keys are its own, while it is drawn.
        if self.speed.open {
            if self.controls_visible() && self.bar_parts(window).speed {
                return;
            }
            self.speed.open = false;
        }
        let Some(command) = model::key_command(&event.keystroke.key, true) else {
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
            KeyCommand::Expand => {
                let expanded = !self.expanded;
                self.set_expanded(expanded, window, cx);
            }
            KeyCommand::Collapse => self.set_expanded(false, window, cx),
        }
        self.commanded(cx);
    }

    fn emit_for_file(&self, cx: &mut Context<Self>, make: fn(String) -> PlayerViewEvent) {
        cx.emit(make(self.source.file_id.clone()));
    }

    fn picture(&self, picture: Picture, radius: Pixels) -> AnyElement {
        match picture {
            Picture::Surface => {
                let frames = self.playback.frames().cloned();
                let key = self.playback.key();
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        if let Some(frames) = &frames {
                            frames.paint(&key, bounds, radius, Fit::Contain, window, cx);
                        }
                    },
                )
                .absolute()
                .size_full()
                .into_any_element()
            }
            Picture::Poster => match &self.poster {
                Some(poster) => div()
                    .id("player-poster")
                    .test_support()
                    .absolute()
                    .size_full()
                    .child(
                        img(poster.clone())
                            .size_full()
                            .rounded(radius)
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
                // At rest the tile is its own poster: a surface fill, the kit's Play and the
                // caption (`stage`), so nothing else is drawn here and the tile never reads as a
                // black hole under the message.
                None if self.playback.phase == Phase::Idle => div()
                    .id("player-poster")
                    .test_support()
                    .absolute()
                    .size_full()
                    .into_any_element(),
                // Playing or loading without a thumbnail: the name, top left, where nothing in the
                // middle covers it. The box is black in every theme, so the text is too.
                None => div()
                    .id("player-poster")
                    .test_support()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .p(px(12.))
                    .text_color(white().opacity(0.75))
                    .child(
                        Icon::new(LoungeIcon::Clapperboard)
                            .size(18.)
                            .color(white().opacity(0.75)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(text(Variant::Caption, self.source.filename.clone())),
                    )
                    .into_any_element(),
            },
        }
    }

    /// Too small for the loading view's words above the control bar.
    fn small(&self) -> bool {
        if self.expanded {
            return false;
        }
        let width = self.room.map_or(self.size.0, |room| room.min(self.size.0));
        width < 240. || width * self.size.1 / self.size.0 - BAR_HEIGHT < WORDS_ROOM
    }

    fn center(
        &self,
        center: Center,
        radius: Pixels,
        bar: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // In a message row that is not the list's Tab stop, Tab skips it, as the kit's controls.
        let row_tab = crate::kit::chat::RowTabScope::active(cx);
        // At rest the Play is the kit's: the accent in a round badge, the control's size, always
        // drawn (the tile is the message's only chrome). Over playing video it stays the dark
        // scrim the player has always had.
        let (badge, ink, icon_size, size) = if self.playback.phase == Phase::Idle {
            let sem = cx.sem();
            (sem.role.accent, sem.role.on_accent, ICON_LG, CONTROL_LG)
        } else {
            (black().opacity(0.6), white(), 40., 64.)
        };
        let round = |id: &'static str, icon: LoungeIcon, label: &'static str| {
            let button = base::Button::new(id)
                .when(!row_tab, |button| button.tab_stop(false))
                .accessibility_label(label)
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(badge)
                .cursor_pointer()
                .child(Icon::new(icon).size(icon_size).color(ink));
            crate::kit::with_tip(button, label)
        };
        let dark = self.playback.phase != Phase::Idle;
        Some(match center {
            Center::Nothing => return None,
            Center::BigPlay => round("player-big-play", LoungeIcon::Play, "Play")
                .when(dark, |button| {
                    button.hover(|style| style.bg(black().opacity(0.8)))
                })
                .on_click(cx.listener(|view, _, window, cx| {
                    window.focus(&view.focus, cx);
                    view.toggle(cx);
                }))
                .into_any_element(),
            Center::Replay => round("player-replay", LoungeIcon::RotateCcw, "Replay")
                .when(dark, |button| {
                    button.hover(|style| style.bg(black().opacity(0.8)))
                })
                .on_click(cx.listener(|view, _, _, cx| view.toggle(cx)))
                .into_any_element(),
            Center::Spinner => MediaLoading::new("player-spinner", "Loading")
                .compact(self.small())
                .clear_of(px(if bar { BAR_HEIGHT } else { 0. }))
                .radius(radius)
                .into_any_element(),
            Center::Failed(failure) => self.failure(failure, radius, cx).into_any_element(),
        })
    }

    fn failure(
        &self,
        failure: model::Failure,
        radius: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, detail) = match failure {
            model::Failure::Unsupported => (
                "Can't play this here",
                "This video's format isn't supported in the app.",
            ),
            model::Failure::Retryable => (
                "Couldn't play this video",
                "Check your connection and try again.",
            ),
            model::Failure::NoPartialDownloads => {
                ("Couldn't play this video", model::NO_PARTIAL_TEXT)
            }
        };
        let download = Button::new("player-download", "Download")
            .text()
            .size(ButtonSize::Sm)
            .start_icon(LoungeIcon::Download)
            .on_click(cx.listener(|view, _, _, cx| {
                view.emit_for_file(cx, |file_id| PlayerViewEvent::Download { file_id })
            }));
        let actions = match failure {
            model::Failure::Unsupported | model::Failure::NoPartialDownloads => div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(8.))
                .child(download.primary())
                .child(
                    Button::new("player-open-external", "Open externally")
                        .soft()
                        .size(ButtonSize::Sm)
                        .start_icon(LoungeIcon::ExternalLink)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.emit_for_file(cx, |file_id| PlayerViewEvent::OpenExternally {
                                file_id,
                            })
                        })),
                ),
            model::Failure::Retryable => div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(8.))
                .child(
                    Button::new("player-retry", "Retry")
                        .primary()
                        .size(ButtonSize::Sm)
                        .start_icon(LoungeIcon::RefreshCw)
                        .on_click(cx.listener(|view, _, window, cx| {
                            // This button goes with the failure.
                            window.focus(&view.focus, cx);
                            view.playback.retry();
                            view.commanded(cx);
                        })),
                )
                .child(download.soft()),
        };
        div()
            .id(match failure {
                model::Failure::Unsupported => "player-unsupported",
                model::Failure::Retryable => "player-error",
                model::Failure::NoPartialDownloads => "player-no-range",
            })
            .test_support()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .p(px(12.))
            .rounded(radius)
            .bg(black().opacity(0.72))
            .text_color(white())
            .child(Icon::new(LoungeIcon::CircleAlert).size(28.).color(white()))
            .child(text(Variant::Subtitle2, title))
            .child(
                div()
                    .text_center()
                    .text_color(white().opacity(0.8))
                    .child(text(Variant::Caption, detail)),
            )
            .child(actions)
    }

    fn bar_parts(&self, window: &Window) -> model::BarParts {
        let width = if self.expanded {
            f32::from(window.viewport_size().width)
        } else {
            self.room.map_or(self.size.0, |room| room.min(self.size.0))
        };
        model::bar_parts(
            width,
            model::time_label(self.playback.position, self.playback.duration).len(),
        )
    }

    /// The way out of a full screen that has no control bar: a failed one.
    fn exit_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().absolute().top(px(8.)).right(px(8.)).child(
            IconButton::new("player-expand", LoungeIcon::X, "Exit full screen")
                .small()
                .color(white())
                .on_click(cx.listener(|view, _, window, cx| view.set_expanded(false, window, cx))),
        )
    }

    fn control_bar(
        &self,
        radius: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ink = Ink::on_video(cx);
        let (expand_icon, expand_label) = if self.expanded {
            (LoungeIcon::X, "Exit full screen")
        } else {
            (LoungeIcon::Maximize, "Full screen")
        };
        let parts = self.bar_parts(window);
        div()
            .id("player-controls")
            .test_support()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .flex_col()
            .px(px(8.))
            .pt(px(4.))
            .pb(px(2.))
            .rounded_b(radius)
            .bg(bar_strip())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(6.))
                    .child(controls::scrubber(
                        &self.playback,
                        &self.scrub,
                        ink,
                        controls::TipAt::Above,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(controls::play_button(&self.playback.phase, ink, cx))
                    .children(
                        parts
                            .time
                            .then(|| controls::time::<Self>(&self.playback, ink)),
                    )
                    .child(div().flex_1())
                    .children(
                        parts.speed.then(|| {
                            controls::speed_control(self.playback.speed, self.speed.open, cx)
                        }),
                    )
                    .children(parts.download.then(|| {
                        IconButton::new("player-save", LoungeIcon::Download, "Download")
                            .small()
                            .color(white())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.emit_for_file(cx, |file_id| PlayerViewEvent::Download {
                                    file_id,
                                })
                            }))
                    }))
                    .children(
                        parts
                            .mute
                            .then(|| controls::mute_button(&self.playback, ink, cx)),
                    )
                    .children(parts.volume.then(|| controls::volume_slider(&self.volume)))
                    .children(parts.expand.then(|| {
                        IconButton::new("player-expand", expand_icon, expand_label)
                            .small()
                            .color(white())
                            .on_click(cx.listener(|view, _, window, cx| {
                                let expanded = !view.expanded;
                                view.set_expanded(expanded, window, cx);
                            }))
                    })),
            )
    }

    /// The file's name and size over the bottom of the tile, at rest: the player is the message's
    /// only chrome, so what it plays has to be readable without hovering.
    fn caption(&self, cx: &App) -> AnyElement {
        let role = cx.sem().role;
        let label = format!(
            "{}, {}",
            self.source.filename,
            crate::format::file_size(self.source.size)
        );
        let pill = div()
            .id("player-caption")
            .test_support()
            .aria_label(label)
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .bg(role.surface)
            .text_color(role.text_secondary)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(text(Variant::Caption, self.source.filename.clone())),
            )
            .child(div().flex_none().child(text(
                Variant::Caption,
                crate::format::file_size(self.source.size),
            )));
        // Inside the tile as drawn, which a card may make narrower than the video asks for.
        div()
            .absolute()
            .left(px(8.))
            .right(px(8.))
            .bottom(px(8.))
            .flex()
            .child(pill)
            .into_any_element()
    }

    /// Picture, centre and controls, filling whatever holds it.
    fn stage(&self, radius: Pixels, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let shown = self.shown();
        let picture = self.picture(shown.picture, radius);
        let center = self.center(shown.center, radius, shown.controls, cx);
        let resting = self.playback.phase == Phase::Idle;
        // At rest the tile is drawn like the kit's attachment: a surface fill, not a black hole.
        let fill = if resting {
            stand_out_fill(cx.sem(), Surface::or_current(None, cx))
        } else {
            black()
        };
        let caption = resting.then(|| self.caption(cx));
        div()
            .id("player-stage")
            .relative()
            .size_full()
            .overflow_hidden()
            // Content masks are rectangles, so every layer that reaches a corner rounds itself.
            .rounded(radius)
            .bg(fill)
            .on_mouse_move(cx.listener(|view, _: &MouseMoveEvent, _, cx| view.wake(cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| window.focus(&view.focus, cx)),
            )
            .child(picture)
            .children(center.map(|center| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(center)
            }))
            .children(caption)
            .when(
                self.expanded && matches!(self.playback.phase, Phase::Failed(_)),
                |el| el.child(self.exit_button(cx)),
            )
            .when(shown.controls, |el| {
                el.child(self.control_bar(radius, window, cx))
            })
    }
}

/// What the control bar covers of the picture: the scrubber's row over the buttons'.
const BAR_HEIGHT: f32 = 66.;

/// The least height the loading view's spinner and words need.
const WORDS_ROOM: f32 = 100.;

/// The control bar's strip: dark enough to read white controls over any picture, and lifted off
/// pure black so it still shows over the black bars beside a tall video (plain translucent
/// black is invisible there, and the strip looks as wide as the picture only).
pub(super) fn bar_strip() -> Hsla {
    let mut strip = black().blend(white().opacity(0.12));
    strip.a = 0.85;
    strip
}

impl PlayerView for VideoPlayer {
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
        self.wake(cx);
        cx.notify();
    }
}

impl Render for VideoPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Frames write their textures off-thread; while video plays, draw every frame. Otherwise
        // a frame (a seek's landing, the poster frame) wakes the inbox instead.
        let animating = self.playback.phase == Phase::Playing && self.playback.has_video;
        self.playback
            .inbox
            .animating
            .store(animating, Ordering::Release);
        if animating {
            window.request_animation_frame();
        }
        // A button or menu that had the keys goes with the bar, so the player takes them back:
        // Escape and f must go on working, and the list keeps the focused player's row drawn.
        let bar = self.controls_visible();
        let hid = std::mem::replace(&mut self.had_bar, bar) && !bar && self.expanded;
        if std::mem::take(&mut self.refocus) || hid {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let (width, height) = self.size;
        let border = cx.sem().role.hairline;
        let inline = div()
            .id(("video-player", cx.entity_id()))
            .relative()
            .w(px(width))
            .max_w_full()
            .aspect_ratio(width / height)
            // The kit attachment tile's corners, so the player and a poster tile match.
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(border)
            // No fill: the stage paints its fill inside the border, so the translucent divider
            // reads as the theme's divider rather than as the stage's colour.
            .overflow_hidden();
        if !self.expanded {
            return inline
                .track_focus(&self.focus)
                .key_context("VideoPlayer")
                .on_key_down(cx.listener(Self::on_key))
                .child(self.stage(px(RADIUS_MD - 1.), window, cx));
        }
        let player = cx.weak_entity();
        window.use_keyed_state(("player-fullscreen", cx.entity_id()), cx, |window, cx| {
            FullscreenHold::take(window, player, cx)
        });
        let viewport = window.viewport_size();
        let overlay = div()
            .id("player-overlay")
            .test_support()
            .track_focus(&self.focus)
            .key_context("VideoPlayer")
            .on_key_down(cx.listener(Self::on_key))
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            .bg(black())
            .child(self.stage(px(0.), window, cx));
        inline
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(cx.sem().role.text_secondary)
                    .child(text(Variant::Caption, "Playing in full screen")),
            )
            .child(
                deferred(anchored().position(point(px(0.), px(0.))).child(overlay))
                    .with_priority(2),
            )
    }
}
