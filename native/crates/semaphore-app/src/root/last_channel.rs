//! The text channel last viewed in each community, kept across restarts: the shell says when it
//! changes (`ShellEvent::LastChannel`), the settings keep it per server and account
//! (`Settings::last_channels`), and a new shell starts with this account's.
//!
//! A burst of channel changes writes the settings file once: the change is made in memory and
//! saved a moment later (any other settings save in between takes it along).

use super::AppRoot;
use crate::settings::{SettingsStore, last_channel_scope};
use gpui_kit::*;
use semaphore_core::model::SessionState;
use std::collections::HashMap;
use std::time::Duration;

/// How long after the last channel change the settings are written.
const SAVE_AFTER: Duration = Duration::from_secs(2);

impl AppRoot {
    /// `"<server URL> <user id>"` for the signed-in account; none while signed out.
    pub(super) fn last_channel_scope(&self) -> Option<String> {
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
        self.save_settings_soon(cx);
    }

    /// Writes the settings changed in memory a moment from now, for small changes that come often.
    pub(super) fn save_settings_soon(&mut self, cx: &mut Context<Self>) {
        // The timer restarts with each change; dropping the old task cancels it.
        self.settings_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            this.update(cx, |root, _| root.save_settings_now()).ok();
        }));
    }

    /// Writes the settings kept in memory; a failure is logged.
    pub(super) fn save_settings_now(&mut self) {
        save_now(&mut self.settings_save, &self.settings);
    }

    /// The process is ending: a debounced save still waiting would never run, so it runs now.
    pub(super) fn flush_pending_settings(&mut self) {
        flush_pending(&mut self.settings_save, &self.settings);
    }
}

fn save_now(pending: &mut Option<Task<()>>, settings: &SettingsStore) {
    *pending = None;
    if let Err(error) = settings.save() {
        log::warn!("saving the settings: {error}");
    }
}

/// Saves the settings if a debounced save is waiting; with none waiting, nothing is written.
fn flush_pending(pending: &mut Option<Task<()>>, settings: &SettingsStore) {
    if pending.is_some() {
        save_now(pending, settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[gpui::test]
    fn shutdown_writes_a_change_still_waiting_for_its_timer(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("semaphore-flush-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = SettingsStore::load(&dir);
        store.update_unsaved(|settings| {
            settings.set_last_channel("server user", "community", Some("channel"));
        });
        let file = dir.join("settings.json");
        assert!(!file.exists(), "nothing is written before the timer");

        let mut pending = Some(cx.update(|cx| {
            cx.spawn(async move |_| {
                std::future::pending::<()>().await;
            })
        }));
        flush_pending(&mut pending, &store);
        assert!(pending.is_none());
        let written = SettingsStore::load(&dir);
        assert_eq!(
            written
                .get()
                .last_channels_for("server user")
                .get("community"),
            Some(&"channel".to_owned())
        );

        // With no save waiting, shutdown writes nothing.
        std::fs::remove_file(&file).unwrap();
        flush_pending(&mut None, &store);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
