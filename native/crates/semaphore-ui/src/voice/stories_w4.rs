//! W4 stories: the incoming call, DM call buttons, the participant menu and kick confirm, server
//! mutes, the soundboard and the debug panel.

use super::debug::{DebugActions, voice_debug_panel};
use super::incoming::{
    DmCallActions, DmCallState, IncomingActions, IncomingProps, dm_call_controls,
    incoming_call_banner,
};
use super::menu::{ParticipantMenu, ParticipantMenuModel, VoiceMenuModeration};
use super::model::display_name;
use super::remove::{RemoveFromCallDialog, RemoveRun};
use super::soundboard::SoundboardBar;
use super::stories::{camera, model, person, stage_entity, stage_entity_as_is};
use super::{QualityLevel, VoiceStageModel};
use crate::auth::{AuthScreen, AuthStep};
use crate::kit::{Variant, text};
use crate::stories::{Story, StoryEnv};
use crate::theme::SemTheme;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    CAMERA_NOT_ALLOWED, ConnectionQuality, ErrorView, IncomingCallView, JoinFailure,
    JoinFailureClass, LoadState, LocalShare, MediaDiagnostics, ParticipantView, PlayingSoundView,
    SCREEN_NOT_ALLOWED, SoundboardBlocked, SoundboardSound, SoundboardView, UserView,
    VoiceDiagnosticEvent, VoiceDiagnosticsView, VoiceModerationCaps, VoiceStatus, VoiceView,
};
use std::rc::Rc;

type Build = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Draws whatever `build` makes, on the page's background.
struct Frame {
    build: Build,
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem();
        div()
            .size_full()
            .relative()
            .bg(sem.role.ground)
            .text_color(sem.role.text)
            .child((self.build)(window, cx))
    }
}

fn frame(cx: &mut App, build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> AnyView {
    cx.new(|_| Frame {
        build: Box::new(build),
    })
    .into()
}

fn noop() -> crate::kit::Action {
    Rc::new(|_, _| {})
}

fn is_phone(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < 600.
}

/// A page under a strip: the strip, then something that reads as the app.
fn page_under(strip: AnyElement, cx: &App) -> AnyElement {
    let sem = cx.sem();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(strip)
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(sem.role.text_dim)
                .child("Conversation"),
        )
        .into_any_element()
}

// Incoming call.

/// The banner over "Add a server", laid over the screen as the app does.
fn incoming_over_add_server(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let screen = cx.new(|cx| {
        let step = AuthStep::ServerUrl {
            testing: false,
            error: None,
        };
        let mut screen = AuthScreen::new(step, window, cx);
        screen.set_server_cancel(true, cx);
        screen
    });
    let ava = caller("Ava Chen", true);
    let call = ring("Ava Chen", ava);
    frame(cx, move |window, cx| {
        let props = IncomingProps {
            touch: is_phone(window),
            server: Some("Harbor".into()),
            ..IncomingProps::default()
        };
        let actions = IncomingActions {
            on_accept: noop(),
            on_decline: noop(),
        };
        div()
            .relative()
            .size_full()
            .child(screen.clone())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .occlude()
                    .child(incoming_call_banner(&call, &props, actions, cx)),
            )
            .into_any_element()
    })
}

fn caller(name: &str, avatar: bool) -> UserView {
    let key = name.to_lowercase().replace(' ', "-");
    UserView {
        id: format!("u-{key}"),
        username: key.clone(),
        display_name: Some(name.to_owned()),
        avatar_file_id: avatar.then(|| format!("avatar:{key}:{}", name.replace(' ', "%20"))),
    }
}

fn ring(group: &str, from: UserView) -> IncomingCallView {
    IncomingCallView {
        dm_group_id: "dm-1".into(),
        group_name: group.into(),
        caller: from,
        is_group: false,
        started_at_ms: 0,
        expires_at_ms: 30_000,
        call_elsewhere: None,
    }
}

fn incoming(cx: &mut App, call: IncomingCallView, props: IncomingProps) -> AnyView {
    frame(cx, move |window, cx| {
        let props = IncomingProps {
            touch: is_phone(window),
            ..props.clone()
        };
        let banner = incoming_call_banner(
            &call,
            &props,
            IncomingActions {
                on_accept: noop(),
                on_decline: noop(),
            },
            cx,
        )
        .into_any_element();
        page_under(banner, cx)
    })
}

fn incoming_one(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    let ava = caller("Ava Chen", true);
    incoming(cx, ring("Ava Chen", ava), IncomingProps::default())
}

