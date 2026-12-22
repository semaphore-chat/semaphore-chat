//! The call bar (design §3.5, guide "Three islands" › The call bar), the native side of
//! `frontend/src/shell/lounge/pieces/call/CallBar.tsx` and `callBarLine.ts`: the strip in the
//! frame's call slot that shows the call you are in.
//!
//! - Row one: the room and its state line, which together are the Open call view control, and the
//!   connection's bars at the right (hover or focus them for the numbers). Connected, the line has
//!   the round trip: "Voice connected · 38 ms".
//! - Row two, equal widths: the mic, Deafen, Camera, Share screen, More and Leave. Nobody is ever
//!   deafened without a control on screen to undeafen.
//! - More: Capture replay (while the replay buffer records, as on the call view), Soundboard (in a
//!   community's channel call), Voice and video settings, then Open call view and Connection
//!   details (the debug panel). Camera and Share do what the call view's buttons do.
//! - Too narrow for six: Camera and Share move into More, before anything else does.
//! - A mic that can do nothing (muted by a moderator, the push-to-talk key) stays focusable and
//!   named, reads as unavailable, and says why when pressed. A moderator's mute is also the line,
//!   in full.
//! - Joining: the room and "Joining…" only, with nothing to press.
//! - Reconnecting: a row with the attempt and Cancel above the rest, and no "connected" line.

use super::super::text_line;
use crate::kit::{
    Button, ButtonSize, Card, Icon, IconButton, IconButtonVariant, ListRow, Menu, MenuEntry,
    MenuItem, Padding, Politeness, Spinner, WidthRange, announce,
};
use crate::theme::SemTheme;
use crate::voice::{
    CallStats, ConnectionBars, QualityLevel, ShareLook, SoundboardBar, VoiceController,
    VoiceStageModel, camera_label_for, cannot_speak, recording_dot, recording_words,
    screen_label_for, soundboard_anchor, speak_blocked_reason,
};
use crate::voice::{deafen_name, mic_name, talk_hint};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{LocalShare, ReplayState, VoiceStatus};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    self as t, CONTROL_SM, ICON_MD, LAYOUT_GUTTER, LAYOUT_LEFT_COLUMN, SPACE_MD, SPACE_XS,
};
use std::sync::Arc;

/// Where the call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallPhase {
    Connecting,
    Connected,
    /// Rejoining, on this attempt.
    Reconnecting(u32),
}

/// How the mic works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MicMode {
    /// A press mutes or unmutes.
    Toggle,
    /// Push to talk on a key: the mic opens only while it is held.
    PushToTalk { key: String },
}

/// What the call bar shows, from the stage's model: both read the same call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallBarModel {
    pub room: String,
    pub is_dm: bool,
    pub phase: CallPhase,
    /// Muted by you (`VoiceView::muted`).
    pub muted: bool,
    /// The push-to-talk key is held.
    pub transmitting: bool,
    /// The engine hears you talking.
    pub speaking: bool,
    pub mode: MicMode,
    pub server_muted: bool,
    /// The call won't let you speak: connected and `may_speak` is false (no SPEAK permission, or
    /// timed out), with no moderator's mute (which wins).
    pub speak_blocked: bool,
    /// When my timeout ends, in the app's time format, while one runs: the reason the mic, camera
    /// and share give.
    pub timed_out_until: Option<String>,
    pub deafened: bool,
    /// Who else is talking, first in the list.
    pub talking: Option<String>,
    pub sharing_screen: bool,
    /// The camera and screen buttons, as the call view's.
    pub camera: ShareLook,
    pub screen: ShareLook,
    /// The replay buffer records: More offers Capture replay.
    pub replay_recording: bool,
    /// Your connection, as the engine rates it.
    pub quality: QualityLevel,
    pub stats: Option<CallStats>,
}

