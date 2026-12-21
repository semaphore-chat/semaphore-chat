//! The voice notice (design F2, §3.5), the native side of `VoiceNoticeBar.tsx` and
//! `voiceNoticeModel.ts`: in the call slot when there is no call, a join that failed or why the
//! last call ended, with Retry when trying again can help, and Dismiss.

use super::super::Act;
use crate::kit::{Alert, Severity};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{JoinFailureClass, VoiceEndReason, VoiceEnded};

/// How the notice reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeSeverity {
    Error,
    Warning,
    Info,
}

/// What the voice notice shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceNoticeModel {
    pub severity: NoticeSeverity,
    pub title: String,
    pub message: String,
    /// Retry is offered: trying again can help.
    pub retry: bool,
}

fn notice(severity: NoticeSeverity, title: &str, message: &str, retry: bool) -> VoiceNoticeModel {
    VoiceNoticeModel {
        severity,
        title: title.into(),
        message: message.into(),
        retry,
    }
}

/// A join that failed, as the web's `VOICE_FAILURE_COPY` words it (`joinFailure.ts`): Retry only
/// where trying again can help, so not for a missing permission, a channel that is gone or a
/// session that ended.
pub fn join_failed_notice(class: JoinFailureClass) -> VoiceNoticeModel {
    use NoticeSeverity::Error;
    match class {
        JoinFailureClass::MediaUnreachable => notice(
            Error,
            "Can't connect to voice",
            "Can't reach the voice server's media ports. Your network may be blocking UDP: try another network, or ask your admin to check the TURN fallback.",
            true,
        ),
        JoinFailureClass::ServerUnreachable => notice(
            Error,
            "Can't reach the voice server",
            "Check your internet connection. If it's working, the voice server may be down or blocked: ask your admin.",
            true,
        ),
        JoinFailureClass::Permission => notice(
            Error,
            "You can't join this voice channel",
            "You don't have permission to connect here. Ask a moderator if you think you should.",
            false,
        ),
        JoinFailureClass::NotFound => notice(
            Error,
            "Voice channel not found",
            "It may have been deleted.",
            false,
        ),
        JoinFailureClass::Session => notice(
            Error,
            "Your session has ended",
            "Sign in again to join voice.",
            false,
        ),
        JoinFailureClass::ServerError => notice(
            Error,
            "Voice server error",
            "Something went wrong on the server. Try again in a moment.",
            true,
        ),
        JoinFailureClass::Unknown => notice(
            Error,
            "Couldn't join voice",
            "Something went wrong while connecting.",
            true,
        ),
    }
}

/// A call that ended on its own, as the web's `voiceNoticeModel.ts` words and ranks it. Retry only
/// when the connection was lost and could not come back; the rest are the server's decision or
/// something retrying cannot change. An ending the engine gave no reason for is a plain "The
/// call ended".
pub fn ended_notice(ended: &VoiceEnded) -> VoiceNoticeModel {
    use NoticeSeverity::{Error, Info, Warning};
    match ended.reason {
        VoiceEndReason::DuplicateIdentity => notice(
            Info,
            "You joined from another device",
            "Voice moved to the device you joined from last.",
            false,
        ),
        VoiceEndReason::ParticipantRemoved => notice(
            Warning,
            "You were removed from the voice channel",
            "A moderator removed you, or your access to the channel changed.",
            false,
        ),
        VoiceEndReason::RoomDeleted => notice(
            Info,
            "The voice channel was closed",
            "The call ended on the server.",
            false,
        ),
        VoiceEndReason::ReconnectFailed => notice(
            Error,
            "Lost connection to voice and could not reconnect",
            "Check your connection, then try again.",
            true,
        ),
        VoiceEndReason::AccessLost => notice(
            Warning,
            "You no longer have access to this voice channel",
            "Your permissions changed while you were reconnecting.",
            false,
        ),
        VoiceEndReason::ChannelNotFound => notice(
            Warning,
            "This voice channel no longer exists",
            "It may have been deleted.",
            false,
        ),
        VoiceEndReason::SessionExpired => notice(
            Warning,
            "Your session has ended. Sign in again to rejoin voice",
            "You were signed out on this device.",
            false,
        ),
        VoiceEndReason::CallDeclined => {
            notice(Info, "Call declined", "They declined this call.", false)
        }
        VoiceEndReason::Other => notice(
            Info,
            "The call ended",
            "You're no longer in the voice call.",
            false,
        ),
    }
}

#[derive(IntoElement)]
pub struct VoiceNoticeBar {
    model: VoiceNoticeModel,
    on_retry: Option<Act>,
    on_dismiss: Act,
}

impl VoiceNoticeBar {
    /// `on_retry` is used only when the model offers Retry.
    pub fn new(model: VoiceNoticeModel, on_retry: Option<Act>, on_dismiss: Act) -> Self {
        Self {
            model,
            on_retry,
            on_dismiss,
        }
    }
}

impl RenderOnce for VoiceNoticeBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let severity = match self.model.severity {
            NoticeSeverity::Error => Severity::Danger,
            NoticeSeverity::Warning => Severity::Warning,
            NoticeSeverity::Info => Severity::Info,
        };
        let dismiss = self.on_dismiss.clone();
        let mut alert = Alert::new("voice-notice", severity, self.model.message.clone())
            .title(self.model.title.clone())
            .on_close(move |window, cx| dismiss(window, cx));
        if let Some(retry) = self.on_retry.filter(|_| self.model.retry) {
            alert = alert.action("Retry", move |window, cx| retry(window, cx));
        }
        div().w_full().child(alert)
    }
}
