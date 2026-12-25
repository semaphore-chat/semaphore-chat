//! The call's buttons and notices (`semaphore_core::model`), so both apps say the same.

use semaphore_core::model::{
    self, CallControl, CallControls, CallHost, CallNotice, CallNoticeSeverity, ControlAction,
    ControlReason, ControlState, JoinFailureClass, PushToTalk, VoiceEndReason, VoiceView,
};

#[uniffi::remote(Record)]
pub struct CallHost {
    pub push_to_talk: Option<PushToTalk>,
    pub mic_allowed: bool,
    pub camera_allowed: bool,
    pub mic_failed: bool,
    pub timed_out_until: Option<String>,
    pub on_hold: bool,
    pub only_leave: bool,
}

#[uniffi::remote(Record)]
pub struct PushToTalk {
    pub key: Option<String>,
    pub held: bool,
}

#[uniffi::remote(Enum)]
pub enum ControlState {
    Off,
    On,
    Busy,
    Failed,
    Blocked,
}

#[uniffi::remote(Enum)]
pub enum ControlAction {
    None,
    TurnOn,
    TurnOff,
    Hold,
    AskPermission,
    Resume,
}

#[uniffi::remote(Enum)]
pub enum ControlReason {
    ModeratorMuted,
    TimedOut,
    NotAllowed,
    Permission,
    DeviceFailed,
    Joining,
    Reconnecting,
    OnHold,
    Deafened,
    PushToTalk,
}

#[uniffi::remote(Record)]
pub struct CallControl {
    pub state: ControlState,
    pub action: ControlAction,
    pub label: String,
    pub reason: Option<ControlReason>,
    pub reason_text: Option<String>,
}

#[uniffi::remote(Record)]
pub struct CallControls {
    pub mic: CallControl,
    pub deafen: CallControl,
    pub camera: CallControl,
    pub screen: CallControl,
    pub failure: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum CallNoticeSeverity {
    Error,
    Warning,
    Info,
}

#[uniffi::remote(Record)]
pub struct CallNotice {
    pub severity: CallNoticeSeverity,
    pub title: String,
    pub message: String,
    pub retry: bool,
}

/// `model::call_controls`. A free function, so Android computes the buttons from the same view it
/// draws.
#[uniffi::export]
pub fn call_controls(view: VoiceView, host: CallHost) -> Option<CallControls> {
    model::call_controls(&view, &host)
}

/// `model::call_ended_notice`.
#[uniffi::export]
pub fn call_ended_notice(reason: VoiceEndReason) -> CallNotice {
    model::call_ended_notice(reason)
}

/// `model::join_failed_notice`.
#[uniffi::export]
pub fn join_failed_notice(class: JoinFailureClass) -> CallNotice {
    model::join_failed_notice(class)
}

/// `model::join_failure_label`.
#[uniffi::export]
pub fn join_failure_label(class: JoinFailureClass) -> String {
    model::join_failure_label(class).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::model::VoiceStatus;

    #[test]
    fn each_export_answers_as_core_does() {
        let view = VoiceView {
            status: VoiceStatus::Connected,
            ..VoiceView::default()
        };
        // Nothing heard from the engine yet: no refusal.
        let controls = call_controls(view.clone(), CallHost::default()).expect("in a call");
        assert_eq!(controls.mic.reason, Some(ControlReason::Joining));
        assert_eq!(controls.camera.reason, Some(ControlReason::Joining));
        let known = VoiceView {
            rights_known: true,
            ..view
        };
        let controls = call_controls(known, CallHost::default()).expect("in a call");
        assert_eq!(controls.mic.reason, Some(ControlReason::NotAllowed));
        assert_eq!(
            call_ended_notice(VoiceEndReason::CallDeclined).title,
            "Call declined"
        );
        assert_eq!(
            join_failed_notice(JoinFailureClass::Unknown).title,
            "Couldn't join voice"
        );
        assert_eq!(
            join_failure_label(JoinFailureClass::Permission),
            "Not allowed"
        );
    }
}