impl CallBarModel {
    /// `None` while there is no call.
    pub fn from_stage(model: &VoiceStageModel) -> Option<Self> {
        let voice = &model.voice;
        voice.room.as_ref()?;
        let phase = match (voice.status, model.reconnect_attempt) {
            (VoiceStatus::Disconnected, _) => return None,
            (VoiceStatus::Connecting, _) => CallPhase::Connecting,
            (_, Some(attempt)) => CallPhase::Reconnecting(attempt),
            (VoiceStatus::Reconnecting, None) => CallPhase::Reconnecting(1),
            (VoiceStatus::Connected, None) => CallPhase::Connected,
        };
        let room = if model.channel_name.is_empty() {
            if model.is_dm {
                "Direct Message"
            } else {
                "Voice Channel"
            }
            .to_owned()
        } else {
            model.channel_name.clone()
        };
        let (mode, transmitting) = match &model.ptt {
            Some(ptt) => (
                MicMode::PushToTalk {
                    key: ptt.key_label.clone(),
                },
                ptt.held,
            ),
            None => (MicMode::Toggle, false),
        };
        let talking = voice
            .participants
            .iter()
            .find(|person| !person.is_self && person.speaking)
            .map(|person| crate::voice::display_name(person).to_owned());
        Some(Self {
            room,
            is_dm: model.is_dm,
            phase,
            muted: voice.muted,
            transmitting,
            speaking: voice
                .participants
                .iter()
                .any(|person| person.is_self && person.speaking),
            mode,
            server_muted: voice.server_muted,
            speak_blocked: cannot_speak(voice),
            timed_out_until: model.timed_out_until.clone(),
            deafened: voice.deafened,
            talking,
            sharing_screen: voice.local.screen == LocalShare::On,
            camera: ShareLook::of(&voice.local.camera, voice.local.may_camera),
            screen: ShareLook::of(&voice.local.screen, voice.local.may_share),
            replay_recording: matches!(voice.replay, ReplayState::Recording { .. }),
            quality: model.local_quality,
            stats: model.stats,
        })
    }

    /// Why the mic can't be turned on, when the channel won't let me speak.
    pub fn speak_reason(&self) -> String {
        speak_blocked_reason(self.timed_out_until.as_deref())
    }

    /// The camera button's name: the reason when it isn't allowed.
    pub fn camera_name(&self) -> String {
        camera_label_for(self.camera, self.timed_out_until.as_deref())
    }

    /// The screen-share button's name: the reason when it isn't allowed.
    pub fn screen_name(&self) -> String {
        screen_label_for(self.screen, self.timed_out_until.as_deref())
    }

    /// Your voice is going out: the key held, or you talking into an open mic.
    pub fn sending(&self) -> bool {
        self.live() && (self.transmitting || self.speaking)
    }

    /// The mic is sending: unmuted, or the push-to-talk key held.
    pub fn live(&self) -> bool {
        if self.speak_blocked {
            return false;
        }
        match self.mode {
            MicMode::Toggle => !self.muted && !self.server_muted,
            MicMode::PushToTalk { .. } => self.transmitting,
        }
    }
}

/// How the line reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineTone {
    Secondary,
    Danger,
    Accent,
}

/// The line under the room's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallBarLine {
    pub text: String,
    pub tone: LineTone,
    /// The user must read it in full: drawn on its own line under the room, wrapping.
    pub full: bool,
}

fn line(text: impl Into<String>, tone: LineTone, full: bool) -> Option<CallBarLine> {
    Some(CallBarLine {
        text: text.into(),
        tone,
        full,
    })
}

