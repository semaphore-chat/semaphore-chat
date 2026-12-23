//! The notice that settings aren't being kept: the app shows it over the whole window (a kit
//! [`Alert`] in the frame's banner row) until the person dismisses it.

use crate::kit::{Alert, Severity};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;

/// Why the settings aren't being kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsNotice {
    /// The settings file is from a newer version of the app.
    NewerVersion,
    /// The settings file can't be read.
    Unreadable,
    /// Writing the settings failed, and failed again when retried.
    SaveFailed,
}

impl SettingsNotice {
    pub fn title(self) -> &'static str {
        match self {
            Self::NewerVersion | Self::Unreadable => "Settings can't be saved",
            Self::SaveFailed => "Settings weren't saved",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NewerVersion => {
                "They were saved by a newer version of the app, so this one leaves them alone and \
                 starts with the default settings. Changes you make now are lost when you quit."
            }
            Self::Unreadable => {
                "The app can't read your settings file, so it leaves it alone and starts with the \
                 default settings. Changes you make now are lost when you quit."
            }
            Self::SaveFailed => {
                "The app couldn't write your settings file. Check that the disk has free space and \
                 that the app may write to its folder. Recent changes may be lost when you quit."
            }
        }
    }
}

/// The notice as drawn. `on_close` is its Dismiss button.
pub fn settings_notice(
    notice: SettingsNotice,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id("settings-notice")
        .test_support()
        .child(
            Alert::new("settings-alert", Severity::Warning, notice.message())
                .title(notice.title())
                .on_close(on_close),
        )
        .into_any_element()
}
