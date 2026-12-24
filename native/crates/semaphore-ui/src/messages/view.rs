//! The message list: `gpui::list` over `Arc<MessageRow>`, plus a selection the app owns.

use super::OpenFailure;
use super::actions::{
    ListPermissions, MessageAction, UnreadDivider, delete_is_removal, render_menu, render_sheet,
};
use super::announce;
use super::fonts::Fonts;
use super::format::TimeFormat;
use super::media::{Media, MediaSource};
use super::row::{
    Decor, ReplyPreview, Separator, Shared, render_empty, render_failure, render_row,
    render_skeleton,
};
use super::seen;
use super::selection::{self, Motion, Pos, Selection, Unit, UnitDrag};
use super::store::{RowChange, RowStore};
use super::text;
use crate::kit::{
    Button as KitButton, Dialog, JumpToLatest, Pill, PillSize, Surface, TextField, UnreadBar,
    live_node, text_state,
};
use crate::shell::lounge::inbox::inbox_time;
use crate::theme::SemTheme;
use gpui_kit::accesskit::Live;
use gpui_kit::base::{AutoScroll, TestSupportExt as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{Landing, ListOp, MessageRow, ReactionUsers, SendState, UnreadMarker};
use semaphore_design::chat::unread_bar_text;
use semaphore_design::lounge::{BREAKPOINT_PHONE, CONTROL_MD, SPACE_XS};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Duration;

actions!(
    message_list,
    [
        CopySelection,
        SelectAll,
        ClearSelection,
        ExtendLeft,
        ExtendRight,
        ExtendUp,
        ExtendDown,
        ExtendWordLeft,
        ExtendWordRight,
        ExtendLineStart,
        ExtendLineEnd,
        ExtendToStart,
        ExtendToEnd,
    ]
);

const KEY_CONTEXT: &str = "MessageList";
/// Rows measured past each end of the viewport.
const OVERDRAW: Pixels = px(400.);
/// Ask for older rows when fewer than this many are left above the viewport.
const LOAD_OLDER_WITHIN: usize = 20;
/// A press that moves less than this is still a click, so a shaky hand can open a link.
const DRAG_THRESHOLD: Pixels = px(3.);
/// Never redraw faster than this for animation, whatever a GIF asks for.
const SHORTEST_ANIMATION_WAKE: Duration = Duration::from_millis(40);
const SKELETON_ROWS: usize = 12;

/// Keyboard shortcuts, the allocator setting, and anything else the list needs once per process.
/// The app calls this at startup.
pub fn init(cx: &mut App) {
    super::media::tune_allocator();
    // Rows are the kit's pieces, which read the theme. A host that set none (a rig) gets the
    // default one; the app's own is left alone.
    if !cx.has_global::<crate::theme::Sem>() {
        crate::theme::init(cx);
    }
    let context = Some(KEY_CONTEXT);
    // `KeyBinding::new` parses with no platform in hand, so it rejects GPUI's "secondary".
    macro_rules! chord {
        ($keys:literal) => {
            if cfg!(target_os = "macos") {
                concat!("cmd-", $keys)
            } else {
                concat!("ctrl-", $keys)
            }
        };
    }
    cx.bind_keys([
        KeyBinding::new(chord!("c"), CopySelection, context),
        KeyBinding::new(chord!("a"), SelectAll, context),
        KeyBinding::new("escape", ClearSelection, context),
        KeyBinding::new("shift-left", ExtendLeft, context),
        KeyBinding::new("shift-right", ExtendRight, context),
        KeyBinding::new("shift-up", ExtendUp, context),
        KeyBinding::new("shift-down", ExtendDown, context),
        KeyBinding::new(chord!("shift-left"), ExtendWordLeft, context),
        KeyBinding::new(chord!("shift-right"), ExtendWordRight, context),
        KeyBinding::new("shift-home", ExtendLineStart, context),
        KeyBinding::new("shift-end", ExtendLineEnd, context),
        KeyBinding::new(chord!("shift-home"), ExtendToStart, context),
        KeyBinding::new(chord!("shift-end"), ExtendToEnd, context),
    ]);
}

/// The window settings a message list needs. GPUI holds an unfocused window to about 30 fps by
/// default, and chat is read in unfocused windows. Every window that shows a list goes through this.
pub fn with_list_frame_policy(options: WindowOptions) -> WindowOptions {
    WindowOptions {
        inactive_frame_interval: None,
        ..options
    }
}

/// What the list asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageListEvent {
    /// U-freeze (UM): the pointer is over this message's "Seen by" (or left it: `None`); the
    /// owner feeds `set_seen_by` from `Core::seen_by(conversation, message_id)`.
    SeenByHovered {
        message_id: Option<String>,
    },
    /// Few rows left above the viewport: `Core::load_older`.
    LoadOlder,
    /// `Core::set_at_newest`: whether the newest row is in view after the landing numbered
    /// `landing` (`MessageList::land`). Sent once it is drawn, then on each change.
    AtNewest {
        landing: u64,
        at: bool,
    },
    /// `Core::hold_rows`: core keeps this span loaded while a selection needs it.
    HoldRows(Option<(i64, i64)>),
    /// A link in a row was followed. `url` is always `check_link`'s address: the words' links come
    /// from `MessageText::on_link`, and a preview card's or a GIF's through `check_link`.
    OpenLink {
        url: String,
    },
    /// An author's name or avatar, or an @mention, was clicked: the owner opens their profile.
    OpenProfile {
        user_id: String,
    },
    /// A visible channel mention was clicked: the owner opens that channel.
    OpenChannel {
        community_id: String,
        channel_id: String,
    },
    OpenAttachment {
        file_id: String,
    },
    /// An inline player can't play this file: hand it to the OS's default app.
    OpenExternally {
        file_id: String,
    },
    OpenThread {
        message_id: String,
        /// The row's "N replies" button, not its "Reply in thread" action: the owner returns
        /// focus there when the thread closes.
        from_replies: bool,
    },
    ToggleReaction {
        message_id: String,
        emoji: String,
    },
    RetrySend {
        client_nonce: String,
    },
    /// The unread bar was pressed and the first unread message isn't loaded: the owner opens the
    /// conversation at `message_id`, the last one read (`Core::open_conversation_at`).
    JumpToUnread {
        message_id: String,
    },
    /// The unread bar's "Mark as read": `Core::mark_conversation_read`, then the marker goes.
    MarkRead,
    /// Throw a failed send away: `Core::discard_failed_send`.
    DiscardFailed {
        client_nonce: String,
    },
    /// Detached from the live edge, and few rows left below the viewport: `Core::load_newer`.
    LoadNewer,
    /// Escape on a focused row with nothing of the list's to close: back to the message box.
    FocusComposer,
    /// The "jump to present" button: `Core::jump_to_present`.
    JumpToPresent,
    /// "Jump to latest" came or went, or its count of new messages changed: the owner draws it
    /// (`jump_control`), so it draws again. Sent only on a change, never per scroll.
    JumpChanged,
    /// A reply's quote was clicked: `Core::open_conversation_at` the message it answers.
    OpenReply {
        message_id: String,
    },
    /// A failed upload's Retry: `Core::retry_upload` for [`UploadView::id`].
    RetryUpload {
        client_nonce: String,
        upload_id: u64,
    },
    /// A failed upload's Remove: `Core::remove_upload`.
    RemoveUpload {
        client_nonce: String,
        upload_id: u64,
    },
    /// Reply: the owner puts the message in the composer's reply banner and focuses it.
    Reply {
        message_id: String,
    },
    /// Edit: the owner builds a composer in edit mode and calls `MessageList::set_editing`.
    Edit {
        message_id: String,
    },
    /// A confirmed delete: `Core::delete_message`. `reason` only for a moderator's removal.
    Delete {
        message_id: String,
        reason: Option<String>,
    },
    /// `Core::pin_message`.
    Pin {
        message_id: String,
    },
    /// `Core::unpin_message`.
    Unpin {
        message_id: String,
    },
    /// The react button: show the emoji picker at `anchor` (window coordinates), then
    /// `Core::add_reaction` with what was picked.
    OpenReactionPicker {
        message_id: String,
        anchor: Point<Pixels>,
    },
    /// The pointer is over a reaction: the owner reads `Core::reaction_users` and answers with
    /// `MessageList::set_reaction_users`, again on `ViewChanged { ReactionUsers }`.
    ReactionHovered {
        message_id: String,
        emoji: String,
    },
    /// The failed load's Try again: set `Loading` and reopen the conversation.
    RetryLoad,
}

/// Which page of history: the one before the rows loaded, or the one after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Older,
    Newer,
}

/// The height the unread bar takes at the top of the list, with its gaps.
const UNREAD_BAR_ROOM: f32 = SPACE_XS + CONTROL_MD + SPACE_XS;

/// Where the first unread message is, as far as the loaded rows tell.
enum FirstUnread {
    /// The last one read is loaded, at this index and seq: the divider is under it.
    AfterRow(usize, i64),
    /// The last one read is gone, and this row is the first unread.
    Row(usize, i64),
    /// Newer than every row loaded.
    Below,
    /// Above the rows loaded, or unknown.
    Unloaded,
}

/// The small "loading" pill over the list's top or bottom edge. Still: it asks for no frames.
/// `under_bar` keeps the older page's words clear of the unread bar.
fn loading_page(page: Page, under_bar: bool) -> AnyElement {
    let top = if under_bar { UNREAD_BAR_ROOM } else { SPACE_XS };
    let (id, label) = match page {
        Page::Older => ("loading-older", "Loading older messages…"),
        Page::Newer => ("loading-newer", "Loading newer messages…"),
    };
    div()
        .absolute()
        .left_0()
        .right_0()
        .when(page == Page::Older, |pill| pill.top(px(top)))
        .when(page == Page::Newer, |pill| pill.bottom(px(SPACE_XS)))
        .flex()
        .justify_center()
        .child(
            div()
                .id(id)
                .test_support()
                .role(Role::Status)
                .aria_label(label)
                .child(
                    Pill::new(label)
                        .size(PillSize::Sm)
                        .on_surface(Surface::Ground),
                ),
        )
        .into_any_element()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStatus {
    Loading,
    Ready,
    /// The first page failed: drawn only when there are no rows.
    Failed(OpenFailure),
}

/// A list's starting data.
pub struct ListData {
    pub me_id: String,
    pub rows: Vec<MessageRow>,
    pub replies: HashMap<i64, ReplyPreview>,
    pub status: ListStatus,
}

pub struct ListOptions {
    pub time: TimeFormat,
    /// Off for stories: the kit's scrollbar fades on a real clock, so with it two renders of the
    /// same frame differ, and T10 needs them identical.
    pub scrollbar: bool,
    /// Audio and video attachments play inline with these; `None` keeps them file rows.
    pub players: Option<crate::player::Players>,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            time: TimeFormat::default(),
            scrollbar: true,
            players: None,
        }
    }
}