/// What is happening now, most important first. `None` while reconnecting with the mic open: the
/// status row above says it, and nothing here may claim the call is connected.
pub fn call_bar_line(model: &CallBarModel) -> Option<CallBarLine> {
    use LineTone::*;
    if model.phase == CallPhase::Connecting {
        return line("Joining\u{2026}", Secondary, false);
    }
    if model.server_muted {
        return line("Muted by a moderator", Danger, true);
    }
    if model.speak_blocked {
        return line(model.speak_reason(), Secondary, true);
    }
    let live = model.live();
    // Mute doesn't undeafen: unmuting while deafened leaves you talking without hearing anyone.
    if model.deafened && live {
        return line("Deafened \u{b7} your mic is on", Danger, true);
    }
    if model.deafened {
        return line("Deafened", Secondary, false);
    }
    if let CallPhase::Reconnecting(_) = model.phase {
        return if live {
            None
        } else {
            line("Muted", Secondary, false)
        };
    }
    if model.transmitting {
        return line("You're talking", Accent, false);
    }
    if let MicMode::PushToTalk { key } = &model.mode {
        return line(talk_hint(key), Secondary, false);
    }
    if !live {
        return line("Muted", Secondary, false);
    }
    if let Some(name) = &model.talking {
        return line(format!("{name} is talking"), Accent, false);
    }
    let connected = if model.is_dm {
        "Call connected"
    } else {
        "Voice connected"
    };
    match model.stats.and_then(|stats| stats.rtt_ms) {
        Some(ms) => line(format!("{connected} \u{b7} {ms} ms"), Secondary, false),
        None => line(connected, Secondary, false),
    }
}

/// The bars' quality: rejoining is trouble whatever the engine last said, as on the call view.
pub fn bar_quality(model: &CallBarModel) -> QualityLevel {
    match model.phase {
        CallPhase::Reconnecting(_) => QualityLevel::Poor,
        _ => model.quality,
    }
}

/// The row of buttons: mic, Deafen, Camera, Share, More, Leave.
const BUTTONS: f32 = 6.;

/// The least a button of row two shrinks to.
const BUTTON_MIN: f32 = CONTROL_SM;

/// Camera and Share go into More: six buttons at their least don't fit `inner` (the card's width
/// inside its padding).
pub fn folds_shares(inner: f32) -> bool {
    inner < BUTTONS * BUTTON_MIN + (BUTTONS - 1.) * SPACE_XS
}

/// The card's width inside its padding, from the window: the left column beside the page, or the
/// whole width less the frame's gutters on a phone.
fn inner_width(window: &Window) -> f32 {
    let slot = if WidthRange::current(window).is_phone() {
        f32::from(window.viewport_size().width) - 2. * LAYOUT_GUTTER
    } else {
        LAYOUT_LEFT_COLUMN
    };
    slot - 2. * SPACE_MD
}

/// Why the mic can do nothing right now, said when it is pressed. `None` when a press acts.
pub fn mic_unavailable_reason(model: &CallBarModel) -> Option<String> {
    if model.server_muted {
        return Some("Muted by a moderator".into());
    }
    if model.speak_blocked {
        return Some(model.speak_reason());
    }
    if let MicMode::PushToTalk { key } = &model.mode {
        return Some(talk_hint(key));
    }
    None
}

/// The bar. Its buttons call the controller, as the call view's do.
#[derive(IntoElement)]
pub struct CallBar {
    model: CallBarModel,
    controller: Arc<dyn VoiceController>,
    soundboard: SoundboardBar,
    inner_width: Option<f32>,
    more_open: Option<bool>,
    connection_open: bool,
}

impl CallBar {
    pub fn new(model: CallBarModel, controller: Arc<dyn VoiceController>) -> Self {
        Self {
            model,
            controller,
            soundboard: SoundboardBar::default(),
            inner_width: None,
            more_open: None,
            connection_open: false,
        }
    }

    /// The soundboard: More offers it while it has a view, and its popover opens over More.
    pub fn soundboard(mut self, soundboard: SoundboardBar) -> Self {
        self.soundboard = soundboard;
        self
    }

    /// The card's width inside its padding, instead of the window's (a story, a test).
    pub fn inner_width(mut self, width: f32) -> Self {
        self.inner_width = Some(width);
        self
    }

    /// The connection's panel shows without a pointer (a story).
    pub fn connection_open(mut self, open: bool) -> Self {
        self.connection_open = open;
        self
    }

