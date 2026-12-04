//! Pictures from other sites (link-preview pictures, GIFs): whether they may load now, where a
//! move of the "Load pictures and previews from other sites" switch is saved, and what to do about
//! a refused "off" the host kept. Pure rules over core's views, shared by every host (desktop's
//! `semaphore-app`, the mobile hosts over UniFFI) so they can't drift apart. The host stores its
//! own device switch and pending "off" and passes them in.

use super::{AppearanceView, LoadState, PrivacyView};

/// Whether pictures from other sites may load now, from the appearance settings as core has them
/// and the device's own stored switch (the host's settings).
///
/// - Until the server has answered for this account (loading), or when its answer can't be read
///   (failed): off, so nothing from another site is fetched on the strength of an old value.
/// - A server that stores `loadRemoteContent`: its answer, with core's changes on their way over it
///   (and off while a refused "off" is held: `PrivacyView::held_off`), and off while a refused
///   "off" for this account waits on the device to be saved (`pending_off`, which outlives a
///   restart or a sign-out).
/// - A server older than the setting: the device's own switch, now that we know it lacks one.
pub fn remote_content_allowed(view: &AppearanceView, local: bool, pending_off: bool) -> bool {
    match view.state {
        LoadState::Ready if view.appearance.remote_content_setting => {
            view.appearance.load_remote_content && !pending_off
        }
        LoadState::Ready => local,
        LoadState::Loading | LoadState::Failed { .. } => false,
    }
}

/// Where a move of the switch is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteContentSave {
    /// With the user's appearance settings on the server.
    Server,
    /// On this device only: the server doesn't store the setting.
    Device,
    /// Nowhere yet: the server hasn't answered, so it isn't known which.
    Unknown,
}

pub fn remote_content_save(view: &AppearanceView) -> RemoteContentSave {
    match view.state {
        LoadState::Ready if view.appearance.remote_content_setting => RemoteContentSave::Server,
        LoadState::Ready => RemoteContentSave::Device,
        LoadState::Loading | LoadState::Failed { .. } => RemoteContentSave::Unknown,
    }
}

/// What to do about a refused "off" kept on the device (`Settings::remote_off_pending`) once the
/// settings are read, from core's privacy view for a server that stores the setting.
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
    if view.state != LoadState::Ready || !view.synced || view.saving || view.held_off {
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

    fn view(state: LoadState, load_remote_content: bool, synced: bool) -> AppearanceView {
        AppearanceView {
            state,
            appearance: Appearance {
                load_remote_content,
                remote_content_setting: synced,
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
        // Loading, or a read that failed: off, whatever the device or the defaults say, so a
        // start or a new account fetches nothing on the strength of an old value.
        for local in [false, true] {
            assert!(!remote_content_allowed(
                &view(LoadState::Loading, true, true),
                local,
                false
            ));
            assert!(!remote_content_allowed(
                &view(failed(), true, true),
                local,
                false
            ));
            assert!(!remote_content_allowed(
                &view(LoadState::Loading, true, false),
                local,
                false
            ));
            assert!(!remote_content_allowed(
                &view(failed(), true, false),
                local,
                false
            ));
        }
        assert_eq!(
            remote_content_save(&view(LoadState::Loading, true, true)),
            RemoteContentSave::Unknown
        );
        assert_eq!(
            remote_content_save(&view(failed(), true, true)),
            RemoteContentSave::Unknown
        );
    }

    #[test]
    fn a_server_with_the_setting_decides_and_is_where_a_move_is_saved() {
        for local in [false, true] {
            assert!(remote_content_allowed(
                &view(LoadState::Ready, true, true),
                local,
                false
            ));
            assert!(!remote_content_allowed(
                &view(LoadState::Ready, false, true),
                local,
                false
            ));
        }
        assert_eq!(
            remote_content_save(&view(LoadState::Ready, true, true)),
            RemoteContentSave::Server
        );
    }

    #[test]
    fn a_refused_off_kept_on_the_device_keeps_pictures_off_though_the_server_says_on() {
        // A refused "off" from an earlier run: the server still says on, and pictures stay off.
        for local in [false, true] {
            assert!(!remote_content_allowed(
                &view(LoadState::Ready, true, true),
                local,
                true
            ));
        }
        // It has no say on a server older than the setting, whose switch is the device's.
        assert!(remote_content_allowed(
            &view(LoadState::Ready, true, false),
            true,
            true
        ));
    }

    fn privacy(load_remote_content: bool) -> PrivacyView {
        PrivacyView {
            state: LoadState::Ready,
            load_remote_content,
            synced: true,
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
        let older = PrivacyView {
            synced: false,
            ..privacy(true)
        };
        assert_eq!(pending_off_step(&older, false), PendingOff::Wait);
    }

    #[test]
    fn a_server_without_the_setting_uses_the_device_s_switch() {
        // An older server sends no `loadRemoteContent` (read as on): the device's switch decides,
        // and a dropped field never turns it back on.
        assert!(!remote_content_allowed(
            &view(LoadState::Ready, true, false),
            false,
            false
        ));
        assert!(remote_content_allowed(
            &view(LoadState::Ready, true, false),
            true,
            false
        ));
        assert_eq!(
            remote_content_save(&view(LoadState::Ready, true, false)),
            RemoteContentSave::Device
        );
    }
}