/// The warning in the delete-with-replies dialog.
pub(super) fn delete_thread_text(replies: u32) -> String {
    match replies {
        0 => "Delete this message?".to_owned(),
        1 => "This message has 1 reply in a thread. Deleting it deletes it too.".to_owned(),
        _ => {
            format!("This message has {replies} replies in a thread. Deleting it deletes them too.")
        }
    }
}

pub struct MessageList {
    pub(crate) shared: Rc<Shared>,
    pub(crate) list: ListState,
    focus: FocusHandle,
    status: ListStatus,
    direct_message: bool,
    scrollbar: bool,
    /// Open at the first row and stay there as rows arrive below (a thread: the parent first).
    start_at_top: bool,
    /// Room under the last row (`set_bottom_room`).
    bottom_room: Pixels,
    /// The number of the last landing (`land`), which the `AtNewest` reports carry.
    landing: Option<u64>,
    /// What was last reported for it.
    reported_at_newest: Option<bool>,
    /// The rows have been drawn since that landing: before that, a report would be of the old place.
    landing_drawn: bool,
    /// A reset since the last draw: what was painted says nothing about the rows now.
    reset_undrawn: bool,
    auto: AutoScroll,
    dragging: bool,
    moved: bool,
    drag: Option<UnitDrag>,
    pressed_at: Point<Pixels>,
    pointer: Point<Pixels>,
    /// Where keyboard extension starts when nothing is selected: the last press.
    caret: Option<Pos>,
    /// The x a run of up and down keeps returning to across short lines.
    goal_x: Option<Pixels>,
    held: Option<(i64, i64)>,
    asked_older: bool,
    /// An older, or newer, page is on its way (`set_loading_page`).
    loading_older: bool,
    loading_newer: bool,
    /// The rows loaded don't reach the newest: see `Core::at_live_edge`.
    detached: bool,
    asked_newer: bool,
    /// Other people's messages that arrived while the reader was away from the newest (the rule
    /// `announce::arrivals` applies): "Jump to latest"'s "N new". Back at the bottom, 0.
    new_while_away: u64,
    /// What "Jump to latest" was last drawn as (`jump_state`): the owner hears only of a change.
    jump_drawn: Option<u64>,
    /// Core's unread marker, loaded or not: what the unread bar says.
    marker: Option<UnreadMarker>,
    /// When the first unread message was sent, remembered from when the last one read had a row
    /// after it here: what places it once that one is deleted or unloaded.
    first_unread_ms: Option<i64>,
    /// The reader has been at the newest message since this marker came: the unread bar is done.
    read_to_newest: bool,
    /// Whether the unread bar is drawn, decided from what the last frame showed.
    unread_bar: bool,
    animation_timer: Option<Task<()>>,
    /// What a screen reader hears about messages that arrive off the live edge (`announce`).
    announce: announce::Announcer,
    /// The batch window's timer, while one is open.
    announce_timer: Option<Task<()>>,
    /// The right-click menu (or the phone sheet): the row and where it was asked for.
    menu: Option<(i64, Point<Pixels>)>,
    /// A moderator removing someone else's message: its seq, and the optional reason.
    remove: Option<(i64, Entity<InputState>)>,
    /// The author deleting their own message that has thread replies: its seq. The server deletes
    /// the replies with it, so a dialog asks first.
    delete_thread: Option<i64>,
    /// A reset happened: if a row had focus, the list takes it at the next draw.
    refocus_after_reset: bool,
}

/// Under this list width the toolbar is one button and the menu a bottom sheet.
const PHONE_WIDTH: f32 = 600.;

impl EventEmitter<MessageListEvent> for MessageList {}

/// A key that moves the list's roving focus from the row that has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowStep {
    Previous,
    Next,
    First,
    Last,
}

impl RowStep {
    /// Up, Down, Home or End, with no modifier.
    pub(crate) fn of(keystroke: &Keystroke) -> Option<Self> {
        let m = keystroke.modifiers;
        if m.shift || m.alt || m.control || m.platform || m.function {
            return None;
        }
        Some(match keystroke.key.as_str() {
            "up" => Self::Previous,
            "down" => Self::Next,
            "home" => Self::First,
            "end" => Self::Last,
            _ => return None,
        })
    }
}

/// Quotes show links the way messages do: when the quoted message is loaded, its words come from
/// its segments through `plain_text`, as the panels' previews do, so a link reads as its checked
/// label. A quote whose message isn't loaded segments core's plain text the same way. A removed
/// row keeps core's text: a moderator's copy must not put its words in a quote.
fn resolve_quote_text(shared: &Shared) {
    if shared.replies.borrow().is_empty() {
        return;
    }
    let rows = shared.rows.borrow();
    let by_id: HashMap<&str, &MessageRow> = rows
        .iter()
        .filter_map(|row| row.id.as_deref().map(|id| (id, row.as_ref())))
        .collect();
    let mut replies = shared.replies.borrow_mut();
    for (seq, reply) in replies.iter_mut() {
        if reply.deleted {
            continue;
        }
        let Some(source) = rows.by_seq(*seq) else {
            continue;
        };
        let Some(quoted) = source.reply_to.as_ref() else {
            continue;
        };
        if quoted.deleted {
            continue;
        }
        let text = match by_id.get(quoted.message_id.as_str()) {
            Some(row) if row.removed => continue,
            Some(row) => text::plain_text(row),
            None => text::quote_fallback(&reply.text),
        };
        if !text.is_empty() {
            reply.text = text;
        }
    }
}

impl MessageList {
    /// Whether third-party pictures (GIFs, link-preview images) may load
    /// (`Core::third_party_media()`). Off (the default) draws "Load" cards and never asks the
    /// media source for such a picture.
    /// Room under the last row. A list in a `ChatPane` keeps the typing line's height
    /// (`semaphore_design::chat::TYPING_LINE_HEIGHT`), which floats there, so it never covers a row.
    pub fn set_bottom_room(&mut self, room: Pixels, cx: &mut Context<Self>) {
        self.bottom_room = room;
        self.shared.bottom_room.set(room);
        cx.notify();
    }

    /// An older or newer page is being fetched (or has arrived). The list says so over its
    /// rows, at the end the page is for, so nothing in it moves.
    pub fn set_loading_page(&mut self, page: Page, loading: bool, cx: &mut Context<Self>) {
        let flag = match page {
            Page::Older => &mut self.loading_older,
            Page::Newer => &mut self.loading_newer,
        };
        if std::mem::replace(flag, loading) != loading {
            cx.notify();
        }
    }

    pub fn set_third_party_media(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.shared.third_party.replace(on) != on {
            // Cards and pictures differ in height, in rows on screen and off it.
            let count = self.list.item_count();
            self.list.remeasure_items(0..count);
        }
        cx.notify();
    }

    /// "Seen by" for the user's own latest message (`Core::seen_by`). The app feeds it when that
    /// message appears or changes and on `SeenByHovered`. It is kept for the message that was the
    /// own latest when it came, and dropped when another message takes that place.
    pub fn set_seen_by(
        &mut self,
        seen: Option<semaphore_core::model::SeenByView>,
        cx: &mut Context<Self>,
    ) {
        let changed = {
            let mut state = self.shared.seen.borrow_mut();
            let before = state.view.clone();
            state.answer(seen);
            before != state.view
        };
        if changed {
            self.remeasure_seen_target();
        }
        cx.notify();
    }

    /// A DM's read watermarks (`Core::dm_peer_reads`). Kept, but the list draws "Seen by" from
    /// `set_seen_by` alone: core decides who has seen a message.
    pub fn set_dm_peer_reads(
        &mut self,
        reads: Option<semaphore_core::model::DmPeerReadsView>,
        cx: &mut Context<Self>,
    ) {
        *self.shared.dm_peer_reads.borrow_mut() = reads;
        cx.notify();
    }

    /// The message "Seen by" would go under (the own latest sent one), for the app and tests.
    pub fn seen_by_target(&self) -> Option<String> {
        self.shared
            .seen
            .borrow()
            .target
            .as_ref()
            .map(|(_, id)| id.clone())
    }

    fn remeasure_seen_target(&self) {
        let seq = self
            .shared
            .seen
            .borrow()
            .target
            .as_ref()
            .map(|(seq, _)| *seq);
        if let Some(seq) = seq {
            self.remeasure_seq(seq);
        }
    }

    /// The rows changed: the own latest message may be another one now.
    fn retarget_seen(&mut self) {
        let target = seen::own_latest(self.shared.rows.borrow().iter().map(|row| row.as_ref()));
        let old = self
            .shared
            .seen
            .borrow()
            .target
            .as_ref()
            .map(|(seq, _)| *seq);
        if self.shared.seen.borrow_mut().retarget(target) {
            if let Some(old) = old {
                self.remeasure_seq(old);
            }
            self.remeasure_seen_target();
        }
    }

