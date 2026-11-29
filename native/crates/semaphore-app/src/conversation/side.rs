//! The shell's side panel, as the pane fills it: the pins and search panels, and the thread pane
//! over whichever of them was open. Closing the thread puts that one back.

use super::{ConversationPane, PaneEvent, Which};
use gpui_kit::*;
use semaphore_core::model::{Conversation, ListOp, LoadState, MessageRow, SearchScope, ViewKey};
use semaphore_core::{Core, CoreEvent};
use semaphore_ui::composer::{Composer, ComposerConfig, ComposerMode};
use semaphore_ui::kit::on_core_event;
use semaphore_ui::messages::{ListStatus, MessageList};
use semaphore_ui::panel::{
    PinsPanel, PinsPanelEvent, SearchPanel, SearchPanelEvent, SearchResults, SearchScopeChoice,
};
use semaphore_ui::thread::{ThreadPane, ThreadPaneEvent};

/// The panel under the thread pane, or on its own.
pub(crate) enum Side {
    Pins {
        panel: Entity<PinsPanel>,
        _subscription: Subscription,
    },
    Search {
        panel: Entity<SearchPanel>,
        /// What the panel last asked: the scope and query "More results" reads its next page of.
        asked: Option<(SearchScope, String)>,
        _subscription: Subscription,
    },
}

impl Side {
    fn view(&self) -> AnyView {
        match self {
            Side::Pins { panel, .. } => panel.clone().into(),
            Side::Search { panel, .. } => panel.clone().into(),
        }
    }
}

/// Which control opened a thread, and so where focus goes back when it closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThreadOpener {
    /// The row's "N replies" button.
    Replies,
    /// The row's "Reply in thread" action (toolbar or menu).
    Action,
}

/// The parent's seq in the thread's list, below every reply's: core numbers each conversation's
/// rows from zero, so a channel row and a thread reply can share a number. The list keeps its rows
/// in seq order, so the parent is given one that sorts first and is copied from its channel row.
pub(crate) const THREAD_PARENT_SEQ: i64 = i64::MIN;

/// An open thread: the pane and the views inside it.
pub(crate) struct ThreadView {
    pub parent_id: String,
    /// `Conversation::Thread` for the parent.
    pub conversation: Conversation,
    /// The channel it was opened from: going elsewhere closes it.
    pub in_conversation: Conversation,
    pub pane: Entity<ThreadPane>,
    /// The one list: the parent at row 0 (seq [`THREAD_PARENT_SEQ`]), then the replies.
    pub list: Entity<MessageList>,
    pub composer: Entity<Composer>,
    /// Every row in the list, in list order, as core sent them.
    pub rows: Vec<MessageRow>,
    /// The server's reply count (`ThreadInfo`), for the separator under the parent.
    pub reply_count: u32,
    /// A reply to tint once it arrives (a jump to a thread reply).
    pub flash: Option<String>,
    /// The search result this thread was opened from: closing the thread gives it focus back.
    pub from_result: Option<String>,
    /// The message whose row opened the thread, and which of its controls: focus goes back there.
    pub opener: Option<(String, ThreadOpener)>,
    _subscriptions: Vec<Subscription>,
}

/// Applies core's ops to a mirror of a list's rows.
pub(crate) fn apply_ops(rows: &mut Vec<MessageRow>, ops: &[ListOp]) {
    for op in ops {
        match op {
            ListOp::Reset { rows: new } => rows.clone_from(new),
            ListOp::Insert { index, rows: new } => {
                let at = (*index as usize).min(rows.len());
                rows.splice(at..at, new.iter().cloned());
            }
            ListOp::Remove { index, count } => {
                let start = (*index as usize).min(rows.len());
                let end = (start + *count as usize).min(rows.len());
                rows.drain(start..end);
            }
            ListOp::Replace { index, rows: new } => {
                for (offset, row) in new.iter().enumerate() {
                    if let Some(slot) = rows.get_mut(*index as usize + offset) {
                        slot.clone_from(row);
                    }
                }
            }
        }
    }
}

