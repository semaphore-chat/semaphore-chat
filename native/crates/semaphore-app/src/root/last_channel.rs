//! The text channel last viewed in each community, kept across restarts: the shell says when it
//! changes (`ShellEvent::LastChannel`), the settings keep it per server and account
//! (`Settings::last_channels`), and a new shell starts with this account's.
//!
//! A burst of channel changes writes the settings file once: the change is made in memory and
//! saved a moment later (any other settings save in between takes it along).

use super::AppRoot;
use crate::settings::last_channel_scope;
use gpui_kit::*;
use semaphore_core::model::SessionState;
use std::collections::HashMap;
use std::time::Duration;

/// How long after the last channel change the settings are written.
const SAVE_AFTER: Duration = Duration::from_secs(2);

impl AppRoot {
    /// `"<server URL> <user id>"` for the signed-in account; none while signed out.
    fn last_channel_scope(&self) -> Option<String> {
        let url = self.services.as_ref()?.backend.server_url()?;
        let SessionState::SignedIn { me } = self.core()?.session() else {
            return None;
        };
        Some(last_channel_scope(&url, &me.id))
    }

    /// The channels this account last viewed, by community, for a new shell.
    pub(super) fn last_channels(&self) -> HashMap<String, String> {
        self.last_channel_scope()
            .map(|scope| self.settings().last_channels_for(&scope))
            .unwrap_or_default()
    }

    /// A community's channel to reopen changed (`None`: there is none any more).
    pub(super) fn remember_last_channel(
        &mut self,
        community_id: &str,
        channel_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = self.last_channel_scope() else {
            return;
        };
        let mut changed = false;
        self.settings.update_unsaved(|settings| {
            changed = settings.set_last_channel(&scope, community_id, channel_id);
        });
        if !changed {
            return;
        }
        // The timer restarts with each change; dropping the old task cancels it.
        self.last_channel_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            this.update(cx, |root, _| root.save_settings_now()).ok();
        }));
    }

    /// Writes the settings kept in memory; a failure is logged.
    pub(super) fn save_settings_now(&mut self) {
        self.last_channel_save = None;
        if let Err(error) = self.settings.save() {
            log::warn!("saving the settings: {error}");
        }
    }
}
