//! The bar along the bottom of a call: where you are, how the connection is, and the controls.
//! The bar is one rounded kit Card; its controls are kit IconButtons with the shared icon set.

use super::connection::ConnectionBars;
use super::model::{
    ShareLook, VoiceController, VoiceStageModel, bar_failure, bar_subtitle, camera_label_for,
    cannot_speak, mic_blocked_reason, screen_label_for, speak_blocked_reason,
};
use super::soundboard::{SoundboardActions, SoundboardBar, soundboard_popover};
use crate::kit::{
    Card, Icon, IconButton, IconButtonVariant, LiveElement, Padding, Politeness, announce,
    type_text,
};
use crate::theme::Sem;
use crate::theme::SemTheme;
use gpui_kit::accesskit::Live;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{ReplayState, VoiceStatus};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    self as t, ICON_MD, ICON_XL, SPACE_2XS, SPACE_MD, SPACE_SM, SPACE_XS,
};
use std::rc::Rc;
use std::sync::Arc;

/// W4: the replay buffer's recording dot over a button's top-right corner (the web's pulsing
/// `FiberManualRecord` badge, held still here).
fn with_recording_dot(button: impl IntoElement, recording: bool, color: Hsla) -> impl IntoElement {
    div()
        .relative()
        .flex_shrink_0()
        .child(button)
        .when(recording, |wrap| wrap.child(recording_dot(color)))
}

/// The hover words of the button the recording dot sits on: its own, then what the dot means (the
/// dot is too small to hover by itself).
pub(crate) fn recording_words(words: &str) -> String {
    format!("{words} \u{b7} replay is recording")
}

/// The dot itself, for a relative parent's top-right corner.
pub(crate) fn recording_dot(color: Hsla) -> impl IntoElement {
    div()
        .id("voice-recording-dot")
        .test_support()
        .absolute()
        .top(px(4.))
        .right(px(4.))
        .size(px(8.))
        .rounded_full()
        .bg(color)
}

/// W4: Capture, while the replay buffer records (the web's success-coloured `MovieCreation`).
fn capture_button(controller: Arc<dyn VoiceController>, sem: &Sem) -> impl IntoElement {
    IconButton::new("voice-capture", LoungeIcon::ImagePlay, "Capture replay")
        .color(sem.role.positive)
        .on_click(move |_, _, _| controller.open_capture())
}

/// A camera or screen button in one of `ShareLook`'s states.
fn share_button(
    id: &'static str,
    glyph: LoungeIcon,
    look: ShareLook,
    label: String,
    sem: &Sem,
    toggle: impl Fn() + 'static,
) -> IconButton {
    let button = IconButton::new(id, glyph, label)
        // On is the kit's toggle; off is quiet.
        .selected(look == ShareLook::On)
        .disabled(!look.clickable())
        .color(if look == ShareLook::Failed {
            sem.role.danger
        } else {
            sem.role.text
        });
    if look.clickable() {
        button.on_click(move |_, _, _| toggle())
    } else {
        button
    }
}

/// The soundboard's button, with its popover above it while open. A press while open does nothing:
/// the popover's press-outside has closed it already.
fn soundboard_button(
    soundboard: &SoundboardBar,
    controller: Arc<dyn VoiceController>,
    cx: &App,
) -> Option<AnyElement> {
    let view = soundboard.view.as_ref()?;
    let open = soundboard.open;
    let toggle = controller.clone();
    let button = IconButton::new("voice-soundboard", LoungeIcon::Music, "Open soundboard")
        .selected(open)
        .popup_open(open)
        .on_click(move |_, _, _| {
            if !open {
                toggle.toggle_soundboard(true);
            }
        });
    let popover = open.then(|| soundboard_anchor(view, controller, cx));
    Some(
        div()
            .relative()
            .flex_shrink_0()
            .child(button)
            .children(popover)
            .into_any_element(),
    )
}

