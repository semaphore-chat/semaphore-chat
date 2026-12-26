//! Pictures from other sites (link-preview pictures, GIFs): whether they may load now, and what to
//! do about a refused "off" of the "Load pictures and previews from other sites" switch that the
//! host kept. Pure rules over core's views, shared by every host (desktop's
//! `semaphore-app`, the mobile hosts over UniFFI) so they can't drift apart. The host stores the
//! pending "off" and passes it in.

use super::{AppearanceView, LoadState, PrivacyView};

/// Whether pictures from other sites may load now, from the appearance settings as core has them.
///
/// - Until the server has answered for this account (loading), or when its answer can't be read
///   (failed): off, so nothing from another site is fetched on the strength of an old value.
/// - Then the server's answer, with core's changes on their way over it (and off while a refused
///   "off" is held: `PrivacyView::held_off`), and off while a refused "off" for this account waits
///   on the device to be saved (`pending_off`, which outlives a restart or a sign-out).
pub fn remote_content_allowed(view: &AppearanceView, pending_off: bool) -> bool {
    view.state == LoadState::Ready && view.appearance.load_remote_content && !pending_off
}

/// What to do about a refused "off" kept on the device (`Settings::remote_off_pending`) once the
/// settings are read, from core's privacy view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingOff {
    /// Nothing yet: a save is on its way, this session's save was refused (the user retries), or
    /// it was already tried this session.
    Wait,
    /// The server still says on: save "off" again.
    Resend,
    /// The server already says off: nothing is left to save.
    Done,
}

pub fn pending_off_step(view: &PrivacyView, resent: bool) -> PendingOff {
    if view.state != LoadState::Ready || view.saving || view.held_off {
        PendingOff::Wait
    } else if !view.load_remote_content {
        PendingOff::Done
    } else if resent {
        PendingOff::Wait
    } else {
        PendingOff::Resend
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::model::{Appearance, ErrorView};

    fn view(state: LoadState, load_remote_content: bool) -> AppearanceView {
        AppearanceView {
            save_failed: false,
            saving: false,
            state,
            appearance: Appearance {
                load_remote_content,
                ..Appearance::default()
            },
        }
    }

    fn failed() -> LoadState {
        LoadState::Failed {
            error: ErrorView {
                code: "UNAVAILABLE".into(),
                message: "down".into(),
                retryable: true,
                retry_after_ms: None,
            },
        }
    }

    #[test]
    fn pictures_from_other_sites_wait_for_the_server_s_answer() {
        // Loading, or a read that failed: off, whatever the defaults say, so a start or a new
        // account fetches nothing on the strength of an old value.
        assert!(!remote_content_allowed(
            &view(LoadState::Loading, true),
            false
        ));
        assert!(!remote_content_allowed(&view(failed(), true), false));
    }

    #[test]
    fn the_server_decides() {
        assert!(remote_content_allowed(&view(LoadState::Ready, true), false));
        assert!(!remote_content_allowed(
            &view(LoadState::Ready, false),
            false
        ));
    }

    #[test]
    fn a_refused_off_kept_on_the_device_keeps_pictures_off_though_the_server_says_on() {
        // A refused "off" from an earlier run: the server still says on, and pictures stay off.
        assert!(!remote_content_allowed(&view(LoadState::Ready, true), true));
    }

    fn privacy(load_remote_content: bool) -> PrivacyView {
        PrivacyView {
            state: LoadState::Ready,
            load_remote_content,
            ..PrivacyView::default()
        }
    }

    #[test]
    fn a_refused_off_is_saved_again_once_and_dropped_when_the_server_says_off() {
        assert_eq!(pending_off_step(&privacy(true), false), PendingOff::Resend);
        assert_eq!(
            pending_off_step(&privacy(true), true),
            PendingOff::Wait,
            "once a session"
        );
        assert_eq!(pending_off_step(&privacy(false), false), PendingOff::Done);
        let saving = PrivacyView {
            saving: true,
            ..privacy(false)
        };
        assert_eq!(pending_off_step(&saving, false), PendingOff::Wait);
        let held = PrivacyView {
            held_off: true,
            ..privacy(false)
        };
        assert_eq!(
            pending_off_step(&held, false),
            PendingOff::Wait,
            "refused this session: the user's retry"
        );
        assert_eq!(
            pending_off_step(&PrivacyView::default(), false),
            PendingOff::Wait,
            "not read yet"
        );
    }
}