    /// More opens on its first frame (a story).
    pub fn more_open(mut self, open: bool) -> Self {
        self.more_open = Some(open);
        self
    }
}

/// One of row two's buttons: an equal share of the row, never under `BUTTON_MIN`.
fn cell(button: impl IntoElement) -> Div {
    div()
        .relative()
        .flex_1()
        .min_w(px(BUTTON_MIN))
        .flex()
        .child(button)
}

/// A camera or share button, as the call view's `share_button`.
fn share_button(
    id: &'static str,
    glyph: LoungeIcon,
    look: ShareLook,
    label: String,
    danger: Hsla,
    toggle: impl Fn() + 'static,
) -> IconButton {
    let button = IconButton::new(id, glyph, label)
        .fill_width()
        .selected(look == ShareLook::On)
        .disabled(!look.clickable())
        .when(look == ShareLook::Failed, |button| button.color(danger));
    if look.clickable() {
        button.on_click(move |_, _, _| toggle())
    } else {
        button
    }
}

fn camera_glyph(look: ShareLook) -> LoungeIcon {
    if look == ShareLook::On {
        LoungeIcon::Video
    } else {
        LoungeIcon::VideoOff
    }
}

/// What More offers, in order. Camera and Share only when `folded`.
fn more_entries(
    model: &CallBarModel,
    soundboard: bool,
    folded: bool,
    controller: &Arc<dyn VoiceController>,
) -> Vec<MenuEntry> {
    let mut entries: Vec<MenuEntry> = Vec::new();
    if folded {
        let (camera, look) = (controller.clone(), model.camera);
        entries.push(
            MenuItem::new("call-bar-more-camera", model.camera_name(), move |_, _| {
                camera.set_camera(look != ShareLook::On)
            })
            .icon(camera_glyph(look))
            .disabled(!look.clickable())
            .into(),
        );
        let share = controller.clone();
        entries.push(
            MenuItem::new("call-bar-more-share", model.screen_name(), move |_, _| {
                share.toggle_screen_share()
            })
            .icon(LoungeIcon::ScreenShare)
            .disabled(!model.screen.clickable())
            .into(),
        );
    }
    if model.replay_recording {
        let capture = controller.clone();
        entries.push(
            MenuItem::new("call-bar-more-capture", "Capture replay", move |_, _| {
                capture.open_capture()
            })
            .icon(LoungeIcon::ImagePlay)
            .into(),
        );
    }
    if soundboard {
        let open = controller.clone();
        entries.push(
            MenuItem::new("call-bar-more-soundboard", "Soundboard", move |_, _| {
                open.toggle_soundboard(true)
            })
            .icon(LoungeIcon::Music)
            .into(),
        );
    }
    let settings = controller.clone();
    entries.push(
        MenuItem::new(
            "call-bar-more-settings",
            "Voice and video settings",
            move |_, _| settings.open_settings(),
        )
        .icon(LoungeIcon::Settings)
        .into(),
    );
    entries.push(MenuEntry::divider("call-bar-more-divider"));
    let open = controller.clone();
    entries.push(
        MenuItem::new("call-bar-more-open", "Open call view", move |_, _| {
            open.open_call_view()
        })
        .icon(LoungeIcon::Maximize)
        .into(),
    );
    let debug = controller.clone();
    entries.push(
        MenuItem::new(
            "call-bar-more-details",
            "Connection details",
            move |_, _| debug.open_voice_debug(),
        )
        .icon(LoungeIcon::Bug)
        .into(),
    );
    entries
}