/// The soundboard's popover, its bottom-right corner at the top-right of the button it is put in
/// (a relative parent): the call view's soundboard button, or the call bar's More.
pub(crate) fn soundboard_anchor(
    view: &semaphore_core::model::SoundboardView,
    controller: Arc<dyn VoiceController>,
    cx: &App,
) -> impl IntoElement + use<> {
    let play = controller.clone();
    let retry = controller.clone();
    let stop = controller.clone();
    let close = controller;
    div().absolute().top_0().right_0().child(
        deferred(
            anchored()
                .anchor(Anchor::BottomRight)
                .snap_to_window_with_margin(px(8.))
                .child(div().pb(px(20.)).child(soundboard_popover(
                    view,
                    SoundboardActions {
                        on_play: Rc::new(move |id, _, _| play.play_sound(id)),
                        on_stop: Rc::new(move |_, _| stop.stop_sound()),
                        on_retry: Rc::new(move |_, _| retry.retry_soundboard()),
                        on_close: Rc::new(move |_, _| close.toggle_soundboard(false)),
                    },
                    cx,
                ))),
        )
        .with_priority(1),
    )
}

pub(super) fn voice_bar(
    model: &VoiceStageModel,
    soundboard: &SoundboardBar,
    narrow: bool,
    controller: Arc<dyn VoiceController>,
    cx: &App,
) -> impl IntoElement + use<> {
    let sem = cx.sem().clone();
    let voice = &model.voice;
    let name: SharedString = if model.channel_name.is_empty() {
        if model.is_dm {
            "Direct Message"
        } else {
            "Voice Channel"
        }
        .into()
    } else {
        model.channel_name.clone().into()
    };
    let subtitle: SharedString = bar_subtitle(model).into();
    let reconnecting = model
        .reconnect_attempt
        .or((voice.status == VoiceStatus::Reconnecting).then_some(1));
    let ptt_held = model.ptt.as_ref().is_some_and(|ptt| ptt.held);
    // Push to talk's resting state is a closed microphone, as the web's participant has it.
    let ptt_idle = model.ptt.as_ref().is_some_and(|ptt| !ptt.held);

    let status = reconnecting.map(|attempt| {
        let leave = controller.clone();
        // The web's `voice-reconnecting` is `role="status"`: polite.
        div()
            .id("voice-reconnecting")
            .role(Role::Status)
            .aria_label(format!("Reconnecting voice ({attempt})\u{2026}"))
            .aria_live(Live::Polite)
            .flex()
            .items_center()
            .gap(px(SPACE_XS))
            .min_w_0()
            .child(
                div()
                    .size(px(10.))
                    .flex_shrink_0()
                    .rounded_full()
                    .border_2()
                    .border_color(sem.role.warning),
            )
            .child(
                type_text(
                    t::TEXT_META,
                    format!("Reconnecting voice ({attempt})\u{2026}"),
                )
                .text_color(sem.role.warning)
                .truncate(),
            )
            .child(
                div()
                    .id("voice-cancel-reconnect")
                    .text_color(sem.role.accent_text)
                    .px(px(SPACE_2XS))
                    .flex_shrink_0()
                    .rounded(px(t::RADIUS_SM))
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER))
                    })
                    .on_click(move |_, _, _| leave.leave())
                    .child("Cancel"),
            )
    });

    let info = div()
        .flex()
        .items_center()
        .gap(px(if narrow { SPACE_XS } else { SPACE_MD }))
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(if narrow { SPACE_XS } else { SPACE_SM }))
                .min_w_0()
                .child(
                    Icon::new(LoungeIcon::Volume2)
                        .size(if narrow { ICON_MD } else { ICON_XL })
                        .color(sem.role.accent_text),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            type_text(t::TEXT_NAME, name)
                                .text_color(sem.role.text)
                                .truncate(),
                        )
                        .children(if narrow {
                            narrow_line(model).map(|(line, tone)| {
                                type_text(t::TEXT_META, line)
                                    .text_color(match tone {
                                        LineTone::Danger => sem.role.danger,
                                        LineTone::Secondary => sem.role.text_secondary,
                                    })
                                    .truncate()
                                    .into_any_element()
                            })
                        } else {
                            Some(match status {
                                Some(status) => status.into_any_element(),
                                None => type_text(t::TEXT_META, subtitle)
                                    .text_color(sem.role.text_secondary)
                                    .truncate()
                                    .into_any_element(),
                            })
                        }),
                ),
        )
        // Always on screen, phone widths too: its panel has the numbers.
        .child(ConnectionBars::new(
            "voice-connection",
            if reconnecting.is_some() {
                super::model::QualityLevel::Poor
            } else {
                model.local_quality
            },
            model.stats,
        ));

    let blocked = mic_blocked_reason(voice, model.timed_out_until.as_deref());
    let live = blocked.is_none() && (!(voice.muted || ptt_idle) || ptt_held);
    let mic_icon = if live {
        LoungeIcon::Mic
    } else {
        LoungeIcon::MicOff
    };
    let muted = voice.muted;
    let mic_controller = controller.clone();
    let push_to_talk = model.ptt.is_some();
    let said = blocked.clone();
    let mut mic = IconButton::new(
        "voice-mic",
        mic_icon,
        // A server mute keeps the reason as the button's name, so it is always discoverable.
        said.clone().unwrap_or_else(|| mic_name(muted).to_owned()),
    )
    // With push-to-talk a press does nothing, so "Mute" would be wrong. A block's reason wins.
    .tip(
        model
            .ptt
            .as_ref()
            .filter(|_| blocked.is_none())
            .map(|ptt| talk_hint(&ptt.key_label)),
    )
    .selected(blocked.is_none() && (voice.muted || ptt_idle))
    .variant(if ptt_held {
        IconButtonVariant::Primary
    } else {
        IconButtonVariant::Ghost
    })
    .unavailable(blocked.is_some())
    .on_unavailable_press(move |_, window, cx| {
        if let Some(said) = &said {
            announce(said.clone(), Politeness::Polite, window, cx);
        }
    });
    let speaking = voice
        .participants
        .iter()
        .any(|person| person.is_self && person.speaking);
    mic = mic.transmitting(live && (ptt_held || speaking));
    // With push-to-talk the key decides, as on the web. A tap must not silently unmute.
    if !push_to_talk {
        mic = mic.on_click(move |_, _, _| mic_controller.set_muted(!muted));
    }

    let deafened = voice.deafened;
    let deafen_controller = controller.clone();
    let deafen = IconButton::new(
        "voice-deafen",
        if deafened {
            LoungeIcon::HeadphoneOff
        } else {
            LoungeIcon::Headphones
        },
        deafen_name(deafened),
    )
    .selected(deafened)
    .on_click(move |_, _, _| deafen_controller.set_deafened(!deafened));

    let local = &voice.local;
    let camera_look = ShareLook::of(&local.camera, local.may_camera);
    let camera_controller = controller.clone();
    let camera = share_button(
        "voice-camera",
        if camera_look == ShareLook::On {
            LoungeIcon::Video
        } else {
            LoungeIcon::VideoOff
        },
        camera_look,
        camera_label_for(camera_look, model.timed_out_until.as_deref()),
        &sem,
        move || camera_controller.set_camera(camera_look != ShareLook::On),
    );
    let screen_look = ShareLook::of(&local.screen, local.may_share);
    let screen_controller = controller.clone();
    let recording = matches!(voice.replay, ReplayState::Recording { .. });
    let screen_label = screen_label_for(screen_look, model.timed_out_until.as_deref());
    let screen_tip = recording.then(|| recording_words(&screen_label));
    let screen = share_button(
        "voice-share",
        LoungeIcon::ScreenShare,
        screen_look,
        screen_label,
        &sem,
        move || screen_controller.toggle_screen_share(),
    )
    .tip(screen_tip);

    let sharing = screen_look == ShareLook::On;

    let leave_controller = controller.clone();
    let leave = IconButton::new("voice-leave", LoungeIcon::PhoneOff, "Leave call")
        .variant(IconButtonVariant::Danger)
        .on_click(move |_, _, _| leave_controller.leave());

    let settings_controller = controller.clone();
    let mut controls = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(if narrow { SPACE_2XS } else { SPACE_XS }))
        .child(if push_to_talk && blocked.is_none() {
            // Hold-to-talk with no keyboard to hold: the web gives touch screens this, and here
            // it's free. The events bubble from the kit button.
            let press = controller.clone();
            let release = controller.clone();
            div()
                .on_mouse_down(MouseButton::Left, move |_, _, _| press.ptt_pressed(true))
                .on_mouse_up(MouseButton::Left, move |_, _, _| release.ptt_pressed(false))
                .child(mic)
                .into_any_element()
        } else {
            mic.into_any_element()
        })
        .child(deafen);
    controls = controls.child(camera);
    let soundboard = soundboard_button(soundboard, controller.clone(), cx);
    if narrow {
        controls = controls.children(soundboard);
        // Screen share lives in "more" here: there's no room for it on a phone-width bar.
        let more_controller = controller.clone();
        // The dot says the share (and its replay) is in "more", as the web's badge does.
        controls = controls.child(with_recording_dot(
            IconButton::new("voice-more", LoungeIcon::Ellipsis, "More call options")
                .tip(more_tip(sharing, recording))
                .on_click(move |_, _, _| more_controller.open_more()),
            sharing || recording,
            sem.role.positive,
        ));
    } else {
        controls = controls
            .child(with_recording_dot(screen, recording, sem.role.positive))
            .when(recording, |controls| {
                controls.child(capture_button(controller.clone(), &sem))
            })
            .children(soundboard)
            .child(
                IconButton::new("voice-settings", LoungeIcon::Settings, "Voice settings")
                    .on_click(move |_, _, _| settings_controller.open_settings()),
            );
    }
    controls = controls.child(leave);

    let row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(SPACE_SM))
        .child(info)
        .child(controls);

    // On a phone the name column is too narrow for why the camera or the share failed.
    let failure_row = narrow.then(|| bar_failure(model)).flatten().map(|failure| {
        div()
            .id("voice-failure")
            .test_support()
            .role(Role::Status)
            .aria_label(failure.clone())
            .aria_live(Live::Polite)
            .min_w_0()
            .pb(px(SPACE_XS))
            .child(
                type_text(t::TEXT_META, failure)
                    .text_color(sem.role.text_secondary)
                    .truncate(),
            )
    });

    // On a phone the name column is too narrow for this, and Cancel needs a real target.
    let touch_row = if narrow {
        reconnecting.map(|attempt| {
            let leave = controller.clone();
            div()
                .id("voice-reconnecting-touch")
                .role(Role::Status)
                .aria_label(format!("Reconnecting voice ({attempt})\u{2026}"))
                .aria_live(Live::Polite)
                .flex()
                .items_center()
                .gap(px(SPACE_XS))
                .min_h(px(44.))
                .child(
                    div()
                        .size(px(10.))
                        .flex_shrink_0()
                        .rounded_full()
                        .border_2()
                        .border_color(sem.role.warning),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        type_text(
                            t::TEXT_META,
                            format!("Reconnecting voice ({attempt})\u{2026}"),
                        )
                        .text_color(sem.role.warning)
                        .truncate(),
                    ),
                )
                .child(
                    div()
                        .id("voice-cancel-reconnect-touch")
                        .flex()
                        .items_center()
                        .min_h(px(44.))
                        .px(px(SPACE_SM))
                        .text_color(sem.role.accent_text)
                        .cursor_pointer()
                        .on_click(move |_, _, _| leave.leave())
                        .child("Cancel"),
                )
        })
    } else {
        None
    };

    div()
        .flex_shrink_0()
        .w_full()
        .px(px(SPACE_SM))
        .pb(px(SPACE_SM))
        .child(
            Card::new("voice-bar")
                .padding(Padding::Md)
                .children(touch_row)
                .children(failure_row)
                .child(row),
        )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineTone {
    Danger,
    Secondary,
}

