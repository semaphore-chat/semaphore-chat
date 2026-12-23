//! The emoji picker's "Recently used", kept across restarts in the settings
//! (`Settings::recent_emoji`), one list per server and account: the pane starts with this
//! account's and says when a pick changes it (`PaneEvent::RecentEmoji`).

use super::AppRoot;

impl AppRoot {
    /// The signed-in account's recent picks, for a new pane.
    pub(super) fn recent_emoji(&self) -> Vec<String> {
        self.last_channel_scope()
            .and_then(|scope| self.settings().recent_emoji.get(&scope).cloned())
            .unwrap_or_default()
    }

    /// The account picked an emoji: its list, saved.
    pub(super) fn remember_recent_emoji(&mut self, recent: Vec<String>) {
        let Some(scope) = self.last_channel_scope() else {
            return;
        };
        self.update_settings(|settings| {
            settings.recent_emoji.insert(scope, recent);
        });
    }
}
