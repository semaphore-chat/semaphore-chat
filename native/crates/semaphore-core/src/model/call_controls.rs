//! The call's buttons: whether the mic, deafen, camera and screen share can be used, what a press
//! does and why not. Pure: what core knows is in [`VoiceView`], what only the app knows is in
//! [`CallHost`].

use super::{LocalShare, VoiceStatus, VoiceView};

/// What only the app knows about the call's buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallHost {
    /// Push to talk is the input mode. `None`: voice activity.
    pub push_to_talk: Option<PushToTalk>,
    /// The system lets the app use the microphone / camera. Always true on desktop.
    pub mic_allowed: bool,
    pub camera_allowed: bool,
    /// The microphone could not be opened or published.
    pub mic_failed: bool,
    /// When my timeout ends, in the app's time format, while one runs.
    pub timed_out_until: Option<String>,
    /// The phone's call system holds the call.
    pub on_hold: bool,
    /// Only Leave may work: Android sets it while joining or answering.
    pub only_leave: bool,
}

impl Default for CallHost {
    fn default() -> Self {
        Self {
            push_to_talk: None,
            mic_allowed: true,
            camera_allowed: true,
            mic_failed: false,
            timed_out_until: None,
            on_hold: false,
            only_leave: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushToTalk {
    /// The key's label; `None` on a phone, which has a button to hold.
    pub key: Option<String>,
    pub held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlState {
    /// Mic muted, camera or share off, not deafened.
    Off,
    /// Mic open, camera or share sending, deafened.
    On,
    /// Asked for, not there yet.
    Busy,
    /// It didn't start or stopped by itself.
    Failed,
    /// Can't be used now.
    Blocked,
}

/// What a press does. `None` = the button is disabled and says its reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    None,
    TurnOn,
    TurnOff,
    Hold,
    AskPermission,
    Resume,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlReason {
    ModeratorMuted,
    TimedOut,
    NotAllowed,
    Permission,
    DeviceFailed,
    Joining,
    Reconnecting,
    OnHold,
    PushToTalk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallControl {
    pub state: ControlState,
    pub action: ControlAction,
    /// The button's name for a screen reader, and its tooltip.
    pub label: String,
    pub reason: Option<ControlReason>,
    /// `reason` in words. `Some` exactly when `reason` is.
    pub reason_text: Option<String>,
}

impl CallControl {
    pub fn enabled(&self) -> bool {
        self.action != ControlAction::None
    }

    fn new(state: ControlState, action: ControlAction, label: impl Into<String>) -> Self {
        Self {
            state,
            action,
            label: label.into(),
            reason: None,
            reason_text: None,
        }
    }

    fn because(mut self, reason: ControlReason, text: impl Into<String>) -> Self {
        self.reason = Some(reason);
        self.reason_text = Some(text.into());
        self
    }

    /// A button that can't be used, whose label says why.
    fn refused(reason: ControlReason, text: impl Into<String>) -> Self {
        let text = text.into();
        Self::new(ControlState::Blocked, ControlAction::None, text.clone()).because(reason, text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallControls {
    pub mic: CallControl,
    pub deafen: CallControl,
    pub camera: CallControl,
    /// Android ignores it: a phone never shares its screen.
    pub screen: CallControl,
    /// The camera's or the share's failure, for the call's own line.
    pub failure: Option<String>,
}

const JOINING: &str = "Joining\u{2026}";
const RECONNECTING: &str = "Reconnecting voice\u{2026}";

/// Why the mic can't be used when the channel won't let us speak: the timeout's line while one
/// runs.
pub fn speak_blocked_text(timed_out_until: Option<&str>) -> String {
    timed_out_until.map_or_else(|| "You can't speak in this channel".into(), timed_out_text)
}

fn timed_out_text(until: &str) -> String {
    format!("Timed out: you can listen until {until}")
}

/// The room refuses the mic, and no moderator's mute, which has its own reason. While joining or
/// rejoining the right is unknown, which is no refusal.
fn cannot_speak(voice: &VoiceView) -> bool {
    knows_rights(voice) && !voice.local.may_speak && !voice.server_muted
}

/// Also by status: the app may draw a copy of the view with another one.
fn knows_rights(voice: &VoiceView) -> bool {
    voice.status == VoiceStatus::Connected && voice.rights_known
}

/// Why nothing can be sent yet: rejoining, or the engine hasn't said what I may send.
fn pending(voice: &VoiceView) -> Option<(ControlReason, &'static str)> {
    if voice.status == VoiceStatus::Reconnecting {
        Some((ControlReason::Reconnecting, RECONNECTING))
    } else if !voice.rights_known {
        Some((ControlReason::Joining, JOINING))
    } else {
        None
    }
}

/// `None` when there is no call.
pub fn call_controls(voice: &VoiceView, host: &CallHost) -> Option<CallControls> {
    if voice.status == VoiceStatus::Disconnected {
        return None;
    }
    Some(CallControls {
        mic: mic(voice, host),
        deafen: deafen(voice, host),
        camera: video(voice, host, &CAMERA),
        screen: video(voice, host, &SCREEN),
        failure: failure(voice),
    })
}

fn mic(voice: &VoiceView, host: &CallHost) -> CallControl {
    use ControlAction as Do;
    use ControlReason as Why;
    use ControlState::{Blocked, Failed, Off, On};
    if host.on_hold {
        return CallControl::new(Blocked, Do::Resume, "Resume").because(Why::OnHold, "On hold");
    }
    if host.only_leave {
        return CallControl::new(Blocked, Do::None, "Mute").because(Why::Joining, JOINING);
    }
    if voice.server_muted {
        return CallControl::refused(Why::ModeratorMuted, "Muted by a moderator");
    }
    if cannot_speak(voice) {
        let until = host.timed_out_until.as_deref();
        let why = if until.is_some() {
            Why::TimedOut
        } else {
            Why::NotAllowed
        };
        return CallControl::refused(why, speak_blocked_text(until));
    }
    if !host.mic_allowed {
        return CallControl::new(Blocked, Do::AskPermission, "Allow the microphone to speak")
            .because(Why::Permission, "Microphone access is off");
    }
    if host.mic_failed {
        // Muted by me, or by the engine that gave the mic up: one press tries again.
        let (action, label) = if voice.mic_off || voice.muted {
            (Do::TurnOn, "Unmute")
        } else {
            (Do::TurnOff, "Mute")
        };
        return CallControl::new(Failed, action, label).because(
            Why::DeviceFailed,
            "The microphone isn't available, so you're listening only.",
        );
    }
    // Deafened shuts the mic too, and an unmute lifts both.
    if voice.deafened || voice.mic_off {
        return CallControl::new(Off, Do::TurnOn, "Unmute");
    }
    if let Some(talk) = &host.push_to_talk {
        let pending = pending(voice);
        if talk.held && pending.is_none() {
            return CallControl::new(On, Do::Hold, "Talking");
        }
        let hint = match talk.key.as_deref() {
            None => "Hold to talk".to_owned(),
            Some("") => "Hold the key to talk".to_owned(),
            Some(key) => format!("Hold {key} to talk"),
        };
        let (why, text) = pending.map_or_else(
            || (Why::PushToTalk, hint.clone()),
            |(why, text)| (why, text.into()),
        );
        return CallControl::new(Off, Do::Hold, hint).because(why, text);
    }
    while_pending(voice, CallControl::new(On, Do::TurnOff, "Mute"))
}

/// Says the call is joining or rejoining under a button that still works.
fn while_pending(voice: &VoiceView, control: CallControl) -> CallControl {
    match pending(voice) {
        Some((why, text)) => control.because(why, text),
        None => control,
    }
}

fn deafen(voice: &VoiceView, host: &CallHost) -> CallControl {
    let (state, action, label) = if voice.deafened {
        (ControlState::On, ControlAction::TurnOff, "Undeafen")
    } else {
        (ControlState::Off, ControlAction::TurnOn, "Deafen")
    };
    if host.only_leave {
        return CallControl::new(ControlState::Blocked, ControlAction::None, label)
            .because(ControlReason::Joining, JOINING);
    }
    CallControl::new(state, action, label)
}

/// What the camera and the screen share say.
struct Video {
    camera: bool,
    turn_off: &'static str,
    turn_on: &'static str,
    not_allowed: &'static str,
    starting: &'static str,
    retry: &'static str,
    /// The start of a failure's line.
    name: &'static str,
}

const CAMERA: Video = Video {
    camera: true,
    turn_off: "Turn off camera",
    turn_on: "Turn on camera",
    not_allowed: "You can't use video in this channel",
    starting: "Camera starting",
    retry: "Retry camera",
    name: "Camera",
};

const SCREEN: Video = Video {
    camera: false,
    turn_off: "Stop sharing screen",
    turn_on: "Share screen",
    not_allowed: "You can't share your screen in this channel",
    starting: "Screen share starting",
    retry: "Retry screen share",
    name: "Screen share",
};

impl Video {
    fn of<'a>(&self, voice: &'a VoiceView) -> (&'a LocalShare, bool) {
        let local = &voice.local;
        if self.camera {
            (&local.camera, local.may_camera)
        } else {
            (&local.screen, local.may_share)
        }
    }

    fn failed(&self, message: &str) -> String {
        format!("{} failed: {message}", self.name)
    }
}

fn video(voice: &VoiceView, host: &CallHost, what: &Video) -> CallControl {
    use ControlAction as Do;
    use ControlReason as Why;
    use ControlState::{Blocked, Busy, Failed, Off, On};
    let (share, may) = what.of(voice);
    // Something that is sending must always be stoppable.
    if *share == LocalShare::On {
        return while_pending(voice, CallControl::new(On, Do::TurnOff, what.turn_off));
    }
    let unheard = voice.status == VoiceStatus::Connected && !voice.rights_known;
    if host.only_leave || voice.status == VoiceStatus::Connecting || unheard {
        return CallControl::new(Blocked, Do::None, what.turn_on).because(Why::Joining, JOINING);
    }
    // While rejoining the right is unknown, which is no refusal.
    if knows_rights(voice) && !may {
        return match host.timed_out_until.as_deref() {
            Some(until) => CallControl::refused(Why::TimedOut, timed_out_text(until)),
            None => CallControl::refused(Why::NotAllowed, what.not_allowed),
        };
    }
    // A rejoin has no room to publish into, so a start could only fail.
    if voice.status == VoiceStatus::Reconnecting && *share != LocalShare::Starting {
        return CallControl::new(Blocked, Do::None, what.turn_on)
            .because(Why::Reconnecting, RECONNECTING);
    }
    if what.camera && !host.camera_allowed {
        return CallControl::new(Blocked, Do::AskPermission, "Allow the camera to turn on")
            .because(Why::Permission, "Camera access is off");
    }
    match share {
        LocalShare::Starting => CallControl::new(Busy, Do::None, what.starting),
        LocalShare::Failed { message } => CallControl::new(Failed, Do::TurnOn, what.retry)
            .because(Why::DeviceFailed, what.failed(message)),
        LocalShare::Off | LocalShare::On => CallControl::new(Off, Do::TurnOn, what.turn_on),
    }
}

/// Why the camera or the screen share is off, when it failed: the camera's first.
fn failure(voice: &VoiceView) -> Option<String> {
    // While we may not send it, a mute or timeout says more than how it went.
    let silenced = voice.server_muted || cannot_speak(voice);
    [CAMERA, SCREEN].iter().find_map(|what| {
        let (share, may) = what.of(voice);
        match share {
            LocalShare::Failed { message } if may || !silenced => Some(what.failed(message)),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::LocalMediaView;
    use super::*;
    use ControlAction as Do;
    use ControlReason as Why;
    use ControlState::{Blocked, Busy, Failed, Off, On};

    fn connected() -> VoiceView {
        VoiceView {
            status: VoiceStatus::Connected,
            rights_known: true,
            local: LocalMediaView {
                may_speak: true,
                may_camera: true,
                may_share: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        }
    }

    fn view(change: impl FnOnce(&mut VoiceView)) -> VoiceView {
        let mut voice = connected();
        change(&mut voice);
        voice
    }

    fn host(change: impl FnOnce(&mut CallHost)) -> CallHost {
        let mut host = CallHost::default();
        change(&mut host);
        host
    }

    fn talk(key: Option<&str>, held: bool) -> CallHost {
        host(|h| {
            h.push_to_talk = Some(PushToTalk {
                key: key.map(str::to_owned),
                held,
            })
        })
    }

    fn controls(voice: &VoiceView, host: &CallHost) -> CallControls {
        let controls = call_controls(voice, host).expect("in a call");
        for control in [
            &controls.mic,
            &controls.deafen,
            &controls.camera,
            &controls.screen,
        ] {
            assert_eq!(
                control.reason.is_some(),
                control.reason_text.is_some(),
                "{control:?}"
            );
        }
        controls
    }

    type Expected = (
        ControlState,
        &'static str,
        ControlAction,
        Option<(ControlReason, &'static str)>,
    );

    #[track_caller]
    fn check(control: &CallControl, (state, label, action, why): Expected) {
        assert_eq!(
            (
                control.state,
                control.label.as_str(),
                control.action,
                control.reason.clone().zip(control.reason_text.as_deref()),
            ),
            (state, label, action, why)
        );
        assert_eq!(control.enabled(), action != Do::None);
    }

    const TIMED_OUT: &str = "Timed out: you can listen until 18:00";
    const CANT_SPEAK: &str = "You can't speak in this channel";
    const MODERATOR: &str = "Muted by a moderator";
    const MIC_FAILED: &str = "The microphone isn't available, so you're listening only.";

    #[test]
    fn no_call_has_no_buttons() {
        assert_eq!(
            call_controls(&VoiceView::default(), &CallHost::default()),
            None
        );
    }

    #[test]
    fn the_mic() {
        let no_speak = view(|v| v.local.may_speak = false);
        let off = view(|v| v.mic_off = true);
        let cases: Vec<(VoiceView, CallHost, Expected)> = vec![
            (
                connected(),
                host(|h| h.on_hold = true),
                (
                    Blocked,
                    "Resume",
                    Do::Resume,
                    Some((Why::OnHold, "On hold")),
                ),
            ),
            (
                connected(),
                host(|h| h.only_leave = true),
                (Blocked, "Mute", Do::None, Some((Why::Joining, JOINING))),
            ),
            (
                view(|v| v.server_muted = true),
                CallHost::default(),
                (
                    Blocked,
                    MODERATOR,
                    Do::None,
                    Some((Why::ModeratorMuted, MODERATOR)),
                ),
            ),
            (
                no_speak.clone(),
                host(|h| h.timed_out_until = Some("18:00".into())),
                (
                    Blocked,
                    TIMED_OUT,
                    Do::None,
                    Some((Why::TimedOut, TIMED_OUT)),
                ),
            ),
            (
                no_speak.clone(),
                CallHost::default(),
                (
                    Blocked,
                    CANT_SPEAK,
                    Do::None,
                    Some((Why::NotAllowed, CANT_SPEAK)),
                ),
            ),
            (
                connected(),
                host(|h| h.mic_allowed = false),
                (
                    Blocked,
                    "Allow the microphone to speak",
                    Do::AskPermission,
                    Some((Why::Permission, "Microphone access is off")),
                ),
            ),
            (
                connected(),
                host(|h| h.mic_failed = true),
                (
                    Failed,
                    "Mute",
                    Do::TurnOff,
                    Some((Why::DeviceFailed, MIC_FAILED)),
                ),
            ),
            (
                off.clone(),
                host(|h| h.mic_failed = true),
                (
                    Failed,
                    "Unmute",
                    Do::TurnOn,
                    Some((Why::DeviceFailed, MIC_FAILED)),
                ),
            ),
            // The engine gave the mic up and muted it, with no mute of my own.
            (
                view(|v| v.muted = true),
                host(|h| h.mic_failed = true),
                (
                    Failed,
                    "Unmute",
                    Do::TurnOn,
                    Some((Why::DeviceFailed, MIC_FAILED)),
                ),
            ),
            (
                view(|v| v.deafened = true),
                CallHost::default(),
                (Off, "Unmute", Do::TurnOn, None),
            ),
            (
                off.clone(),
                CallHost::default(),
                (Off, "Unmute", Do::TurnOn, None),
            ),
            (
                connected(),
                talk(Some("F8"), true),
                (On, "Talking", Do::Hold, None),
            ),
            (
                connected(),
                talk(Some("F8"), false),
                (
                    Off,
                    "Hold F8 to talk",
                    Do::Hold,
                    Some((Why::PushToTalk, "Hold F8 to talk")),
                ),
            ),
            (
                connected(),
                talk(Some(""), false),
                (
                    Off,
                    "Hold the key to talk",
                    Do::Hold,
                    Some((Why::PushToTalk, "Hold the key to talk")),
                ),
            ),
            (
                connected(),
                talk(None, false),
                (
                    Off,
                    "Hold to talk",
                    Do::Hold,
                    Some((Why::PushToTalk, "Hold to talk")),
                ),
            ),
            (
                connected(),
                CallHost::default(),
                (On, "Mute", Do::TurnOff, None),
            ),
            (
                view(|v| v.status = VoiceStatus::Reconnecting),
                CallHost::default(),
                (
                    On,
                    "Mute",
                    Do::TurnOff,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
            ),
            // A moderator's mute says more than the timeout.
            (
                view(|v| {
                    v.server_muted = true;
                    v.local.may_speak = false;
                }),
                host(|h| h.timed_out_until = Some("18:00".into())),
                (
                    Blocked,
                    MODERATOR,
                    Do::None,
                    Some((Why::ModeratorMuted, MODERATOR)),
                ),
            ),
            // While rejoining, nothing is known to be refused.
            (
                view(|v| {
                    v.status = VoiceStatus::Reconnecting;
                    v.local.may_speak = false;
                }),
                host(|h| h.timed_out_until = Some("18:00".into())),
                (
                    On,
                    "Mute",
                    Do::TurnOff,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
            ),
            // A listen-only room: asking for the microphone would get nothing.
            (
                no_speak,
                host(|h| h.mic_allowed = false),
                (
                    Blocked,
                    CANT_SPEAK,
                    Do::None,
                    Some((Why::NotAllowed, CANT_SPEAK)),
                ),
            ),
            (
                off,
                talk(Some("F8"), true),
                (Off, "Unmute", Do::TurnOn, None),
            ),
        ];
        for (voice, host, expected) in cases {
            check(&controls(&voice, &host).mic, expected);
        }
    }

    #[test]
    fn deafen() {
        let deafened = view(|v| v.deafened = true);
        let joining = host(|h| h.only_leave = true);
        let cases: Vec<(VoiceView, CallHost, Expected)> = vec![
            (
                connected(),
                joining.clone(),
                (Blocked, "Deafen", Do::None, Some((Why::Joining, JOINING))),
            ),
            (
                deafened.clone(),
                joining,
                (Blocked, "Undeafen", Do::None, Some((Why::Joining, JOINING))),
            ),
            (
                deafened,
                CallHost::default(),
                (On, "Undeafen", Do::TurnOff, None),
            ),
            (
                connected(),
                CallHost::default(),
                (Off, "Deafen", Do::TurnOn, None),
            ),
            (
                view(|v| {
                    v.status = VoiceStatus::Reconnecting;
                    v.server_muted = true;
                }),
                host(|h| h.on_hold = true),
                (Off, "Deafen", Do::TurnOn, None),
            ),
        ];
        for (voice, host, expected) in cases {
            check(&controls(&voice, &host).deafen, expected);
        }
    }

    /// Each row of the table, with what the camera and the share say for it.
    #[test]
    fn camera_and_screen_share() {
        let both = |share: LocalShare| {
            view(|v| {
                v.local.camera = share.clone();
                v.local.screen = share;
            })
        };
        let none_allowed = view(|v| {
            v.local.may_camera = false;
            v.local.may_share = false;
        });
        let failed = both(LocalShare::Failed {
            message: "no device".into(),
        });
        let cases: Vec<(VoiceView, CallHost, Expected, Expected)> = vec![
            (
                both(LocalShare::On),
                CallHost::default(),
                (On, "Turn off camera", Do::TurnOff, None),
                (On, "Stop sharing screen", Do::TurnOff, None),
            ),
            (
                view(|v| {
                    v.status = VoiceStatus::Reconnecting;
                    v.local.camera = LocalShare::On;
                    v.local.screen = LocalShare::On;
                }),
                CallHost::default(),
                (
                    On,
                    "Turn off camera",
                    Do::TurnOff,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
                (
                    On,
                    "Stop sharing screen",
                    Do::TurnOff,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
            ),
            // Sending with the right gone: still stoppable.
            (
                view(|v| {
                    v.local.camera = LocalShare::On;
                    v.local.screen = LocalShare::On;
                    v.local.may_camera = false;
                    v.local.may_share = false;
                }),
                CallHost::default(),
                (On, "Turn off camera", Do::TurnOff, None),
                (On, "Stop sharing screen", Do::TurnOff, None),
            ),
            (
                connected(),
                host(|h| h.only_leave = true),
                (
                    Blocked,
                    "Turn on camera",
                    Do::None,
                    Some((Why::Joining, JOINING)),
                ),
                (
                    Blocked,
                    "Share screen",
                    Do::None,
                    Some((Why::Joining, JOINING)),
                ),
            ),
            (
                VoiceView {
                    status: VoiceStatus::Connecting,
                    ..VoiceView::default()
                },
                CallHost::default(),
                (
                    Blocked,
                    "Turn on camera",
                    Do::None,
                    Some((Why::Joining, JOINING)),
                ),
                (
                    Blocked,
                    "Share screen",
                    Do::None,
                    Some((Why::Joining, JOINING)),
                ),
            ),
            (
                none_allowed.clone(),
                host(|h| h.timed_out_until = Some("18:00".into())),
                (
                    Blocked,
                    TIMED_OUT,
                    Do::None,
                    Some((Why::TimedOut, TIMED_OUT)),
                ),
                (
                    Blocked,
                    TIMED_OUT,
                    Do::None,
                    Some((Why::TimedOut, TIMED_OUT)),
                ),
            ),
            (
                none_allowed,
                host(|h| h.camera_allowed = false),
                (
                    Blocked,
                    "You can't use video in this channel",
                    Do::None,
                    Some((Why::NotAllowed, "You can't use video in this channel")),
                ),
                (
                    Blocked,
                    "You can't share your screen in this channel",
                    Do::None,
                    Some((
                        Why::NotAllowed,
                        "You can't share your screen in this channel",
                    )),
                ),
            ),
            (
                connected(),
                host(|h| h.camera_allowed = false),
                (
                    Blocked,
                    "Allow the camera to turn on",
                    Do::AskPermission,
                    Some((Why::Permission, "Camera access is off")),
                ),
                (Off, "Share screen", Do::TurnOn, None),
            ),
            (
                both(LocalShare::Starting),
                CallHost::default(),
                (Busy, "Camera starting", Do::None, None),
                (Busy, "Screen share starting", Do::None, None),
            ),
            (
                failed,
                CallHost::default(),
                (
                    Failed,
                    "Retry camera",
                    Do::TurnOn,
                    Some((Why::DeviceFailed, "Camera failed: no device")),
                ),
                (
                    Failed,
                    "Retry screen share",
                    Do::TurnOn,
                    Some((Why::DeviceFailed, "Screen share failed: no device")),
                ),
            ),
            (
                connected(),
                CallHost::default(),
                (Off, "Turn on camera", Do::TurnOn, None),
                (Off, "Share screen", Do::TurnOn, None),
            ),
            // Rejoining: the rights are unknown, not refused, and a start could only fail.
            (
                VoiceView {
                    status: VoiceStatus::Reconnecting,
                    ..VoiceView::default()
                },
                host(|h| {
                    h.timed_out_until = Some("18:00".into());
                    h.camera_allowed = false;
                }),
                (
                    Blocked,
                    "Turn on camera",
                    Do::None,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
                (
                    Blocked,
                    "Share screen",
                    Do::None,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
            ),
            // One that failed isn't retried until the call is back.
            (
                VoiceView {
                    status: VoiceStatus::Reconnecting,
                    local: LocalMediaView {
                        camera: LocalShare::Failed {
                            message: "no device".into(),
                        },
                        screen: LocalShare::Failed {
                            message: "no device".into(),
                        },
                        ..LocalMediaView::default()
                    },
                    ..VoiceView::default()
                },
                CallHost::default(),
                (
                    Blocked,
                    "Turn on camera",
                    Do::None,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
                (
                    Blocked,
                    "Share screen",
                    Do::None,
                    Some((Why::Reconnecting, RECONNECTING)),
                ),
            ),
        ];
        for (voice, host, camera, screen) in cases {
            let controls = controls(&voice, &host);
            check(&controls.camera, camera);
            check(&controls.screen, screen);
        }
    }

    #[test]
    fn the_failure_line() {
        let failed = |message: &str| LocalShare::Failed {
            message: message.into(),
        };
        let line = |voice: &VoiceView| controls(voice, &CallHost::default()).failure;
        assert_eq!(line(&connected()), None);
        let both = view(|v| {
            v.local.camera = failed("a");
            v.local.screen = failed("b");
        });
        assert_eq!(line(&both).as_deref(), Some("Camera failed: a"));
        let share = view(|v| v.local.screen = failed("b"));
        assert_eq!(line(&share).as_deref(), Some("Screen share failed: b"));
        // The mute explains it better than the failure does.
        let muted = view(|v| {
            v.local.camera = failed("a");
            v.local.may_camera = false;
            v.server_muted = true;
        });
        assert_eq!(line(&muted), None);
    }

    /// Core says connected and the engine nothing yet: no right is refused.
    #[test]
    fn rights_not_known_yet_are_no_refusal() {
        let unknown = view(|v| {
            v.rights_known = false;
            v.local = LocalMediaView::default();
        });
        let all = controls(&unknown, &CallHost::default());
        check(
            &all.mic,
            (On, "Mute", Do::TurnOff, Some((Why::Joining, JOINING))),
        );
        for (control, label) in [
            (&all.camera, "Turn on camera"),
            (&all.screen, "Share screen"),
        ] {
            check(
                control,
                (Blocked, label, Do::None, Some((Why::Joining, JOINING))),
            );
        }
    }

    #[test]
    fn push_to_talk_does_not_say_talking_while_the_call_cannot_send() {
        let rejoining = view(|v| {
            v.status = VoiceStatus::Reconnecting;
            v.rights_known = false;
        });
        let unknown = view(|v| v.rights_known = false);
        for held in [true, false] {
            for (voice, why) in [
                (&rejoining, (Why::Reconnecting, RECONNECTING)),
                (&unknown, (Why::Joining, JOINING)),
            ] {
                check(
                    &controls(voice, &talk(Some("F8"), held)).mic,
                    (Off, "Hold F8 to talk", Do::Hold, Some(why)),
                );
            }
        }
    }

    #[test]
    fn the_timeout_replaces_the_speak_refusal() {
        assert_eq!(speak_blocked_text(None), CANT_SPEAK);
        assert_eq!(speak_blocked_text(Some("18:00")), TIMED_OUT);
    }
}