/// Core's reply ops moved past the parent at row 0: its reply list numbers from zero, the
/// thread's list starts with the parent. A reset is the parent row, then the replies.
pub(crate) fn thread_ops(parent: &MessageRow, ops: &[ListOp]) -> Vec<ListOp> {
    ops.iter()
        .map(|op| match op {
            ListOp::Reset { rows } => {
                let mut all = Vec::with_capacity(rows.len() + 1);
                all.push(parent.clone());
                all.extend(rows.iter().cloned());
                ListOp::Reset { rows: all }
            }
            ListOp::Insert { index, rows } => ListOp::Insert {
                index: index.saturating_add(1),
                rows: rows.clone(),
            },
            ListOp::Remove { index, count } => ListOp::Remove {
                index: index.saturating_add(1),
                count: *count,
            },
            ListOp::Replace { index, rows } => ListOp::Replace {
                index: index.saturating_add(1),
                rows: rows.clone(),
            },
        })
        .collect()
}

/// The op that puts the channel's copy of the parent at row 0, keeping the replies under it.
pub(crate) fn parent_row_op(parent: &MessageRow) -> ListOp {
    let mut parent = parent.clone();
    parent.seq = THREAD_PARENT_SEQ;
    ListOp::Replace {
        index: 0,
        rows: vec![parent],
    }
}

/// The separator under the parent: "No replies yet", "1 reply", "3 replies".
pub(crate) fn replies_label(count: u32) -> String {
    match count {
        0 => "No replies yet".to_owned(),
        1 => "1 reply".to_owned(),
        n => format!("{n} replies"),
    }
}

/// Row 0 while the channel's rows don't have the parent yet: core's reply ops still need a row
/// there, and the pane shows the parent error rather than this row.
fn missing_parent(parent_id: &str) -> MessageRow {
    MessageRow {
        seq: THREAD_PARENT_SEQ,
        id: Some(parent_id.to_owned()),
        ..MessageRow::default()
    }
}

/// Pushes core's page for `scope`/`query` into the panel: the hits, whether another page is
/// there, and whether one is on its way.
fn feed_search(
    panel: &mut SearchPanel,
    core: &Core,
    scope: &SearchScope,
    query: &str,
    cx: &mut Context<SearchPanel>,
) {
    let choice = match scope {
        SearchScope::Community { .. } => SearchScopeChoice::Community,
        SearchScope::Channel { .. } | SearchScope::DirectMessage { .. } => SearchScopeChoice::Here,
    };
    let view = core.search_results(scope.clone(), query.to_owned());
    let results = match &view.state {
        LoadState::Loading => SearchResults::Loading,
        LoadState::Ready => SearchResults::Ready {
            hits: view.hits.clone(),
            at_limit: view.more,
        },
        LoadState::Failed { error } => SearchResults::Failed {
            message: error.message.clone(),
        },
    };
    panel.set_more(view.more, view.loading_more, cx);
    panel.set_results(choice, view.query.clone(), results, cx);
}

impl ConversationPane {
    // ---- What the rig reads. ----

