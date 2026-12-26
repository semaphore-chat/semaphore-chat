//! The emoji picker's "Recently used", kept across restarts in the settings
//! (`Settings::recent_emoji`), one list per server and account: the pane starts with this
//! account's and says when a pick changes it (`PaneEvent::RecentEmoji`).

use super::AppRoot;
use gpui_kit::*;

impl AppRoot {
    /// The signed-in account's recent picks, for a new pane.
    pub(super) fn recent_emoji(&self, cx: &App) -> Vec<String> {
        self.last_channel_scope(cx)
            .and_then(|scope| self.settings().recent_emoji.get(&scope).cloned())
            .unwrap_or_default()
    }

    /// The account picked an emoji: its list, if that changed it, saved a moment later.
    pub(super) fn remember_recent_emoji(&mut self, recent: Vec<String>, cx: &mut Context<Self>) {
        let Some(scope) = self.last_channel_scope(cx) else {
            return;
        };
        if self.settings().recent_emoji.get(&scope) == Some(&recent) {
            return;
        }
        self.settings.update_unsaved(|settings| {
            settings.recent_emoji.insert(scope, recent);
        });
        self.save_settings_soon(cx);
    }
}
