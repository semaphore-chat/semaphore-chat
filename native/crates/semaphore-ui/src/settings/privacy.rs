//! Settings > Privacy: whether pictures from other sites load on their own, after the web's
//! `PrivacySection.tsx`. The switch moves at once, saves through core, and goes back with a notice
//! if the save fails.

use super::shell::tab_page;
use super::{PrivacyEvent, PrivacySettings, REMOTE_CONTENT_LABEL};
use crate::kit::{Alert, Severity, Skeleton, Switch, spacing};
use crate::panel::common::error_block;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::LoadState;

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
                .child(Skeleton::sized(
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
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .child(remote)
                    .children(self.view.save_failed.then(|| {
                        Alert::new(
                            "privacy-save-failed",
                            Severity::Danger,
                            "Couldn't save the setting. Try again.",
                        )
                    }))
                    .into_any_element()
            }
        };
        tab_page("privacy-settings", "Privacy", None, Vec::new(), body, cx)
    }
}