    pub fn new(
        data: ListData,
        media: Rc<dyn MediaSource>,
        options: ListOptions,
        cx: &mut Context<Self>,
    ) -> Self {
        let list_focus = cx.focus_handle();
        let shared = Rc::new(Shared {
            rows: RefCell::new(RowStore::new(data.rows)),
            prepared: RefCell::default(),
            visible: RefCell::new(BTreeMap::new()),
            selection: Cell::new(None),
            fonts: Fonts::pick(cx),
            stills: RefCell::default(),
            me_id: data.me_id,
            time: options.time,
            media: Media::new(media, cx),
            replies: RefCell::new(data.replies),
            author_colours: RefCell::default(),
            #[cfg(test)]
            drawn_names: RefCell::default(),
            #[cfg(test)]
            drawn_quotes: RefCell::default(),
            frozen_decor: RefCell::default(),
            animation_started: Cell::new(None),
            next_animation_frame: Cell::new(None),
            animated_paints: Cell::new(0),
            view: RefCell::new(cx.weak_entity()),
            hovered: Cell::new(None),
            permissions: Cell::new(ListPermissions::default()),
            staged_delete: Cell::new(None),
            menu_for: Cell::new(None),
            editing: RefCell::new(None),
            unread: Cell::new(None),
            separator: RefCell::new(None),
            thread_footers: Cell::new(true),
            opener_for: Cell::new(None),
            highlight: Cell::new(None),
            hovered_reaction: RefCell::new(None),
            reaction_users: RefCell::new(HashMap::new()),
            phone: Cell::new(false),
            players: options.players,
            list_players: crate::player::ListPlayers::default(),
            third_party: Cell::new(false),
            seen: RefCell::default(),
            seen_hovered: Cell::new(false),
            dm_peer_reads: RefCell::new(None),
            row_focus: RefCell::new(HashMap::new()),
            thread_footer_focus: RefCell::new(HashMap::new()),
            thread_action_focus: RefCell::new(HashMap::new()),
            roving: Cell::new(None),
            focusable: Cell::new(None),
            drawn: RefCell::new(Vec::new()),
            last_drawn: RefCell::new(Vec::new()),
            viewport: Cell::new(Bounds::default()),
            bottom_room: Cell::new(px(8.)),
            stop: Cell::new(None),
            focus_row: Cell::new(None),
            list_focus: list_focus.clone(),
        });
        resolve_quote_text(&shared);
        let target = seen::own_latest(shared.rows.borrow().iter().map(|row| row.as_ref()));
        shared.seen.borrow_mut().retarget(target);
        let count = shared.rows.borrow().len();
        let list = ListState::new(count, ListAlignment::Top, OVERDRAW);
        // Each row's focus handle goes to the list, so a row that has focus stays drawn.
        list.splice_focusable(0..count, shared.row_handles(0..count, cx));
        list.set_follow_mode(FollowMode::Tail);
        let weak = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            let weak = weak.clone();
            cx.defer(move |cx| {
                weak.update(cx, |list, cx| {
                    list.refresh_jump(cx);
                    cx.notify();
                })
                .ok();
            });
        });
        Self {
            shared,
            list,
            focus: list_focus,
            status: data.status,
            direct_message: false,
            scrollbar: options.scrollbar,
            start_at_top: false,
            bottom_room: px(8.),
            landing: None,
            reported_at_newest: None,
            landing_drawn: false,
            reset_undrawn: false,
            auto: AutoScroll::default(),
            dragging: false,
            moved: false,
            drag: None,
            pressed_at: Point::default(),
            pointer: Point::default(),
            caret: None,
            goal_x: None,
            held: None,
            asked_older: false,
            loading_older: false,
            loading_newer: false,
            detached: false,
            asked_newer: false,
            new_while_away: 0,
            jump_drawn: None,
            marker: None,
            first_unread_ms: None,
            read_to_newest: false,
            unread_bar: false,
            animation_timer: None,
            announce: announce::Announcer::default(),
            announce_timer: None,
            menu: None,
            remove: None,
            delete_thread: None,
            refocus_after_reset: false,
        }
    }

    /// What the user may do here; decides every row's toolbar and menu.
    pub fn set_permissions(&mut self, permissions: ListPermissions, cx: &mut Context<Self>) {
        if self.shared.permissions.replace(permissions) != permissions {
            cx.notify();
        }
    }

    /// Shows the toolbar on this row as if the pointer were over it. For stories and rigs.
    pub fn set_hovered(&mut self, seq: Option<i64>, cx: &mut Context<Self>) {
        self.shared.hovered.set(seq);
        cx.notify();
    }

    /// Draws `editor` in place of the row's text (the owner's composer in edit mode), or none.
    pub fn set_editing(&mut self, editing: Option<(i64, AnyView)>, cx: &mut Context<Self>) {
        let old = self.editing_seq();
        *self.shared.editing.borrow_mut() = editing;
        let new = self.editing_seq();
        for seq in [old, new].into_iter().flatten() {
            self.remeasure_seq(seq);
        }
        cx.notify();
    }

    pub fn editing_seq(&self) -> Option<i64> {
        self.shared.editing.borrow().as_ref().map(|(seq, _)| *seq)
    }

    /// `Core::unread_marker`: the divider goes below the row it names, once that row is loaded.
    pub fn set_unread_marker(&mut self, marker: Option<&UnreadMarker>, cx: &mut Context<Self>) {
        let divider = marker.and_then(|marker| {
            marker.after_seq.map(|after_seq| UnreadDivider {
                after_seq,
                count: marker.unread_count,
            })
        });
        let after = |marker: Option<&UnreadMarker>| marker.map(|m| m.after_message_id.clone());
        if after(self.marker.as_ref()) != after(marker) {
            self.read_to_newest = false;
            self.first_unread_ms = None;
        }
        if self.marker.as_ref() != marker {
            self.marker = marker.cloned();
            self.unread_bar &= marker.is_some();
            cx.notify();
        }
        self.note_first_unread();
        let old = self.shared.unread.replace(divider);
        if old != divider {
            // The row the divider follows grows by it, and the one after it may lose its grouping.
            for seq in [old, divider].into_iter().flatten().map(|d| d.after_seq) {
                let ix = self.shared.rows.borrow().index_of(seq);
                if let Some(ix) = ix {
                    self.shared.frozen_decor.borrow_mut().remove(&seq);
                    let next = self.shared.rows.borrow().get(ix + 1).map(|row| row.seq);
                    if let Some(next) = next {
                        self.shared.frozen_decor.borrow_mut().remove(&next);
                    }
                    let end = (ix + 2).min(self.shared.rows.borrow().len());
                    self.list.remeasure_items(ix..end);
                }
            }
            cx.notify();
        }
    }

    pub fn unread_divider(&self) -> Option<UnreadDivider> {
        self.shared.unread.get()
    }

    /// The index of the row the marker follows, if it is loaded.
    fn marker_index(&self) -> Option<usize> {
        let marker = self.marker.as_ref()?;
        let rows = self.shared.rows.borrow();
        let ix = rows.index_of(marker.after_seq?)?;
        // Seqs start again after a reset, so the row is checked against the message.
        (rows.get(ix)?.id.as_deref() == Some(marker.after_message_id.as_str())).then_some(ix)
    }

    /// Whether the last message read has its row here. When it hasn't, the owner reads
    /// `Core::unread_marker` again after a change.
    pub fn unread_row_loaded(&self) -> bool {
        self.marker_index().is_some()
    }

    fn note_first_unread(&mut self) {
        let Some(ix) = self.marker_index() else {
            return;
        };
        if let Some(row) = self.shared.rows.borrow().get(ix + 1) {
            self.first_unread_ms = Some(row.sent_at_ms);
        }
    }

    fn first_unread(&self) -> FirstUnread {
        let rows = self.shared.rows.borrow();
        if let Some(ix) = self.marker_index()
            && let Some(row) = rows.get(ix)
        {
            return FirstUnread::AfterRow(ix, row.seq);
        }
        let Some(sent) = self.first_unread_ms else {
            return FirstUnread::Unloaded;
        };
        // Rows are in the order they were sent: the first one sent no earlier.
        let (mut from, mut to) = (0, rows.len());
        while from < to {
            let mid = from + (to - from) / 2;
            if rows.get(mid).is_some_and(|row| row.sent_at_ms < sent) {
                from = mid + 1;
            } else {
                to = mid;
            }
        }
        match rows.get(from) {
            // With no older row before it, an earlier one may be the first.
            Some(row) if from > 0 => FirstUnread::Row(from, row.seq),
            None if !rows.is_empty() => FirstUnread::Below,
            _ => FirstUnread::Unloaded,
        }
    }

    /// The unread bar shows while the first unread message is above the view, until the reader has
    /// been at the newest message.
    fn update_unread_bar(&mut self, cx: &mut Context<Self>) {
        if self.status != ListStatus::Ready {
            return;
        }
        // Only a placed list says anything about where the reader has been.
        if self.marker.is_some()
            && self.landing.is_some()
            && self.landing_drawn
            && !self.detached
            && !self.away_from_bottom()
        {
            self.read_to_newest = true;
        }
        let above = |ix| self.list.item_is_above_viewport(ix) == Some(true);
        let shown = self.marker.is_some()
            && !self.read_to_newest
            && match self.first_unread() {
                FirstUnread::AfterRow(ix, _) | FirstUnread::Row(ix, _) => above(ix),
                FirstUnread::Below => false,
                FirstUnread::Unloaded => true,
            };
        if std::mem::replace(&mut self.unread_bar, shown) != shown {
            cx.notify();
        }
    }

    /// The unread bar's words while it shows. The time is the first unread message's, left out
    /// if it was never here.
    pub fn unread_bar_label(&self) -> Option<String> {
        let marker = self.marker.as_ref().filter(|_| self.unread_bar)?;
        let since = self
            .first_unread_ms
            .map(|sent| inbox_time(&self.shared.time, sent));
        Some(unread_bar_text(
            u64::from(marker.unread_count),
            since.as_deref(),
        ))
    }

    /// To the first unread message: scrolls to it when the loaded rows tell where it is, else asks
    /// the owner for the rows around the last one read. The list takes the focus the bar had.
    fn jump_to_unread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(marker) = self.marker.clone() else {
            return;
        };
        match self.first_unread() {
            FirstUnread::AfterRow(_, seq) | FirstUnread::Row(_, seq) => self.scroll_to_seq(seq, 0.),
            FirstUnread::Below | FirstUnread::Unloaded => {
                // A held selection keeps core from replacing the rows.
                self.set_selection(None, cx);
                cx.emit(MessageListEvent::JumpToUnread {
                    message_id: marker.after_message_id,
                });
            }
        }
        window.focus(&self.focus, cx);
        self.refresh_jump(cx);
        cx.notify();
    }

    /// Scrolls on so that the row at `ix`, just revealed, isn't under the unread bar.
    fn clear_unread_bar(&self, ix: usize) {
        if !self.unread_bar {
            return;
        }
        let at = self.list.logical_scroll_top();
        let top = self
            .list
            .bounds_for_item(ix)
            .map(|bounds| bounds.top() - self.list.viewport_bounds().top())
            .or_else(|| (at.item_ix == ix).then(|| -at.offset_in_item));
        if let Some(top) = top
            && top < px(UNREAD_BAR_ROOM)
        {
            self.list.scroll_by(top - px(UNREAD_BAR_ROOM));
        }
    }

    fn render_unread_bar(&self, cx: &mut Context<Self>) -> Option<UnreadBar> {
        let label = self.unread_bar_label()?;
        let (jump, read) = (cx.entity().downgrade(), cx.entity().downgrade());
        Some(UnreadBar::new(
            "unread-bar",
            label,
            move |window, cx| {
                jump.update(cx, |list, cx| list.jump_to_unread(window, cx))
                    .ok();
            },
            move |window, cx| {
                read.update(cx, |list, cx| {
                    window.focus(&list.focus, cx);
                    cx.emit(MessageListEvent::MarkRead);
                })
                .ok();
            },
        ))
    }

    /// A labelled break under the row with `after_seq`: the thread's "No replies yet"/"N replies",
    /// between the parent and its replies. It waits for that row, as the unread divider does, and
    /// the row after it starts a new group.
    pub fn set_separator_after(
        &mut self,
        separator: Option<(i64, String)>,
        cx: &mut Context<Self>,
    ) {
        let separator = separator.map(|(after_seq, label)| Separator { after_seq, label });
        let old = self.shared.separator.replace(separator);
        let new = self.shared.separator.borrow().clone();
        if old == new {
            return;
        }
        // The row the separator follows grows by it, and the one after it may lose its grouping.
        for seq in [old, new].into_iter().flatten().map(|s| s.after_seq) {
            let ix = self.shared.rows.borrow().index_of(seq);
            if let Some(ix) = ix {
                self.shared.frozen_decor.borrow_mut().remove(&seq);
                let next = self.shared.rows.borrow().get(ix + 1).map(|row| row.seq);
                if let Some(next) = next {
                    self.shared.frozen_decor.borrow_mut().remove(&next);
                }
                let end = (ix + 2).min(self.shared.rows.borrow().len());
                self.list.remeasure_items(ix..end);
            }
        }
        cx.notify();
    }

    /// Whether each row's "N replies" footer shows. A thread's list turns it off: its parent's
    /// count is the separator under it.
    pub fn set_thread_footers(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.shared.thread_footers.replace(on) != on {
            self.list.remeasure();
            cx.notify();
        }
    }

    /// The break set by [`Self::set_separator_after`], for tests.
    pub fn separator_after(&self) -> Option<(i64, String)> {
        self.shared
            .separator
            .borrow()
            .as_ref()
            .map(|separator| (separator.after_seq, separator.label.clone()))
    }

    /// Focus goes back to what opened a thread on the row with `message_id`: its "N replies"
    /// button when `from_replies`, else its "Reply in thread" action (or the other one when the
    /// first is gone). Scrolls the row into view first. False when the row is gone.
    pub fn focus_thread_opener(
        &mut self,
        message_id: &str,
        from_replies: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let found = {
            let rows = self.shared.rows.borrow();
            rows.iter()
                .find(|row| row.id.as_deref() == Some(message_id))
                .map(|row| {
                    let permissions = self.shared.permissions.get();
                    // The toolbar's "Reply in thread" is what takes focus back: at a phone's
                    // width with the pointer it is a sheet, which the button doesn't open.
                    let drawn = permissions.threads
                        && super::actions::message_actions(row, permissions)
                            .contains(&MessageAction::Thread)
                        && !(self.shared.phone.get() && !window.last_input_was_keyboard());
                    (row.seq, row.reply_count, drawn)
                })
        };
        let Some((seq, reply_count, action)) = found else {
            return false;
        };
        if let Some(ix) = self.shared.rows.borrow().index_of(seq) {
            self.list.scroll_to_reveal_item(ix);
        }
        self.shared.roving.set(Some(seq));
        self.sync_focusable_row(cx);
        let footer = reply_count > 0 && self.shared.thread_footers.get();
        let use_footer = (from_replies && footer) || (!from_replies && !action && footer);
        let handle = if use_footer {
            self.shared.thread_footer_focus(seq, cx)
        } else if action {
            // The toolbar stays up for that row until focus moves on.
            self.shared.opener_for.set(Some(seq));
            self.shared.thread_action_focus(seq, cx)
        } else {
            // Neither control is drawn: the row takes focus, and `recover_focus` keeps it there
            // if the frame is yet to draw the row's handle.
            self.shared.focus_row.set(Some(seq));
            self.shared.row_focus(seq, cx).handle
        };
        window.focus(&handle, cx);
        cx.notify();
        true
    }

    /// Tints a row the user jumped to. The owner clears it after a moment.
    pub fn set_highlight(&mut self, seq: Option<i64>, cx: &mut Context<Self>) {
        if self.shared.highlight.replace(seq) != seq {
            cx.notify();
        }
    }

    /// Who reacted with `emoji`, for the tooltip.
    pub fn set_reaction_users(
        &mut self,
        message_id: String,
        emoji: String,
        users: ReactionUsers,
        cx: &mut Context<Self>,
    ) {
        self.shared
            .reaction_users
            .borrow_mut()
            .insert((message_id, emoji), users);
        cx.notify();
    }

    /// Shows the tooltip of a reaction as if the pointer were over it. For stories and rigs.
    pub fn set_hovered_reaction(&mut self, hovered: Option<(i64, String)>, cx: &mut Context<Self>) {
        *self.shared.hovered_reaction.borrow_mut() = hovered;
        cx.notify();
    }

    fn remeasure_seq(&self, seq: i64) {
        if let Some(ix) = self.shared.rows.borrow().index_of(seq) {
            self.list.remeasure_items(ix..ix + 1);
        }
    }

    fn message_id(&self, seq: i64) -> Option<String> {
        self.shared
            .rows
            .borrow()
            .by_seq(seq)
            .and_then(|row| row.id.clone())
    }

    /// Opens the actions menu for a row at `position` (a sheet at a phone's width). Nothing if the
    /// row offers no actions.
    pub fn open_menu(&mut self, seq: i64, position: Point<Pixels>, cx: &mut Context<Self>) {
        let has_actions = self.shared.rows.borrow().by_seq(seq).is_some_and(|row| {
            !super::actions::message_actions(row, self.shared.permissions.get()).is_empty()
        });
        if !has_actions {
            return;
        }
        self.menu = Some((seq, position));
        self.shared.menu_for.set(Some(seq));
        cx.notify();
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            self.shared.menu_for.set(None);
            cx.notify();
        }
    }

    pub fn menu_open(&self) -> Option<i64> {
        self.menu.map(|(seq, _)| seq)
    }

    /// What a toolbar button, menu item or sheet item does.
    pub fn run_action(
        &mut self,
        seq: i64,
        action: MessageAction,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(cx);
        let Some(message_id) = self.message_id(seq) else {
            return;
        };
        match action {
            MessageAction::React => {
                cx.emit(MessageListEvent::OpenReactionPicker { message_id, anchor })
            }
            MessageAction::Reply => cx.emit(MessageListEvent::Reply { message_id }),
            MessageAction::Thread => cx.emit(MessageListEvent::OpenThread {
                message_id,
                from_replies: false,
            }),
            MessageAction::Edit => cx.emit(MessageListEvent::Edit { message_id }),
            MessageAction::Pin => cx.emit(MessageListEvent::Pin { message_id }),
            MessageAction::Unpin => cx.emit(MessageListEvent::Unpin { message_id }),
            MessageAction::Copy => {
                let text = self
                    .shared
                    .rows
                    .borrow()
                    .by_seq(seq)
                    .map(|row| text::plain_text(row))
                    .unwrap_or_default();
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            MessageAction::Delete => {
                let (removal, replies) = self
                    .shared
                    .rows
                    .borrow()
                    .by_seq(seq)
                    .map(|row| {
                        (
                            delete_is_removal(row, self.shared.permissions.get()),
                            row.reply_count,
                        )
                    })
                    .unwrap_or_default();
                if removal {
                    let reason = text_state(window, cx, false);
                    self.remove = Some((seq, reason));
                } else if replies > 0 {
                    self.delete_thread = Some(seq);
                } else {
                    self.shared.staged_delete.set(Some(seq));
                }
                cx.notify();
            }
        }
    }

    /// Opens the moderator's removal dialog for a row. For stories and rigs; a click on Delete does
    /// the same.
    pub fn open_remove_dialog(&mut self, seq: i64, window: &mut Window, cx: &mut Context<Self>) {
        let reason = text_state(window, cx, false);
        self.remove = Some((seq, reason));
        cx.notify();
    }

    pub fn hovered(&self) -> Option<i64> {
        self.shared.hovered.get()
    }

    pub fn remove_dialog_open(&self) -> bool {
        self.remove.is_some()
    }

    /// The seq of the message whose delete-with-replies dialog is open. Closed with its row.
    pub fn delete_thread_open(&self) -> Option<i64> {
        let seq = self.delete_thread?;
        self.shared.rows.borrow().by_seq(seq).map(|_| seq)
    }

    pub fn staged_delete(&self) -> Option<i64> {
        self.shared.staged_delete.get()
    }

    /// The staged delete's tick: if the row is still this author's own and now has replies, ask
    /// in the thread dialog instead of deleting them unseen.
    pub fn confirm_staged_delete(&mut self, seq: i64, cx: &mut Context<Self>) {
        let needs_dialog = self.shared.rows.borrow().by_seq(seq).is_some_and(|row| {
            !delete_is_removal(row, self.shared.permissions.get()) && row.reply_count > 0
        });
        if needs_dialog {
            self.shared.staged_delete.set(None);
            self.delete_thread = Some(seq);
            cx.notify();
        } else {
            self.confirm_delete(seq, None, cx);
        }
    }

    /// The staged delete's confirm, or the removal dialog's Remove.
    pub fn confirm_delete(&mut self, seq: i64, reason: Option<String>, cx: &mut Context<Self>) {
        self.shared.staged_delete.set(None);
        self.remove = None;
        self.delete_thread = None;
        if let Some(message_id) = self.message_id(seq) {
            let reason = reason
                .map(|reason| reason.trim().to_owned())
                .filter(|reason| !reason.is_empty());
            cx.emit(MessageListEvent::Delete { message_id, reason });
        }
        cx.notify();
    }

    pub fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.shared.staged_delete.set(None);
        self.remove = None;
        self.delete_thread = None;
        cx.notify();
    }

    /// A quick reaction from the phone sheet: toggles it, as a chip does.
    pub fn quick_react(&mut self, seq: i64, emoji: String, cx: &mut Context<Self>) {
        self.close_menu(cx);
        if let Some(message_id) = self.message_id(seq) {
            cx.emit(MessageListEvent::ToggleReaction { message_id, emoji });
        }
    }

    /// Escape: closes whatever is open, else clears the selection, else leaves a focused row for
    /// the message box. With none of those the list has nothing to do, and the key goes on: the
    /// pane's own Escape closes its side panel or marks the conversation read.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.close_menu(cx);
        } else if self.remove.is_some()
            || self.delete_thread.is_some()
            || self.shared.staged_delete.get().is_some()
        {
            self.cancel_delete(cx);
        } else if self.shared.selection.get().is_some() {
            self.set_selection(None, cx);
        } else if self.row_has_focus(window, cx) {
            cx.emit(MessageListEvent::FocusComposer);
        } else {
            cx.propagate();
        }
    }

    /// Whether the keyboard is on a row, or on a control in one (not an open editor).
    fn row_has_focus(&self, window: &Window, cx: &App) -> bool {
        let editing = self.editing_seq();
        self.shared
            .row_focus
            .borrow()
            .iter()
            .any(|(seq, handle)| Some(*seq) != editing && handle.contains_focused(window, cx))
    }

    /// "Delete message?" for the author's own message with replies: the server deletes them too.
    fn render_delete_thread_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let seq = self.delete_thread_open()?;
        let replies = self.shared.rows.borrow().by_seq(seq)?.reply_count;
        let text = delete_thread_text(replies);
        let confirm = if replies == 0 { "Delete" } else { "Delete all" };
        Some(
            Dialog::new("delete-thread-dialog", "Delete message?")
                .on_close({
                    let view = cx.weak_entity();
                    move |_, cx| {
                        view.update(cx, |list, cx| list.cancel_delete(cx)).ok();
                    }
                })
                .body(
                    div()
                        .id("delete-thread-body")
                        .test_support()
                        .aria_label(text.clone())
                        .child(text),
                )
                .action(
                    KitButton::new("delete-thread-cancel", "Cancel")
                        .ghost()
                        .on_click({
                            let view = cx.weak_entity();
                            move |_, _, cx| {
                                view.update(cx, |list, cx| list.cancel_delete(cx)).ok();
                            }
                        }),
                )
                .action(
                    KitButton::new("delete-thread-confirm", confirm)
                        .danger()
                        .on_click({
                            let view = cx.weak_entity();
                            move |_, _, cx| {
                                view.update(cx, |list, cx| list.confirm_delete(seq, None, cx))
                                    .ok();
                            }
                        }),
                ),
        )
    }

    fn render_remove_dialog(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (seq, reason) = self.remove.clone()?;
        let confirm_reason = reason.clone();
        Some(
            Dialog::new("remove-message-dialog", "Remove message")
                .on_close({
                    let view = cx.weak_entity();
                    move |_, cx| {
                        view.update(cx, |list, cx| list.cancel_delete(cx)).ok();
                    }
                })
                .body(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child("Remove this message for everyone? Moderators will still see it.")
                        .child(
                            TextField::new("remove-reason", &reason, "Reason (optional)")
                                .placeholder("Shown to moderators"),
                        ),
                )
                .action(KitButton::new("remove-cancel", "Cancel").ghost().on_click({
                    let view = cx.weak_entity();
                    move |_, _, cx| {
                        view.update(cx, |list, cx| list.cancel_delete(cx)).ok();
                    }
                }))
                .action(
                    KitButton::new("remove-confirm", "Remove")
                        .danger()
                        .on_click({
                            let view = cx.weak_entity();
                            move |_, _, cx| {
                                let reason = confirm_reason.read(cx).value().to_string();
                                view.update(cx, |list, cx| {
                                    list.confirm_delete(seq, Some(reason), cx)
                                })
                                .ok();
                            }
                        }),
                ),
        )
    }

    /// Moves the roving focus from the row `from` by `step`: the row it lands on is scrolled into
    /// view, becomes the list's Tab stop and takes focus.
    pub(crate) fn move_row_focus(
        &mut self,
        from: i64,
        step: RowStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = {
            let rows = self.shared.rows.borrow();
            let Some(ix) = rows.index_of(from) else {
                return;
            };
            let last = rows.len().saturating_sub(1);
            let to = match step {
                RowStep::Previous => ix.saturating_sub(1),
                RowStep::Next => (ix + 1).min(last),
                RowStep::First => 0,
                RowStep::Last => last,
            };
            rows.get(to).map(|row| (to, row.seq))
        };
        let Some((ix, seq)) = target else {
            return;
        };
        let last = self.shared.rows.borrow().len().saturating_sub(1);
        if ix == last && !self.detached {
            self.list.set_follow_mode(FollowMode::Tail);
        } else {
            // Following the tail would snap the list back to the end at the next layout.
            self.list.set_follow_mode(FollowMode::Normal);
        }
        self.list.scroll_to_reveal_item(ix);
        self.clear_unread_bar(ix);
        self.shared.roving.set(Some(seq));
        self.sync_focusable_row(cx);
        let handle = self.shared.row_focus(seq, cx).handle;
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Hands the list the roving row's focus handle (and takes the last one's back), so the row
    /// with focus stays drawn when it scrolls out of view.
    fn sync_focusable_row(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shared.roving.get();
        let held = self.shared.focusable.get();
        if wanted == held {
            return;
        }
        let index_of =
            |seq: Option<i64>| seq.and_then(|seq| self.shared.rows.borrow().index_of(seq));
        let (old, new) = (index_of(held), index_of(wanted));
        self.shared.focusable.set(wanted);
        // A splice puts the list back at the top of the row it is scrolled to, and the follow
        // state with it: keep both.
        let top = self.list.logical_scroll_top();
        let following = self.list.is_following_tail();
        for ix in [old, new].into_iter().flatten() {
            let handles = self.shared.row_handles(ix..ix + 1, cx);
            self.list.splice_focusable(ix..ix + 1, handles);
        }
        if following {
            self.list.set_follow_mode(FollowMode::Tail);
        } else if self.list.logical_scroll_top() != top {
            self.list.scroll_to(top);
        }
    }

    /// After a draw: if focus was in a row and the window now has none, the row (or the list, if
    /// the row is gone) takes it. If focus is elsewhere, the list forgets the row.
    fn recover_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(seq) = self.shared.focus_row.get() else {
            return;
        };
        if window.focused(cx).is_some() {
            if !self.focus.contains_focused(window, cx) {
                self.shared.focus_row.set(None);
            }
            return;
        }
        let present = self.shared.rows.borrow().by_seq(seq).is_some();
        if present {
            let handle = self.shared.row_focus(seq, cx).handle;
            window.focus(&handle, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The row that is the list's one Tab stop this frame, from where the list is scrolled now
    /// (only rows drawn are in the window's Tab order): the roving row (else the newest) when it
    /// is among the rows this frame shows, otherwise the first row wholly on screen. Picked from
    /// the scroll position before the rows are laid out, so a jump or a scroll needs no second
    /// frame to have a stop on screen.
    fn tab_stop(&self) -> Option<i64> {
        let rows = self.shared.rows.borrow();
        let last = rows.len().checked_sub(1)?;
        let wanted = self
            .shared
            .roving
            .get()
            .and_then(|seq| rows.index_of(seq))
            .unwrap_or(last);
        // How many rows the view holds: as many as were wholly on screen last frame, at least one.
        let shown = {
            let viewport = self.shared.viewport.get();
            self.shared
                .last_drawn
                .borrow()
                .iter()
                .filter(|(_, bounds)| {
                    bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom()
                })
                .count()
                .max(1)
        };
        let (first, end) = if self.list.is_following_tail() {
            ((last + 1).saturating_sub(shown), last + 1)
        } else {
            let top = self.list.logical_scroll_top();
            let first = if top.offset_in_item > px(0.) && top.item_ix < last {
                top.item_ix + 1
            } else {
                top.item_ix.min(last)
            };
            (first, (first + shown).min(last + 1))
        };
        let ix = if (first..end).contains(&wanted) {
            wanted
        } else if self.list.is_following_tail() {
            last
        } else {
            first
        };
        rows.get(ix).map(|row| row.seq)
    }

    /// The row holding the list's roving focus (its one Tab stop).
    pub fn focused_row(&self) -> Option<i64> {
        self.shared.tab_stop_seq()
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn set_status(&mut self, status: ListStatus, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    /// The list's current face.
    pub fn status(&self) -> ListStatus {
        self.status
    }

    /// The failure the list was left in, if its first page failed.
    pub fn failure(&self) -> Option<OpenFailure> {
        match self.status {
            ListStatus::Failed(failure) => Some(failure),
            _ => None,
        }
    }

    /// A direct message's failure wording says "conversation".
    pub fn set_direct_message(&mut self, direct_message: bool, cx: &mut Context<Self>) {
        if self.direct_message != direct_message {
            self.direct_message = direct_message;
            cx.notify();
        }
    }

    /// Opens at the first row and stays there while rows arrive below: a thread shows its parent
    /// first, not the newest reply. The reader's own reply still scrolls down to it.
    pub fn set_start_at_top(&mut self, on: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.start_at_top, on) != on {
            self.list.set_follow_mode(if on {
                FollowMode::Normal
            } else {
                FollowMode::Tail
            });
            cx.notify();
        }
    }

    /// Whether the rows here stop short of the newest. The owner reads `Core::at_live_edge` after
    /// each change. While detached the list asks for newer rows near its end, offers a way back to the
    /// present, and doesn't follow the tail: a newer page must not carry the reader to its end.
    pub fn set_detached(&mut self, detached: bool, cx: &mut Context<Self>) {
        if !self.start_at_top {
            if detached {
                self.list.set_follow_mode(FollowMode::Normal);
            } else if self.detached {
                // Attached again: follows once the reader is at the bottom, and moves nothing.
                let top = self.list.logical_scroll_top();
                self.list.set_follow_mode(FollowMode::Tail);
                self.list.scroll_to(top);
            }
        }
        if detached != self.detached {
            self.detached = detached;
            self.asked_newer = false;
            self.refresh_jump(cx);
            cx.notify();
        }
    }

    /// Whether the reader is scrolled up from the newest row: the list stopped following the
    /// tail, and isn't at the bottom anyway (a row reached by the keyboard turns following off).
    fn away_from_bottom(&self) -> bool {
        if self.list.is_following_tail() {
            return false;
        }
        let max = self.list.max_offset_for_scrollbar().y;
        let scrolled = -self.list.scroll_px_offset_for_scrollbar().y;
        scrolled < max - px(1.)
    }

    /// "Jump to latest" as it should be drawn: `None` while the reader is at the newest message,
    /// else the count of new messages for its "N new" (the web's `ConversationJump`). It shows
    /// while scrolled up, and whenever the rows loaded stop short of the newest (detached).
    pub fn jump_state(&self) -> Option<u64> {
        (self.detached || self.away_from_bottom()).then_some(self.new_while_away)
    }

    /// After a scroll or a change: back at the bottom clears the count, and the owner hears of
    /// "Jump to latest" only when it comes, goes or counts something else.
    fn refresh_jump(&mut self, cx: &mut Context<Self>) {
        if !self.detached && !self.away_from_bottom() {
            self.new_while_away = 0;
        }
        let state = self.jump_state();
        if state != self.jump_drawn {
            self.jump_drawn = state;
            cx.emit(MessageListEvent::JumpChanged);
        }
    }

    /// The jump control was pressed: the newest rows from core when detached, else a scroll down
    /// to them.
    pub fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        if self.detached {
            self.request_jump_to_present(cx);
            return;
        }
        self.scroll_to_latest();
        self.new_while_away = 0;
        self.refresh_jump(cx);
        cx.notify();
    }

    pub fn is_detached(&self) -> bool {
        self.detached
    }

    /// Asks for the newest rows (`MessageListEvent::JumpToPresent`). The jump control calls it.
    pub fn request_jump_to_present(&mut self, cx: &mut Context<Self>) {
        cx.emit(MessageListEvent::JumpToPresent);
    }

    /// The role colours the rows draw from.
    pub fn author_colours(&self) -> HashMap<String, String> {
        self.shared.author_colours.borrow().clone()
    }

    /// `Core::author_colours` for the conversation's community. Rows read it as they draw.
    pub fn set_author_colours(&mut self, colours: HashMap<String, String>, cx: &mut Context<Self>) {
        if *self.shared.author_colours.borrow() != colours {
            *self.shared.author_colours.borrow_mut() = colours;
            cx.notify();
        }
    }

    pub fn set_replies(&mut self, replies: HashMap<i64, ReplyPreview>, cx: &mut Context<Self>) {
        *self.shared.replies.borrow_mut() = replies;
        resolve_quote_text(&self.shared);
        self.list.remeasure();
        cx.notify();
    }

    /// Takes one change from core. The list keeps its anchor through it, and follows the tail if
    /// it was at the end.
    pub fn apply(&mut self, op: ListOp, cx: &mut Context<Self>) {
        // Before the change: the web's "scrolled away" rule is the state the reader was in when
        // the message arrived, and a detached window's newer pages are history, not arrivals.
        let len_before = self.shared.rows.borrow().len();
        let away = !self.detached && !self.list.is_following_tail();
        let loading = self.status == ListStatus::Loading;
        let announce = self.announce.observe(&op, len_before, away, loading);
        if matches!(op, ListOp::Reset { .. }) {
            self.new_while_away = 0;
        } else {
            let arrived = announce::arrivals(&op, len_before, away, loading).count();
            self.new_while_away = self.new_while_away.saturating_add(arrived as u64);
        }
        let own_send_at_end = match &op {
            ListOp::Insert { index, rows } => {
                *index as usize >= self.shared.rows.borrow().len()
                    && rows
                        .iter()
                        .any(|row| matches!(row.send_state, SendState::Pending))
            }
            _ => false,
        };
        let inserted_at_front = matches!(&op, ListOp::Insert { index: 0, .. });
        let replaced_seqs: Vec<i64> = match &op {
            ListOp::Replace { rows, .. } => rows.iter().map(|row| row.seq).collect(),
            _ => Vec::new(),
        };
        // A row's header and separator depend on the row before it, so a change above the row the
        // reader is anchored on could resize that row. Decide that while the old neighbours are here.
        if let ListOp::Insert { index, .. } = &op {
            self.freeze_anchor_decor(*index as usize);
        } else if let ListOp::Remove { index, count } = &op {
            self.freeze_anchor_decor(index.saturating_add(*count) as usize);
        }
        let change = self.shared.rows.borrow_mut().apply(op);
        self.shared.prune_row_focus();
        if let Some(seq) = self.delete_thread {
            let stale = self
                .shared
                .rows
                .borrow()
                .by_seq(seq)
                .is_none_or(|row| row.removed || row.id.is_none());
            if stale {
                self.delete_thread = None;
            }
        }
        // A deleted or removed message's player goes with it, and stops.
        self.shared
            .list_players
            .retain_rows(self.shared.rows.borrow().iter().map(|row| row.as_ref()));
        match change {
            RowChange::Reset { count } => {
                self.reset_undrawn = true;
                self.shared.prepared.borrow_mut().clear();
                self.shared.frozen_decor.borrow_mut().clear();
                // Seqs aren't stable across a reset, so a held selection now means nothing.
                self.set_selection(None, cx);
                self.caret = None;
                // Another conversation, or the same one anew: the newest row is the Tab stop,
                // and a row that had focus gives it to the list (`render`), even if a new row
                // has its seq.
                self.shared.roving.set(None);
                self.shared.focusable.set(None);
                self.shared.focus_row.set(None);
                self.refocus_after_reset = true;
                self.list.reset(count);
                self.list
                    .splice_focusable(0..count, self.shared.row_handles(0..count, cx));
                if self.start_at_top || self.detached {
                    self.list.set_follow_mode(FollowMode::Normal);
                } else {
                    self.list.set_follow_mode(FollowMode::Tail);
                }
            }
            RowChange::Splice { old, count } => {
                self.list.splice_focusable(
                    old.clone(),
                    self.shared.row_handles(old.start..old.start + count, cx),
                );
                let after = old.start + count;
                if after < self.list.item_count() {
                    self.list.remeasure_items(after..after + 1);
                }
            }
            RowChange::Replaced { range } => {
                {
                    let mut prepared = self.shared.prepared.borrow_mut();
                    for seq in replaced_seqs {
                        prepared.remove(&seq);
                    }
                }
                let end = (range.end + 1).min(self.list.item_count());
                self.list.remeasure_items(range.start..end);
            }
            RowChange::Nothing => {}
        }
        if inserted_at_front {
            self.asked_older = false;
        } else {
            // Rows arrived at the end, or the list changed shape: whatever was asked has answered.
            self.asked_newer = false;
        }
        if own_send_at_end {
            self.scroll_to_latest();
        }
        self.note_first_unread();
        self.retarget_seen();
        resolve_quote_text(&self.shared);
        if announce {
            self.arm_announcement(cx);
        }
        self.refresh_jump(cx);
        cx.notify();
    }

    /// Opens the announcement batch's window: two seconds after the first message that arrived off
    /// the live edge, the batch is read out.
    fn arm_announcement(&mut self, cx: &mut Context<Self>) {
        let epoch = self.announce.epoch();
        let timer = cx.background_executor().timer(announce::BATCH_WINDOW);
        self.announce_timer = Some(cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |list, cx| {
                if list.announce.flush(epoch).is_some() {
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// What the announcement region last said (`None` before the first announcement), for tests
    /// and rigs.
    pub fn announcement(&self) -> Option<&crate::kit::Said> {
        self.announce.last()
    }

    /// When rows change above index `following`, and that row is the one the list is anchored on,
    /// keeps its current header and separator for now. Its neighbour may now say it continues a run,
    /// and removing a header from the row at the top of the viewport would move everything below it.
    /// `render` lets go once the row is out of view, when its height no longer matters.
    fn freeze_anchor_decor(&mut self, following: usize) {
        if self.list.logical_scroll_top().item_ix != following {
            return;
        }
        let rows = self.shared.rows.borrow();
        if let Some(row) = rows.get(following) {
            let decor: Decor = self.shared.decor_at(&rows, following);
            self.shared.frozen_decor.borrow_mut().insert(row.seq, decor);
        }
    }

    fn release_frozen_decor(&mut self) {
        let mut frozen = self.shared.frozen_decor.borrow_mut();
        if frozen.is_empty() {
            return;
        }
        let rows = self.shared.rows.borrow();
        frozen.retain(|seq, _| {
            let Some(ix) = rows.index_of(*seq) else {
                return false;
            };
            let out_of_view = self.list.item_is_above_viewport(ix) == Some(true)
                || self.list.item_is_below_viewport(ix) == Some(true);
            if out_of_view {
                self.list.remeasure_items(ix..ix + 1);
            }
            !out_of_view
        });
    }

    /// The inline players this list holds, drawn or not.
    pub fn players(&self) -> Vec<crate::player::AttachmentPlayer> {
        self.shared.list_players.players()
    }

    pub fn row_count(&self) -> usize {
        self.shared.rows.borrow().len()
    }

    /// Scrolls so `seq`'s row is at the top, `offset` pixels into it.
    pub fn scroll_to_seq(&self, seq: i64, offset: f32) {
        if let Some(ix) = self.shared.rows.borrow().index_of(seq) {
            self.list.set_follow_mode(FollowMode::Normal);
            self.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(offset),
            });
        }
    }

    pub fn scroll_to_latest(&self) {
        self.list.set_follow_mode(FollowMode::Tail);
    }

    pub fn is_following_tail(&self) -> bool {
        self.list.is_following_tail()
    }

    /// The pane was over the list and isn't now: the next frame says again whether the newest row
    /// is in view.
    pub fn report_again(&mut self, cx: &mut Context<Self>) {
        self.reported_at_newest = None;
        cx.notify();
    }

    /// Places the list for `CoreEvent::Landed`, once: the rows are already here. `Unread` puts the
    /// divider's row at the top, and a list with little below it stays at the newest, following.
    pub fn land(&mut self, landing: u64, at: &Landing, cx: &mut Context<Self>) {
        self.landing = Some(landing);
        self.reported_at_newest = None;
        self.landing_drawn = false;
        match at {
            Landing::Kept => {}
            Landing::Newest => self.scroll_to_latest(),
            Landing::Unread { after_seq } => {
                let item_ix = self.shared.rows.borrow().index_of(*after_seq);
                if let Some(item_ix) = item_ix {
                    self.list.scroll_to(ListOffset {
                        item_ix,
                        offset_in_item: px(0.),
                    });
                }
            }
            // The owner scrolls to a jump's message. A reload of the rows under it (a gap while
            // it loaded) leaves the list at the newest, and lands on the message again.
            Landing::Message { message_id } => {
                let seq = self
                    .shared
                    .rows
                    .borrow()
                    .iter()
                    .find(|row| row.id.as_ref() == Some(message_id))
                    .map(|row| row.seq);
                if let Some(seq) = seq
                    && (self.reset_undrawn
                        || !self.painted_blocks().iter().any(|(on, _)| *on == seq))
                {
                    self.scroll_to_seq(seq, 0.);
                }
            }
        }
        self.refresh_jump(cx);
        cx.notify();
    }

    pub fn selection(&self) -> Option<Selection> {
        self.shared.selection.get()
    }

    pub fn set_selection(&mut self, selection: Option<Selection>, cx: &mut Context<Self>) {
        let selection = selection.map(|selection| self.widen_out_of_links(selection));
        self.shared.selection.set(selection);
        let held = selection.map(|selection| selection.seq_range());
        if held != self.held {
            self.held = held;
            cx.emit(MessageListEvent::HoldRows(held));
        }
        cx.notify();
    }

    /// A selection end inside a relabelled link (drawn by a label other than its written text)
    /// widens to the link's end away from the other end, so the link is one unit: a drag from
    /// inside it takes it all, and a key step into it crosses it. Highlight and copy then agree.
    fn widen_out_of_links(&self, selection: Selection) -> Selection {
        let rows = self.shared.rows.borrow();
        let widen = |pos: Pos, to_end: bool| {
            let Some(row) = rows.by_seq(pos.seq).cloned() else {
                return pos;
            };
            match self.shared.prepared_for(&row).text.map.atomic_at(pos.byte) {
                Some(link) => Pos {
                    seq: pos.seq,
                    byte: if to_end { link.end } else { link.start },
                },
                None => pos,
            }
        };
        if selection.is_empty() {
            let at = widen(selection.cursor, false);
            return Selection {
                anchor: at,
                cursor: at,
            };
        }
        let forward = selection.anchor <= selection.cursor;
        Selection {
            anchor: widen(selection.anchor, !forward),
            cursor: widen(selection.cursor, forward),
        }
    }

    pub fn selected_text(&self) -> String {
        self.shared
            .selection
            .get()
            .map_or_else(String::new, |selection| {
                selection::copy_text(&self.shared.rows.borrow(), selection)
            })
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let selection = selection::select_all(&self.shared.rows.borrow());
        self.set_selection(selection, cx);
    }

    /// The text position for a window point: the painted block at that height, or the nearest.
    pub fn hit(&self, position: Point<Pixels>) -> Option<Pos> {
        let visible = self.shared.visible.borrow();
        let mut best = None;
        let mut best_distance = Pixels::MAX;
        for (key, block) in visible.iter() {
            let distance = if position.y < block.bounds.top() {
                block.bounds.top() - position.y
            } else if position.y >= block.bounds.bottom() {
                position.y - block.bounds.bottom()
            } else {
                px(0.)
            };
            if distance < best_distance {
                best = Some((key, block));
                best_distance = distance;
            }
        }
        let (&(seq, base), block) = best?;
        let byte = if position.y < block.bounds.top() {
            base
        } else if position.y >= block.bounds.bottom() {
            base + block.selectable
        } else {
            block.display_of(
                block
                    .layout
                    .index_for_position(position)
                    .unwrap_or_else(|closest| closest),
            )
        };
        Some(Pos { seq, byte })
    }

    /// Text blocks painted in the last frame, in order, with their bounds.
    pub fn painted_blocks(&self) -> Vec<(i64, Bounds<Pixels>)> {
        self.shared
            .visible
            .borrow()
            .iter()
            .map(|((seq, _), block)| (*seq, block.bounds))
            .collect()
    }

    /// Where a byte of a painted row is, plus half a line, so the point lands on the glyphs.
    pub fn point_of(&self, pos: Pos) -> Option<Point<Pixels>> {
        let visible = self.shared.visible.borrow();
        let (_, block) = visible
            .range((pos.seq, 0)..=(pos.seq, pos.byte))
            .next_back()?;
        let index = block.index_of(pos.byte);
        let line = block.layout.line_height();
        let mut position = block.layout.position_for_index(index)?;
        // At a soft wrap the index is drawn at the start of the next line, not past the end of
        // this one, where nothing is under the point.
        let on_glyph = |at: Point<Pixels>| {
            block
                .layout
                .index_for_position(point(at.x + px(1.), at.y + line / 2.))
                .ok()
        };
        if on_glyph(position) != Some(index) {
            let next = point(block.bounds.left(), position.y + line);
            if on_glyph(next) == Some(index) {
                position = next;
            }
        }
        Some(point(position.x + px(1.), position.y + line / 2.))
    }

    /// How many animated images have painted since the list opened. The rigs use this.
    pub fn animated_paints(&self) -> u64 {
        self.shared.animated_paints.get()
    }

    /// Bytes each image cache holds, and how many images the larger one has evicted.
    pub fn image_cache_stats(&self, cx: &App) -> (usize, usize, usize) {
        let images = self.shared.media.images.read(cx);
        (
            images.bytes(),
            self.shared.media.small.read(cx).bytes(),
            images.evicted,
        )
    }

    fn clamped_pointer(&self) -> Point<Pixels> {
        let viewport = self.list.viewport_bounds();
        point(
            self.pointer.x,
            self.pointer
                .y
                .clamp(viewport.top(), viewport.bottom() - px(1.)),
        )
    }

    fn update_drag(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.hit(self.clamped_pointer()) else {
            return;
        };
        let (Some(drag), Some(row)) = (
            self.drag,
            self.shared.rows.borrow().by_seq(hit.seq).cloned(),
        ) else {
            return;
        };
        self.set_selection(Some(drag.to(&row, hit)), cx);
        self.caret = Some(hit);
    }

    fn on_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A pointer press focuses the list, as it always did, so its shortcuts work wherever the
        // pressed row scrolls to. Rows take focus from the keyboard.
        window.focus(&self.focus, cx);
        self.pointer = event.position;
        self.pressed_at = event.position;
        self.moved = false;
        self.goal_x = None;
        let Some(hit) = self.hit(event.position) else {
            self.set_selection(None, cx);
            return;
        };
        let Some(row) = self.shared.rows.borrow().by_seq(hit.seq).cloned() else {
            return;
        };
        let existing = self.shared.selection.get();
        let drag = match existing {
            Some(selection) if event.modifiers.shift => UnitDrag {
                unit: Unit::Char,
                first: (selection.anchor, selection.anchor),
            },
            _ => UnitDrag::start(Unit::from_click_count(event.click_count), &row, hit.byte),
        };
        self.drag = Some(drag);
        self.caret = Some(hit);
        let selection = if event.modifiers.shift {
            drag.to(&row, hit)
        } else {
            Selection {
                anchor: drag.first.0,
                cursor: drag.first.1,
            }
        };
        self.set_selection(Some(selection), cx);
        self.dragging = true;
    }

    fn on_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        let offset = event.position - self.pressed_at;
        self.moved |= offset.x.abs() > DRAG_THRESHOLD || offset.y.abs() > DRAG_THRESHOLD;
        self.pointer = event.position;
        if !self.moved {
            return;
        }
        self.update_drag(cx);
        let delta = AutoScroll::compute_delta(event.position.y, self.list.viewport_bounds());
        self.auto.set(delta, cx, |delta, view: &mut Self, cx| {
            view.list.scroll_by(delta);
            view.update_drag(cx);
            cx.notify();
        });
        cx.notify();
    }

    fn on_release(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        self.dragging = false;
        self.pointer = event.position;
        self.auto.stop();
        // A click on a link or a mention is the words' own (`MessageText`'s `on_link`).
        if self.moved {
            self.update_drag(cx);
        }
        if self
            .shared
            .selection
            .get()
            .is_some_and(|selection| selection.is_empty())
        {
            self.set_selection(None, cx);
        }
        // As a terminal does: a mouse selection is what a middle click pastes elsewhere. Never
        // empty, so a plain click leaves the last one alone.
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            let text = self.selected_text();
            if !text.is_empty() {
                cx.write_to_primary(ClipboardItem::new_string(text));
            }
        }
        cx.notify();
    }

    /// Where keyboard extension starts: the selection's moving end, else the last press, else the
    /// last text on screen.
    fn keyboard_cursor(&self) -> Option<Pos> {
        if let Some(selection) = self.shared.selection.get() {
            return Some(selection.cursor);
        }
        if self.caret.is_some() {
            return self.caret;
        }
        let visible = self.shared.visible.borrow();
        let ((seq, base), block) = visible.iter().next_back()?;
        Some(Pos {
            seq: *seq,
            byte: base + block.selectable,
        })
    }

    fn extend_to(&mut self, target: Pos, cx: &mut Context<Self>) {
        let anchor = self
            .shared
            .selection
            .get()
            .map_or_else(|| self.keyboard_cursor().unwrap_or(target), |s| s.anchor);
        self.caret = Some(target);
        let selection = Selection {
            anchor,
            cursor: target,
        };
        self.set_selection((!selection.is_empty()).then_some(selection), cx);
        if let Some(ix) = self.shared.rows.borrow().index_of(target.seq) {
            self.list.scroll_to_reveal_item(ix);
        }
    }

    fn extend(&mut self, motion: Motion, cx: &mut Context<Self>) {
        let Some(cursor) = self.keyboard_cursor() else {
            return;
        };
        self.goal_x = None;
        let target = selection::step(&self.shared.rows.borrow(), cursor, motion);
        self.extend_to(target, cx);
    }

    /// One wrapped line up or down, using the painted layout. A row that isn't painted has no lines
    /// to go by, so the step falls back to its logical line.
    fn extend_vertically(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(cursor) = self.keyboard_cursor() else {
            return;
        };
        let target = self.vertical_target(cursor, down).unwrap_or_else(|| {
            let rows = self.shared.rows.borrow();
            let edge = if down {
                Motion::LineEnd
            } else {
                Motion::LineStart
            };
            let at_edge = selection::step(&rows, cursor, edge);
            let across = if down {
                Motion::NextChar
            } else {
                Motion::PreviousChar
            };
            selection::step(&rows, at_edge, across)
        });
        self.extend_to(target, cx);
    }

    fn vertical_target(&mut self, cursor: Pos, down: bool) -> Option<Pos> {
        let visible = self.shared.visible.borrow();
        let (&key, block) = visible
            .range((cursor.seq, 0)..=(cursor.seq, cursor.byte))
            .next_back()?;
        let local = block.index_of(cursor.byte);
        let at = block.layout.position_for_index(local)?;
        let line = block.layout.line_height();
        let goal = self.goal_x.get_or_insert(at.x);
        let goal_x = *goal;
        let y = if down {
            at.y + line * 1.5
        } else {
            at.y - line * 0.5
        };
        if y >= block.bounds.top() && y < block.bounds.bottom() {
            let index = block
                .layout
                .index_for_position(point(goal_x, y))
                .unwrap_or_else(|closest| closest);
            return Some(Pos {
                seq: cursor.seq,
                byte: block.display_of(index),
            });
        }
        let next = if down {
            visible
                .range((std::ops::Bound::Excluded(key), std::ops::Bound::Unbounded))
                .find(|(_, block)| block.selectable > 0)
        } else {
            visible
                .range(..key)
                .rev()
                .find(|(_, block)| block.selectable > 0)
        };
        let (&next_key, next_block) = next?;
        let y = if down {
            next_block.bounds.top() + line * 0.5
        } else {
            next_block.bounds.bottom() - line * 0.5
        };
        let index = next_block
            .layout
            .index_for_position(point(goal_x, y))
            .unwrap_or_else(|closest| closest);
        Some(Pos {
            seq: next_key.0,
            byte: next_block.display_of(index),
        })
    }

    /// What's decided by what the last frame showed.
    fn after_paint(&mut self, cx: &mut Context<Self>) {
        // The width is known only once laid out: a first frame at a phone's width redraws as one.
        let width = f32::from(self.list.viewport_bounds().size.width);
        if (width > 0. && width < PHONE_WIDTH) != self.shared.phone.get() {
            cx.notify();
        }
        // Here rather than in the scroll handler, which only hears the wheel: not a scrollbar drag,
        // a drag's auto-scroll or `scroll_to`.
        if self.list.logical_scroll_top().item_ix >= LOAD_OLDER_WITHIN {
            self.asked_older = false;
        } else if !self.asked_older {
            self.asked_older = true;
            cx.emit(MessageListEvent::LoadOlder);
        }
        if self.detached && !self.asked_newer {
            let count = self.list.item_count();
            let near_end = count == 0
                || self
                    .list
                    .item_is_below_viewport(count.saturating_sub(LOAD_OLDER_WITHIN))
                    == Some(false);
            if near_end {
                self.asked_newer = true;
                cx.emit(MessageListEvent::LoadNewer);
            }
        }
        // Not from a frame drawn before the landing, whose callback may run after it.
        if let Some(landing) = self.landing.filter(|_| self.landing_drawn)
            && self.status == ListStatus::Ready
        {
            let at = !self.detached && !self.away_from_bottom();
            if self.reported_at_newest != Some(at) {
                self.reported_at_newest = Some(at);
                cx.emit(MessageListEvent::AtNewest { landing, at });
            }
        }
        self.update_unread_bar(cx);
        self.arm_animation(cx);
    }

    /// Arms one timer for the next frame any animated image needs, replacing the last. With nothing
    /// animated in view, nothing runs and the list stays idle.
    fn arm_animation(&mut self, cx: &mut Context<Self>) {
        let Some(wait) = self.shared.next_animation_frame.take() else {
            self.animation_timer = None;
            return;
        };
        let wait = wait.max(SHORTEST_ANIMATION_WAKE);
        let timer = cx.background_executor().timer(wait);
        self.animation_timer = Some(cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |_, cx| cx.notify()).ok();
        }));
    }
}

