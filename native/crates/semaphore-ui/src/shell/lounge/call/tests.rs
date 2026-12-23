//! The call slot: its words (pure, the web's `callBarLine` and `callSurfaceText` cases) and what
//! the bar, the surface and the notice draw and do.

use super::bar::{bar_quality, folds_shares};
use super::*;
use crate::dms::rig::{Rig, rig};
use crate::kit::BehaviourRoot;
use crate::voice::{
    CANNOT_SPEAK_REASON, CallStats, PttState, QualityLevel, ShareLook, TileDemand, VoiceController,
    VoiceStageModel,
};
use core::prelude::v1::test;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::*;
use semaphore_core::model::{
    JoinFailureClass, LocalMediaView, LocalShare, ParticipantView, UserView, VideoTrackView,
    VoiceEndReason, VoiceEnded, VoiceJoinOptions, VoiceRoom, VoiceStatus, VoiceView,
};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------------------------
// The model and its words

fn person(id: &str, is_self: bool) -> ParticipantView {
    ParticipantView {
        identity: id.into(),
        user: UserView {
            id: id.into(),
            username: id.into(),
            ..UserView::default()
        },
        is_self,
        ..ParticipantView::default()
    }
}

fn stage(status: VoiceStatus) -> VoiceStageModel {
    VoiceStageModel {
        voice: VoiceView {
            status,
            room: Some(VoiceRoom::Channel {
                channel_id: "vc".into(),
                community_id: Some("c".into()),
            }),
            participants: vec![person("me", true), person("pri", false)],
            local: LocalMediaView {
                may_speak: status == VoiceStatus::Connected,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        },
        channel_name: "Squad Up".into(),
        ..VoiceStageModel::default()
    }
}

fn bar(edit: impl FnOnce(&mut CallBarModel)) -> CallBarModel {
    let mut model = CallBarModel::from_stage(&stage(VoiceStatus::Connected)).expect("a call");
    edit(&mut model);
    model
}

fn text(model: &CallBarModel) -> Option<(String, LineTone, bool)> {
    call_bar_line(model).map(|line| (line.text, line.tone, line.full))
}

fn ptt(key: &str) -> MicMode {
    MicMode::PushToTalk { key: key.into() }
}

#[test]
fn no_call_no_bar_and_the_phase_follows_the_call() {
    assert_eq!(CallBarModel::from_stage(&VoiceStageModel::default()), None);
    let phase = |status, attempt| {
        let mut model = stage(status);
        model.reconnect_attempt = attempt;
        CallBarModel::from_stage(&model).map(|model| model.phase)
    };
    assert_eq!(
        phase(VoiceStatus::Connecting, None),
        Some(CallPhase::Connecting)
    );
    assert_eq!(
        phase(VoiceStatus::Connected, None),
        Some(CallPhase::Connected)
    );
    assert_eq!(
        phase(VoiceStatus::Reconnecting, None),
        Some(CallPhase::Reconnecting(1))
    );
    assert_eq!(
        phase(VoiceStatus::Connected, Some(3)),
        Some(CallPhase::Reconnecting(3))
    );
    let mut gone = stage(VoiceStatus::Disconnected);
    gone.voice.room = None;
    assert_eq!(CallBarModel::from_stage(&gone), None);
}

#[test]
fn the_model_reads_the_room_the_key_and_who_talks() {
    let mut model = stage(VoiceStatus::Connected);
    model.voice.participants[1].speaking = true;
    model.voice.participants[0].speaking = true;
    model.voice.local.screen = LocalShare::On;
    model.ptt = Some(PttState {
        held: true,
        key_label: "V".into(),
    });
    let bar = CallBarModel::from_stage(&model).expect("a call");
    assert_eq!(bar.room, "Squad Up");
    assert_eq!(bar.talking.as_deref(), Some("pri"), "never yourself");
    assert_eq!(bar.mode, ptt("V"));
    assert!(bar.transmitting && bar.live());
    assert!(bar.sharing_screen);
    model.channel_name.clear();
    model.is_dm = true;
    assert_eq!(
        CallBarModel::from_stage(&model).expect("a call").room,
        "Direct Message"
    );
}

#[test]
fn the_line_says_the_most_important_thing_first() {
    use LineTone::*;
    let s = |text: &str, tone, full| Some((text.to_owned(), tone, full));
    assert_eq!(
        text(&bar(|m| m.phase = CallPhase::Connecting)),
        s("Joining\u{2026}", Secondary, false)
    );
    assert_eq!(
        text(&bar(|m| m.server_muted = true)),
        s("Muted by a moderator", Danger, true)
    );
    assert_eq!(
        text(&bar(|m| m.deafened = true)),
        s("Deafened \u{b7} your mic is on", Danger, true)
    );
    assert_eq!(
        text(&bar(|m| {
            m.deafened = true;
            m.muted = true;
        })),
        s("Deafened", Secondary, false)
    );
    assert_eq!(text(&bar(|m| m.phase = CallPhase::Reconnecting(2))), None);
    assert_eq!(
        text(&bar(|m| {
            m.phase = CallPhase::Reconnecting(2);
            m.muted = true;
        })),
        s("Muted", Secondary, false)
    );
    assert_eq!(
        text(&bar(|m| {
            m.mode = ptt("V");
            m.transmitting = true;
        })),
        s("You're talking", Accent, false)
    );
    assert_eq!(
        text(&bar(|m| m.mode = ptt("V"))),
        s("Hold V to talk", Secondary, false)
    );
    assert_eq!(
        text(&bar(|m| m.mode = ptt(""))),
        s("Hold the key to talk", Secondary, false)
    );
    assert_eq!(text(&bar(|m| m.muted = true)), s("Muted", Secondary, false));
    assert_eq!(
        text(&bar(|m| m.talking = Some("dropbear".into()))),
        s("dropbear is talking", Accent, false)
    );
    assert_eq!(text(&bar(|_| {})), s("Voice connected", Secondary, false));
    let measured = |m: &mut CallBarModel| {
        m.stats = Some(CallStats {
            rtt_ms: Some(38),
            ..CallStats::default()
        })
    };
    assert_eq!(
        text(&bar(measured)),
        s("Voice connected \u{b7} 38 ms", Secondary, false)
    );
    assert_eq!(
        text(&bar(|m| {
            measured(m);
            m.is_dm = true;
        })),
        s("Call connected \u{b7} 38 ms", Secondary, false)
    );
    // The round trip is only ever on the connected line.
    assert_eq!(
        text(&bar(|m| {
            measured(m);
            m.muted = true;
        })),
        s("Muted", Secondary, false)
    );
    assert_eq!(
        text(&bar(|m| m.is_dm = true)),
        s("Call connected", Secondary, false)
    );
}

#[test]
fn the_mic_says_why_it_can_do_nothing() {
    assert_eq!(mic_unavailable_reason(&bar(|_| {})), None);
    assert_eq!(
        mic_unavailable_reason(&bar(|m| m.server_muted = true)).as_deref(),
        Some("Muted by a moderator")
    );
    assert_eq!(
        mic_unavailable_reason(&bar(|m| m.mode = ptt("V"))).as_deref(),
        Some("Hold V to talk")
    );
    // A moderator's mute closes the mic whatever you chose.
    assert!(!bar(|m| m.server_muted = true).live());
}

/// A timeout explains the mic, the camera and the share alike, with the clock time the app wrote.
#[test]
fn a_timeout_is_the_reason_for_the_mic_the_camera_and_the_share() {
    use LineTone::*;
    let timed_out = |until: Option<&str>| {
        let mut stage = stage(VoiceStatus::Connected);
        stage.voice.local.may_speak = false;
        stage.voice.local.may_camera = false;
        stage.voice.local.may_share = false;
        stage.timed_out_until = until.map(str::to_owned);
        CallBarModel::from_stage(&stage).expect("a call")
    };
    let model = timed_out(Some("3:40 PM"));
    let reason = "Timed out: you can listen until 3:40 PM";
    assert_eq!(mic_unavailable_reason(&model).as_deref(), Some(reason));
    assert_eq!(text(&model), Some((reason.to_owned(), Secondary, true)));
    assert_eq!(model.camera_name(), reason);
    assert_eq!(model.screen_name(), reason);
    assert!(!model.live(), "the mic doesn't look on");

    // No timeout: the channel's own words.
    let model = timed_out(None);
    assert_eq!(
        mic_unavailable_reason(&model).as_deref(),
        Some("You can't speak in this channel")
    );
    assert_eq!(model.camera_name(), "You can't use video in this channel");
    assert_eq!(
        model.screen_name(),
        "You can't share your screen in this channel"
    );
}

#[test]
fn the_mic_is_blocked_when_connected_without_the_right_to_speak() {
    use LineTone::*;
    let reason = CANNOT_SPEAK_REASON;
    let blocked = |status| {
        let mut stage = stage(status);
        stage.voice.local.may_speak = false;
        CallBarModel::from_stage(&stage).expect("a call")
    };
    let connected = blocked(VoiceStatus::Connected);
    assert!(connected.speak_blocked);
    assert!(!connected.live());
    assert_eq!(mic_unavailable_reason(&connected).as_deref(), Some(reason));
    assert_eq!(text(&connected), Some((reason.to_owned(), Secondary, true)));
    // Connecting and reconnecting: the engine hasn't reported yet, so the mic is not blocked.
    for status in [VoiceStatus::Connecting, VoiceStatus::Reconnecting] {
        let model = blocked(status);
        assert!(!model.speak_blocked, "{status:?}");
        assert!(model.live(), "{status:?}");
        assert_eq!(mic_unavailable_reason(&model), None, "{status:?}");
        assert_ne!(
            call_bar_line(&model).map(|line| line.text),
            Some(reason.to_owned()),
            "{status:?}"
        );
    }
    // A moderator's mute comes first and keeps its wording.
    let moderated = {
        let mut stage = stage(VoiceStatus::Connected);
        stage.voice.local.may_speak = false;
        stage.voice.server_muted = true;
        CallBarModel::from_stage(&stage).expect("a call")
    };
    assert!(!moderated.speak_blocked);
    assert!(!moderated.live());
    assert_eq!(
        mic_unavailable_reason(&moderated).as_deref(),
        Some("Muted by a moderator")
    );
    assert_eq!(
        text(&moderated),
        Some(("Muted by a moderator".to_owned(), Danger, true))
    );
    // Push to talk: the key is refused too, and the line says why instead of how to talk.
    let ptt_blocked = {
        let mut stage = stage(VoiceStatus::Connected);
        stage.voice.local.may_speak = false;
        stage.ptt = Some(PttState {
            held: false,
            key_label: "V".into(),
        });
        CallBarModel::from_stage(&stage).expect("a call")
    };
    assert!(ptt_blocked.speak_blocked);
    assert!(!ptt_blocked.live());
    assert_eq!(
        mic_unavailable_reason(&ptt_blocked).as_deref(),
        Some(reason)
    );
    assert_eq!(
        text(&ptt_blocked),
        Some((reason.to_owned(), Secondary, true))
    );
    // Allowed to speak: connected and normal.
    let allowed = CallBarModel::from_stage(&stage(VoiceStatus::Connected)).expect("a call");
    assert!(!allowed.speak_blocked && allowed.live());
    assert_eq!(mic_unavailable_reason(&allowed), None);
    assert_eq!(
        text(&allowed),
        Some(("Voice connected".to_owned(), Secondary, false))
    );
}

fn track(sid: &str) -> VideoTrackView {
    VideoTrackView {
        track_sid: sid.into(),
        width: 640,
        height: 480,
    }
}

#[test]
fn the_surface_offers_others_shares_first_then_cameras() {
    let mut voice = stage(VoiceStatus::Connected).voice;
    voice.participants[0].screen_share = Some(track("my-screen"));
    voice.participants[1].camera = Some(track("pri-cam"));
    let mut sol = person("sol", false);
    sol.screen_share = Some(track("sol-screen"));
    sol.speaking = true;
    voice.participants.push(sol);
    let watched: BTreeSet<String> = ["pri-cam".to_owned()].into();
    let tiles = surface_tiles(&voice, &watched);
    let shown: Vec<(&str, TileKind, bool)> = tiles
        .iter()
        .map(|tile| (tile.id.as_str(), tile.kind, tile.watched))
        .collect();
    assert_eq!(
        shown,
        [
            ("sol-screen", TileKind::Screen, false),
            ("pri-cam", TileKind::Camera, true)
        ]
    );
    assert!(tiles[0].speaking);
    assert_eq!(tile_label(&tiles[0]), "sol's screen");
    assert_eq!(tile_label(&tiles[1]), "pri");
    assert!(shows_surface(&tiles, false));
    assert!(shows_surface(&[], true));
    assert!(!shows_surface(&[], false));
}

#[test]
fn rows_say_the_name_over_what_it_is() {
    let tile = |kind| SurfaceTile {
        id: "x".into(),
        name: "wombat_of_the_eternal_couch".into(),
        kind,
        watched: false,
        speaking: false,
    };
    assert_eq!(offer_status(&tile(TileKind::Screen)), "Sharing screen");
    assert_eq!(offer_status(&tile(TileKind::Camera)), "Camera on");
    assert_eq!(watching_more(2), "Watching 2 more");
}

#[test]
fn the_summary_counts_by_kind_shares_first() {
    let tile = |kind| SurfaceTile {
        id: String::new(),
        name: String::new(),
        kind,
        watched: false,
        speaking: false,
    };
    assert_eq!(offered_summary(&[]), "");
    assert_eq!(offered_summary(&[tile(TileKind::Camera)]), "1 camera on");
    assert_eq!(
        offered_summary(&[
            tile(TileKind::Camera),
            tile(TileKind::Screen),
            tile(TileKind::Screen),
            tile(TileKind::Camera),
        ]),
        "2 screens shared \u{b7} 2 cameras on"
    );
}

/// The web's end reasons (`voiceEndReason.ts`, `voiceNoticeModel.ts`): title, second line,
/// severity, and whether Retry is offered (only for a connection lost for good).
#[test]
fn every_end_reason_reads_as_the_web_words_it() {
    use NoticeSeverity::{Error, Info, Warning};
    let table = [
        (
            VoiceEndReason::DuplicateIdentity,
            "You joined from another device",
            "Voice moved to the device you joined from last.",
            Info,
            false,
        ),
        (
            VoiceEndReason::ParticipantRemoved,
            "You were removed from the voice channel",
            "A moderator removed you, or your access to the channel changed.",
            Warning,
            false,
        ),
        (
            VoiceEndReason::RoomDeleted,
            "The voice channel was closed",
            "The call ended on the server.",
            Info,
            false,
        ),
        (
            VoiceEndReason::ReconnectFailed,
            "Lost connection to voice and could not reconnect",
            "Check your connection, then try again.",
            Error,
            true,
        ),
        (
            VoiceEndReason::AccessLost,
            "You no longer have access to this voice channel",
            "Your permissions changed while you were reconnecting.",
            Warning,
            false,
        ),
        (
            VoiceEndReason::ChannelNotFound,
            "This voice channel no longer exists",
            "It may have been deleted.",
            Warning,
            false,
        ),
        (
            VoiceEndReason::SessionExpired,
            "Your session has ended. Sign in again to rejoin voice",
            "You were signed out on this device.",
            Warning,
            false,
        ),
        (
            VoiceEndReason::CallDeclined,
            "Call declined",
            "They declined this call.",
            Info,
            false,
        ),
        (
            VoiceEndReason::Other,
            "The call ended",
            "You're no longer in the voice call.",
            Info,
            false,
        ),
    ];
    for (reason, title, message, severity, retry) in table {
        let notice = ended_notice(&VoiceEnded {
            room: VoiceRoom::Channel {
                channel_id: "vc".into(),
                community_id: None,
            },
            reason,
            // The notice follows the reason, not how the call was when it ended.
            while_reconnecting: true,
            error: Some("no route".into()),
            options: VoiceJoinOptions::default(),
        });
        assert_eq!(notice.title, title, "{reason:?}");
        assert_eq!(notice.message, message, "{reason:?}");
        assert_eq!(notice.severity, severity, "{reason:?}");
        assert_eq!(notice.retry, retry, "{reason:?}");
    }
}

/// The web's join failures (`joinFailure.ts`): the copy, and Retry only where it can help.
#[test]
fn every_join_failure_reads_as_the_web_words_it() {
    let table = [
        (
            JoinFailureClass::MediaUnreachable,
            "Can't connect to voice",
            "Can't reach the voice server's media ports. Your network may be blocking UDP: try another network, or ask your admin to check the TURN fallback.",
            true,
        ),
        (
            JoinFailureClass::ServerUnreachable,
            "Can't reach the voice server",
            "Check your internet connection. If it's working, the voice server may be down or blocked: ask your admin.",
            true,
        ),
        (
            JoinFailureClass::Permission,
            "You can't join this voice channel",
            "You don't have permission to connect here. Ask a moderator if you think you should.",
            false,
        ),
        (
            JoinFailureClass::NotFound,
            "Voice channel not found",
            "It may have been deleted.",
            false,
        ),
        (
            JoinFailureClass::Session,
            "Your session has ended",
            "Sign in again to join voice.",
            false,
        ),
        (
            JoinFailureClass::ServerError,
            "Voice server error",
            "Something went wrong on the server. Try again in a moment.",
            true,
        ),
        (
            JoinFailureClass::Unknown,
            "Couldn't join voice",
            "Something went wrong while connecting.",
            true,
        ),
    ];
    for (class, title, message, retry) in table {
        let notice = join_failed_notice(class);
        assert_eq!(notice.title, title, "{class:?}");
        assert_eq!(notice.message, message, "{class:?}");
        assert_eq!(notice.retry, retry, "{class:?}");
        // A failed join is always an error, as the web's.
        assert_eq!(notice.severity, NoticeSeverity::Error, "{class:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// The views

#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl Recorder {
    fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
    fn push(&self, call: impl Into<String>) {
        self.0.lock().unwrap().push(call.into());
    }
}

impl VoiceController for Recorder {
    fn set_muted(&self, muted: bool) {
        self.push(format!("muted {muted}"));
    }
    fn set_deafened(&self, deafened: bool) {
        self.push(format!("deafened {deafened}"));
    }
    fn leave(&self) {
        self.push("leave");
    }
    fn set_video_demands(&self, _: Vec<TileDemand>) {}
    fn open_call_view(&self) {
        self.push("open");
    }
    fn set_camera(&self, on: bool) {
        self.push(format!("camera {on}"));
    }
    fn toggle_screen_share(&self) {
        self.push("share");
    }
    fn open_capture(&self) {
        self.push("capture");
    }
    fn toggle_soundboard(&self, open: bool) {
        self.push(format!("soundboard {open}"));
    }
    fn open_settings(&self) {
        self.push("settings");
    }
    fn open_voice_debug(&self) {
        self.push("debug");
    }
}

type Body = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

struct Host(Body);

impl EventEmitter<()> for Host {}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        BehaviourRoot::new(div().w(px(288.)).child((self.0)(window, cx)))
    }
}

fn bar_rig(cx: &mut TestAppContext, model: CallBarModel) -> (Rig<Host, ()>, Arc<Recorder>) {
    bar_rig_with(cx, model, |bar| bar)
}

fn bar_rig_with(
    cx: &mut TestAppContext,
    model: CallBarModel,
    edit: impl Fn(CallBar) -> CallBar + 'static,
) -> (Rig<Host, ()>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let controller = recorder.clone();
    let rig = rig(cx, 900., move |_, _| {
        Host(Box::new(move |_, _| {
            edit(CallBar::new(model.clone(), controller.clone())).into_any_element()
        }))
    });
    (rig, recorder)
}

fn with_soundboard(bar: CallBar) -> CallBar {
    bar.soundboard(crate::voice::SoundboardBar {
        view: Some(semaphore_core::model::SoundboardView {
            community_id: "c".into(),
            state: semaphore_core::model::LoadState::Ready,
            sounds: Vec::new(),
            playing: None,
            error: None,
            blocked: None,
            cooldown_until_ms: None,
        }),
        open: false,
    })
}

#[gpui_kit::test]
fn the_bar_mutes_deafens_leaves_and_opens_the_call_view(cx: &mut TestAppContext) {
    let (rig, calls) = bar_rig(cx, bar(|_| {}));
    rig.click(cx, "call-bar-mic");
    rig.click(cx, "call-bar-deafen");
    rig.click(cx, "call-bar-open");
    rig.click(cx, "call-bar-leave");
    assert_eq!(
        calls.calls(),
        ["muted true", "deafened true", "open", "leave"]
    );
    assert!(!rig.has(cx, "call-bar-reconnecting"));
    assert!(!rig.has(cx, "call-bar-line"), "a short line shares the row");
}

/// What the announcer has said through the bar's `BehaviourRoot`.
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
fn an_unavailable_mic_does_nothing_and_its_reason_is_the_line(cx: &mut TestAppContext) {
    let (rig, calls) = bar_rig(cx, bar(|m| m.server_muted = true));
    rig.click(cx, "call-bar-mic");
    assert!(calls.calls().is_empty(), "the mic stays shut");
    assert_eq!(
        said(&rig, cx),
        ["Muted by a moderator"],
        "pressing says why nobody hears a thing"
    );
    assert!(
        rig.has(cx, "call-bar-line"),
        "read in full, on its own line"
    );
    let (rig, calls) = bar_rig(cx, bar(|m| m.mode = ptt("V")));
    rig.click(cx, "call-bar-mic");
    assert!(calls.calls().is_empty());
    assert_eq!(said(&rig, cx), ["Hold V to talk"]);
}

#[gpui_kit::test]
fn a_blocked_mic_says_why_instead_of_unmuting(cx: &mut TestAppContext) {
    let mut connected = stage(VoiceStatus::Connected);
    connected.voice.local.may_speak = false;
    connected.voice.muted = true;
    let model = CallBarModel::from_stage(&connected).expect("a call");
    let (rig, calls) = bar_rig(cx, model);
    rig.click(cx, "call-bar-mic");
    assert!(calls.calls().is_empty(), "the mic stays shut");
    assert_eq!(said(&rig, cx), [CANNOT_SPEAK_REASON]);
    assert!(
        rig.has(cx, "call-bar-line"),
        "the reason is the line, in full"
    );

    // Push to talk: the same reason, not the key's instructions.
    let mut ptt = connected.clone();
    ptt.ptt = Some(PttState {
        held: false,
        key_label: "V".into(),
    });
    let model = CallBarModel::from_stage(&ptt).expect("a call");
    let (rig, calls) = bar_rig(cx, model);
    rig.click(cx, "call-bar-mic");
    assert!(calls.calls().is_empty());
    assert_eq!(said(&rig, cx), [CANNOT_SPEAK_REASON]);

    // Reconnecting is not blocked: a press mutes as usual.
    let mut reconnecting = stage(VoiceStatus::Reconnecting);
    reconnecting.voice.local.may_speak = false;
    let model = CallBarModel::from_stage(&reconnecting).expect("a call");
    let (rig, calls) = bar_rig(cx, model);
    rig.click(cx, "call-bar-mic");
    assert_eq!(calls.calls(), ["muted true"]);

    // When may_speak comes back, the button works again.
    let mut allowed = connected;
    allowed.voice.local.may_speak = true;
    let model = CallBarModel::from_stage(&allowed).expect("a call");
    let (rig, calls) = bar_rig(cx, model);
    assert!(!rig.has(cx, "call-bar-line"));
    rig.click(cx, "call-bar-mic");
    assert_eq!(calls.calls(), ["muted false"]);
}

#[gpui_kit::test]
fn joining_offers_nothing_to_press(cx: &mut TestAppContext) {
    let (rig, calls) = bar_rig(cx, bar(|m| m.phase = CallPhase::Connecting));
    assert!(rig.has(cx, "call-bar-open"));
    for id in ["call-bar-mic", "call-bar-deafen", "call-bar-leave"] {
        assert!(!rig.has(cx, id), "{id}");
    }
    rig.click(cx, "call-bar-open");
    assert!(calls.calls().is_empty());
}

#[gpui_kit::test]
fn reconnecting_has_cancel_and_never_says_connected(cx: &mut TestAppContext) {
    let (rig, calls) = bar_rig(cx, bar(|m| m.phase = CallPhase::Reconnecting(2)));
    assert!(rig.has(cx, "call-bar-reconnecting"));
    let description = |rig: &Rig<Host, ()>, cx: &mut TestAppContext| {
        rig.with(cx, |_, window, _| {
            window
                .find("call-bar-open")
                .description()
                .map(str::to_owned)
        })
    };
    // The mic is open, so the line says nothing at all: the status row above says what's up, and
    // nothing here claims the call is connected while it isn't.
    assert_eq!(description(&rig, cx), None);
    rig.click(cx, "call-bar-cancel");
    assert_eq!(calls.calls(), ["leave"]);
    // Muted, it says so, still without "connected".
    let (rig, _) = bar_rig(
        cx,
        bar(|m| {
            m.phase = CallPhase::Reconnecting(2);
            m.muted = true;
        }),
    );
    assert_eq!(description(&rig, cx).as_deref(), Some("Muted"));
}

type Log = Rc<RefCell<Vec<String>>>;

fn surface_rig(
    cx: &mut TestAppContext,
    tiles: Vec<SurfaceTile>,
    sharing: bool,
) -> (Rig<Host, ()>, Log) {
    surface_rig_at(cx, 900., tiles, sharing)
}

/// The surface in a `width`-wide window: under the phone breakpoint, the phone's surface.
fn surface_rig_at(
    cx: &mut TestAppContext,
    width: f32,
    tiles: Vec<SurfaceTile>,
    sharing: bool,
) -> (Rig<Host, ()>, Log) {
    let log: Log = Rc::default();
    let shared = log.clone();
    let rig = rig(cx, width, move |_, _| {
        let log = shared.clone();
        Host(Box::new(move |_, _| {
            let (watch, stop, share, open, demands) = (
                log.clone(),
                log.clone(),
                log.clone(),
                log.clone(),
                log.clone(),
            );
            let stream = log.clone();
            let all = log.clone();
            CallSurface::new(
                tiles.clone(),
                sharing,
                None,
                SurfaceActions {
                    watch: Rc::new(move |id, _, _| watch.borrow_mut().push(format!("watch {id}"))),
                    open_stream: Rc::new(move |id, _, _| {
                        stream.borrow_mut().push(format!("open-stream {id}"))
                    }),
                    stop_watching: Rc::new(move |id, _, _| {
                        stop.borrow_mut().push(format!("stop {id}"))
                    }),
                    stop_sharing: Rc::new(move |_, _| share.borrow_mut().push("unshare".into())),
                    open_call_view: Rc::new(move |_, _| open.borrow_mut().push("open".into())),
                    open_watched: Rc::new(move |_, _| all.borrow_mut().push("open-all".into())),
                    demands: Rc::new(move |list: Vec<TileDemand>| {
                        let ids: Vec<String> =
                            list.into_iter().map(|demand| demand.track_sid).collect();
                        let line = format!("demands {}", ids.join(","));
                        let mut log = demands.borrow_mut();
                        if log.last() != Some(&line) {
                            log.push(line);
                        }
                    }),
                },
            )
            .into_any_element()
        }))
    });
    (rig, log)
}

fn offered(id: &str, kind: TileKind, watched: bool) -> SurfaceTile {
    SurfaceTile {
        id: id.into(),
        name: id.into(),
        kind,
        watched,
        speaking: false,
    }
}

fn entries(log: &Log) -> Vec<String> {
    log.borrow().clone()
}

fn actions(log: &Log) -> Vec<String> {
    entries(log)
        .into_iter()
        .filter(|line| !line.starts_with("demands"))
        .collect()
}

fn asked(log: &Log) -> Vec<String> {
    let mut lines: Vec<String> = entries(log)
        .into_iter()
        .filter(|line| line.starts_with("demands"))
        .collect();
    lines.dedup();
    lines
}

#[gpui_kit::test]
fn nothing_is_received_until_watch_and_stop_watching_stops_it(cx: &mut TestAppContext) {
    let (rig, log) = surface_rig(cx, vec![offered("s1", TileKind::Screen, false)], false);
    assert_eq!(asked(&log), ["demands "], "an offer asks for no video");
    rig.click(cx, "call-watch-0");
    assert_eq!(actions(&log), ["watch s1"]);
    let (rig, log) = surface_rig(cx, vec![offered("s1", TileKind::Screen, true)], false);
    assert_eq!(
        asked(&log),
        ["demands s1"],
        "a watched tile asks for its video"
    );
    rig.click(cx, "call-stop-watching");
    assert_eq!(actions(&log), ["stop s1"]);
}

/// The watched picture leads to the call view: a click on it, or its Open button, opens that
/// stream; its X only stops it.
#[gpui_kit::test]
fn the_picture_opens_its_stream_in_the_call_view(cx: &mut TestAppContext) {
    let (rig, log) = surface_rig(cx, vec![offered("s1", TileKind::Screen, true)], false);
    rig.click(cx, "call-surface-open");
    rig.click(cx, "call-open-stream");
    rig.click(cx, "call-stop-watching");
    assert_eq!(
        actions(&log),
        ["open-stream s1", "open-stream s1", "stop s1"],
        "the buttons on the picture don't also open it"
    );
}

/// The 288 px column shows one picture: more watched streams are a row that counts them and
/// opens the call view on the grid (not the plain call view, which may be on one picture alone),
/// and only the shown one is received here.
#[gpui_kit::test]
fn one_picture_at_most_and_a_row_for_the_rest(cx: &mut TestAppContext) {
    let (rig, log) = surface_rig(
        cx,
        vec![
            offered("screen", TileKind::Screen, true),
            offered("camera", TileKind::Camera, true),
            offered("other", TileKind::Camera, true),
        ],
        false,
    );
    assert_eq!(
        asked(&log),
        ["demands screen"],
        "the share is the one shown"
    );
    assert!(rig.has(cx, "call-watching-more"));
    rig.click(cx, "call-watching-open");
    assert_eq!(actions(&log), ["open-all"]);
}

/// A phone shows no picture: a row per watched stream, the row or its Open taking it to the call
/// view, X stopping it, and nothing received for the surface.
#[gpui_kit::test]
fn a_phone_shows_rows_and_no_picture(cx: &mut TestAppContext) {
    let (rig, log) = surface_rig_at(
        cx,
        390.,
        vec![
            offered("screen", TileKind::Screen, true),
            offered("camera", TileKind::Camera, false),
        ],
        false,
    );
    assert!(!rig.has(cx, "call-surface-open"));
    assert_eq!(asked(&log), ["demands "], "no picture, no video");
    rig.click(cx, "call-watched-screen");
    rig.click(cx, "call-open-0");
    rig.click(cx, "call-watch-0");
    rig.click(cx, "call-stop-watching");
    assert_eq!(
        actions(&log),
        [
            "open-stream screen",
            "open-stream screen",
            "watch camera",
            "stop screen"
        ],
        "the row itself opens it too; its X only stops it"
    );
}

#[gpui_kit::test]
fn demands_cover_the_watched_tiles_only(cx: &mut TestAppContext) {
    let (_, log) = surface_rig(
        cx,
        vec![
            offered("screen", TileKind::Screen, false),
            offered("camera", TileKind::Camera, true),
        ],
        false,
    );
    assert_eq!(
        asked(&log),
        ["demands camera"],
        "the offered screen is never received"
    );
    assert!(actions(&log).is_empty());
}

#[gpui_kit::test]
fn past_three_offers_a_summary_with_see_all_comes_first(cx: &mut TestAppContext) {
    let tiles: Vec<SurfaceTile> = (0..5)
        .map(|n| offered(&format!("c{n}"), TileKind::Camera, false))
        .collect();
    let (rig, log) = surface_rig(cx, tiles, true);
    assert!(rig.has(cx, "call-offered-summary"));
    assert!(rig.has(cx, "call-watch-2"));
    assert!(!rig.has(cx, "call-watch-3"), "three rows at most");
    rig.click(cx, "call-see-all");
    rig.click(cx, "call-stop-sharing");
    assert_eq!(actions(&log), ["open", "unshare"]);
}

#[gpui_kit::test]
fn the_notice_retries_only_when_it_can_help(cx: &mut TestAppContext) {
    let log: Log = Rc::default();
    let shared = log.clone();
    let rig = rig(cx, 900., move |_, _| {
        let log = shared.clone();
        Host(Box::new(move |_, _| {
            let (retry, dismiss) = (log.clone(), log.clone());
            let model = if log.borrow().is_empty() {
                join_failed_notice(JoinFailureClass::Unknown)
            } else {
                ended_notice(&VoiceEnded {
                    room: VoiceRoom::Dm {
                        dm_group_id: "d".into(),
                    },
                    reason: VoiceEndReason::Other,
                    while_reconnecting: false,
                    error: None,
                    options: VoiceJoinOptions::default(),
                })
            };
            VoiceNoticeBar::new(
                model,
                Some(Rc::new(move |_, _| retry.borrow_mut().push("retry".into()))),
                Rc::new(move |_, _| dismiss.borrow_mut().push("dismiss".into())),
            )
            .into_any_element()
        }))
    });
    rig.click(cx, "voice-notice-action");
    assert_eq!(entries(&log), ["retry"]);
    // A plain ending now: no Retry, only Dismiss.
    assert!(!rig.has(cx, "voice-notice-action"));
    rig.click(cx, "voice-notice-dismiss");
    assert_eq!(entries(&log), ["retry", "dismiss"]);
}

// ---------------------------------------------------------------------------------------------
// Row two, More and the connection

#[test]
fn the_model_reads_the_shares_replay_quality_and_numbers() {
    let mut model = stage(VoiceStatus::Connected);
    model.voice.local.may_camera = true;
    model.voice.local.camera = LocalShare::On;
    model.voice.local.may_share = false;
    model.voice.replay = semaphore_core::model::ReplayState::Recording {
        session_id: "r".into(),
    };
    model.local_quality = QualityLevel::Poor;
    model.stats = Some(CallStats {
        rtt_ms: Some(80),
        ..CallStats::default()
    });
    let bar = CallBarModel::from_stage(&model).expect("a call");
    assert_eq!(bar.camera, ShareLook::On);
    assert_eq!(bar.screen, ShareLook::NotAllowed);
    assert!(bar.replay_recording);
    assert_eq!(bar.quality, QualityLevel::Poor);
    assert_eq!(bar.stats.and_then(|stats| stats.rtt_ms), Some(80));
}

#[test]
fn rejoining_reads_as_poor_whatever_the_engine_said() {
    let model = bar(|m| {
        m.quality = QualityLevel::Excellent;
        m.phase = CallPhase::Reconnecting(1);
    });
    assert_eq!(bar_quality(&model), QualityLevel::Poor);
    assert_eq!(
        bar_quality(&bar(|m| m.quality = QualityLevel::Good)),
        QualityLevel::Good
    );
}

#[test]
fn camera_and_share_fold_only_when_six_cannot_fit() {
    // The left column (288 less the card's padding) and a 360 phone keep all six.
    assert!(!folds_shares(264.));
    assert!(!folds_shares(320.));
    // Six at 32 with five 4 px gaps is 212.
    assert!(!folds_shares(212.));
    assert!(folds_shares(211.));
}

#[gpui_kit::test]
fn camera_and_share_do_what_the_call_view_does(cx: &mut TestAppContext) {
    let (rig, calls) = bar_rig(
        cx,
        bar(|m| {
            m.camera = ShareLook::On;
            m.screen = ShareLook::Off;
        }),
    );
    rig.click(cx, "call-bar-camera");
    rig.click(cx, "call-bar-share");
    assert_eq!(calls.calls(), ["camera false", "share"]);
    // Starting or not allowed: shown, and nothing happens.
    let (rig, calls) = bar_rig(
        cx,
        bar(|m| {
            m.camera = ShareLook::Starting;
            m.screen = ShareLook::NotAllowed;
        }),
    );
    rig.click(cx, "call-bar-camera");
    rig.click(cx, "call-bar-share");
    assert!(calls.calls().is_empty());
}

#[gpui_kit::test]
fn more_offers_settings_the_call_view_and_details(cx: &mut TestAppContext) {
    let (rig, calls) = bar_rig(cx, bar(|_| {}));
    assert!(!rig.has(cx, "call-bar-more-menu"));
    rig.click(cx, "call-bar-more");
    assert!(rig.has(cx, "call-bar-more-settings"));
    assert!(!rig.has(cx, "call-bar-more-capture"), "no replay running");
    assert!(
        !rig.has(cx, "call-bar-more-soundboard"),
        "no soundboard offered"
    );
    assert!(!rig.has(cx, "call-bar-more-camera"), "camera is on the row");
    rig.click(cx, "call-bar-more-settings");
    assert!(
        !rig.has(cx, "call-bar-more-settings"),
        "a choice closes the menu"
    );
    rig.click(cx, "call-bar-more");
    rig.click(cx, "call-bar-more-open");
    rig.click(cx, "call-bar-more");
    rig.click(cx, "call-bar-more-details");
    assert_eq!(calls.calls(), ["settings", "open", "debug"]);
}

#[gpui_kit::test]
fn more_offers_replay_and_the_soundboard_when_there_are_any(cx: &mut TestAppContext) {
    let (rig, calls) = bar_rig_with(cx, bar(|m| m.replay_recording = true), with_soundboard);
    rig.click(cx, "call-bar-more");
    rig.click(cx, "call-bar-more-capture");
    rig.click(cx, "call-bar-more");
    rig.click(cx, "call-bar-more-soundboard");
    assert_eq!(calls.calls(), ["capture", "soundboard true"]);
}

#[gpui_kit::test]
fn too_narrow_camera_and_share_move_into_more(cx: &mut TestAppContext) {
    let shares = |m: &mut CallBarModel| {
        m.camera = ShareLook::Off;
        m.screen = ShareLook::Off;
    };
    let (rig, calls) = bar_rig_with(cx, bar(shares), |bar| bar.inner_width(180.));
    assert!(!rig.has(cx, "call-bar-camera"));
    assert!(!rig.has(cx, "call-bar-share"));
    for id in [
        "call-bar-mic",
        "call-bar-deafen",
        "call-bar-more",
        "call-bar-leave",
    ] {
        assert!(rig.has(cx, id), "{id} stays on the row");
    }
    rig.click(cx, "call-bar-more");
    rig.click(cx, "call-bar-more-camera");
    rig.click(cx, "call-bar-more");
    rig.click(cx, "call-bar-more-share");
    assert_eq!(calls.calls(), ["camera true", "share"]);
}

#[gpui_kit::test]
fn the_bars_show_their_numbers_on_hover_and_on_a_press(cx: &mut TestAppContext) {
    let measured = bar(|m| {
        m.quality = QualityLevel::Good;
        m.stats = Some(CallStats {
            rtt_ms: Some(38),
            loss_tenths: Some(4),
            jitter_ms: Some(3),
            sending: None,
        })
    });
    let (rig, _) = bar_rig(cx, measured);
    assert!(rig.has(cx, "call-bar-connection"));
    assert!(!rig.has(cx, "connection-panel"), "hidden until asked");
    rig.with(cx, |_, window, _| {
        assert!(
            window
                .try_find_by_label("Good connection, 38 ms round trip")
                .is_some()
        );
    });
    rig.with(cx, |_, window, cx| window.hover("call-bar-connection", cx));
    assert!(rig.has(cx, "connection-panel"), "hover shows it");
    rig.with(cx, |_, window, _| {
        for words in [
            "Good connection",
            "Round trip: 38 ms",
            "Packet loss: 0.4%",
            "Jitter: 3 ms",
        ] {
            assert!(window.try_find_by_label(words).is_some(), "{words}");
        }
        assert!(
            window.try_find_by_label("Sending").is_none(),
            "no video goes out"
        );
    });
}

#[gpui_kit::test]
fn a_press_pins_the_numbers_for_touch(cx: &mut TestAppContext) {
    let (rig, _) = bar_rig(cx, bar(|_| {}));
    rig.click(cx, "call-bar-connection");
    assert!(rig.has(cx, "connection-panel"), "pressed open");
    rig.with(cx, |_, window, cx| window.hover("call-bar-mic", cx));
    assert!(
        rig.has(cx, "connection-panel"),
        "pinned past the pointer leaving"
    );
    rig.click(cx, "call-bar-connection");
    rig.with(cx, |_, window, cx| window.hover("call-bar-mic", cx));
    assert!(!rig.has(cx, "connection-panel"), "a second press unpins it");
}

#[gpui_kit::test]
fn joining_has_no_bars_and_no_row_of_buttons(cx: &mut TestAppContext) {
    let (rig, _) = bar_rig(cx, bar(|m| m.phase = CallPhase::Connecting));
    for id in [
        "call-bar-connection",
        "call-bar-controls",
        "call-bar-more",
        "call-bar-camera",
    ] {
        assert!(!rig.has(cx, id), "{id}");
    }
}

#[gpui_kit::test]
fn keyboard_focus_shows_the_numbers_and_escape_hides_them(cx: &mut TestAppContext) {
    let (rig, _) = bar_rig(cx, bar(|_| {}));
    // By id: while the panel shows, its title shares the bars' label.
    let focused = |rig: &Rig<Host, ()>, cx: &mut TestAppContext| {
        rig.with(cx, move |_, window, _| {
            window
                .try_find("call-bar-connection")
                .and_then(|node| node.focused())
                == Some(true)
        })
    };
    let mut steps = 0;
    while !focused(&rig, cx) && steps < 12 {
        rig.with(cx, |_, window, cx| window.focus_next(cx));
        steps += 1;
    }
    assert!(focused(&rig, cx), "Tab reaches the bars");
    // A key press makes it keyboard focus, as a real Tab is.
    rig.with(cx, |_, window, cx| window.press("shift", cx));
    assert!(rig.has(cx, "connection-panel"), "keyboard focus shows it");
    rig.with(cx, |_, window, cx| window.press("escape", cx));
    assert!(!rig.has(cx, "connection-panel"), "Escape hides it");
    // Tab away and back: it shows again.
    rig.with(cx, |_, window, cx| window.focus_next(cx));
    rig.with(cx, |_, window, cx| window.press("shift", cx));
    assert!(!focused(&rig, cx), "focus moved on");
    assert!(!rig.has(cx, "connection-panel"));
    rig.with(cx, |_, window, cx| window.focus_prev(cx));
    rig.with(cx, |_, window, cx| window.press("shift", cx));
    assert!(focused(&rig, cx), "back on the bars");
    assert!(
        rig.has(cx, "connection-panel"),
        "focus coming back shows it again"
    );
}

#[gpui_kit::test]
fn the_mic_rings_while_your_voice_is_sent(cx: &mut TestAppContext) {
    let quiet = bar(|_| {});
    assert!(!quiet.sending());
    assert!(bar(|m| m.speaking = true).sending());
    assert!(
        !bar(|m| {
            m.speaking = true;
            m.muted = true;
        })
        .sending()
    );
    let (rig, _) = bar_rig_with(cx, bar(|m| m.speaking = true), with_soundboard);
    assert!(rig.has(cx, "icon-button-transmitting"));
}

#[gpui_kit::test]
fn the_share_button_shows_the_replay_recording(cx: &mut TestAppContext) {
    let (rig, _) = bar_rig_with(cx, bar(|m| m.replay_recording = true), with_soundboard);
    assert!(rig.has(cx, "voice-recording-dot"));
}

#[gpui_kit::test]
fn the_button_under_the_recording_dot_says_replay_is_recording(cx: &mut TestAppContext) {
    let tip = |cx: &mut TestAppContext, width: f32, id: &'static str| {
        let model = bar(|model| model.replay_recording = true);
        let (rig, _) = bar_rig_with(cx, model, move |bar| bar.inner_width(width));
        rig.with(cx, move |_, window, cx| window.hover(id, cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        rig.with(cx, |_, window, _| {
            window
                .try_find("tooltip")
                .map(|tip| tip.label().unwrap_or_default().to_owned())
        })
    };
    let share = tip(cx, 260., "call-bar-share").unwrap();
    assert!(share.ends_with(" \u{b7} replay is recording"), "{share}");
    assert_eq!(
        tip(cx, 260., "call-bar-more").as_deref(),
        Some("More call options")
    );
    assert_eq!(
        tip(cx, 120., "call-bar-more").as_deref(),
        Some("More call options \u{b7} replay is recording")
    );
}

/// What hovering `id` says.
fn said_on_hover(
    cx: &mut TestAppContext,
    model: CallBarModel,
    edit: impl Fn(CallBar) -> CallBar + 'static,
    id: &'static str,
) -> Option<String> {
    let (rig, _) = bar_rig_with(cx, model, edit);
    rig.with(cx, move |_, window, cx| window.hover(id, cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    rig.with(cx, |_, window, _| {
        window
            .try_find("tooltip")
            .map(|tip| tip.label().unwrap_or_default().to_owned())
    })
}

type Edit = fn(&mut CallBarModel);

#[gpui_kit::test]
fn the_mic_and_deafen_tooltips_say_what_a_press_does(cx: &mut TestAppContext) {
    let cases: [(Edit, &str, &str); 6] = [
        (|_| {}, "call-bar-mic", "Mute"),
        (|m| m.muted = true, "call-bar-mic", "Unmute"),
        (
            |m| m.server_muted = true,
            "call-bar-mic",
            "Muted by a moderator",
        ),
        (|m| m.mode = ptt("V"), "call-bar-mic", "Hold V to talk"),
        (|_| {}, "call-bar-deafen", "Deafen"),
        (|m| m.deafened = true, "call-bar-deafen", "Undeafen"),
    ];
    for (edit, id, words) in cases {
        let tip = said_on_hover(cx, bar(edit), |bar| bar, id);
        assert_eq!(tip.as_deref(), Some(words), "{id}");
    }
    let mut blocked = bar(|m| m.speak_blocked = true);
    blocked.muted = true;
    let tip = said_on_hover(cx, blocked, |bar| bar, "call-bar-mic");
    assert_eq!(tip.as_deref(), Some(CANNOT_SPEAK_REASON));
}

#[gpui_kit::test]
fn more_has_no_tooltip_under_the_open_soundboard(cx: &mut TestAppContext) {
    let open = |bar: CallBar| {
        bar.soundboard(crate::voice::SoundboardBar {
            view: Some(semaphore_core::model::SoundboardView {
                community_id: "c".into(),
                state: semaphore_core::model::LoadState::Ready,
                sounds: Vec::new(),
                playing: None,
                error: None,
                blocked: None,
                cooldown_until_ms: None,
            }),
            open: true,
        })
    };
    assert_eq!(
        said_on_hover(cx, bar(|_| {}), with_soundboard, "call-bar-more").as_deref(),
        Some("More call options")
    );
    assert_eq!(said_on_hover(cx, bar(|_| {}), open, "call-bar-more"), None);
}
