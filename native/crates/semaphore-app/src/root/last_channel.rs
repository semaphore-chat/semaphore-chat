//! The text channel last viewed in each community, kept across restarts: the shell says when it
//! changes (`ShellEvent::LastChannel`), the settings keep it per server and account
//! (`Settings::last_channels`), and a new shell starts with this account's.
//!
//! A burst of channel changes writes the settings file once: the change is made in memory and
//! saved a moment later (any other settings save in between takes it along).

use super::AppRoot;
use crate::settings::{SaveError, SettingsStore, last_channel_scope};
use gpui_kit::*;
use semaphore_core::model::SessionState;
use semaphore_ui::settings::SettingsNotice;
use std::collections::HashMap;
use std::time::Duration;

/// How long after the last channel change the settings are written.
const SAVE_AFTER: Duration = Duration::from_secs(2);

/// How writing the settings is going.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Saving {
    #[default]
    Fine,
    /// A write failed: the delayed save tries once more before anyone is told.
    Retrying,
    /// The retry failed too, and the notice has said so.
    Failing,
}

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
            this.update(cx, |root, cx| root.save_settings_now(cx)).ok();
        }));
    }

    /// The delayed save: writes the settings kept in memory.
    fn save_settings_now(&mut self, cx: &mut Context<Self>) {
        let result = save_now(&mut self.settings_save, &self.settings);
        self.settings_written(result, true, cx);
    }

    /// Every write of the settings reports here. A failed one is retried by the delayed save
    /// (`delayed`: this write was it), and said on screen only if the retry fails too. A store
    /// that never writes was said at start, and is not retried.
    pub(super) fn settings_written(
        &mut self,
        result: Result<(), SaveError>,
        delayed: bool,
        cx: &mut Context<Self>,
    ) {
        let Err(error) = result else {
            self.saving = Saving::Fine;
            if self.settings_notice == Some(SettingsNotice::SaveFailed) {
                self.show_settings_notice(None, cx);
            }
            return;
        };
        log::warn!("saving the settings: {error}");
        if self.settings.is_read_only() {
            return;
        }
        match self.saving {
            Saving::Fine => {
                self.saving = Saving::Retrying;
                self.save_settings_soon(cx);
            }
            Saving::Retrying if delayed => {
                self.saving = Saving::Failing;
                self.show_settings_notice(Some(SettingsNotice::SaveFailed), cx);
            }
            Saving::Retrying | Saving::Failing => {}
        }
    }

    pub(super) fn show_settings_notice(
        &mut self,
        notice: Option<SettingsNotice>,
        cx: &mut Context<Self>,
    ) {
        self.settings_notice = notice;
        if let Some(shell) = &self.shell {
            shell.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// The process is ending: a debounced save still waiting would never run, so it runs now,
    /// and one that failed gets a last try.
    pub(super) fn flush_pending_settings(&mut self) {
        let failed = self.saving != Saving::Fine;
        flush_pending(&mut self.settings_save, &self.settings, failed);
    }
}

fn save_now(pending: &mut Option<Task<()>>, settings: &SettingsStore) -> Result<(), SaveError> {
    *pending = None;
    settings.save()
}

/// Saves the settings if a debounced save is waiting or the last one `failed`; otherwise nothing
/// is written.
fn flush_pending(pending: &mut Option<Task<()>>, settings: &SettingsStore, failed: bool) {
    if (pending.is_some() || failed)
        && let Err(error) = save_now(pending, settings)
    {
        log::warn!("saving the settings: {error}");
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
        flush_pending(&mut pending, &store, false);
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
        flush_pending(&mut None, &store, false);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
