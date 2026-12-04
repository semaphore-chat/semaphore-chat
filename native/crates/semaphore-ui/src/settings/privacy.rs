//! Settings > Privacy: whether pictures from other sites load on their own, after the web's
//! `PrivacySection.tsx`. The switch moves at once, saves through core, and goes back with a notice
//! if the save fails.

use super::shell::tab_page;
use super::{PrivacyEvent, PrivacySettings, REMOTE_CONTENT_LABEL};
use crate::kit::{Alert, Severity, Skeleton, Switch, Variant, spacing, text};
use crate::panel::common::error_block;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::LoadState;

/// Under the switch on a server older than the synced setting: it is kept on this device.
pub const REMOTE_CONTENT_LOCAL_ONLY: &str =
    "Saved on this device. Your server doesn't sync this setting.";

/// The web's description under the switch, verbatim.
pub const REMOTE_CONTENT_DESCRIPTION: &str = "Shows link pictures, site icons, GIFs and webhook avatars automatically. Turn this off to keep other sites from seeing your IP address: links then show their text only.";

impl Render for PrivacySettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = match self.view.state {
            LoadState::Loading => div()
                .id("privacy-loading")
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label("Loading privacy settings")
                .flex()
                .flex_col()
                .gap(spacing(2.))
                .child(Skeleton::block(
                    ("privacy-skeleton", 0usize),
                    relative(1.),
                    64.,
                ))
                .into_any_element(),
            LoadState::Failed { .. } => error_block(
                "privacy-retry",
                "Couldn't load your privacy settings",
                "Check your connection and try again.",
                cx.listener(|_, _, _, cx| cx.emit(PrivacyEvent::Retry)),
                cx,
            ),
            LoadState::Ready => {
                let view = cx.weak_entity();
                let remote = Switch::new(
                    "privacy-remote-content",
                    REMOTE_CONTENT_LABEL,
                    self.view.load_remote_content,
                )
                .description(REMOTE_CONTENT_DESCRIPTION)
                .disabled(self.view.saving)
                .on_change(move |on, _, cx| {
                    view.update(cx, |_, cx| cx.emit(PrivacyEvent::SetLoadRemoteContent(on)))
                        .ok();
                });
                let secondary = cx.sem().role.text_secondary;
                let local_only = (!self.view.synced).then(|| {
                    div().id("privacy-local-only").test_support().child(
                        text(Variant::Caption, REMOTE_CONTENT_LOCAL_ONLY).text_color(secondary),
                    )
                });
                let failed = self.view.save_failed.then(|| {
                    if self.view.held_off {
                        // A refused "off" stays off here; saving it again is one click.
                        let view = cx.weak_entity();
                        Alert::new(
                            "privacy-save-failed",
                            Severity::Danger,
                            "Couldn't save the setting. Pictures from other sites stay off on \
                             this device until it saves.",
                        )
                        .action("Try again", move |_, cx| {
                            view.update(cx, |_, cx| cx.emit(PrivacyEvent::RetrySave))
                                .ok();
                        })
                    } else {
                        Alert::new(
                            "privacy-save-failed",
                            Severity::Danger,
                            "Couldn't save the setting. Try again.",
                        )
                    }
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .child(remote)
                    .children(local_only)
                    .children(failed)
                    .into_any_element()
            }
        };
        tab_page("privacy-settings", "Privacy", None, Vec::new(), body, cx)
    }
}