/// The line under the name on a phone. No room for the subtitle there, but a server mute must say
/// why the mic is greyed: there's no hover to show a tooltip.
fn narrow_line(model: &VoiceStageModel) -> Option<(String, LineTone)> {
    if model.voice.server_muted {
        return Some(("Muted by a moderator".into(), LineTone::Danger));
    }
    cannot_speak(&model.voice).then(|| {
        (
            speak_blocked_reason(model.timed_out_until.as_deref()),
            LineTone::Secondary,
        )
    })
}

/// What the narrow bar's "more" says on hover while it wears the dot: which of the two it means.
fn more_tip(sharing: bool, recording: bool) -> Option<String> {
    let words = "More call options";
    let shared = format!("{words} \u{b7} you're sharing your screen");
    match (sharing, recording) {
        (false, false) => None,
        (true, false) => Some(shared),
        (false, true) => Some(recording_words(words)),
        (true, true) => Some(format!("{shared}, replay is recording")),
    }
}

/// What a push-to-talk mic says: the key opens it, not a press.
pub(crate) fn talk_hint(key: &str) -> String {
    let key = if key.is_empty() { "the key" } else { key };
    format!("Hold {key} to talk")
}

/// The mic button's name: what pressing it does, as the player's mute button says it.
pub(crate) fn mic_name(muted: bool) -> &'static str {
    if muted { "Unmute" } else { "Mute" }
}