fn incoming_server(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    let ava = caller("Ava Chen", true);
    incoming(
        cx,
        ring("Ava Chen", ava),
        IncomingProps {
            server: Some("Harbor".into()),
            ..IncomingProps::default()
        },
    )
}

fn incoming_server_long(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    let ava = caller("Ava Chen", true);
    incoming(
        cx,
        ring("Ava Chen", ava),
        IncomingProps {
            server: Some("The server with a name far longer than the banner can hold".into()),
            ..IncomingProps::default()
        },
    )
}

fn incoming_group(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    incoming(
        cx,
        ring("Weekend plans", caller("Devraj Patel", true)),
        IncomingProps {
            is_group: true,
            ..IncomingProps::default()
        },
    )
}

fn incoming_long(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    incoming(
        cx,
        ring(
            "A group with a name that goes on far longer than any banner could hold",
            caller(
                "Someone With An Unreasonably Long Display Name Indeed",
                false,
            ),
        ),
        IncomingProps {
            is_group: true,
            ..IncomingProps::default()
        },
    )
}

fn incoming_accepting(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    incoming(
        cx,
        ring("Ava Chen", caller("Ava Chen", true)),
        IncomingProps {
            accepting: true,
            ..IncomingProps::default()
        },
    )
}

/// The ring under a named theme: the accent and danger are red in two of them, Accept stays green.
fn incoming_themed(id: &str, cx: &mut App) -> AnyView {
    let theme = semaphore_design::THEMES
        .iter()
        .find(|theme| theme.id == id)
        .expect("a named theme");
    crate::theme::apply(crate::theme::ThemeInput::named(theme), cx);
    let ava = caller("Ava Chen", true);
    incoming(cx, ring("Ava Chen", ava), IncomingProps::default())
}

fn incoming_fire_truck(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    incoming_themed("fire-truck", cx)
}

fn incoming_cherry_cola(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    incoming_themed("cherry-cola", cx)
}

fn incoming_pine(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    incoming_themed("pine", cx)
}

// DM call buttons.

fn dm_controls(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    frame(cx, |_, cx| {
        let sem = cx.sem().clone();
        let states = [
            ("Idle", DmCallState::Idle),
            ("Joining", DmCallState::Joining),
            ("In this call", DmCallState::InThisCall),
            ("In another call", DmCallState::InOtherCall),
            ("Not loaded", DmCallState::NotReady),
        ];
        div()
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(states.into_iter().map(|(label, state)| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .max_w(px(420.))
                    .h(px(48.))
                    .px(px(16.))
                    .bg(sem.role.surface)
                    .border_b_1()
                    .border_color(sem.role.hairline)
                    .child(text(Variant::Subtitle1, label).text_color(sem.role.text))
                    .child(dm_call_controls(
                        state,
                        DmCallActions {
                            on_voice: noop(),
                            on_video: noop(),
                        },
                        cx,
                    ))
            }))
            .into_any_element()
    })
}

// The participant menu, over the call.

fn people() -> Vec<ParticipantView> {
    let mut people: Vec<_> = (0..4).map(person).collect();
    people[1].speaking = true;
    people[2].muted = true;
    people
}

struct MenuFrame {
    stage: AnyView,
    /// The menu, or W5's kick dialog its Kick opens (the app's, `ModerationDialog`).
    menu: AnyView,
}

impl Render for MenuFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(self.stage.clone())
            .child(self.menu.clone())
    }
}

