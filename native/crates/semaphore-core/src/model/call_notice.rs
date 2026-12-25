//! Why a call ended on its own, or a join failed, in words. The web's `voiceNoticeModel.ts` and
//! `VOICE_FAILURE_COPY` (`joinFailure.ts`) are the reference.

use super::{JoinFailureClass, VoiceEndReason};

/// How the notice reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallNoticeSeverity {
    Error,
    Warning,
    Info,
}

/// What the call notice shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallNotice {
    pub severity: CallNoticeSeverity,
    pub title: String,
    pub message: String,
    /// Trying again can help.
    pub retry: bool,
}

fn notice(severity: CallNoticeSeverity, title: &str, message: &str, retry: bool) -> CallNotice {
    CallNotice {
        severity,
        title: title.into(),
        message: message.into(),
        retry,
    }
}

/// A join that failed: Retry only where trying again can help, so not for a missing permission, a
/// channel that is gone or a session that ended.
pub fn join_failed_notice(class: JoinFailureClass) -> CallNotice {
    use CallNoticeSeverity::Error;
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

/// A join failure's class in a few words, for the voice debug panel.
pub fn join_failure_label(class: JoinFailureClass) -> &'static str {
    match class {
        JoinFailureClass::MediaUnreachable => "Media server unreachable",
        JoinFailureClass::ServerUnreachable => "Server unreachable",
        JoinFailureClass::Permission => "Not allowed",
        JoinFailureClass::NotFound => "Not found",
        JoinFailureClass::Session => "Session expired",
        JoinFailureClass::ServerError => "Server error",
        JoinFailureClass::Unknown => "Unknown",
    }
}

/// A call that ended on its own. Retry only when the connection was lost and could not come back;
/// the rest are the server's decision or something retrying cannot change.
pub fn call_ended_notice(reason: VoiceEndReason) -> CallNotice {
    use CallNoticeSeverity::{Error, Info, Warning};
    match reason {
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

#[cfg(test)]
mod tests {
    use super::*;
    use CallNoticeSeverity::{Error, Info, Warning};

    fn check(
        notice: CallNotice,
        severity: CallNoticeSeverity,
        title: &str,
        message: &str,
        retry: bool,
    ) {
        assert_eq!(
            (notice.severity, notice.title.as_str(), notice.retry),
            (severity, title, retry)
        );
        assert_eq!(notice.message, message);
    }

    #[test]
    fn every_ending() {
        use VoiceEndReason as R;
        for (reason, severity, title, message, retry) in [
            (
                R::DuplicateIdentity,
                Info,
                "You joined from another device",
                "Voice moved to the device you joined from last.",
                false,
            ),
            (
                R::ParticipantRemoved,
                Warning,
                "You were removed from the voice channel",
                "A moderator removed you, or your access to the channel changed.",
                false,
            ),
            (
                R::RoomDeleted,
                Info,
                "The voice channel was closed",
                "The call ended on the server.",
                false,
            ),
            (
                R::ReconnectFailed,
                Error,
                "Lost connection to voice and could not reconnect",
                "Check your connection, then try again.",
                true,
            ),
            (
                R::AccessLost,
                Warning,
                "You no longer have access to this voice channel",
                "Your permissions changed while you were reconnecting.",
                false,
            ),
            (
                R::ChannelNotFound,
                Warning,
                "This voice channel no longer exists",
                "It may have been deleted.",
                false,
            ),
            (
                R::SessionExpired,
                Warning,
                "Your session has ended. Sign in again to rejoin voice",
                "You were signed out on this device.",
                false,
            ),
            (
                R::CallDeclined,
                Info,
                "Call declined",
                "They declined this call.",
                false,
            ),
            (
                R::Other,
                Info,
                "The call ended",
                "You're no longer in the voice call.",
                false,
            ),
        ] {
            check(call_ended_notice(reason), severity, title, message, retry);
        }
    }

    #[test]
    fn every_failed_join() {
        use JoinFailureClass as C;
        for (class, title, message, retry, label) in [
            (
                C::MediaUnreachable,
                "Can't connect to voice",
                "Can't reach the voice server's media ports. Your network may be blocking UDP: try another network, or ask your admin to check the TURN fallback.",
                true,
                "Media server unreachable",
            ),
            (
                C::ServerUnreachable,
                "Can't reach the voice server",
                "Check your internet connection. If it's working, the voice server may be down or blocked: ask your admin.",
                true,
                "Server unreachable",
            ),
            (
                C::Permission,
                "You can't join this voice channel",
                "You don't have permission to connect here. Ask a moderator if you think you should.",
                false,
                "Not allowed",
            ),
            (
                C::NotFound,
                "Voice channel not found",
                "It may have been deleted.",
                false,
                "Not found",
            ),
            (
                C::Session,
                "Your session has ended",
                "Sign in again to join voice.",
                false,
                "Session expired",
            ),
            (
                C::ServerError,
                "Voice server error",
                "Something went wrong on the server. Try again in a moment.",
                true,
                "Server error",
            ),
            (
                C::Unknown,
                "Couldn't join voice",
                "Something went wrong while connecting.",
                true,
                "Unknown",
            ),
        ] {
            check(join_failed_notice(class), Error, title, message, retry);
            assert_eq!(join_failure_label(class), label);
        }
    }
}