/// The kit's `JumpToLatest` while the reader is away from the newest message (scrolled up, or the
/// rows stop short of it), with the count of new messages that came meanwhile. A press jumps
/// (`MessageList::jump_to_latest`). A `ChatPane` places it (`ChatPane::jump`); the owner draws
/// again on `MessageListEvent::JumpChanged`.
pub fn jump_control(list: &Entity<MessageList>, cx: &App) -> Option<JumpToLatest> {
    let new_count = list.read(cx).jump_state()?;
    let list = list.downgrade();
    Some(
        JumpToLatest::new("jump-to-present", move |_, cx| {
            if let Some(list) = list.upgrade() {
                list.update(cx, |list, cx| list.jump_to_latest(cx));
            }
        })
        .new_count(new_count),
    )
}

impl Render for MessageList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.shared.visible.borrow_mut().clear();
        {
            let drawn = std::mem::take(&mut *self.shared.drawn.borrow_mut());
            *self.shared.last_drawn.borrow_mut() = drawn;
        }
        // A row the keyboard focused, or a control in it, that is gone (deleted, or a reset): the
        // list takes focus, so its shortcuts still work. Last frame's tree still has the row.
        let reset = std::mem::take(&mut self.refocus_after_reset);
        let focused_row_gone = {
            let rows = self.shared.rows.borrow();
            self.shared.row_focus.borrow().iter().any(|(seq, handle)| {
                (reset || rows.by_seq(*seq).is_none()) && handle.contains_focused(window, cx)
            })
        };
        if focused_row_gone {
            window.focus(&self.focus, cx);
        }
        let full_screen = self
            .shared
            .list_players
            .full_screen_row(self.shared.rows.borrow().iter().map(|row| row.as_ref()), cx);
        if let Some(seq) = full_screen {
            self.shared.roving.set(Some(seq));
        }
        self.sync_focusable_row(cx);
        self.shared.stop.set(self.tab_stop());
        self.shared.list_players.next_frame();
        self.release_frozen_decor();
        let sem = cx.sem();
        let (ground, ink) = (sem.role.ground, sem.role.text);

        let root = div()
            .id("message-list")
            .test_support()
            .role(Role::List)
            .aria_label("Messages")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(ground)
            .text_color(ink)
            .font_family(self.shared.fonts.body.clone());

        if self.status == ListStatus::Loading {
            return root
                .pt(px(16.))
                .overflow_hidden()
                .children((0..SKELETON_ROWS).map(render_skeleton));
        }
        if self.shared.rows.borrow().is_empty() {
            if let ListStatus::Failed(failure) = self.status {
                let weak = cx.entity().downgrade();
                let retry = move |_: &mut Window, cx: &mut App| {
                    weak.update(cx, |_, cx| cx.emit(MessageListEvent::RetryLoad))
                        .ok();
                };
                return root.child(render_failure(failure, self.direct_message, retry));
            }
            return root.child(render_empty());
        }

        self.landing_drawn = true;
        self.reset_undrawn = false;
        let width = f32::from(self.list.viewport_bounds().size.width);
        self.shared.phone.set(width > 0. && width < PHONE_WIDTH);
        // The editor grows as it's typed in; its row is measured afresh each frame.
        if let Some(seq) = self.editing_seq() {
            self.remeasure_seq(seq);
        }
        let menu_row = self
            .menu
            .and_then(|(seq, at)| Some((self.shared.rows.borrow().by_seq(seq)?.clone(), at)));
        let menu = menu_row.map(|(row, at)| {
            // The kit Sheet is a window-level modal and picks a bottom sheet by the window's
            // width, so the list matches it: a narrow list in a wide window gets the pointer
            // menu instead.
            let phone =
                self.shared.phone.get() && window.viewport_size().width < px(BREAKPOINT_PHONE);
            if phone {
                render_sheet(&self.shared, &row, cx).into_any_element()
            } else {
                render_menu(&self.shared, &row, at, cx).into_any_element()
            }
        });
        let remove_dialog = self.render_remove_dialog(cx);
        let delete_thread_dialog = self.render_delete_thread_dialog(cx);
        let shared = self.shared.clone();
        let rows = list(self.list.clone(), move |ix, window, cx| {
            render_row(&shared, ix, window, cx)
        })
        .pb(self.bottom_room)
        .size_full();
        let entity = cx.entity();
        root.on_action(cx.listener(|view, _: &CopySelection, _, cx| view.copy(cx)))
            .on_action(cx.listener(|view, _: &SelectAll, _, cx| view.select_all(cx)))
            .on_action(cx.listener(|view, _: &ClearSelection, window, cx| view.escape(window, cx)))
            .on_action(
                cx.listener(|view, _: &ExtendLeft, _, cx| view.extend(Motion::PreviousChar, cx)),
            )
            .on_action(
                cx.listener(|view, _: &ExtendRight, _, cx| view.extend(Motion::NextChar, cx)),
            )
            .on_action(
                cx.listener(|view, _: &ExtendWordLeft, _, cx| {
                    view.extend(Motion::PreviousWord, cx)
                }),
            )
            .on_action(
                cx.listener(|view, _: &ExtendWordRight, _, cx| view.extend(Motion::NextWord, cx)),
            )
            .on_action(
                cx.listener(|view, _: &ExtendLineStart, _, cx| view.extend(Motion::LineStart, cx)),
            )
            .on_action(
                cx.listener(|view, _: &ExtendLineEnd, _, cx| view.extend(Motion::LineEnd, cx)),
            )
            .on_action(
                cx.listener(|view, _: &ExtendToStart, _, cx| view.extend(Motion::FirstRow, cx)),
            )
            .on_action(cx.listener(|view, _: &ExtendToEnd, _, cx| view.extend(Motion::LastRow, cx)))
            .on_action(cx.listener(|view, _: &ExtendUp, _, cx| view.extend_vertically(false, cx)))
            .on_action(cx.listener(|view, _: &ExtendDown, _, cx| view.extend_vertically(true, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, window, cx| {
                    view.on_press(event, window, cx);
                }),
            )
            .child(rows)
            // Window-level, because a drag has to keep working outside the list's bounds. Painted
            // after the rows, so `after_paint` sees what they asked of the animation clock.
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, cx| {
                        let on_move = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase.bubble() {
                                on_move.update(cx, |view, cx| view.on_move(event, cx));
                            }
                        });
                        let on_up = entity.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase.bubble() {
                                on_up.update(cx, |view, cx| view.on_release(event, cx));
                            }
                        });
                        let after = entity.clone();
                        cx.defer(move |cx| after.update(cx, |view, cx| view.after_paint(cx)));
                        // A control in a row that had focus and went (a reaction taken back, a
                        // Load card): once its handle is dropped the window has no focus. Give it
                        // to that row, or to the list.
                        let lost = entity.clone();
                        window.defer(cx, move |window, cx| {
                            lost.update(cx, |view, cx| view.recover_focus(window, cx));
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
            .children(
                self.loading_older
                    .then(|| loading_page(Page::Older, self.unread_bar)),
            )
            .children(self.loading_newer.then(|| loading_page(Page::Newer, false)))
            .when(self.scrollbar, |root| root.vertical_scrollbar(&self.list))
            .children(self.render_unread_bar(cx))
            .children(menu)
            .children(remove_dialog)
            .children(delete_thread_dialog)
            // The polite region new messages are read from. A fresh node per announcement (the
            // sequence number), so the same words twice are read twice.
            .children(self.announce.last().map(|said| {
                live_node(
                    ("message-announcement", said.seq),
                    said.text.clone(),
                    Live::Polite,
                )
            }))
    }
}