    /// `none`, `pins`, `search` or `thread`: what the side panel shows.
    pub fn side_panel_kind(&self) -> &'static str {
        match (&self.thread, &self.side) {
            (Some(_), _) => "thread",
            (None, Some(Side::Pins { .. })) => "pins",
            (None, Some(Side::Search { .. })) => "search",
            (None, None) => "none",
        }
    }

    /// The search result a jump in progress came from, to mark the thread it opens (the rig).
    pub fn jump_from_result(&self) -> Option<&str> {
        self.from_result.as_deref()
    }

    /// The open thread's replies, as core sent them. Row 0 is the parent.
    pub fn thread_rows(&self) -> &[MessageRow] {
        self.thread
            .as_ref()
            .and_then(|thread| thread.rows.get(1..))
            .unwrap_or_default()
    }

    pub fn thread_parent(&self) -> Option<&str> {
        self.thread.as_ref().map(|thread| thread.parent_id.as_str())
    }

    pub fn thread_composer(&self) -> Option<&Entity<Composer>> {
        self.thread.as_ref().map(|thread| &thread.composer)
    }

    pub fn thread_list(&self) -> Option<&Entity<MessageList>> {
        self.thread.as_ref().map(|thread| &thread.list)
    }

    /// The pins panel's or the search panel's hits, for the rig: the search panel's view.
    pub fn search_panel(&self) -> Option<&Entity<SearchPanel>> {
        match &self.side {
            Some(Side::Search { panel, .. }) => Some(panel),
            _ => None,
        }
    }

    // ---- The side panel. ----

    /// Tells the app what the side panel shows now.
    pub(crate) fn sync_side(&mut self, cx: &mut Context<Self>) {
        let (view, over_chat) = match (&self.thread, &self.side) {
            // A thread is a cover over the channel on a phone, not a drawer: the shell lets the
            // conversation pane draw it there.
            (Some(thread), _) => (Some(thread.pane.clone().into()), true),
            (None, Some(side)) => (Some(side.view()), false),
            (None, None) => (None, false),
        };
        cx.emit(PaneEvent::SidePanel {
            panel: view,
            over_chat,
        });
        cx.notify();
    }

    /// The scrim, or a panel's own close: everything in the side panel goes.
    pub fn close_side(&mut self, cx: &mut Context<Self>) {
        self.thread = None;
        self.side = None;
        self.sync_side(cx);
    }

    /// A panel's Close, or Escape: the panel goes and focus goes back to its opener (B9).
    pub(crate) fn close_side_by_hand(&mut self, cx: &mut Context<Self>) {
        let had = self.side.is_some() || self.thread.is_some();
        self.close_side(cx);
        if had {
            cx.emit(PaneEvent::FocusOpener);
        }
    }

    /// The header's pin button: the pins panel, or closed again if it's what shows.
    pub fn toggle_pins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side_panel_kind() == "pins" {
            self.close_side_by_hand(cx);
            return;
        }
        self.show_pins(window, cx);
    }

    /// More's Pinned messages: the pins panel in the side panel's place (it replaces the search
    /// and a thread, B9), with focus in it.
    pub fn show_pins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Side::Pins { panel, .. }) = &self.side
            && self.thread.is_none()
        {
            panel.update(cx, |panel, cx| panel.focus_in(window, cx));
            return;
        }
        if self.channel_id().is_none() {
            return;
        }
        let panel = cx.new(|cx| {
            let mut panel = PinsPanel::new(cx);
            panel.set_clock(self.panel_clock, cx);
            panel
        });
        panel.update(cx, |panel, cx| panel.focus_in(window, cx));
        let subscription = cx.subscribe_in(&panel, window, Self::on_pins_event);
        self.thread = None;
        self.side = Some(Side::Pins {
            panel,
            _subscription: subscription,
        });
        self.refresh_pins(cx);
        self.sync_side(cx);
    }

    /// A DM header's search button: the search panel, or closed again if it's what shows.
    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side_panel_kind() == "search" {
            self.close_side_by_hand(cx);
            return;
        }
        self.show_search(window, cx);
    }

    /// More's Search messages: the search panel with the caret in its field. Chosen again while
    /// it shows, the caret goes back to its field.
    pub fn show_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Side::Search { panel, .. }) = &self.side
            && self.thread.is_none()
        {
            panel.update(cx, |panel, cx| panel.focus_field(window, cx));
            return;
        }
        let community_scope = self.community_id.is_some();
        let panel = cx.new(|cx| {
            let mut panel = SearchPanel::new(community_scope, window, cx);
            panel.set_clock(self.panel_clock, cx);
            panel
        });
        panel.update(cx, |panel, cx| panel.focus_field(window, cx));
        // Core pages a search's results itself: the panel is fed from the cache whenever the page
        // it asked for changes, and "More results" asks core for the next one. The listener is on
        // the panel, so it goes with the panel when the side panel closes.
        let core = self.core.clone();
        on_core_event(
            panel.downgrade(),
            move |panel, event, cx| {
                if let CoreEvent::ViewChanged {
                    view: ViewKey::Search { scope, query },
                } = event
                {
                    feed_search(panel, &core, scope, query, cx);
                }
            },
            cx,
        );
        let subscription = cx.subscribe_in(&panel, window, Self::on_search_event);
        self.thread = None;
        self.side = Some(Side::Search {
            panel,
            asked: None,
            _subscription: subscription,
        });
        self.sync_side(cx);
    }

    /// The channel's pins: into the panel if it's open, and the header's count.
    pub(crate) fn refresh_pins(&mut self, cx: &mut Context<Self>) {
        let Some(channel_id) = self.channel_id() else {
            return;
        };
        let pins = self.core.pinned_messages(channel_id);
        if pins.state == semaphore_core::model::LoadState::Ready {
            let count = pins.rows.len() as u32;
            if self.pinned_count != Some(count) {
                self.pinned_count = Some(count);
                cx.emit(PaneEvent::PinnedCount(count));
            }
        }
        if let Some(Side::Pins { panel, .. }) = &self.side {
            let can_unpin = self.moderation.unpin;
            panel.update(cx, |panel, cx| panel.set_pins(pins, can_unpin, cx));
        }
    }

    fn on_pins_event(
        &mut self,
        _: &Entity<PinsPanel>,
        event: &PinsPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            PinsPanelEvent::Jump {
                message_id,
                parent_message_id,
            } => {
                if let Some(conversation) = self.conversation.clone() {
                    let community_id = self.community_id.clone();
                    self.jump(
                        conversation,
                        community_id,
                        message_id,
                        parent_message_id,
                        window,
                        cx,
                    );
                }
            }
            PinsPanelEvent::Unpin { message_id } => {
                let core = self.core.clone();
                let asked = message_id.clone();
                self.exec.run(
                    window,
                    cx,
                    async move { core.unpin_message(message_id, None).await },
                    move |this, result, _, cx| {
                        if let Err(error) = result {
                            // The pin stays: the panel moves no focus for it.
                            if let Some(Side::Pins { panel, .. }) = &this.side {
                                panel.update(cx, |panel, _| panel.unpin_failed(&asked));
                            }
                            this.report("unpinning the message", &error, cx);
                        }
                    },
                );
            }
            PinsPanelEvent::Retry => {
                self.core.retry_failed();
                self.refresh_pins(cx);
            }
            PinsPanelEvent::Close => self.close_side_by_hand(cx),
        }
    }

    fn on_search_event(
        &mut self,
        _panel: &Entity<SearchPanel>,
        event: &SearchPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            // The next page: core appends it to the page it keeps, and says so on its own view.
            SearchPanelEvent::More => {
                let Some(Side::Search {
                    asked: Some((scope, query)),
                    ..
                }) = &self.side
                else {
                    return;
                };
                let (core, scope, query) = (self.core.clone(), scope.clone(), query.clone());
                self.exec.run(
                    window,
                    cx,
                    async move { core.load_more_search(scope, query).await },
                    |_, result, _, _| {
                        if let Err(error) = result {
                            log::warn!("loading more results: {error}");
                        }
                    },
                );
            }
            SearchPanelEvent::Search { scope, query } => {
                let Some(searched) = self.search_scope(scope) else {
                    return;
                };
                let Some(Side::Search { panel, asked, .. }) = &mut self.side else {
                    return;
                };
                let core = self.core.clone();
                let panel = panel.clone();
                *asked = Some((searched.clone(), query.clone()));
                // The first page is core's: it fetches it and keeps it, for "More results" to read
                // the next one. This shows the spinner at once; the page itself arrives on the
                // panel's `ViewChanged { Search }` listener, as every later page does.
                panel.update(cx, |panel, cx| {
                    feed_search(panel, &core, &searched, &query, cx)
                });
            }
            SearchPanelEvent::Jump(hit) => {
                let Some(message_id) = hit.row.id.clone() else {
                    return;
                };
                let community_id = self.community_id.clone();
                // A reply opens its thread over the search; closing it comes back to this result.
                self.from_result = hit.parent_message_id.is_some().then(|| message_id.clone());
                self.jump(
                    hit.conversation.clone(),
                    community_id,
                    message_id,
                    hit.parent_message_id.clone(),
                    window,
                    cx,
                );
            }
            SearchPanelEvent::Close => self.close_side_by_hand(cx),
        }
    }

    /// Where a search looks, from the panel's scope: the community when "All channels" is chosen
    /// and there is one, else the conversation on screen.
    fn search_scope(&self, scope: SearchScopeChoice) -> Option<SearchScope> {
        match (scope, &self.community_id, &self.conversation) {
            (SearchScopeChoice::Community, Some(community_id), _) => Some(SearchScope::Community {
                id: community_id.clone(),
            }),
            (_, _, Some(Conversation::Channel { id })) => {
                Some(SearchScope::Channel { id: id.clone() })
            }
            (_, _, Some(Conversation::DirectMessage { id })) => {
                Some(SearchScope::DirectMessage { id: id.clone() })
            }
            _ => None,
        }
    }

    // ---- The thread pane. ----

    /// "Reply in thread", or a thread's link under its message: the pane over the side panel.
    pub(crate) fn open_thread(
        &mut self,
        parent_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conversation) = self.conversation.clone() else {
            return;
        };
        self.open_thread_in(parent_id, conversation, window, cx);
    }

    /// Opens the thread of `parent_id`, a message in `in_conversation`.
    pub(crate) fn open_thread_in(
        &mut self,
        parent_id: String,
        in_conversation: Conversation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .thread
            .as_ref()
            .is_some_and(|thread| thread.parent_id == parent_id)
        {
            return;
        }
        if self
            .editing
            .as_ref()
            .is_some_and(|editing| editing.which != Which::Main)
        {
            self.finish_edit(window, cx);
        }
        let conversation = Conversation::Thread {
            parent_message_id: parent_id.clone(),
        };
        let channel = self.thread_channel(&in_conversation);
        let info = self.core.thread_info(parent_id.clone());
        let reply_count = info.reply_count;
        let parent_loaded = self
            .rows
            .iter()
            .any(|row| row.id.as_deref() == Some(parent_id.as_str()));
        let mut parent = self
            .rows
            .iter()
            .find(|row| row.id.as_deref() == Some(parent_id.as_str()))
            .cloned()
            .unwrap_or_else(|| missing_parent(&parent_id));
        parent.seq = THREAD_PARENT_SEQ;
        let list = self.new_list(vec![parent.clone()], ListStatus::Ready, cx);
        let parent_seq = parent.seq;
        list.update(cx, |list, cx| {
            list.set_thread_footers(false, cx);
            list.set_start_at_top(true, cx);
            list.set_separator_after(Some((parent_seq, replies_label(reply_count))), cx)
        });
        let config = ComposerConfig {
            conversation: conversation.clone(),
            source: self.mentions.clone(),
            drafts: self.drafts.clone(),
            placeholder: "Reply in thread...".into(),
            max_file_bytes: None,
            mode: ComposerMode::Thread,
        };
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(config, window, cx);
            composer.set_gifs_enabled(self.media_gifs_enabled(), cx);
            composer
        });
        let pane = {
            let (list, input): (AnyView, AnyView) = (list.clone().into(), composer.clone().into());
            cx.new(|cx| {
                let mut pane = ThreadPane::new(list, input);
                pane.set_info(info, cx);
                pane.set_parent_loaded(parent_loaded, cx);
                pane.set_channel(channel, cx);
                pane
            })
        };
        let subscriptions = vec![
            cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                this.on_list_event(Which::Thread, event, window, cx)
            }),
            cx.subscribe_in(&composer, window, Self::on_composer_event),
            cx.subscribe_in(&pane, window, Self::on_thread_event),
        ];
        self.thread = Some(ThreadView {
            parent_id,
            conversation: conversation.clone(),
            in_conversation,
            pane,
            list,
            composer,
            rows: vec![parent],
            reply_count,
            flash: None,
            from_result: None,
            opener: None,
            _subscriptions: subscriptions,
        });
        self.apply_permissions(cx);
        self.sync_side(cx);
        let core = self.core.clone();
        let opening = conversation.clone();
        self.exec.run(
            window,
            cx,
            async move { core.open_conversation(opening).await },
            move |this, result, _, cx| {
                let Some(thread) = &this.thread else {
                    return;
                };
                if thread.conversation != conversation {
                    return;
                }
                if let Err(error) = result {
                    this.report("opening the thread", &error, cx);
                }
            },
        );
    }

    /// Closing the thread: the side panel shows what it showed before.
    pub fn close_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .editing
            .as_ref()
            .is_some_and(|editing| editing.which != Which::Main)
        {
            self.finish_edit(window, cx);
        }
        if let Some(thread) = self.thread.take() {
            self.sync_side(cx);
            // Opened from a search result, the search comes back with focus on that result (B9).
            let mut moved = false;
            if let (Some(result), Some(Side::Search { panel, .. })) =
                (thread.from_result.as_deref(), &self.side)
            {
                panel.update(cx, |panel, cx| panel.focus_result(result, cx));
                moved = true;
            }
            // Else focus goes back to what opened it: the row's "N replies" button, or its
            // "Reply in thread" action. A thread from a pin's jump has neither, so the caret goes
            // back to the conversation's composer, where the user was.
            if !moved
                && let Some((opener, from)) = thread.opener.as_ref()
                && let Some(list) = &self.list
            {
                moved = list.update(cx, |list, cx| {
                    list.focus_thread_opener(opener, *from == ThreadOpener::Replies, window, cx)
                });
            }
            if !moved && let Some(composer) = &self.composer {
                composer.update(cx, |composer, cx| composer.focus(window, cx));
            }
        }
    }

    fn on_thread_event(
        &mut self,
        _: &Entity<ThreadPane>,
        event: &ThreadPaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent_id) = self.thread.as_ref().map(|thread| thread.parent_id.clone()) else {
            return;
        };
        match event {
            ThreadPaneEvent::SetSubscribed(subscribed) => {
                let core = self.core.clone();
                let subscribed = *subscribed;
                self.command(
                    "changing the thread's notifications",
                    window,
                    cx,
                    async move { core.set_thread_subscribed(parent_id, subscribed).await },
                );
            }
            ThreadPaneEvent::Retry => {
                self.core.retry_failed();
                self.refresh_thread_info(&parent_id, cx);
            }
            ThreadPaneEvent::Close => self.close_thread(window, cx),
        }
    }

    /// "#general", or "a DM", for the thread's heading and Back. None while the channel's row is
    /// not loaded (or for a conversation that is neither).
    fn thread_channel(&self, conversation: &Conversation) -> Option<SharedString> {
        match conversation {
            Conversation::Channel { id } => self
                .channel
                .as_ref()
                .filter(|channel| &channel.id == id)
                .map(|channel| format!("#{}", channel.name).into()),
            Conversation::DirectMessage { .. } => Some("a DM".into()),
            _ => None,
        }
    }

    /// The channel on screen changed (a jump into another channel): the open thread there takes
    /// its name once the row is known.
    pub(crate) fn refresh_thread_channel(
        &mut self,
        conversation: &Conversation,
        cx: &mut Context<Self>,
    ) {
        let channel = self.thread_channel(conversation);
        let Some(thread) = &self.thread else {
            return;
        };
        if &thread.in_conversation != conversation {
            return;
        }
        thread
            .pane
            .update(cx, |pane, cx| pane.set_channel(channel, cx));
    }

    pub(crate) fn refresh_thread_info(&mut self, parent_id: &str, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let Some(thread) = &mut self.thread else {
            return;
        };
        if thread.parent_id != parent_id {
            return;
        }
        let info = core.thread_info(parent_id.to_owned());
        thread.reply_count = info.reply_count;
        thread.pane.update(cx, |pane, cx| pane.set_info(info, cx));
        self.refresh_thread_separator(cx);
    }

    /// The separator under the parent: the server's count, or the loaded rows when they are more
    /// (a first reply whose echo has not moved the count yet).
    fn refresh_thread_separator(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = &self.thread else {
            return;
        };
        let Some(parent) = thread.rows.first() else {
            return;
        };
        let count = thread
            .reply_count
            .max(thread.rows.len().saturating_sub(1) as u32);
        let after = Some((parent.seq, replies_label(count)));
        thread
            .list
            .update(cx, |list, cx| list.set_separator_after(after, cx));
    }

    /// Core's ops for the open thread's replies, moved past the parent at row 0.
    pub(crate) fn thread_rows_changed(&mut self, ops: &[ListOp], cx: &mut Context<Self>) {
        let Some(thread) = &mut self.thread else {
            return;
        };
        let Some(parent) = thread.rows.first().cloned() else {
            return;
        };
        let ops = thread_ops(&parent, ops);
        for op in &ops {
            thread
                .list
                .update(cx, |list, cx| list.apply(op.clone(), cx));
        }
        apply_ops(&mut thread.rows, &ops);
        self.refresh_thread_separator(cx);
    }

    /// The channel's rows changed: the thread's parent row (row 0) follows its copy there.
    pub(crate) fn parent_changed(&mut self, cx: &mut Context<Self>) {
        let Some(thread) = &mut self.thread else {
            return;
        };
        let Some(mut parent) = self
            .rows
            .iter()
            .find(|row| row.id.as_deref() == Some(thread.parent_id.as_str()))
            .cloned()
        else {
            return;
        };
        parent.seq = THREAD_PARENT_SEQ;
        if thread.rows.first() == Some(&parent) {
            thread
                .pane
                .update(cx, |pane, cx| pane.set_parent_loaded(true, cx));
            return;
        }
        if thread.rows.is_empty() {
            thread.rows.push(parent.clone());
            thread.list.update(cx, |list, cx| {
                list.apply(ListOp::Reset { rows: vec![parent] }, cx)
            });
        } else {
            let op = parent_row_op(&parent);
            thread.list.update(cx, |list, cx| list.apply(op, cx));
            if let Some(first) = thread.rows.first_mut() {
                first.clone_from(&parent);
            }
        }
        thread
            .pane
            .update(cx, |pane, cx| pane.set_parent_loaded(true, cx));
        self.refresh_thread_separator(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    fn row(seq: i64, id: &str) -> MessageRow {
        MessageRow {
            seq,
            id: Some(id.into()),
            ..MessageRow::default()
        }
    }

    fn parent() -> MessageRow {
        row(THREAD_PARENT_SEQ, "parent")
    }

    fn rows() -> Vec<MessageRow> {
        vec![parent(), row(1, "r1"), row(2, "r2")]
    }

    fn apply(rows: &mut Vec<MessageRow>, op: ListOp) {
        let ops = thread_ops(&rows[0], std::slice::from_ref(&op));
        apply_ops(rows, &ops);
    }

    fn ids(rows: &[MessageRow]) -> Vec<String> {
        rows.iter()
            .map(|row| row.id.clone().unwrap_or_default())
            .collect()
    }

    #[test]
    fn reply_ops_land_after_the_parent() {
        let mut all = rows();
        apply(
            &mut all,
            ListOp::Insert {
                index: 0,
                rows: vec![row(9, "new")],
            },
        );
        assert_eq!(ids(&all), ["parent", "new", "r1", "r2"]);
        apply(
            &mut all,
            ListOp::Insert {
                index: 3,
                rows: vec![row(10, "last")],
            },
        );
        assert_eq!(ids(&all), ["parent", "new", "r1", "r2", "last"]);
        apply(
            &mut all,
            ListOp::Replace {
                index: 0,
                rows: vec![row(9, "edited")],
            },
        );
        assert_eq!(ids(&all), ["parent", "edited", "r1", "r2", "last"]);
        apply(
            &mut all,
            ListOp::Replace {
                index: 3,
                rows: vec![row(10, "last-edited")],
            },
        );
        assert_eq!(ids(&all), ["parent", "edited", "r1", "r2", "last-edited"]);
        apply(&mut all, ListOp::Remove { index: 0, count: 1 });
        assert_eq!(ids(&all), ["parent", "r1", "r2", "last-edited"]);
        apply(&mut all, ListOp::Remove { index: 2, count: 1 });
        assert_eq!(ids(&all), ["parent", "r1", "r2"]);
    }

    #[test]
    fn a_reply_reset_puts_the_parent_first() {
        let mut all = rows();
        apply(
            &mut all,
            ListOp::Reset {
                rows: vec![row(1, "r1"), row(3, "r3")],
            },
        );
        assert_eq!(ids(&all), ["parent", "r1", "r3"]);
        assert_eq!(all[0].seq, THREAD_PARENT_SEQ);
    }

    #[test]
    fn the_parent_changes_in_place() {
        let mut all = rows();
        let mut changed = parent();
        changed.display = "edited parent".into();
        let ops = thread_ops(&all[0], &[]);
        assert!(ops.is_empty());
        let op = parent_row_op(&changed);
        apply_ops(&mut all, std::slice::from_ref(&op));
        assert_eq!(ids(&all), ["parent", "r1", "r2"]);
        assert_eq!(all[0].display, "edited parent");
        assert_eq!(all[0].seq, THREAD_PARENT_SEQ, "still row 0");
    }

    #[test]
    fn a_parent_that_has_not_loaded_still_holds_row_zero() {
        let missing = missing_parent("p-1");
        let mut all = vec![missing];
        apply(
            &mut all,
            ListOp::Reset {
                rows: vec![row(1, "r1"), row(2, "r2")],
            },
        );
        assert_eq!(all.first().map(|row| row.id.as_deref()), Some(Some("p-1")));
        assert_eq!(all[0].seq, THREAD_PARENT_SEQ);
        assert_eq!(all.len(), 3, "the replies came after the stand-in");
        apply(
            &mut all,
            ListOp::Insert {
                index: 0,
                rows: vec![row(3, "first")],
            },
        );
        assert_eq!(ids(&all), ["p-1", "first", "r1", "r2"]);
    }

    #[test]
    fn the_separator_counts_zero_one_or_many() {
        assert_eq!(replies_label(0), "No replies yet");
        assert_eq!(replies_label(1), "1 reply");
        assert_eq!(replies_label(7), "7 replies");
    }
}
