//! The bar along the bottom of a call: where you are, how the connection is, and the controls.
//! The bar is one rounded kit Card; its controls are kit IconButtons with the shared icon set.

use super::connection::ConnectionBars;
use super::model::{VoiceController, VoiceStageModel, bar_subtitle};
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
use semaphore_core::model::{
    CallControl, CallControls, ControlAction, ControlReason, ControlState, ReplayState, VoiceStatus,
};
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

/// Core's reason as the hover text, when it says more than the button's name.
pub(crate) fn reason_tip(control: &CallControl) -> Option<String> {
    control
        .reason_text
        .clone()
        .filter(|text| *text != control.label)
}

/// A camera or screen button, as core says it is.
fn share_button(
    id: &'static str,
    glyph: LoungeIcon,
    control: &CallControl,
    sem: &Sem,
    toggle: impl Fn() + 'static,
) -> IconButton {
    let button = IconButton::new(id, glyph, control.label.clone())
        // On is the kit's toggle; off is quiet.
        .selected(control.state == ControlState::On)
        .disabled(!control.enabled())
        // Why it is off or failed, where the name doesn't say.
        .tip(reason_tip(control))
        .color(if control.state == ControlState::Failed {
            sem.role.danger
        } else {
            sem.role.text
        });
    if control.enabled() {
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
    let popover = open.then(|| soundboard_anchor(view, soundboard.entrance, controller, cx));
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
    entrance: bool,
    controller: Arc<dyn VoiceController>,
    cx: &App,
) -> impl IntoElement + use<> {
    let play = controller.clone();
    let retry = controller.clone();
    let stop = controller.clone();
    let pick = controller.clone();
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
                        on_entrance_sound: entrance.then(|| {
                            Rc::new(move |_: &mut Window, _: &mut App| pick.open_entrance_sound())
                                as Rc<dyn Fn(&mut Window, &mut App)>
                        }),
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
) -> Option<impl IntoElement + use<>> {
    let controls = model.controls()?;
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
                            narrow_line(&controls).map(|(line, tone)| {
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

    let control = &controls.mic;
    // Push to talk's resting state is a closed microphone, as the web's participant has it.
    let live = control.state == ControlState::On;
    let mic_icon = if live {
        LoungeIcon::Mic
    } else {
        LoungeIcon::MicOff
    };
    let holds = control.action == ControlAction::Hold;
    let press = match control.action {
        ControlAction::TurnOn => Some(false),
        ControlAction::TurnOff => Some(true),
        _ => None,
    };
    let mic_controller = controller.clone();
    let said = (!control.enabled()).then(|| control.label.clone());
    let mut mic = IconButton::new("voice-mic", mic_icon, control.label.clone())
        // Where the name alone doesn't say why.
        .tip(mic_tip(control))
        .selected(match control.state {
            ControlState::Failed => voice.mic_off,
            ControlState::Blocked => false,
            _ => !live,
        })
        .variant(if holds && ptt_held {
            IconButtonVariant::Primary
        } else {
            IconButtonVariant::Ghost
        })
        .unavailable(!control.enabled())
        .on_unavailable_press(move |_, window, cx| {
            if let Some(said) = &said {
                announce(said.clone(), Politeness::Polite, window, cx);
            }
        });
    if control.state == ControlState::Failed {
        mic = mic.color(sem.role.danger);
    }
    let speaking = voice
        .participants
        .iter()
        .any(|person| person.is_self && person.speaking);
    mic = mic.transmitting(live && (ptt_held || speaking));
    // With push-to-talk the key decides, as on the web. A tap must not silently unmute.
    if let Some(muted) = press {
        mic = mic.on_click(move |_, _, _| mic_controller.set_muted(muted));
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
        controls.deafen.label.clone(),
    )
    .selected(deafened)
    .on_click(move |_, _, _| deafen_controller.set_deafened(!deafened));

    let camera_on = controls.camera.state == ControlState::On;
    let camera_controller = controller.clone();
    let camera = share_button(
        "voice-camera",
        if camera_on {
            LoungeIcon::Video
        } else {
            LoungeIcon::VideoOff
        },
        &controls.camera,
        &sem,
        move || camera_controller.set_camera(!camera_on),
    );
    let screen_controller = controller.clone();
    let recording = matches!(voice.replay, ReplayState::Recording { .. });
    let screen_tip = recording.then(|| recording_words(&controls.screen.label));
    let screen = share_button(
        "voice-share",
        LoungeIcon::ScreenShare,
        &controls.screen,
        &sem,
        move || screen_controller.toggle_screen_share(),
    )
    .when_some(screen_tip, |button, tip| button.tip(Some(tip)));

    let sharing = controls.screen.state == ControlState::On;

    let leave_controller = controller.clone();
    let leave = IconButton::new("voice-leave", LoungeIcon::PhoneOff, "Leave call")
        .variant(IconButtonVariant::Danger)
        .on_click(move |_, _, _| leave_controller.leave());

    let settings_controller = controller.clone();
    let failure = controls.failure.clone();
    let mut controls = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(if narrow { SPACE_2XS } else { SPACE_XS }))
        .child(if model.ptt.is_some() {
            // Hold-to-talk with no keyboard to hold: the web gives touch screens this, and here
            // it's free. The events bubble from the kit button.
            let press = controller.clone();
            let release = controller.clone();
            let release_out = controller.clone();
            // Nothing opens while rejoining; a release is always heard, whatever the button
            // turned into during the hold.
            let can_press = holds && voice.status == VoiceStatus::Connected;
            div()
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    if can_press {
                        press.ptt_pressed(true);
                    }
                })
                .on_mouse_up(MouseButton::Left, move |_, _, _| release.ptt_pressed(false))
                // Let go off the button. Not while the key holds: that hold is the key's to end.
                .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
                    if !ptt_held {
                        release_out.ptt_pressed(false);
                    }
                })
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
    let failure_row = failure.filter(|_| narrow).map(|failure| {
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

    Some(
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
            ),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineTone {
    Danger,
    Secondary,
}

/// The line under the name on a phone. No room for the subtitle there, but a greyed or failed mic
/// must say why: there's no hover to show a tooltip.
fn narrow_line(controls: &CallControls) -> Option<(String, LineTone)> {
    let tone = match controls.mic.reason {
        Some(ControlReason::ModeratorMuted | ControlReason::DeviceFailed) => LineTone::Danger,
        Some(ControlReason::TimedOut | ControlReason::NotAllowed) => LineTone::Secondary,
        _ => return None,
    };
    Some((controls.mic.reason_text.clone()?, tone))
}

/// The mic's hover words where its name doesn't say why: a device that failed.
pub(crate) fn mic_tip(mic: &CallControl) -> Option<String> {
    (mic.reason == Some(ControlReason::DeviceFailed))
        .then(|| mic.reason_text.clone())
        .flatten()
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

#[cfg(test)]
mod mic_tests {
    use super::*;
    use crate::dms::rig::{Rig, rig};
    use crate::kit::BehaviourRoot;
    use crate::voice::{PttState, TileDemand};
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
        fn open_entrance_sound(&self) {
            self.0.lock().unwrap().push("entrance".into());
        }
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
        fn ptt_pressed(&self, pressed: bool) {
            self.0.lock().unwrap().push(format!("ptt {pressed}"));
        }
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

    const CANNOT_SPEAK: &str = "You can't speak in this channel";

    fn stage(status: VoiceStatus, may_speak: bool) -> VoiceStageModel {
        VoiceStageModel {
            voice: VoiceView {
                status,
                rights_known: status == VoiceStatus::Connected,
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
                voice_bar(&model, &soundboard, narrow, controller.clone(), cx)
                    .expect("a call")
                    .into_any_element()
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
            entrance: true,
            open: true,
        };
        let model = stage(VoiceStatus::Connected, true);
        let rig = rig(cx, 900., move |_, _| {
            let (model, controller, soundboard) =
                (model.clone(), controller.clone(), soundboard.clone());
            Host(Box::new(move |_, cx| {
                div()
                    .pt(px(500.))
                    .children(voice_bar(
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
    fn the_boards_foot_opens_the_entrance_sound_even_when_off(cx: &mut TestAppContext) {
        let (rig, recorder) = board_rig(cx, Some(SoundboardBlocked::Deafened), None);
        rig.click(cx, "soundboard-entrance");
        assert!(recorder.calls().contains(&"entrance".to_owned()));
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
                voice_bar(&model, &soundboard, narrow, controller.clone(), cx)
                    .expect("a call")
                    .into_any_element()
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
        assert_eq!(narrow_line(&model.controls().unwrap()), muted);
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
        assert_eq!(tip.as_deref(), Some("Muted by a moderator"));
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
            (CANNOT_SPEAK.into(), Some("unavailable".into()))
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
            ("Muted by a moderator".into(), Some("unavailable".into()))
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
            (CANNOT_SPEAK.into(), Some("unavailable".into()))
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
        connected.voice.mic_off = true;
        let (rig, calls) = bar_rig(cx, connected.clone());
        rig.click(cx, "voice-mic");
        assert!(calls.calls().is_empty(), "the mic stays shut");
        assert_eq!(said(&rig, cx), [CANNOT_SPEAK]);

        // Push to talk is refused the same way: the reason, not a silent no-op.
        let mut ptt = connected.clone();
        ptt.ptt = Some(PttState {
            held: false,
            key_label: "V".into(),
        });
        let (rig, calls) = bar_rig(cx, ptt);
        rig.click(cx, "voice-mic");
        assert_eq!(calls.calls(), ["ptt false"]);
        assert_eq!(said(&rig, cx), [CANNOT_SPEAK]);

        // A moderator's mute still says its own reason.
        let mut moderated = connected.clone();
        moderated.voice.server_muted = true;
        let (rig, calls) = bar_rig(cx, moderated);
        rig.click(cx, "voice-mic");
        assert!(calls.calls().is_empty());
        assert_eq!(said(&rig, cx), ["Muted by a moderator"]);

        // The right to speak comes back: the button unmutes again.
        let mut allowed = connected;
        allowed.voice.local.may_speak = true;
        let (rig, calls) = bar_rig(cx, allowed);
        assert_eq!(look(&rig, cx), ("Unmute".into(), None));
        rig.click(cx, "voice-mic");
        assert_eq!(calls.calls(), ["muted false"]);
        assert!(said(&rig, cx).is_empty());
    }

    fn label(rig: &Rig<Host, ()>, cx: &mut TestAppContext, id: &'static str) -> String {
        rig.with(cx, move |_, window, _| {
            window.find(id).label().unwrap_or_default().to_owned()
        })
    }

    /// Finding 5: muted with push to talk, the mic is an ordinary button that unmutes, and holding
    /// it opens nothing.
    #[gpui_kit::test]
    fn muted_with_push_to_talk_the_call_view_mic_unmutes(cx: &mut TestAppContext) {
        let mut model = stage(VoiceStatus::Connected, true);
        model.voice.muted = true;
        model.voice.mic_off = true;
        model.ptt = Some(PttState {
            held: false,
            key_label: "V".into(),
        });
        let (rig, calls) = bar_rig(cx, model);
        assert_eq!(label(&rig, cx, "voice-mic"), "Unmute");
        rig.click(cx, "voice-mic");
        // The release also closes a hold that wasn't open.
        assert_eq!(calls.calls(), ["muted false", "ptt false"]);
    }

    fn talking(status: VoiceStatus, held: bool) -> VoiceStageModel {
        let mut model = stage(status, true);
        model.ptt = Some(PttState {
            held,
            key_label: "V".into(),
        });
        model
    }

    /// Presses the mic with the mouse and lets go `off` the button, or on it.
    fn hold_mic(rig: &Rig<Host, ()>, cx: &mut TestAppContext, off: bool) {
        let at = rig.with(cx, |_, window, _| {
            window.find("voice-mic").bounds().center()
        });
        let up = if off { point(px(880.), px(780.)) } else { at };
        let mut vcx = VisualTestContext::from_window(rig.window, cx);
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_move(up, Some(MouseButton::Left), Modifiers::default());
        vcx.simulate_mouse_up(up, MouseButton::Left, Modifiers::default());
        vcx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_hold_let_go_off_the_button_is_released(cx: &mut TestAppContext) {
        let (rig, calls) = bar_rig(cx, talking(VoiceStatus::Connected, false));
        hold_mic(&rig, cx, true);
        assert_eq!(calls.calls(), ["ptt true", "ptt false"]);
    }

    #[gpui_kit::test]
    fn a_press_elsewhere_leaves_the_keys_hold_alone(cx: &mut TestAppContext) {
        let (rig, calls) = bar_rig(cx, talking(VoiceStatus::Connected, true));
        let off = point(px(880.), px(780.));
        let mut vcx = VisualTestContext::from_window(rig.window, cx);
        vcx.simulate_mouse_down(off, MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_up(off, MouseButton::Left, Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(calls.calls(), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn a_hold_is_released_after_the_device_failed_during_it(cx: &mut TestAppContext) {
        let mut model = talking(VoiceStatus::Connected, false);
        model.mic_failed = true;
        let (rig, calls) = bar_rig(cx, model);
        hold_mic(&rig, cx, false);
        // No new hold, and the old one's release is heard. The press is the failed mic's own.
        let calls = calls.calls();
        assert!(calls.contains(&"ptt false".to_owned()), "{calls:?}");
        assert!(!calls.contains(&"ptt true".to_owned()), "{calls:?}");
    }

    #[gpui_kit::test]
    fn rejoining_the_mouse_hold_opens_nothing(cx: &mut TestAppContext) {
        let (rig, calls) = bar_rig(cx, talking(VoiceStatus::Reconnecting, false));
        assert_eq!(label(&rig, cx, "voice-mic"), "Hold V to talk");
        hold_mic(&rig, cx, false);
        assert_eq!(calls.calls(), ["ptt false"]);
    }

    #[gpui_kit::test]
    fn deafened_with_push_to_talk_a_press_in_the_call_view_unmutes(cx: &mut TestAppContext) {
        let mut model = talking(VoiceStatus::Connected, false);
        model.voice.deafened = true;
        model.voice.mic_off = true;
        let (rig, calls) = bar_rig(cx, model);
        rig.click(cx, "voice-mic");
        assert_eq!(calls.calls(), ["muted false", "ptt false"]);
        assert_eq!(said(&rig, cx), Vec::<String>::new());
    }

    #[gpui_kit::test]
    fn a_camera_greyed_out_says_why_on_hover(cx: &mut TestAppContext) {
        let why = "Reconnecting voice\u{2026}";
        for id in ["voice-camera", "voice-share"] {
            let model = stage(VoiceStatus::Reconnecting, true);
            assert_eq!(
                hovered_tip(cx, model, false, id).as_deref(),
                Some(why),
                "{id}"
            );
        }
    }

    #[gpui_kit::test]
    fn joining_and_rejoining_the_call_view_never_says_video_is_refused(cx: &mut TestAppContext) {
        for status in [VoiceStatus::Connecting, VoiceStatus::Reconnecting] {
            let (rig, _) = bar_rig(cx, stage(status, false));
            assert_eq!(
                label(&rig, cx, "voice-camera"),
                "Turn on camera",
                "{status:?}"
            );
            assert_eq!(label(&rig, cx, "voice-share"), "Share screen", "{status:?}");
        }
    }

    #[gpui_kit::test]
    fn the_call_view_says_the_microphone_failed(cx: &mut TestAppContext) {
        let why = "The microphone isn't available, so you're listening only.";
        let mut model = stage(VoiceStatus::Connected, true);
        model.mic_failed = true;
        assert_eq!(bar_subtitle(&model), why);
        let line = narrow_line(&model.controls().unwrap());
        assert_eq!(line, Some((why.to_owned(), LineTone::Danger)));
        let tip = hovered_tip(cx, model, false, "voice-mic");
        assert_eq!(tip.as_deref(), Some(why));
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