/// The deafen button's name, by what pressing it does.
pub(crate) fn deafen_name(deafened: bool) -> &'static str {
    if deafened { "Undeafen" } else { "Deafen" }
}

#[cfg(test)]
mod mic_tests {
    use super::*;
    use crate::dms::rig::{Rig, rig};
    use crate::kit::BehaviourRoot;
    use crate::voice::{CANNOT_SPEAK_REASON, PttState, TileDemand};
    use core::prelude::v1::test;
    use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
    use semaphore_core::model::{
        LoadState, LocalMediaView, SoundboardBlocked, SoundboardSound, SoundboardView, VoiceRoom,
        VoiceView,
    };
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<String>>);

    impl Recorder {
        fn calls(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    impl VoiceController for Recorder {
        fn set_muted(&self, muted: bool) {
            self.0.lock().unwrap().push(format!("muted {muted}"));
        }
        fn set_deafened(&self, _: bool) {}
        fn play_sound(&self, sound_id: String) {
            self.0.lock().unwrap().push(format!("play {sound_id}"));
        }
        fn stop_sound(&self) {
            self.0.lock().unwrap().push("stop".into());
        }
        fn leave(&self) {}
        fn set_video_demands(&self, _: Vec<TileDemand>) {}
    }

    type Body = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

    struct Host(Body);

    impl EventEmitter<()> for Host {}

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            BehaviourRoot::new(div().w(px(288.)).child((self.0)(window, cx)))
        }
    }

    fn stage(status: VoiceStatus, may_speak: bool) -> VoiceStageModel {
        VoiceStageModel {
            voice: VoiceView {
                status,
                room: Some(VoiceRoom::Channel {
                    channel_id: "vc".into(),
                    community_id: Some("c".into()),
                }),
                local: LocalMediaView {
                    may_speak,
                    ..LocalMediaView::default()
                },
                ..VoiceView::default()
            },
            channel_name: "Squad Up".into(),
            ..VoiceStageModel::default()
        }
    }

    fn bar_rig(cx: &mut TestAppContext, model: VoiceStageModel) -> (Rig<Host, ()>, Arc<Recorder>) {
        bar_rig_at(cx, model, false)
    }

    fn bar_rig_at(
        cx: &mut TestAppContext,
        model: VoiceStageModel,
        narrow: bool,
    ) -> (Rig<Host, ()>, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        let controller: Arc<dyn VoiceController> = recorder.clone();
        let soundboard = SoundboardBar::default();
        let rig = rig(cx, 900., move |_, _| {
            let (model, controller, soundboard) =
                (model.clone(), controller.clone(), soundboard.clone());
            Host(Box::new(move |_, cx| {
                voice_bar(&model, &soundboard, narrow, controller.clone(), cx).into_any_element()
            }))
        });
        (rig, recorder)
    }

    fn board_rig(
        cx: &mut TestAppContext,
        blocked: Option<SoundboardBlocked>,
        cooldown_until_ms: Option<u64>,
    ) -> (Rig<Host, ()>, Arc<Recorder>) {
        board_rig_with(cx, blocked, cooldown_until_ms, Some("s1"))
    }

    fn board_rig_with(
        cx: &mut TestAppContext,
        blocked: Option<SoundboardBlocked>,
        cooldown_until_ms: Option<u64>,
        playing: Option<&str>,
    ) -> (Rig<Host, ()>, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        let controller: Arc<dyn VoiceController> = recorder.clone();
        let soundboard = SoundboardBar {
            view: Some(SoundboardView {
                community_id: "c".into(),
                state: LoadState::Ready,
                sounds: vec![SoundboardSound {
                    id: "s1".into(),
                    name: "Airhorn".into(),
                    emoji: None,
                    file_id: "f".into(),
                }],
                playing: playing.map(str::to_owned),
                blocked,
                cooldown_until_ms,
                error: None,
            }),
            open: true,
        };
        let model = stage(VoiceStatus::Connected, true);
        let rig = rig(cx, 900., move |_, _| {
            let (model, controller, soundboard) =
                (model.clone(), controller.clone(), soundboard.clone());
            Host(Box::new(move |_, cx| {
                div()
                    .pt(px(500.))
                    .child(voice_bar(
                        &model,
                        &soundboard,
                        false,
                        controller.clone(),
                        cx,
                    ))
                    .into_any_element()
            }))
        });
        (rig, recorder)
    }

    #[gpui_kit::test]
    fn the_board_plays_and_stops(cx: &mut TestAppContext) {
        let (rig, recorder) = board_rig(cx, None, None);
        rig.click(cx, "sound-s1");
        rig.click(cx, "soundboard-stop");
        assert_eq!(recorder.calls(), ["play s1", "stop"]);
    }

    #[gpui_kit::test]
    fn a_blocked_or_cooling_board_plays_nothing_but_still_stops(cx: &mut TestAppContext) {
        for (blocked, cooldown) in [(Some(SoundboardBlocked::Deafened), None), (None, Some(1))] {
            let (rig, recorder) = board_rig(cx, blocked, cooldown);
            rig.click(cx, "sound-s1");
            rig.click(cx, "soundboard-stop");
            assert_eq!(recorder.calls(), ["stop"]);
        }
    }

    fn look(rig: &Rig<Host, ()>, cx: &mut TestAppContext) -> (String, Option<String>) {
        rig.with(cx, |_, window, _| {
            let node = window.find("voice-mic");
            (
                node.label().unwrap_or_default().to_owned(),
                node.description().map(str::to_owned),
            )
        })
    }

    fn hovered_tip(
        cx: &mut TestAppContext,
        model: VoiceStageModel,
        narrow: bool,
        id: &'static str,
    ) -> Option<String> {
        let controller: Arc<dyn VoiceController> = Arc::new(Recorder::default());
        let soundboard = SoundboardBar::default();
        let rig: Rig<Host, ()> = rig(cx, 900., move |_, _| {
            let (model, controller, soundboard) =
                (model.clone(), controller.clone(), soundboard.clone());
            Host(Box::new(move |_, cx| {
                voice_bar(&model, &soundboard, narrow, controller.clone(), cx).into_any_element()
            }))
        });
        rig.with(cx, move |_, window, cx| window.hover(id, cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        rig.with(cx, |_, window, _| {
            window
                .try_find("tooltip")
                .map(|tip| tip.label().unwrap_or_default().to_owned())
        })
    }

    #[gpui_kit::test]
    fn the_narrow_bar_says_why_the_camera_or_the_share_failed(cx: &mut TestAppContext) {
        fn shown(cx: &mut TestAppContext, model: &VoiceStageModel, narrow: bool) -> Option<String> {
            let (rig, _) = bar_rig_at(cx, model.clone(), narrow);
            said(&rig, cx)
                .into_iter()
                .find(|words| words.contains("failed"))
        }
        let failed = |message: &str| semaphore_core::model::LocalShare::Failed {
            message: message.into(),
        };
        let mut model = stage(VoiceStatus::Connected, true);
        assert_eq!(shown(cx, &model, true), None);
        model.voice.local.screen = failed("the picker was closed");
        let share = "Screen share failed: the picker was closed";
        assert_eq!(shown(cx, &model, true).as_deref(), Some(share));
        model.voice.local.camera = failed("no camera");
        let camera = "Camera failed: no camera";
        assert_eq!(shown(cx, &model, true).as_deref(), Some(camera));
        // The wide bar has the same words under the name.
        assert_eq!(bar_subtitle(&model), camera);
        assert_eq!(shown(cx, &model, false), None);
        // While neither may be sent, a mute is why; it stays under the name.
        model.voice.server_muted = true;
        assert_eq!(shown(cx, &model, true), None);
        let muted = Some(("Muted by a moderator".into(), LineTone::Danger));
        assert_eq!(narrow_line(&model), muted);
    }

    #[gpui_kit::test]
    fn a_push_to_talk_mic_says_to_hold_the_key(cx: &mut TestAppContext) {
        let mut model = stage(VoiceStatus::Connected, true);
        model.ptt = Some(PttState {
            held: false,
            key_label: "V".into(),
        });
        let tip = hovered_tip(cx, model.clone(), false, "voice-mic");
        assert_eq!(tip.as_deref(), Some("Hold V to talk"));
        // A moderator's mute is why the key does nothing, so it wins.
        model.voice.server_muted = true;
        let tip = hovered_tip(cx, model, false, "voice-mic");
        assert_eq!(tip.as_deref(), Some("A moderator muted you"));
    }

    #[gpui_kit::test]
    fn the_buttons_under_the_recording_dot_say_what_it_means(cx: &mut TestAppContext) {
        let call = |sharing: bool, recording: bool| {
            let mut model = stage(VoiceStatus::Connected, true);
            model.voice.local.may_share = true;
            if sharing {
                model.voice.local.screen = semaphore_core::model::LocalShare::On;
            }
            if recording {
                model.voice.replay = ReplayState::Recording {
                    session_id: "s".into(),
                };
            }
            model
        };
        let share = hovered_tip(cx, call(true, true), false, "voice-share").unwrap();
        assert!(share.ends_with(" \u{b7} replay is recording"), "{share}");
        let share = hovered_tip(cx, call(true, false), false, "voice-share").unwrap();
        assert!(!share.contains("recording"), "{share}");
        for (sharing, recording, words) in [
            (false, false, "More call options"),
            (
                true,
                false,
                "More call options \u{b7} you're sharing your screen",
            ),
            (false, true, "More call options \u{b7} replay is recording"),
            (
                true,
                true,
                "More call options \u{b7} you're sharing your screen, replay is recording",
            ),
        ] {
            let tip = hovered_tip(cx, call(sharing, recording), true, "voice-more");
            assert_eq!(tip.as_deref(), Some(words));
        }
    }

    fn said(rig: &Rig<Host, ()>, cx: &mut TestAppContext) -> Vec<String> {
        rig.with(cx, |_, window, _| {
            window
                .find_all_by_role(Role::Status)
                .iter()
                .filter_map(|node| node.label().map(str::to_owned))
                .collect()
        })
    }

    #[gpui_kit::test]
    fn the_call_view_mic_blocks_only_when_connected_and_not_allowed_to_speak(
        cx: &mut TestAppContext,
    ) {
        let blocked = || stage(VoiceStatus::Connected, false);
        let (rig, _) = bar_rig(cx, blocked());
        assert_eq!(
            look(&rig, cx),
            (CANNOT_SPEAK_REASON.into(), Some("unavailable".into()))
        );
        for status in [VoiceStatus::Connecting, VoiceStatus::Reconnecting] {
            let (rig, _) = bar_rig(cx, stage(status, false));
            assert_eq!(look(&rig, cx), ("Mute".into(), None), "{status:?}");
        }
        // A moderator's mute comes first and keeps its wording.
        let mut moderated = blocked();
        moderated.voice.server_muted = true;
        let (rig, _) = bar_rig(cx, moderated);
        assert_eq!(
            look(&rig, cx),
            ("A moderator muted you".into(), Some("unavailable".into()))
        );
        // Push to talk doesn't make the mic look usable when the call won't let you speak.
        let mut ptt = blocked();
        ptt.ptt = Some(PttState {
            held: false,
            key_label: "V".into(),
        });
        let (rig, _) = bar_rig(cx, ptt);
        assert_eq!(
            look(&rig, cx),
            (CANNOT_SPEAK_REASON.into(), Some("unavailable".into()))
        );
        // Connected with may_speak true is an ordinary mic.
        let (rig, _) = bar_rig(cx, stage(VoiceStatus::Connected, true));
        assert_eq!(look(&rig, cx), ("Mute".into(), None));
    }

    #[gpui_kit::test]
    fn a_blocked_call_view_mic_says_why_and_still_works_when_speaking_returns(
        cx: &mut TestAppContext,
    ) {
        let mut connected = stage(VoiceStatus::Connected, false);
        connected.voice.muted = true;
        let (rig, calls) = bar_rig(cx, connected.clone());
        rig.click(cx, "voice-mic");
        assert!(calls.calls().is_empty(), "the mic stays shut");
        assert_eq!(said(&rig, cx), [CANNOT_SPEAK_REASON]);

        // Push to talk is refused the same way: the reason, not a silent no-op.
        let mut ptt = connected.clone();
        ptt.ptt = Some(PttState {
            held: false,
            key_label: "V".into(),
        });
        let (rig, calls) = bar_rig(cx, ptt);
        rig.click(cx, "voice-mic");
        assert!(calls.calls().is_empty());
        assert_eq!(said(&rig, cx), [CANNOT_SPEAK_REASON]);

        // A moderator's mute still says its own reason.
        let mut moderated = connected.clone();
        moderated.voice.server_muted = true;
        let (rig, calls) = bar_rig(cx, moderated);
        rig.click(cx, "voice-mic");
        assert!(calls.calls().is_empty());
        assert_eq!(said(&rig, cx), ["A moderator muted you"]);

        // The right to speak comes back: the button unmutes again.
        let mut allowed = connected;
        allowed.voice.local.may_speak = true;
        let (rig, calls) = bar_rig(cx, allowed);
        assert_eq!(look(&rig, cx), ("Unmute".into(), None));
        rig.click(cx, "voice-mic");
        assert_eq!(calls.calls(), ["muted false"]);
        assert!(said(&rig, cx).is_empty());
    }

    #[gpui_kit::test]
    fn a_disabled_sound_says_it_is_unavailable(cx: &mut TestAppContext) {
        for (blocked, cooldown) in [(Some(SoundboardBlocked::Deafened), None), (None, Some(1))] {
            let (rig, _) = board_rig_with(cx, blocked, cooldown, None);
            let label = rig.with(cx, |_, window, _| {
                window.find("sound-s1").label().map(str::to_owned)
            });
            assert_eq!(label.as_deref(), Some("Play Airhorn, unavailable"));
        }
    }

    fn key(rig: &Rig<Host, ()>, cx: &mut TestAppContext, key: &str) {
        rig.with(cx, |_, window, _| window.activate_window());
        rig.with(cx, |_, window, cx| window.key_down(key, false, cx));
        rig.with(cx, |_, _, _| {});
        rig.with(cx, |_, window, cx| window.key_up(key, cx));
        rig.with(cx, |_, _, _| {});
    }

    /// Tabs along the bar and the board, pressing `press` at every stop, and what played. The
    /// test support sees no focus handle GPUI makes itself, so the press is what shows it.
    fn tab_and_press(
        rig: &Rig<Host, ()>,
        cx: &mut TestAppContext,
        recorder: &Recorder,
        press: &str,
    ) -> Vec<String> {
        let played = || {
            let mut calls = recorder.calls();
            calls.retain(|call| call.starts_with("play"));
            calls
        };
        // Tab is the window's key only once something has the focus, as in the app.
        rig.with(cx, |_, window, cx| window.focus_next(cx));
        for _ in 0..12 {
            key(rig, cx, "tab");
            key(rig, cx, press);
            if !played().is_empty() {
                break;
            }
        }
        played()
    }

    #[gpui_kit::test]
    fn tab_reaches_a_sound_and_enter_and_space_play_it(cx: &mut TestAppContext) {
        for press in ["enter", "space"] {
            let (rig, recorder) = board_rig_with(cx, None, None, None);
            let played = tab_and_press(&rig, cx, &recorder, press);
            assert_eq!(played, ["play s1"], "{press}");
        }
    }

    #[gpui_kit::test]
    fn a_disabled_sound_plays_nothing_from_the_keyboard(cx: &mut TestAppContext) {
        let (rig, recorder) = board_rig_with(cx, None, Some(1), None);
        for press in ["enter", "space"] {
            assert!(tab_and_press(&rig, cx, &recorder, press).is_empty());
        }
    }

    /// The sound was deleted while it plays: Stop stays, as on the web.
    #[gpui_kit::test]
    fn a_deleted_sound_can_still_be_stopped(cx: &mut TestAppContext) {
        let (rig, recorder) = board_rig_with(cx, None, None, Some("gone"));
        let label = rig.with(cx, |_, window, _| {
            window.find("soundboard-stop").label().map(str::to_owned)
        });
        assert_eq!(label.as_deref(), Some("Stop sound"));
        rig.click(cx, "soundboard-stop");
        assert_eq!(recorder.calls(), ["stop"]);
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;
    use std::prelude::rust_2024::test;

    #[test]
    fn the_mic_and_deafen_names_follow_their_state() {
        assert_eq!(mic_name(false), "Mute");
        assert_eq!(mic_name(true), "Unmute");
        assert_eq!(deafen_name(false), "Deafen");
        assert_eq!(deafen_name(true), "Undeafen");
    }
}