fn menu_story(
    target: ParticipantView,
    volume_percent: u32,
    caps: VoiceModerationCaps,
    in_channel: bool,
    kick: Option<(&'static str, bool, Option<&'static str>)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    // A moderator who may kick may time out and ban too, as the default roles have it.
    let moderation = VoiceMenuModeration {
        can_timeout: caps.can_kick,
        can_remove_timeout: caps.can_kick,
        can_ban: caps.can_kick,
        can_kick: caps.can_kick,
        timed_out: false,
    };
    menu_story_with(
        target,
        volume_percent,
        caps,
        moderation,
        in_channel,
        kick,
        false,
        false,
        false,
        window,
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
fn menu_story_with(
    target: ParticipantView,
    volume_percent: u32,
    caps: VoiceModerationCaps,
    moderation: VoiceMenuModeration,
    in_channel: bool,
    kick: Option<(&'static str, bool, Option<&'static str>)>,
    timeout_open: bool,
    bottom: bool,
    soundboard_muted: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let mut call = model(people());
    if !in_channel {
        call.is_dm = true;
        call.channel_name = "Ava Chen".into();
    }
    if let Some(found) = call
        .voice
        .participants
        .iter_mut()
        .find(|p| p.identity == target.identity)
    {
        *found = target.clone();
    }
    let stage = stage_entity(call, window, cx).into();
    let phone = is_phone(window);
    if let Some((reason, busy, error)) = kick {
        let user = target.user.clone();
        let dialog = cx.new(|cx| {
            let mut dialog = crate::moderation::ModerationDialog::new(window, cx);
            dialog.open_kick(user, window, cx);
            dialog.set_reason(reason, window, cx);
            dialog.set_busy(busy, cx);
            if let Some(error) = error {
                dialog.set_error(Some(error.into()), cx);
            }
            dialog
        });
        return cx
            .new(|_| MenuFrame {
                stage,
                menu: dialog.into(),
            })
            .into();
    }
    let menu = cx.new(|cx| {
        let mut menu = ParticipantMenu::new(
            ParticipantMenuModel {
                participant: target,
                volume_percent,
                screen_share_volume_percent: 100,
                soundboard_muted,
                caps,
                in_channel,
                moderation,
            },
            point(
                px(if phone { 80. } else { 360. }),
                // At the bottom: the window pushes the menu up, and the submenu with it.
                if bottom {
                    window.viewport_size().height - px(40.)
                } else {
                    px(140.)
                },
            ),
            window,
            cx,
        );
        menu.set_timeout_open(timeout_open, cx);
        menu
    });
    cx.new(|_| MenuFrame {
        stage,
        menu: menu.into(),
    })
    .into()
}

const MODERATOR: VoiceModerationCaps = VoiceModerationCaps {
    can_server_mute: true,
    can_kick: true,
};
const MEMBER: VoiceModerationCaps = VoiceModerationCaps {
    can_server_mute: false,
    can_kick: false,
};

fn menu_member(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(person(2), 100, MEMBER, true, None, window, cx)
}

fn menu_self(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(person(0), 100, MODERATOR, true, None, window, cx)
}

fn menu_moderator(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(person(2), 100, MODERATOR, true, None, window, cx)
}

fn menu_server_muted(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut target = person(2);
    target.server_muted = true;
    target.muted = true;
    menu_story(target, 100, MODERATOR, true, None, window, cx)
}

fn menu_mute_only(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let caps = VoiceModerationCaps {
        can_server_mute: true,
        can_kick: false,
    };
    menu_story(person(2), 100, caps, true, None, window, cx)
}

/// May kick and nothing else: no Timeout or Ban either.
fn menu_kick_only(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let caps = VoiceModerationCaps {
        can_server_mute: false,
        can_kick: true,
    };
    // As presence answers someone without MUTE_PARTICIPANT.
    let mut target = person(2);
    target.can_moderate = Some(false);
    let moderation = VoiceMenuModeration {
        can_kick: true,
        ..VoiceMenuModeration::default()
    };
    menu_story_with(
        target, 100, caps, moderation, true, None, false, false, false, window, cx,
    )
}

/// Opened low in the window: the lengths move up to stay inside it.
fn menu_timeout_bottom(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story_with(
        person(2),
        100,
        MODERATOR,
        ALL_MODERATION,
        true,
        None,
        true,
        true,
        false,
        window,
        cx,
    )
}

fn menu_silenced(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(person(2), 0, MEMBER, true, None, window, cx)
}

fn menu_loud(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(person(2), 200, MEMBER, true, None, window, cx)
}

fn menu_dm(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(person(1), 100, MODERATOR, false, None, window, cx)
}

/// Their screen share carries audio: the menu offers the share's own slider under the mic's.
fn menu_screen_share(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut target = person(2);
    target.screen_share = camera(2);
    target.screen_share_audio = true;
    menu_story(target, 100, MEMBER, true, None, window, cx)
}

const ALL_MODERATION: VoiceMenuModeration = VoiceMenuModeration {
    can_timeout: true,
    can_remove_timeout: true,
    can_ban: true,
    can_kick: true,
    timed_out: false,
};

/// "Timeout ›" opened: the web's six lengths beside it.
fn menu_timeout_open(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story_with(
        person(2),
        100,
        MODERATOR,
        ALL_MODERATION,
        true,
        None,
        true,
        false,
        false,
        window,
        cx,
    )
}

/// They're timed out: "Remove Timeout" stands in for "Timeout ›".
fn menu_timed_out(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let moderation = VoiceMenuModeration {
        timed_out: true,
        ..ALL_MODERATION
    };
    menu_story_with(
        person(2),
        100,
        MODERATOR,
        moderation,
        true,
        None,
        false,
        false,
        false,
        window,
        cx,
    )
}

/// May ban but not kick or time out (a custom role): Ban alone under its own divider.
fn menu_ban_only(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let moderation = VoiceMenuModeration {
        can_ban: true,
        ..VoiceMenuModeration::default()
    };
    menu_story_with(
        person(2),
        100,
        MEMBER,
        moderation,
        true,
        None,
        false,
        false,
        false,
        window,
        cx,
    )
}

/// The ban dialog the menu's "Ban…" opens: W5's, with its length and reason.
/// "Remove from call" asks first (#1270); `answered` presses Remove, and the server refuses.
fn remove_story(answered: bool, window: &mut Window, cx: &mut App) -> AnyView {
    let stage = stage_entity(model(people()), window, cx).into();
    let name = display_name(&person(2)).to_owned();
    let run: RemoveRun =
        Rc::new(|_, _| Task::ready(Err("You can only remove someone you outrank".to_owned())));
    let dialog = cx.new(|_| {
        let dialog = RemoveFromCallDialog::new(name, run);
        if answered { dialog.answered() } else { dialog }
    });
    cx.new(|_| MenuFrame {
        stage,
        menu: dialog.into(),
    })
    .into()
}

fn remove_confirm(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    remove_story(false, window, cx)
}

fn remove_refused(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    remove_story(true, window, cx)
}

/// A moderator's menu on someone who outranks them: presence says no mute or removal (#1274), and
/// the rank allows no kick, timeout or ban either.
fn menu_outranked(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut target = person(2);
    target.can_moderate = Some(false);
    menu_story_with(
        target,
        100,
        MODERATOR,
        VoiceMenuModeration::default(),
        true,
        None,
        false,
        false,
        false,
        window,
        cx,
    )
}

fn ban_confirm(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let call = model(people());
    let stage = stage_entity(call, window, cx).into();
    let user = person(2).user;
    let dialog = cx.new(|cx| {
        let mut dialog = crate::moderation::ModerationDialog::new(window, cx);
        dialog.open_ban(user, window, cx);
        dialog
    });
    cx.new(|_| MenuFrame {
        stage,
        menu: dialog.into(),
    })
    .into()
}

fn kick_confirm(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(
        person(2),
        100,
        MODERATOR,
        true,
        Some(("", false, None)),
        window,
        cx,
    )
}

fn kick_reason(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(
        person(2),
        100,
        MODERATOR,
        true,
        Some(("Spamming the soundboard", false, None)),
        window,
        cx,
    )
}

fn kick_busy(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(
        person(2),
        100,
        MODERATOR,
        true,
        Some(("Spamming the soundboard", true, None)),
        window,
        cx,
    )
}

fn kick_error(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story(
        person(2),
        100,
        MODERATOR,
        true,
        Some((
            "",
            false,
            Some("You can't kick someone with a role at or above yours."),
        )),
        window,
        cx,
    )
}

// Server mutes.

fn server_muted_me(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut people = people();
    people[0].server_muted = true;
    people[0].muted = true;
    let mut call = model(people);
    call.voice.server_muted = true;
    call.voice.muted = true;
    call.voice.mic_off = true;
    call.voice.local.may_speak = false;
    stage_entity(call, window, cx).into()
}

fn cannot_speak(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.voice.muted = true;
    call.voice.mic_off = true;
    call.voice.local.may_speak = false;
    stage_entity(call, window, cx).into()
}

fn timed_out(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.voice.muted = true;
    call.voice.mic_off = true;
    call.voice.local.may_speak = false;
    call.voice.local.may_camera = false;
    call.voice.local.may_share = false;
    call.timed_out_until = Some("3:40 PM".into());
    stage_entity(call, window, cx).into()
}

/// The microphone couldn't be opened: listen-only.
fn mic_failed(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.mic_failed = true;
    stage_entity(call, window, cx).into()
}

/// Rejoining with the camera off: no word about rights that aren't known.
fn reconnecting_camera_off(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.voice.status = VoiceStatus::Reconnecting;
    call.voice.rights_known = false;
    call.voice.local = Default::default();
    call.reconnect_attempt = Some(2);
    stage_entity(call, window, cx).into()
}

/// Rejoining with push to talk: the mic stays the key's button.
fn ptt_reconnecting(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.voice.status = VoiceStatus::Reconnecting;
    call.voice.rights_known = false;
    call.voice.local = Default::default();
    call.reconnect_attempt = Some(2);
    call.ptt = Some(crate::voice::PttState {
        held: false,
        key_label: "V".into(),
    });
    stage_entity(call, window, cx).into()
}

/// The camera taken away with the right to video, the rest still allowed.
fn camera_withdrawn(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.voice.local.camera = LocalShare::Failed {
        message: CAMERA_NOT_ALLOWED.into(),
    };
    call.voice.local.may_camera = false;
    stage_entity(call, window, cx).into()
}

/// The share taken away with the right to it.
fn share_withdrawn(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.voice.local.screen = LocalShare::Failed {
        message: SCREEN_NOT_ALLOWED.into(),
    };
    call.voice.local.may_share = false;
    stage_entity(call, window, cx).into()
}

/// A timeout that took a running camera: the timeout is the line, not the camera.
fn camera_timed_out(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    call.voice.muted = true;
    call.voice.mic_off = true;
    call.voice.local.camera = LocalShare::Failed {
        message: CAMERA_NOT_ALLOWED.into(),
    };
    call.voice.local.may_speak = false;
    call.voice.local.may_camera = false;
    call.voice.local.may_share = false;
    call.timed_out_until = Some("3:40 PM".into());
    stage_entity(call, window, cx).into()
}

fn server_muted_others(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut people: Vec<_> = (0..8).map(person).collect();
    people[1].server_muted = true;
    people[1].muted = true;
    people[2].muted = true;
    people[3].server_muted = true;
    people[3].deafened = true;
    people[4].camera = camera(4);
    people[4].server_muted = true;
    stage_entity(model(people), window, cx).into()
}

// The replay buffer recording a share: Capture on the bar, the dot on the share button (in "more"
// at phone width).

fn bar_recording(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    recording_stage(window, cx)
}

/// The stage of a call whose share's replay records (the bar shows Capture), for the shell's
/// story of a toast over the stage.
pub(crate) fn recording_stage(window: &mut Window, cx: &mut App) -> AnyView {
    let mut model = model(people());
    model.voice.local.screen = semaphore_core::model::LocalShare::On;
    model.voice.local.may_share = true;
    model.voice.replay = semaphore_core::model::ReplayState::Recording {
        session_id: "session-1".into(),
    };
    let stage = stage_entity(model, window, cx);
    stage.update(cx, |stage, cx| {
        stage.set_soundboard(
            SoundboardBar {
                view: Some(board(LoadState::Ready, some_sounds())),
                open: false,
                entrance: true,
            },
            cx,
        )
    });
    stage.into()
}

// The soundboard, open over the bar.

fn sound(index: usize, name: &str, emoji: Option<&str>) -> SoundboardSound {
    SoundboardSound {
        id: format!("s{index}"),
        name: name.into(),
        emoji: emoji.map(str::to_owned),
        file_id: format!("file-s{index}"),
    }
}

fn some_sounds() -> Vec<SoundboardSound> {
    vec![
        sound(1, "Airhorn", Some("\u{1f4ef}")),
        sound(2, "Applause", Some("\u{1f44f}")),
        sound(3, "Drum roll", Some("\u{1f941}")),
        sound(4, "Sad trombone", Some("\u{1f3ba}")),
        sound(5, "Bruh", None),
    ]
}

fn soundboard_story(view: SoundboardView, window: &mut Window, cx: &mut App) -> AnyView {
    let stage = stage_entity(model(people()), window, cx);
    stage.update(cx, |stage, cx| {
        stage.set_soundboard(
            SoundboardBar {
                view: Some(view),
                open: true,
                entrance: true,
            },
            cx,
        )
    });
    stage.into()
}

/// A ready soundboard, for other modules' stories (the call bar's More).
pub(crate) fn sample_soundboard() -> SoundboardView {
    board(LoadState::Ready, some_sounds())
}

fn board(state: LoadState, sounds: Vec<SoundboardSound>) -> SoundboardView {
    SoundboardView {
        community_id: "c1".into(),
        state,
        sounds,
        playing: None,
        error: None,
        blocked: None,
        cooldown_until_ms: None,
    }
}

fn failure(message: &str) -> ErrorView {
    ErrorView {
        code: "network".into(),
        message: message.into(),
        retryable: true,
        retry_after_ms: None,
    }
}

fn soundboard_loading(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    soundboard_story(board(LoadState::Loading, Vec::new()), window, cx)
}

fn soundboard_empty(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    soundboard_story(board(LoadState::Ready, Vec::new()), window, cx)
}

fn soundboard_error(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    soundboard_story(
        board(
            LoadState::Failed {
                error: failure("The server didn't answer"),
            },
            Vec::new(),
        ),
        window,
        cx,
    )
}

fn soundboard_grid(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    soundboard_story(board(LoadState::Ready, some_sounds()), window, cx)
}

fn soundboard_many(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let sounds = (0..20)
        .map(|index| {
            sound(
                index,
                &format!("A sound with a really long name number {index}"),
                (index % 3 != 0).then_some("\u{1f3b5}"),
            )
        })
        .collect();
    soundboard_story(board(LoadState::Ready, sounds), window, cx)
}

fn soundboard_starting(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut view = board(LoadState::Ready, some_sounds());
    view.playing = Some("s2".into());
    soundboard_story(view, window, cx)
}

fn soundboard_cooldown(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut view = board(LoadState::Ready, some_sounds());
    view.cooldown_until_ms = Some(1_000);
    soundboard_story(view, window, cx)
}

fn soundboard_blocked_story(
    blocked: SoundboardBlocked,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let mut view = board(LoadState::Ready, some_sounds());
    view.blocked = Some(blocked);
    soundboard_story(view, window, cx)
}

fn soundboard_deafened(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    soundboard_blocked_story(SoundboardBlocked::Deafened, window, cx)
}

fn soundboard_server_muted(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    soundboard_blocked_story(SoundboardBlocked::ServerMuted, window, cx)
}

fn soundboard_cannot_speak(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    soundboard_blocked_story(SoundboardBlocked::CannotSpeak, window, cx)
}

fn soundboard_long_stop(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let name = "A sound with a really long name that goes on and on";
    let mut view = board(LoadState::Ready, vec![sound(1, name, None)]);
    view.playing = Some("s1".into());
    soundboard_story(view, window, cx)
}

/// Sound badges on tiles: with an emoji, without one, and a long name.
fn sound_badges(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(people());
    let playing = |index: usize, name: &str, emoji: Option<&str>| PlayingSoundView {
        play_id: format!("play-{index}"),
        user_id: person(index).user.id,
        name: name.into(),
        emoji: emoji.map(str::to_owned),
    };
    call.voice.sounds_playing = vec![
        playing(0, "Airhorn", Some("\u{1f4ef}")),
        playing(1, "Bruh", None),
        playing(
            2,
            "A sound with a really long name that goes on and on",
            Some("\u{1f3ba}"),
        ),
    ];
    stage_entity(call, window, cx).into()
}

/// One person playing a sound on a tile that also has the stage's own marks or buttons at its top
/// left: their camera alone, a camera not watched, and a poor connection.
fn sounding(camera_on: bool) -> VoiceStageModel {
    let mut person = person(1);
    person.muted = true;
    person.camera = camera_on.then(|| camera(1)).flatten();
    let user_id = person.user.id.clone();
    let mut call = model(vec![person]);
    call.voice.sounds_playing = vec![PlayingSoundView {
        play_id: "play-1".into(),
        user_id,
        name: "A sound with a really long name that goes on and on".into(),
        emoji: Some("\u{1f4ef}".into()),
    }];
    call
}

fn sound_badge_camera_alone(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage_entity(sounding(true), window, cx).into()
}

fn sound_badge_unwatched(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage_entity_as_is(sounding(true), window, cx).into()
}

fn sound_badge_poor_connection(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = sounding(false);
    let identity = call.voice.participants[0].identity.clone();
    call.quality.insert(identity, QualityLevel::Poor);
    stage_entity(call, window, cx).into()
}

/// The sound was deleted while it plays: Stop stays.
fn soundboard_deleted_stop(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut view = board(LoadState::Ready, some_sounds());
    view.playing = Some("deleted".into());
    soundboard_story(view, window, cx)
}

fn menu_soundboard_muted(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    menu_story_with(
        person(2),
        100,
        MEMBER,
        VoiceMenuModeration::default(),
        true,
        None,
        false,
        false,
        true,
        window,
        cx,
    )
}

fn soundboard_play_error(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut view = board(LoadState::Ready, some_sounds());
    view.error = Some(failure("the call refused the soundboard track"));
    soundboard_story(view, window, cx)
}

fn soundboard_closed(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let stage = stage_entity(model(people()), window, cx);
    stage.update(cx, |stage, cx| {
        stage.set_soundboard(
            SoundboardBar {
                view: Some(board(LoadState::Ready, some_sounds())),
                open: false,
                entrance: true,
            },
            cx,
        )
    });
    stage.into()
}

// The debug panel.

fn diagnostics(status: VoiceStatus) -> VoiceDiagnosticsView {
    VoiceDiagnosticsView {
        status,
        server_host: Some("livekit.example.org".into()),
        media: Some(MediaDiagnostics {
            candidate_types: vec!["host".into(), "srflx".into()],
            rtt_ms: Some(42),
            packet_loss_pct: Some(0.4),
            jitter_ms: Some(3),
            sending: None,
            audio_codec: Some("opus".into()),
            bitrate_in_kbps: Some(96),
            bitrate_out_kbps: Some(48),
        }),
        last_failure: None,
        events: vec![
            VoiceDiagnosticEvent {
                at_ms: 36_000_000,
                message: "Joining general-voice".into(),
            },
            VoiceDiagnosticEvent {
                at_ms: 36_001_250,
                message: "Connected to livekit.example.org".into(),
            },
            VoiceDiagnosticEvent {
                at_ms: 36_004_000,
                message: "Tobias Weber joined".into(),
            },
        ],
    }
}

fn debug_voice(status: VoiceStatus) -> VoiceView {
    let mut people = people();
    people[1].quality = ConnectionQuality::Excellent;
    people[2].quality = ConnectionQuality::Poor;
    people[3].quality = ConnectionQuality::Good;
    people[3].server_muted = true;
    people[0].quality = ConnectionQuality::Excellent;
    let mut voice = model(people).voice;
    voice.status = status;
    voice
}

fn debug_story(diag: VoiceDiagnosticsView, voice: VoiceView, cx: &mut App) -> AnyView {
    frame(cx, move |window, cx| {
        let phone = is_phone(window);
        let panel = voice_debug_panel(
            &diag,
            &voice,
            phone,
            DebugActions {
                on_refresh: noop(),
                on_copy: noop(),
                on_close: noop(),
            },
            cx,
        );
        div()
            .size_full()
            .flex()
            .justify_end()
            .items_start()
            .when(!phone, |area| area.p(px(16.)))
            .child(panel)
            .into_any_element()
    })
}

fn debug_disconnected(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    let diag = VoiceDiagnosticsView {
        server_host: None,
        media: None,
        events: Vec::new(),
        ..diagnostics(VoiceStatus::Disconnected)
    };
    debug_story(diag, VoiceView::default(), cx)
}

fn debug_connecting(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    let diag = VoiceDiagnosticsView {
        media: None,
        ..diagnostics(VoiceStatus::Connecting)
    };
    let mut voice = debug_voice(VoiceStatus::Connecting);
    voice.participants.truncate(1);
    debug_story(diag, voice, cx)
}

fn debug_connected(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    debug_story(
        diagnostics(VoiceStatus::Connected),
        debug_voice(VoiceStatus::Connected),
        cx,
    )
}

fn debug_failure(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    let diag = VoiceDiagnosticsView {
        media: None,
        last_failure: Some(JoinFailure {
            class: JoinFailureClass::MediaUnreachable,
            message: "Couldn't reach the media server: ICE gathering timed out after 15 s".into(),
            duration_ms: 15_230,
            at_ms: 36_100_000,
        }),
        ..diagnostics(VoiceStatus::Disconnected)
    };
    let voice = VoiceView {
        error: Some("Couldn't reach the media server".into()),
        ..VoiceView::default()
    };
    debug_story(diag, voice, cx)
}

fn debug_long_log(_: &StoryEnv, _: &mut Window, cx: &mut App) -> AnyView {
    let mut diag = diagnostics(VoiceStatus::Reconnecting);
    diag.events = (0..80)
        .map(|index| VoiceDiagnosticEvent {
            at_ms: 36_000_000 + index * 1_500,
            message: if index % 7 == 0 {
                format!(
                    "Reconnect attempt {index}: signal connection closed before the room answered, \
                     trying again with a fresh token"
                )
            } else {
                format!("Track subscribed: TR_mic{index}")
            },
        })
        .collect();
    let mut voice = debug_voice(VoiceStatus::Reconnecting);
    voice.reconnect_attempt = Some(3);
    debug_story(diag, voice, cx)
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("voice-incoming", incoming_one),
        Story::new("voice-incoming-over-add-server", incoming_over_add_server),
        Story::new("voice-incoming-server", incoming_server),
        Story::new("voice-incoming-server-long", incoming_server_long),
        Story::new("voice-incoming-group", incoming_group),
        Story::new("voice-incoming-long", incoming_long),
        Story::new("voice-incoming-accepting", incoming_accepting),
        Story::new("voice-incoming-fire-truck", incoming_fire_truck),
        Story::new("voice-incoming-cherry-cola", incoming_cherry_cola),
        Story::new("voice-incoming-pine", incoming_pine),
        Story::new("voice-dm-controls", dm_controls),
        Story::new("voice-menu-member", menu_member),
        Story::new("voice-menu-self", menu_self),
        Story::new("voice-menu-moderator", menu_moderator),
        Story::new("voice-menu-server-muted", menu_server_muted),
        Story::new("voice-menu-mute-only", menu_mute_only),
        Story::new("voice-menu-kick-only", menu_kick_only),
        Story::new("voice-menu-silenced", menu_silenced),
        Story::new("voice-menu-soundboard-muted", menu_soundboard_muted),
        Story::new("voice-menu-loud", menu_loud),
        Story::new("voice-menu-dm", menu_dm),
        Story::new("voice-menu-screen-share", menu_screen_share),
        Story::new("voice-menu-timeout-open", menu_timeout_open),
        Story::new("voice-menu-timeout-bottom", menu_timeout_bottom),
        Story::new("voice-menu-timed-out", menu_timed_out),
        Story::new("voice-menu-ban-only", menu_ban_only),
        Story::new("voice-menu-ban-confirm", ban_confirm),
        Story::new("voice-menu-outranked", menu_outranked),
        Story::new("voice-menu-remove-confirm", remove_confirm),
        Story::new("voice-menu-remove-refused", remove_refused),
        Story::new("voice-kick-confirm", kick_confirm),
        Story::new("voice-kick-reason", kick_reason),
        Story::new("voice-kick-busy", kick_busy),
        Story::new("voice-kick-error", kick_error),
        Story::new("voice-server-muted-me", server_muted_me),
        Story::new("voice-cannot-speak", cannot_speak),
        Story::new("voice-timed-out", timed_out),
        Story::new("voice-mic-failed", mic_failed),
        Story::new("voice-reconnecting-camera-off", reconnecting_camera_off),
        Story::new("voice-ptt-reconnecting", ptt_reconnecting),
        Story::new("voice-camera-withdrawn", camera_withdrawn),
        Story::new("voice-share-withdrawn", share_withdrawn),
        Story::new("voice-camera-timed-out", camera_timed_out),
        Story::new("voice-server-muted-others", server_muted_others),
        Story::new("voice-bar-recording", bar_recording),
        Story::new("voice-soundboard-closed", soundboard_closed),
        Story::new("voice-soundboard-loading", soundboard_loading),
        Story::new("voice-soundboard-empty", soundboard_empty),
        Story::new("voice-soundboard-error", soundboard_error),
        Story::new("voice-soundboard-grid", soundboard_grid),
        Story::new("voice-soundboard-many", soundboard_many),
        Story::new("voice-soundboard-starting", soundboard_starting),
        Story::new("voice-soundboard-play-error", soundboard_play_error),
        Story::new("voice-soundboard-cooldown", soundboard_cooldown),
        Story::new("voice-soundboard-deafened", soundboard_deafened),
        Story::new("voice-soundboard-server-muted", soundboard_server_muted),
        Story::new("voice-soundboard-cannot-speak", soundboard_cannot_speak),
        Story::new("voice-soundboard-long-stop", soundboard_long_stop),
        Story::new("voice-sound-badges", sound_badges),
        Story::new("voice-sound-badge-camera-alone", sound_badge_camera_alone),
        Story::new("voice-sound-badge-unwatched", sound_badge_unwatched),
        Story::new(
            "voice-sound-badge-poor-connection",
            sound_badge_poor_connection,
        ),
        Story::new("voice-soundboard-deleted-stop", soundboard_deleted_stop),
        Story::new("voice-debug-disconnected", debug_disconnected),
        Story::new("voice-debug-connecting", debug_connecting),
        Story::new("voice-debug-connected", debug_connected),
        Story::new("voice-debug-failure", debug_failure),
        Story::new("voice-debug-long-log", debug_long_log),
    ]
}
