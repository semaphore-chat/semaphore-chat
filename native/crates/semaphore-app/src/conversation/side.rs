//! The shell's side panel, as the pane fills it: the pins and search panels, and the thread pane
//! over whichever of them was open. Closing the thread puts that one back.

use super::{ConversationPane, PaneEvent, Which};
use gpui_kit::*;
use semaphore_core::model::{Conversation, ListOp, LoadState, MessageRow, SearchScope, ViewKey};
use semaphore_core::{Core, CoreEvent};
use semaphore_ui::composer::{Composer, ComposerConfig, ComposerMode};
use semaphore_ui::kit::{WidthRange, on_core_event};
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
    /// The channel's loaded rows had the parent when the thread opened (not a stand-in at row 0).
    pub parent_loaded: bool,
    /// The server's reply count (`ThreadInfo`), for the separator under the parent.
    pub reply_count: u32,
    /// The last load of the replies failed: the pane says so.
    pub replies_failed: bool,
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

/// What a retry opens when the thread's parent is not loaded: the channel at the parent's
/// message, so its rows land and [`ConversationPane::parent_changed`] fills row 0.
fn retry_parent_target(
    parent_loaded: bool,
    in_conversation: &Conversation,
    parent_id: &str,
) -> Option<(Conversation, String)> {
    (!parent_loaded).then(|| (in_conversation.clone(), parent_id.to_owned()))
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
            message: error.line().to_owned(),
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
            panel.set_media(self.media.clone(), cx);
            panel.set_author_colours(self.author_colours.clone(), cx);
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
            panel.set_author_colours(self.author_colours.clone(), cx);
            panel
        });
        panel.update(cx, |panel, cx| panel.focus_field(window, cx));
        // Core pages a search's results itself: the panel is fed from the cache whenever the page
        // it asked for changes, and "More results" asks core for the next one. The listener is on
        // the panel, so it goes with the panel when the side panel closes.
        let core = self.core.clone();
        on_core_event(
            &self.media.server,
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

    /// The open panel's names follow the conversation's role colours.
    pub(crate) fn colour_side(&mut self, cx: &mut Context<Self>) {
        let colours = self.author_colours.clone();
        match &self.side {
            Some(Side::Pins { panel, .. }) => {
                panel.update(cx, |panel, cx| panel.set_author_colours(colours, cx));
            }
            Some(Side::Search { panel, .. }) => {
                panel.update(cx, |panel, cx| panel.set_author_colours(colours, cx));
            }
            _ => {}
        }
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
            max_file_bytes: self.max_file_bytes(),
            attachment_type_caps: self.attachment_type_caps(),
            mode: ComposerMode::Thread,
        };
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(config, window, cx);
            composer.set_gifs_enabled(self.media_gifs_enabled(), cx);
            composer.set_slowmode_wait(self.slowmode_wait(), window, cx);
            composer
        });
        let pane = {
            let (list, input): (AnyView, AnyView) = (list.clone().into(), composer.clone().into());
            cx.new(|cx| {
                let mut pane = ThreadPane::new(list, input, cx);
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
            parent_loaded,
            reply_count,
            replies_failed: false,
            flash: None,
            from_result: None,
            opener: None,
            _subscriptions: subscriptions,
        });
        self.apply_permissions(cx);
        self.apply_thread_availability(window, cx);
        if let (Some(main), Some(thread)) = (&self.composer, &self.thread) {
            let (main, thread_composer) = (main.clone(), thread.composer.clone());
            main.update(cx, |main, _| {
                main.set_sibling(Some(thread_composer.downgrade()))
            });
            thread_composer.update(cx, |thread, _| thread.set_sibling(Some(main.downgrade())));
        }
        self.sync_side(cx);
        // A phone shows the thread as a cover: the caret goes into it, as into a screen.
        if WidthRange::current(window).is_phone()
            && let Some(thread) = &self.thread
        {
            let composer = thread.composer.clone();
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
        self.load_replies(conversation, window, cx);
    }

    /// Opens the thread's conversation in core, which fetches its replies; a failure is said in
    /// the pane, with Try again.
    fn load_replies(
        &mut self,
        conversation: Conversation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(thread) = &mut self.thread {
            thread.replies_failed = false;
            thread
                .pane
                .update(cx, |pane, cx| pane.set_replies_failed(false, cx));
        }
        let core = self.core.clone();
        let opening = conversation.clone();
        self.exec.run(
            window,
            cx,
            async move { core.open_conversation(opening).await },
            move |this, result, _, cx| {
                let Some(thread) = &mut this.thread else {
                    return;
                };
                if thread.conversation != conversation {
                    return;
                }
                if let Err(error) = result {
                    log::warn!("opening the thread failed: {error}");
                    thread.replies_failed = true;
                    thread
                        .pane
                        .update(cx, |pane, cx| pane.set_replies_failed(true, cx));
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
            if let Some(main) = &self.composer {
                main.update(cx, |main, _| main.set_sibling(None));
            }
            thread
                .composer
                .update(cx, |thread, _| thread.set_sibling(None));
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
                // Replies that failed are asked for again here; a parent the channel had not
                // loaded needs the channel opened at it, which sends its rows and fills row 0.
                let target = self.thread.as_ref().and_then(|thread| {
                    retry_parent_target(
                        thread.parent_loaded,
                        &thread.in_conversation,
                        &thread.parent_id,
                    )
                });
                let replies = self
                    .thread
                    .as_ref()
                    .filter(|thread| thread.replies_failed)
                    .map(|thread| thread.conversation.clone());
                if let Some(conversation) = replies {
                    self.load_replies(conversation, window, cx);
                }
                if let Some((conversation, message_id)) = target {
                    let core = self.core.clone();
                    self.command("loading the original message", window, cx, async move {
                        core.open_conversation_at(conversation, message_id).await
                    });
                }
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
        // Replies that came another way (the connection returning) answer a failed load.
        // A reset is only sent for a loaded window, so an empty one answers it too.
        let replies_came = ops.iter().any(|op| match op {
            ListOp::Reset { .. } => true,
            ListOp::Insert { rows, .. } => !rows.is_empty(),
            _ => false,
        });
        if replies_came && std::mem::take(&mut thread.replies_failed) {
            thread
                .pane
                .update(cx, |pane, cx| pane.set_replies_failed(false, cx));
        }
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
            thread.parent_loaded = true;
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
        thread.parent_loaded = true;
        thread
            .pane
            .update(cx, |pane, cx| pane.set_parent_loaded(true, cx));
        self.refresh_thread_separator(cx);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::conversation::OpenHow;
    use crate::conversation::actions::last_editable;
    use crate::files::{AppMedia, FileStore, PreviewFetcher};
    use crate::runtime::{Activity, Exec};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, size,
    };
    use semaphore_core::model::{ChannelRow, ThreadInfo};
    use semaphore_core::platform::{Clock, EventSink};
    use semaphore_ui::composer::Availability;
    use semaphore_ui::messages::TimeFormat;
    use std::cell::RefCell;
    use std::prelude::rust_2024::test;
    use std::rc::Rc;
    use std::sync::Arc;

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

    #[test]
    fn a_retry_with_the_parent_missing_opens_the_channel_at_it() {
        let channel = Conversation::Channel { id: "ch".into() };
        assert_eq!(
            retry_parent_target(false, &channel, "p"),
            Some((channel.clone(), "p".to_owned()))
        );
        assert_eq!(retry_parent_target(true, &channel, "p"), None);
    }

    /// Up in a thread's empty composer edits the user's newest reply, never the parent at row 0;
    /// with no replies of theirs, the rule finds nothing however editable the parent looks.
    #[test]
    fn up_in_a_thread_edits_the_newest_reply_never_the_parent() {
        let mut all = rows();
        for row in &mut all {
            row.mine = true;
        }
        assert_eq!(
            last_editable(&all, true).and_then(|row| row.id.clone()),
            Some("r2".to_owned()),
            "the newest reply"
        );
        all[2].removed = true;
        assert_eq!(
            last_editable(&all, true).and_then(|row| row.id.clone()),
            Some("r1".to_owned())
        );
        all[1].send_state = semaphore_core::model::SendState::Pending;
        assert_eq!(last_editable(&all, true), None, "a pending reply waits");
        // Row 0 is the parent: skipped in a thread, taken in the channel's own list.
        assert_eq!(last_editable(&all[..1], true), None);
        assert_eq!(
            last_editable(&all[..1], false).and_then(|row| row.id.clone()),
            Some("parent".to_owned())
        );
        assert_eq!(last_editable(&[], true), None, "no thread open");
    }

    // ---- The pane itself, in a window: focus, Escape, and core's ops on a thread. ----

    struct FixedClock;

    impl Clock for FixedClock {
        fn now_ms(&self) -> u64 {
            0
        }
    }

    struct NoEvents;

    impl EventSink for NoEvents {
        fn on_event(&self, _: CoreEvent) {}
    }

    pub(crate) struct PaneRig {
        pub(crate) window: AnyWindowHandle,
        pub(crate) pane: Entity<ConversationPane>,
        /// The runtime `Exec` commands are queued on, kept alive for the test. It is a
        /// current-thread runtime, so no command runs unless the test polls it (`reopen_tests`),
        /// and no other thread ever wakes the test scheduler (a real one made the GPUI test
        /// nondeterministic).
        pub(crate) runtime: tokio::runtime::Runtime,
        /// The other end of the media fetcher's wake-up channel.
        _arrived: async_channel::Receiver<()>,
    }

    pub(crate) fn pane_rig(cx: &mut TestAppContext, width: f32) -> PaneRig {
        pane_rig_with(cx, width, Rc::new(|_, _, _: OpenHow, _, _| {}))
    }

    /// The pane with `open_attachment` as the app's: what a pressed attachment asks for.
    pub(crate) fn pane_rig_with(
        cx: &mut TestAppContext,
        width: f32,
        open_attachment: super::super::OpenAttachment,
    ) -> PaneRig {
        let core = Arc::new(Core::new(Arc::new(FixedClock), Arc::new(NoEvents)));
        pane_rig_on(cx, width, core, open_attachment)
    }

    /// The pane over a core the test made: one with a fake server behind it.
    pub(crate) fn pane_rig_on(
        cx: &mut TestAppContext,
        width: f32,
        core: Arc<Core>,
        open_attachment: super::super::OpenAttachment,
    ) -> PaneRig {
        pane_rig_sized(cx, size(px(width), px(800.)), true, core, open_attachment)
    }

    /// [`pane_rig_on`] at any size, in a window that has focus or not.
    pub(crate) fn pane_rig_sized(
        cx: &mut TestAppContext,
        window_size: Size<Pixels>,
        focused: bool,
        core: Arc<Core>,
        open_attachment: super::super::OpenAttachment,
    ) -> PaneRig {
        cx.update(|cx| {
            gpui_kit::init(cx);
            semaphore_ui::theme::init(cx);
            semaphore_ui::messages::init(cx);
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the exec runtime");
        let exec = Exec::new(runtime.handle().clone(), Arc::new(Activity::default()));
        let (arrived, arrived_rx) = async_channel::unbounded();
        let media = Rc::new(AppMedia {
            server: semaphore_ui::kit::story_server(),
            core: core.clone(),
            exec: exec.clone(),
            store: Arc::new(FileStore::default()),
            previews: Arc::new(PreviewFetcher::new(false)),
            arrived,
            community: RefCell::new(None),
            upload_previews: Default::default(),
        });
        let server_url: super::super::ServerUrl = Rc::new(|| None);
        let (window, pane) = cx.update(|cx| {
            let mut made = None;
            let handle = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: window_size,
                    })),
                    focus: focused,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let pane = cx.new(|cx| {
                        ConversationPane::new(
                            core.clone(),
                            exec.clone(),
                            TimeFormat::fixed(0),
                            false,
                            media.clone(),
                            None,
                            open_attachment.clone(),
                            server_url.clone(),
                            window,
                            cx,
                        )
                    });
                    made = Some(pane.clone());
                    pane
                },
            )
            .expect("window");
            (handle.0, made.expect("built"))
        });
        PaneRig {
            window,
            pane,
            runtime,
            _arrived: arrived_rx,
        }
    }

    impl PaneRig {
        pub(crate) fn draw(&self, cx: &mut TestAppContext) {
            cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
            })
            .expect("window");
            cx.run_until_parked();
        }

        pub(crate) fn start(
            &self,
            cx: &mut TestAppContext,
            conversation: Conversation,
            rows: Vec<MessageRow>,
        ) {
            self.pane.update(cx, |pane, _| {
                pane.conversation = Some(conversation);
                pane.rows = rows;
            });
        }

        pub(crate) fn open_thread(
            &self,
            cx: &mut TestAppContext,
            parent_id: &str,
            channel: Conversation,
        ) {
            cx.update_window(self.window, |_, window, cx| {
                self.pane.update(cx, |pane, cx| {
                    pane.open_thread_in(parent_id.to_owned(), channel, window, cx)
                });
            })
            .expect("window");
        }

        pub(crate) fn send_core(&self, cx: &mut TestAppContext, event: CoreEvent) {
            self.pane.update(cx, |pane, cx| pane.on_core(&event, cx));
        }

        /// The thread's info is core's (Loading without a server): make it ready so the list and
        /// the composer are the ones a loaded thread draws.
        pub(crate) fn thread_ready(&self, cx: &mut TestAppContext) {
            let pane = self
                .pane
                .read_with(cx, |pane, _| {
                    pane.thread.as_ref().map(|thread| thread.pane.clone())
                })
                .expect("the thread is open");
            pane.update(cx, |pane, cx| {
                pane.set_info(
                    ThreadInfo {
                        state: LoadState::Ready,
                        ..ThreadInfo::default()
                    },
                    cx,
                )
            });
        }
    }

    fn channel() -> Conversation {
        Conversation::Channel { id: "ch".into() }
    }

    fn thread_conversation() -> Conversation {
        Conversation::Thread {
            parent_message_id: "p".into(),
        }
    }

    #[gpui_kit::test]
    fn a_zoom_closes_the_emoji_picker(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let open = |cx: &mut TestAppContext| {
            cx.update_window(rig.window, |_, window, cx| {
                window.render_frame(cx);
                rig.pane.read(cx).picker.is_some()
            })
            .unwrap()
        };
        assert!(!open(cx));
        cx.update_window(rig.window, |_, window, cx| {
            let what = crate::conversation::actions::PickFor::React {
                message_id: "m".into(),
            };
            rig.pane.update(cx, |pane, cx| {
                pane.open_picker(what, point(px(100.), px(100.)), window, cx)
            });
        })
        .unwrap();
        assert!(open(cx));
        cx.update_window(rig.window, |_, window, cx| window.set_ui_zoom(1.5, cx))
            .unwrap();
        assert!(!open(cx));
    }

    #[gpui_kit::test]
    fn a_phone_thread_takes_the_caret_and_escape_closes_it(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 390.);
        let channel = channel();
        rig.start(cx, channel.clone(), vec![row(1, "p")]);
        rig.draw(cx);
        rig.open_thread(cx, "p", channel);
        rig.thread_ready(cx);
        rig.draw(cx);
        rig.draw(cx);
        let focused = cx
            .update_window(rig.window, |_, window, cx| {
                rig.pane
                    .read(cx)
                    .thread
                    .as_ref()
                    .expect("the thread is open")
                    .pane
                    .read(cx)
                    .has_focus(window, cx)
            })
            .expect("window");
        assert!(focused, "the thread's composer has the caret on a phone");

        cx.simulate_keystrokes(rig.window, "escape");
        rig.draw(cx);
        assert_eq!(
            rig.pane.read_with(cx, |pane, _| pane.side_panel_kind()),
            "none",
            "Escape closes the thread"
        );
    }

    #[gpui_kit::test]
    fn a_thread_follows_reply_ops_and_the_parents_changes(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let channel = channel();
        rig.start(cx, channel.clone(), vec![row(1, "p")]);
        rig.draw(cx);
        rig.open_thread(cx, "p", channel.clone());
        rig.draw(cx);

        // Core resets the thread to its replies...
        rig.send_core(
            cx,
            CoreEvent::MessagesChanged {
                conversation: thread_conversation(),
                ops: vec![ListOp::Reset {
                    rows: vec![row(10, "r1"), row(11, "r2")],
                }],
            },
        );
        // ...and the channel's rows change above, below, and at the parent.
        rig.send_core(
            cx,
            CoreEvent::MessagesChanged {
                conversation: channel.clone(),
                ops: vec![ListOp::Insert {
                    index: 0,
                    rows: vec![row(2, "zero")],
                }],
            },
        );
        rig.send_core(
            cx,
            CoreEvent::MessagesChanged {
                conversation: channel.clone(),
                ops: vec![ListOp::Insert {
                    index: 2,
                    rows: vec![row(3, "last")],
                }],
            },
        );
        let mut edited = row(1, "p");
        edited.display = "edited parent".into();
        rig.send_core(
            cx,
            CoreEvent::MessagesChanged {
                conversation: channel,
                ops: vec![ListOp::Replace {
                    index: 1,
                    rows: vec![edited],
                }],
            },
        );
        rig.draw(cx);

        let (rows, seq, display, replies) = rig.pane.read_with(cx, |pane, _| {
            let thread = pane.thread.as_ref().expect("the thread is open");
            (
                thread
                    .rows
                    .iter()
                    .map(|row| row.id.clone().unwrap_or_default())
                    .collect::<Vec<_>>(),
                thread.rows[0].seq,
                thread.rows[0].display.clone(),
                pane.thread_rows().len(),
            )
        });
        assert_eq!(rows, ["p", "r1", "r2"], "the parent stays row 0");
        assert_eq!(seq, THREAD_PARENT_SEQ);
        assert_eq!(display, "edited parent");
        assert_eq!(replies, 2);
        let list = rig
            .pane
            .read_with(cx, |pane, _| pane.thread_list().cloned())
            .expect("the thread's list");
        assert_eq!(list.read_with(cx, |list, _| list.row_count()), 3);
        assert_eq!(
            list.read_with(cx, |list, _| list.separator_after()),
            Some((THREAD_PARENT_SEQ, "2 replies".to_owned()))
        );
    }

    // ---- The thread box follows the channel's posting rules. ----

    fn channel_row(permissions: Option<semaphore_core::model::ChannelPermissions>) -> ChannelRow {
        ChannelRow {
            id: "ch".into(),
            community_id: "c".into(),
            name: "general".into(),
            kind: semaphore_core::model::ChannelKind::Text,
            is_private: false,
            position: 0,
            unread_count: 0,
            mention_count: 0,
            voice_users: Vec::new(),
            voice_deafened: Vec::new(),
            voice_server_muted: Vec::new(),
            voice_replays: Vec::new(),
            slowmode_seconds: 0,
            voice_bitrate_kbps: None,
            permissions,
            preset: semaphore_core::model::ChannelPreset::Normal,
        }
    }

    fn may_reply() -> semaphore_core::model::ChannelPermissions {
        semaphore_core::model::ChannelPermissions {
            post: true,
            thread_reply: true,
            ..Default::default()
        }
    }

    /// Gives the pane's channel these permissions and runs the pane's own availability pass.
    fn set_permissions(
        rig: &PaneRig,
        cx: &mut TestAppContext,
        permissions: semaphore_core::model::ChannelPermissions,
    ) {
        cx.update_window(rig.window, |_, window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.channel = Some(channel_row(Some(permissions)));
                pane.apply_availability(window, cx);
            });
        })
        .expect("window");
    }

    fn thread_box(rig: &PaneRig, cx: &mut TestAppContext) -> Entity<Composer> {
        rig.pane.read_with(cx, |pane, _| {
            pane.thread
                .as_ref()
                .expect("the thread is open")
                .composer
                .clone()
        })
    }

    fn thread_availability(rig: &PaneRig, cx: &mut TestAppContext) -> Availability {
        let composer = thread_box(rig, cx);
        composer.read_with(cx, |composer, _| composer.availability().clone())
    }

    fn open_thread_rig(cx: &mut TestAppContext) -> PaneRig {
        let rig = pane_rig(cx, 900.);
        let channel = channel();
        rig.start(cx, channel.clone(), vec![row(1, "p")]);
        rig.draw(cx);
        rig.pane
            .update(cx, |pane, _| pane.channel = Some(channel_row(None)));
        rig.open_thread(cx, "p", channel);
        rig.thread_ready(cx);
        rig.draw(cx);
        rig
    }

    #[gpui_kit::test]
    fn an_empty_reload_clears_the_failed_replies(cx: &mut TestAppContext) {
        let rig = open_thread_rig(cx);
        let failed = |cx: &mut TestAppContext| {
            rig.pane.read_with(cx, |pane, _| {
                pane.thread.as_ref().expect("thread").replies_failed
            })
        };
        rig.pane.update(cx, |pane, cx| {
            pane.thread.as_mut().expect("thread").replies_failed = true;
            pane.thread_rows_changed(
                &[ListOp::Insert {
                    index: 0,
                    rows: Vec::new(),
                }],
                cx,
            );
        });
        assert!(failed(cx), "nothing was loaded");
        rig.pane.update(cx, |pane, cx| {
            pane.thread_rows_changed(&[ListOp::Reset { rows: Vec::new() }], cx)
        });
        assert!(!failed(cx));
    }

    #[gpui_kit::test]
    fn a_thread_box_closes_when_the_user_may_not_reply(cx: &mut TestAppContext) {
        let rig = open_thread_rig(cx);
        assert!(matches!(
            thread_availability(&rig, cx),
            Availability::Open { .. }
        ));
        // May post in the channel but not reply in threads: the thread box shuts.
        set_permissions(
            &rig,
            cx,
            semaphore_core::model::ChannelPermissions {
                post: true,
                thread_reply: false,
                ..Default::default()
            },
        );
        assert!(matches!(
            thread_availability(&rig, cx),
            Availability::NoPermission { .. }
        ));
    }

    #[gpui_kit::test]
    fn a_thread_box_opens_already_closed_when_permissions_are_known(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let channel = channel();
        rig.start(cx, channel.clone(), vec![row(1, "p")]);
        rig.draw(cx);
        rig.pane.update(cx, |pane, _| {
            pane.channel = Some(channel_row(Some(Default::default())))
        });
        rig.open_thread(cx, "p", channel);
        assert!(matches!(
            thread_availability(&rig, cx),
            Availability::NoPermission { .. }
        ));
    }

    #[gpui_kit::test]
    fn a_thread_box_locks_for_a_timeout_and_keeps_the_text_when_it_ends(cx: &mut TestAppContext) {
        let rig = open_thread_rig(cx);
        let composer = thread_box(&rig, cx);
        cx.update_window(rig.window, |_, window, cx| {
            composer.update(cx, |composer, cx| {
                composer.insert_at_caret("half a reply", window, cx)
            })
        })
        .expect("window");
        set_permissions(
            &rig,
            cx,
            semaphore_core::model::ChannelPermissions {
                timed_out_until_ms: Some(super::super::now_ms() + 60_000),
                ..may_reply()
            },
        );
        assert!(matches!(
            thread_availability(&rig, cx),
            Availability::TimedOut { .. }
        ));
        // The permission returns while the thread is still open.
        set_permissions(&rig, cx, may_reply());
        assert!(matches!(
            thread_availability(&rig, cx),
            Availability::Open { .. }
        ));
        let text = cx.update(|cx| composer.read(cx).value(cx).to_string());
        assert_eq!(text, "half a reply", "what was typed before is kept");
    }

    #[gpui_kit::test]
    fn a_thread_from_another_conversation_is_left_alone(cx: &mut TestAppContext) {
        let rig = open_thread_rig(cx);
        // The pane moved on (the thread closes on its own a moment later).
        rig.pane.update(cx, |pane, _| {
            pane.conversation = Some(Conversation::Channel { id: "other".into() })
        });
        set_permissions(&rig, cx, Default::default());
        assert!(matches!(
            thread_availability(&rig, cx),
            Availability::Open { .. }
        ));
    }

    #[gpui_kit::test]
    fn replying_to_a_webhook_post_names_the_webhook(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let channel = channel();
        let mut hook = row(1, "m1");
        hook.webhook = Some(semaphore_core::model::WebhookView {
            id: "wh".into(),
            name: "Deploy bot".into(),
            avatar_url: None,
        });
        rig.start(cx, channel.clone(), vec![hook]);
        rig.draw(cx);
        cx.update_window(rig.window, |_, window, cx| {
            rig.pane.update(cx, |pane, cx| {
                let config = ComposerConfig {
                    conversation: channel,
                    source: pane.mentions.clone(),
                    drafts: pane.drafts.clone(),
                    placeholder: "Message".into(),
                    max_file_bytes: pane.max_file_bytes(),
                    attachment_type_caps: pane.attachment_type_caps(),
                    mode: ComposerMode::Send,
                };
                pane.composer = Some(cx.new(|cx| Composer::new(config, window, cx)));
                pane.on_list_event(
                    Which::Main,
                    &semaphore_ui::messages::MessageListEvent::Reply {
                        message_id: "m1".into(),
                    },
                    window,
                    cx,
                );
            });
        })
        .expect("window");
        let name = rig.pane.read_with(cx, |pane, cx| {
            let composer = pane.composer.as_ref().expect("composer").read(cx);
            composer.reply().map(|reply| reply.author_name.clone())
        });
        assert_eq!(name.as_deref(), Some("Deploy bot (APP)"));
    }
}