impl RenderOnce for CallBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let model = self.model;
        let line = call_bar_line(&model);
        let joining = model.phase == CallPhase::Connecting;
        let room = model.room.clone();
        let folded = folds_shares(self.inner_width.unwrap_or_else(|| inner_width(window)));
        let initially_open = self.more_open.unwrap_or(false);
        let more_state = window.use_keyed_state("call-bar-more-state", cx, |_, _| initially_open);

        let controls = (!joining).then(|| {
            let live = model.live();
            let reason = mic_unavailable_reason(&model);
            let (mute, deafen, leave) = (
                self.controller.clone(),
                self.controller.clone(),
                self.controller.clone(),
            );
            let muted = model.muted;
            let deafened = model.deafened;
            let toggle = model.mode == MicMode::Toggle;
            let said = reason.clone();
            let mic = IconButton::new(
                "call-bar-mic",
                if live {
                    LoungeIcon::Mic
                } else {
                    LoungeIcon::MicOff
                },
                // The name stays "Mute" (pressed means muted), except when the channel or a
                // moderator won't let you speak: then the button says why.
                if model.speak_blocked || model.server_muted {
                    reason.clone().unwrap_or_else(|| "Mute".into())
                } else {
                    "Mute".into()
                },
            )
            .fill_width()
            // The name says what the toggle is; the hover text says what a press does.
            .tip(Some(
                reason.clone().unwrap_or_else(|| mic_name(muted).to_owned()),
            ))
            .transmitting(model.sending())
            .selected(toggle && !live)
            .variant(if model.transmitting {
                IconButtonVariant::Primary
            } else {
                IconButtonVariant::Ghost
            })
            .unavailable(reason.is_some())
            .on_unavailable_press(move |_, window, cx| {
                if let Some(said) = &said {
                    announce(said.clone(), Politeness::Polite, window, cx);
                }
            })
            .on_click(move |_, _, _| mute.set_muted(!muted));

            let deafen = IconButton::new(
                "call-bar-deafen",
                if deafened {
                    LoungeIcon::HeadphoneOff
                } else {
                    LoungeIcon::Headphones
                },
                "Deafen",
            )
            .fill_width()
            .tip(Some(deafen_name(deafened)))
            .selected(deafened)
            .on_click(move |_, _, _| deafen.set_deafened(!deafened));

            let shares = (!folded).then(|| {
                let (camera, share) = (self.controller.clone(), self.controller.clone());
                let camera_look = model.camera;
                [
                    cell(share_button(
                        "call-bar-camera",
                        camera_glyph(camera_look),
                        camera_look,
                        model.camera_name(),
                        sem.role.danger,
                        move || camera.set_camera(camera_look != ShareLook::On),
                    )),
                    cell(
                        share_button(
                            "call-bar-share",
                            LoungeIcon::ScreenShare,
                            model.screen,
                            model.screen_name(),
                            sem.role.danger,
                            move || share.toggle_screen_share(),
                        )
                        .tip(
                            model
                                .replay_recording
                                .then(|| recording_words(&model.screen_name())),
                        ),
                    )
                    .when(model.replay_recording, |cell| {
                        cell.child(recording_dot(sem.role.positive))
                    }),
                ]
            });

            let more_open = *more_state.read(cx);
            let soundboard_open = self.soundboard.open && self.soundboard.view.is_some();
            let toggle_more = more_state.clone();
            let more_button =
                IconButton::new("call-bar-more", LoungeIcon::Ellipsis, "More call options")
                    .fill_width()
                    .selected(more_open)
                    // The soundboard opens over More too.
                    .popup_open(more_open || soundboard_open)
                    // Folded, More wears Share's dot, so it says what the dot means.
                    .tip(
                        (folded && model.replay_recording)
                            .then(|| recording_words("More call options")),
                    )
                    .on_click(move |_, _, cx| {
                        toggle_more.update(cx, |open, cx| {
                            *open = !*open;
                            cx.notify();
                        });
                    });
            let menu = more_open.then(|| {
                let close = more_state.clone();
                let menu = Menu::new(
                    "Call options",
                    more_entries(
                        &model,
                        self.soundboard.view.is_some(),
                        folded,
                        &self.controller,
                    ),
                )
                .id("call-bar-more-menu")
                .on_close(move |_, _, cx| {
                    close.update(cx, |open, cx| {
                        *open = false;
                        cx.notify();
                    });
                });
                // Its bottom-right corner at More's top-right.
                div().absolute().top_0().right_0().child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomRight)
                            .snap_to_window_with_margin(px(LAYOUT_GUTTER))
                            .child(
                                div()
                                    .pb(px(crate::kit::ANCHOR_GAP))
                                    .child(div().occlude().child(menu)),
                            ),
                    )
                    .with_priority(1),
                )
            });
            let soundboard = self
                .soundboard
                .view
                .as_ref()
                .filter(|_| self.soundboard.open)
                .map(|view| soundboard_anchor(view, self.controller.clone(), cx));
            // Folded, Share is in More: so is its dot.
            let more = cell(more_button)
                .when(folded && model.replay_recording, |cell| {
                    cell.child(recording_dot(sem.role.positive))
                })
                .children(menu)
                .children(soundboard);

            div()
                .id("call-bar-controls")
                .test_support()
                .flex()
                .items_center()
                .gap(px(SPACE_XS))
                .child(cell(mic))
                .child(cell(deafen))
                .children(shares.into_iter().flatten())
                .child(more)
                .child(cell(
                    IconButton::new("call-bar-leave", LoungeIcon::PhoneOff, "Leave call")
                        .fill_width()
                        .variant(IconButtonVariant::Danger)
                        .on_click(move |_, _, _| leave.leave()),
                ))
        });

        let short = line.as_ref().filter(|line| !line.full);
        let mut row = ListRow::new("call-bar-open", room.clone())
            .size(crate::kit::RowSize::Lg)
            // The kit's strong primary line: the room is the bar's title.
            .strong(true)
            .leading(
                Icon::new(LoungeIcon::Volume2)
                    .size(ICON_MD)
                    .color(sem.role.accent_text),
            );
        if let Some(short) = short {
            row = row.secondary(short.text.clone());
        }
        if !joining {
            let open = self.controller.clone();
            row = row
                .label(format!("Open call view, {room}"))
                .on_click(move |_, _| open.open_call_view());
        }
        let bars = (!joining).then(|| {
            ConnectionBars::new("call-bar-connection", bar_quality(&model), model.stats)
                .open(self.connection_open)
        });
        let heading = div()
            .flex()
            .items_center()
            .gap(px(SPACE_XS))
            .child(div().flex_1().min_w_0().child(row))
            .children(bars);

        let tone = |tone: LineTone| match tone {
            LineTone::Secondary => sem.role.text_secondary,
            LineTone::Danger => sem.role.danger,
            LineTone::Accent => sem.role.accent,
        };
        let full = line.as_ref().filter(|line| line.full).map(|line| {
            div()
                .id("call-bar-line")
                .test_support()
                .child(text_line(t::TEXT_META, line.text.clone()).text_color(tone(line.tone)))
        });

        let reconnecting = match model.phase {
            CallPhase::Reconnecting(attempt) => {
                let cancel = self.controller.clone();
                let words = format!("Reconnecting ({attempt})\u{2026}");
                Some(
                    div()
                        .id("call-bar-reconnecting")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(words.clone())
                        .child(
                            ListRow::new("call-bar-reconnecting-row", words)
                                .leading(
                                    Spinner::new("call-bar-spinner").size(crate::kit::IconSize::Sm),
                                )
                                .trailing(
                                    Button::new("call-bar-cancel", "Cancel")
                                        .ghost()
                                        .size(ButtonSize::Sm)
                                        .on_click(move |_, _, _| cancel.leave()),
                                ),
                        ),
                )
            }
            _ => None,
        };

        div()
            .id("call-bar")
            .test_support()
            .role(Role::Region)
            .aria_label(format!("Call in {room}"))
            .child(
                Card::new("call-bar-card")
                    .padding(Padding::Md)
                    .children(reconnecting)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_XS))
                            .child(heading)
                            .children(full)
                            .children(controls),
                    ),
            )
    }
}
