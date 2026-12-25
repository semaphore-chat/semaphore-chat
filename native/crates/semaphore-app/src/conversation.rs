//! The middle column for a text conversation: core's rows in the message list, and the composer.
//!
//! Core sends rows as `ListOp`s for the conversation on screen. The pane hands them to the list, keeps
//! a mirror for what the list doesn't expose (the reply quotes it draws and the rig's checks), and
//! answers what the list and composer ask by calling core. Core decides where the list lands and
//! when messages are read (`CoreEvent::Landed`, `Core::set_at_newest`).
//!
//! W1's message features live in two children: `actions` (edit in place, delete, pins, reactions
//! and the emoji picker, links and jumps, the error notice) and `side` (the pins and search panels
//! and the thread pane, in the shell's side panel). The pane asks the app for what it can't do
//! itself with a [`PaneEvent`]: show a side panel, go to another channel, the header's pin count.

mod actions;
#[cfg(test)]
pub(crate) use actions::PickFor;
mod media;
#[cfg(test)]
pub(crate) mod reopen_tests;
mod seen;
mod side;

use crate::files::AppMedia;
use crate::runtime::Exec;
use gpui_kit::accesskit::Live;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::commands::messages::{OpenFailure, open_failure};
use semaphore_core::composer::{PostRefusal, post_refusal};
pub use semaphore_core::model::mime_for;
use semaphore_core::model::{AttachmentView, FileBody, OutgoingFile};
use semaphore_core::model::{
    ChannelModeration, ChannelPermissions, ChannelRow, Conversation, ListOp, MentionCandidate,
    MessageRow, SessionState, ViewKey,
};
use semaphore_core::{ConnectionState, Core, CoreError, CoreEvent};
use semaphore_ui::composer::{Availability, Composer, ComposerConfig, DraftStore, MentionSource};
use semaphore_ui::kit::{ChatPane, Speaker, TypingLine, WidthRange, on_core_event};
use semaphore_ui::messages::{
    ListData, ListOptions, ListPermissions, ListStatus, MessageList, ReplyPreview, TimeFormat,
    jump_control,
};
use semaphore_ui::panel::PanelClock;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What the app does with a clicked attachment: the image viewer, or Save as; or, for a file the
/// inline player can't play, the OS's default app. For the viewer it gets the pictures of the
/// pressed attachment's message and the pressed one's place among them; otherwise one file and 0.
pub type OpenAttachment = Rc<dyn Fn(Vec<AttachmentView>, usize, OpenHow, &mut Window, &mut App)>;

// What the web does with Escape inside a conversation, one thing per press: close the docked side
// panel if one is open, else mark the conversation read. Bound in the context the pane's root
// element carries (`ConversationPane`), so every dialog, menu, the search field, the composer's
// own Escape and the list's take the key first, and the key reaches this only while nothing of
// theirs handled it.
actions!(conversation, [EscapePane]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenHow {
    View,
    Externally,
}

/// The server this session is on, for telling its message links from the rest.
pub type ServerUrl = Rc<dyn Fn() -> Option<String>>;

/// Why the shell isn't drawing the pane, which decides what choosing its conversation again does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hidden {
    /// Another screen is over it (settings, a call, the channel list on a phone): the reading
    /// place is kept.
    Covered,
    /// It is gone from the screen: coming back is a new visit.
    Left,
}

/// How an open asks core for a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    /// Chosen by the reader: core keeps the place, or lands at the first unread, else the newest.
    Visit,
    /// Core already opened it, at a message: its rows are sent again.
    Jumped,
}

/// What the pane asks of the app.
#[derive(Clone)]
pub enum PaneEvent {
    /// Show this in the shell's side panel, or close it. `over_chat` marks a thread, which fills
    /// the conversation as a cover on a phone instead of a drawer.
    SidePanel {
        panel: Option<AnyView>,
        over_chat: bool,
    },
    /// Go to a channel: a jump or a link to a message elsewhere. Core has already opened it there.
    Navigate {
        community_id: String,
        channel_id: String,
    },
    /// Go to a DM: a jump or a link to a message in one. Core has already opened it there.
    OpenDm { dm_id: String },
    /// The header's pin badge.
    PinnedCount(u32),
    /// An author or a mention was clicked: their profile.
    OpenProfile { user_id: String },
    /// GIFs wait for consent (pictures from other sites are off) and the picker's "Allow" was
    /// pressed: save the switch on (`AppRoot::media_set_third_party`).
    EnableThirdPartyMedia,
    /// The pins or search panel closed by the user's hand: focus goes back to what opened it,
    /// the channel header's More.
    FocusOpener,
    /// An emoji was picked from the picker: this account's "Recently used" now, to be kept.
    RecentEmoji(Vec<String>),
}

/// Which of the pane's lists something happened in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// The conversation's own list.
    Main,
    /// The thread pane's one list: the parent at row 0, then the replies.
    Thread,
}

/// The web sends `typingStart` at most this often while keys keep coming.
const TYPING_EVERY: Duration = Duration::from_secs(3);

/// The web's `TYPING_IDLE_MS`: keys stopping this long sends "stopped typing".
const TYPING_IDLE: Duration = Duration::from_secs(5);

/// `Core::mention_candidates` for the community on screen, or `Core::dm_mention_candidates` for a
/// DM or group DM. The composer asks with the query alone and keeps the candidates whose trigger
/// matches, so for a community this asks for both kinds.
struct CoreMentions {
    core: Arc<Core>,
    community_id: RefCell<Option<String>>,
    /// The channel on screen: people who can't see it aren't suggested.
    channel_id: RefCell<Option<String>>,
    dm_id: RefCell<Option<String>>,
}

impl MentionSource for CoreMentions {
    fn candidates(&self, query: &str) -> Vec<MentionCandidate> {
        if let Some(dm_id) = self.dm_id.borrow().clone() {
            return self.core.dm_mention_candidates(dm_id, query.to_owned());
        }
        let Some(community_id) = self.community_id.borrow().clone() else {
            return Vec::new();
        };
        let mut candidates = match self.channel_id.borrow().clone() {
            Some(channel_id) => self.core.channel_mention_candidates(
                community_id.clone(),
                channel_id,
                query.to_owned(),
            ),
            None => self
                .core
                .mention_candidates(community_id.clone(), query.to_owned()),
        };
        candidates.extend(
            self.core
                .mention_candidates(community_id, format!("#{query}")),
        );
        candidates
    }

    fn max_message_length(&self) -> u32 {
        self.core.max_message_length()
    }
}

pub struct ConversationPane {
    core: Arc<Core>,
    exec: Exec,
    time: TimeFormat,
    /// Core's clock, which a timeout's end is told in (`with_clock`); the system's without one.
    clock: Option<Arc<dyn semaphore_core::platform::Clock>>,
    scrollbar: bool,
    window: AnyWindowHandle,
    conversation: Option<Conversation>,
    community_id: Option<String>,
    channel: Option<ChannelRow>,
    /// The DM's composer placeholder ("Message @Ava"), once its row is known.
    dm_placeholder: Option<String>,
    list: Option<Entity<MessageList>>,
    /// The community's role colours (`Core::author_colours`), read once per `RoleStyles` event
    /// and handed to every list and panel.
    author_colours: HashMap<String, String>,
    composer: Option<Entity<Composer>>,
    drafts: Entity<DraftStore>,
    mentions: Rc<CoreMentions>,
    /// The rows as core sent them, in list order.
    rows: Vec<MessageRow>,
    replies: HashMap<i64, ReplyPreview>,
    last_typing: Option<Instant>,
    /// Sends "stopped typing" once [`TYPING_IDLE`] passes with no keystroke; `None` when none is
    /// counting.
    typing_idle: Option<Task<()>>,
    /// Where "typing" goes: core's socket, or a rig counting the signals.
    typing_out: Rc<dyn Fn(Conversation, bool)>,
    /// [`Self::hide`]: the shell isn't drawing the pane.
    hidden: Option<Hidden>,
    /// A phone's thread, search or pins is over the whole conversation: nothing in it is seen.
    covered: bool,
    /// The number of the last `CoreEvent::Landed` for the conversation on screen.
    landing: u64,
    media: Rc<AppMedia>,
    /// Inline audio and video players for every list, or `None` (the app built without them).
    players: Option<semaphore_ui::player::Players>,
    /// The app opens an attachment: the image viewer, or Save as.
    open_attachment: OpenAttachment,
    list_subscription: Option<Subscription>,
    server_url: ServerUrl,
    /// What "5 minutes ago" in the panels is measured from: the rows' clock.
    panel_clock: PanelClock,
    /// What this user may do to others' messages in the channel on screen.
    moderation: ChannelModeration,
    pinned_count: Option<u32>,
    pub(crate) thread: Option<side::ThreadView>,
    pub(crate) side: Option<side::Side>,
    /// A search result being jumped to that opens a thread: the thread remembers it, so closing
    /// it gives the result focus back.
    pub(crate) from_result: Option<String>,
    pub(crate) editing: Option<actions::Editing>,
    pub(crate) picker: Option<actions::OpenPicker>,
    /// The account's recent picks, newest first; the root keeps them (`PaneEvent::RecentEmoji`).
    pub(crate) recent_emoji: Vec<String>,
    /// WP: what "Seen by" last asked core for (`seen.rs`).
    pub(crate) seen: seen::SeenAsk,
    /// WM: the open GIF picker, and whether the server offers GIFs (the root says).
    pub(crate) gif: Option<media::GifHost>,
    /// The zoom the pickers' anchors were taken at (`zoom::changed`).
    zoom: Option<f32>,
    pub(crate) gifs_enabled: bool,
    /// The reaction whose tooltip shows: its list, message and emoji.
    hovered_reaction: Option<(Which, String, String)>,
    /// The last thing the server refused, in its words, until dismissed.
    notice: Option<String>,
    /// A message to scroll to and tint once its rows arrive: its conversation and id.
    flash: Option<(Conversation, String)>,
    /// Takes the tint away again.
    flash_timer: Option<Task<()>>,
    /// What a screen reader hears about the shortcuts (`Marked as read`), as the web's
    /// `ShortcutsProvider` says it.
    announce: Speaker,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PaneEvent> for ConversationPane {}

impl ConversationPane {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: Arc<Core>,
        exec: Exec,
        time: TimeFormat,
        scrollbar: bool,
        media: Rc<AppMedia>,
        players: Option<semaphore_ui::player::Players>,
        open_attachment: OpenAttachment,
        server_url: ServerUrl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        on_core_event(cx.entity().downgrade(), Self::on_core, cx);
        // Core takes an app as focused until told otherwise, and marks only then.
        core.set_focused(window.is_window_active());
        let panel_clock = time.now;
        let typing_core = core.clone();
        let typing_exec = exec.clone();
        let typing_out: Rc<dyn Fn(Conversation, bool)> = Rc::new(move |conversation, started| {
            let core = typing_core.clone();
            typing_exec.fire(async move {
                let _ = core.send_typing(conversation, started).await;
            });
        });
        Self {
            mentions: Rc::new(CoreMentions {
                core: core.clone(),
                community_id: RefCell::new(None),
                channel_id: RefCell::new(None),
                dm_id: RefCell::new(None),
            }),
            core,
            exec,
            time,
            clock: None,
            scrollbar,
            window: window.window_handle(),
            conversation: None,
            community_id: None,
            channel: None,
            dm_placeholder: None,
            author_colours: HashMap::new(),
            list: None,
            composer: None,
            drafts: cx.new(|_| DraftStore::default()),
            rows: Vec::new(),
            replies: HashMap::new(),
            last_typing: None,
            typing_idle: None,
            typing_out,
            hidden: None,
            covered: false,
            landing: 0,
            media,
            players,
            open_attachment,
            list_subscription: None,
            server_url,
            panel_clock,
            moderation: ChannelModeration::default(),
            pinned_count: None,
            thread: None,
            side: None,
            from_result: None,
            editing: None,
            picker: None,
            recent_emoji: Vec::new(),
            seen: seen::SeenAsk::default(),
            gif: None,
            zoom: None,
            gifs_enabled: false,
            hovered_reaction: None,
            notice: None,
            flash: None,
            flash_timer: None,
            announce: Speaker::default(),
            _subscriptions: Vec::new(),
        }
    }

    pub fn conversation(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    /// The rows on screen, as core sent them.
    pub fn rows(&self) -> &[MessageRow] {
        &self.rows
    }

    pub fn list(&self) -> Option<&Entity<MessageList>> {
        self.list.as_ref()
    }

    pub fn composer(&self) -> Option<&Entity<Composer>> {
        self.composer.as_ref()
    }

    /// The instance's upload limit (`ServerInfo::max_file_bytes`), for the composers it builds;
    /// `None` when the server sent none, so they keep the web's 10 MB (`MAX_FILE_BYTES`).
    fn max_file_bytes(&self) -> Option<u64> {
        self.core.server_info().and_then(|info| info.max_file_bytes)
    }

    fn attachment_type_caps(&self) -> Option<semaphore_core::model::AttachmentTypeCaps> {
        self.core
            .server_info()
            .and_then(|info| info.attachment_type_caps)
    }

    /// Keyboard focus to the composer, for a conversation the shell just landed on or re-selected.
    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(composer) = &self.composer {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
    }

    pub fn set_focused(&mut self, focused: bool, _: &mut Context<Self>) {
        if !focused && let Some(conversation) = self.conversation.clone() {
            // The window went to the background: no one can keep typing here.
            self.stop_typing_for(conversation);
        }
    }

    /// A keystroke in the conversation's own composer: a start at most every [`TYPING_EVERY`], and
    /// the idle countdown restarted whether or not this one sent a start.
    fn typed(&mut self, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation.clone() else {
            return;
        };
        let now = Instant::now();
        if !self
            .last_typing
            .is_some_and(|last| now.duration_since(last) < TYPING_EVERY)
        {
            self.last_typing = Some(now);
            (self.typing_out)(conversation.clone(), true);
        }
        self.typing_idle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING_IDLE).await;
            this.update(cx, |this, _| this.stop_typing_for(conversation))
                .ok();
        }));
    }

    /// Sends "stopped typing" once, if a start is outstanding, and ends the idle countdown.
    fn stop_typing_for(&mut self, conversation: Conversation) {
        self.typing_idle = None;
        if self.last_typing.take().is_none() {
            return;
        }
        (self.typing_out)(conversation, false);
    }

    /// The shell isn't drawing the pane: core has its conversation covered or left, and nothing
    /// is marked read until [`Self::show`] again. Called on every draw, so it acts on a change
    /// only: covered can turn into left, never back.
    pub fn hide(&mut self, to: Hidden, _: &mut Context<Self>) {
        let Some(conversation) = self.conversation.clone() else {
            return;
        };
        if self.hidden == Some(to) || self.hidden == Some(Hidden::Left) {
            return;
        }
        self.hidden = Some(to);
        self.stop_typing_for(conversation.clone());
        match to {
            Hidden::Covered => self.core.cover_conversation(conversation),
            Hidden::Left => self.core.close_conversation(conversation),
        }
    }

    /// Shows `conversation`, or keeps showing it with this channel row's permissions.
    pub fn show(
        &mut self,
        conversation: Conversation,
        community_id: Option<String>,
        channel: Option<ChannelRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.conversation.as_ref() != Some(&conversation);
        let for_thread = conversation.clone();
        let dm_id = match &conversation {
            Conversation::DirectMessage { id } => Some(id.clone()),
            _ => None,
        };
        let hidden = self.hidden.take();
        let permissions_changed = self.channel.as_ref().map(|row| &row.permissions)
            != channel.as_ref().map(|row| &row.permissions)
            || self.channel.as_ref().map(|row| row.slowmode_seconds)
                != channel.as_ref().map(|row| row.slowmode_seconds);
        let community_changed = self.community_id != community_id;
        self.channel = channel;
        *self.mentions.community_id.borrow_mut() = community_id.clone();
        *self.mentions.channel_id.borrow_mut() = self.channel.as_ref().map(|row| row.id.clone());
        *self.mentions.dm_id.borrow_mut() = dm_id;
        *self.media.community.borrow_mut() = community_id.clone();
        self.community_id = community_id;
        if community_changed {
            self.read_author_colours(cx);
        }
        if changed {
            // Leaving the conversation on screen: its readers stop seeing "typing" at once.
            if let Some(left) = self.conversation.clone() {
                self.stop_typing_for(left);
            }
            self.open(conversation, window, cx);
        } else {
            match hidden {
                // Underneath all along: the same list, where it was.
                Some(Hidden::Covered) => self.reopen(conversation.clone(), Open::Visit, window, cx),
                Some(Hidden::Left) => self.open(conversation.clone(), window, cx),
                None => {}
            }
            if permissions_changed {
                self.apply_availability(window, cx);
                self.apply_permissions(cx);
            }
        }
        // A thread opened here takes the channel's name once its row is known.
        self.refresh_thread_channel(&for_thread, cx);
        // The composer outlives the conversation: it takes this one's name ("Message #random").
        let placeholder = self.placeholder();
        if let Some(composer) = &self.composer {
            composer.update(cx, |composer, cx| {
                composer.set_placeholder(placeholder, window, cx)
            });
        }
    }

    /// The channel on screen, if a channel is.
    pub(crate) fn channel_id(&self) -> Option<String> {
        match &self.conversation {
            Some(Conversation::Channel { id }) => Some(id.clone()),
            _ => None,
        }
    }

    /// What the rows offer: posting and reacting from the channel's capabilities (open while they
    /// load, as the composer is: the server enforces them), the rest from its moderation roles.
    pub(crate) fn list_permissions(&self, which: Which) -> ListPermissions {
        let permissions = self
            .channel
            .as_ref()
            .and_then(|row| row.permissions.as_ref());
        let (post, react, thread_reply) = permissions.map_or((true, true, true), |p| {
            (
                p.post
                    && p.timed_out_until_ms
                        .is_none_or(|until| until <= self.now_ms()),
                p.react,
                p.thread_reply,
            )
        });
        let main = which == Which::Main;
        ListPermissions {
            reply: main && post,
            react,
            threads: main && thread_reply,
            pin: self.moderation.pin,
            unpin: self.moderation.unpin,
            remove_any: self.moderation.remove_any,
        }
    }

    /// Hands every list what it may offer now.
    pub(crate) fn apply_permissions(&mut self, cx: &mut Context<Self>) {
        for which in [Which::Main, Which::Thread] {
            let permissions = self.list_permissions(which);
            if let Some(list) = self.list_of(which) {
                list.update(cx, |list, cx| list.set_permissions(permissions, cx));
            }
        }
    }

    pub(crate) fn list_of(&self, which: Which) -> Option<Entity<MessageList>> {
        match which {
            Which::Main => self.list.clone(),
            Which::Thread => self.thread.as_ref().map(|thread| thread.list.clone()),
        }
    }

    /// The rows a list shows, as core sent them. The thread's list holds its parent at row 0.
    pub(crate) fn rows_of(&self, which: Which) -> &[MessageRow] {
        match (which, &self.thread) {
            (Which::Main, _) => &self.rows,
            (Which::Thread, Some(thread)) => &thread.rows,
            (Which::Thread, None) => &[],
        }
    }

    /// The conversation a list's paging and holds go to.
    fn conversation_of(&self, which: Which) -> Option<Conversation> {
        match which {
            Which::Main => self.conversation.clone(),
            Which::Thread => self
                .thread
                .as_ref()
                .map(|thread| thread.conversation.clone()),
        }
    }

    /// A message list over core's rows, as the conversation's own is made.
    pub(crate) fn new_list(
        &self,
        rows: Vec<MessageRow>,
        status: ListStatus,
        cx: &mut Context<Self>,
    ) -> Entity<MessageList> {
        let me_id = match self.core.session() {
            SessionState::SignedIn { me } => me.id,
            _ => String::new(),
        };
        let (time, scrollbar) = (self.time, self.scrollbar);
        let media: Rc<dyn semaphore_ui::messages::MediaSource> = self.media.clone();
        // The third-party media switch, as the preview fetcher has it (`media.rs`).
        let third_party = self.media.previews.allowed();
        let direct_message = matches!(
            self.conversation.as_ref(),
            Some(Conversation::DirectMessage { .. })
        );
        let author_colours = self.author_colours.clone();
        cx.new(|cx| {
            let mut list = MessageList::new(
                ListData {
                    me_id,
                    rows,
                    replies: HashMap::new(),
                    status,
                },
                media,
                ListOptions {
                    time,
                    scrollbar,
                    players: self.players.clone(),
                },
                cx,
            );
            list.set_direct_message(direct_message, cx);
            list.set_third_party_media(third_party, cx);
            list.set_author_colours(author_colours, cx);
            list
        })
    }

    fn read_author_colours(&mut self, cx: &mut Context<Self>) {
        self.author_colours = match &self.community_id {
            Some(community_id) => self.core.author_colours(community_id.clone()),
            None => HashMap::new(),
        };
        for which in [Which::Main, Which::Thread] {
            if let Some(list) = self.list_of(which) {
                let colours = self.author_colours.clone();
                list.update(cx, |list, cx| list.set_author_colours(colours, cx));
            }
        }
        self.colour_side(cx);
    }

    /// The divider from core's snapshot of where reading stopped when the conversation opened.
    fn refresh_unread(&mut self, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation.clone() else {
            return;
        };
        let marker = self.core.unread_marker(conversation);
        if let Some(list) = &self.list {
            list.update(cx, |list, cx| list.set_unread_marker(marker.as_ref(), cx));
        }
    }

    /// Reads the moderation roles for the channel on screen, and what they allow.
    fn refresh_moderation(&mut self, cx: &mut Context<Self>) {
        self.moderation = match self.channel_id() {
            Some(channel_id) => self.core.channel_moderation(channel_id).allowed,
            None => ChannelModeration::default(),
        };
        self.apply_permissions(cx);
        self.refresh_pins(cx);
    }

    fn open(&mut self, conversation: Conversation, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.conversation.replace(conversation.clone())
            && previous != conversation
        {
            self.core.close_conversation(previous);
        }
        let how = self.how(&conversation);
        if how == Open::Visit {
            // A jump whose message never came isn't waited for in another conversation.
            self.flash = None;
            // A new list: core may have it open already (a link), and this list needs its rows.
            self.core.close_conversation(conversation.clone());
        }
        self.rows.clear();
        self.replies.clear();
        self.editing = None;
        self.picker = None;
        self.hovered_reaction = None;
        self.pinned_count = None;
        // A thread belongs to the channel it was opened in, unless a jump opened it for this one.
        if self
            .thread
            .as_ref()
            .is_some_and(|thread| thread.in_conversation != conversation)
        {
            self.thread = None;
            self.sync_side(cx);
        }
        let list = self.new_list(Vec::new(), ListStatus::Loading, cx);
        // The pane's typing line floats over the list's foot: keep its height free under the rows.
        list.update(cx, |list, cx| {
            list.set_bottom_room(px(TypingLine::HEIGHT), cx)
        });
        let list_events = cx.subscribe_in(&list, window, |this, _, event, window, cx| {
            this.on_list_event(Which::Main, event, window, cx)
        });
        self.list = Some(list);

        self.list_subscription = Some(list_events);
        match &self.composer {
            Some(composer) => {
                composer.update(cx, |composer, cx| {
                    composer.set_conversation(conversation.clone(), window, cx)
                });
            }
            None => {
                let config = ComposerConfig {
                    conversation: conversation.clone(),
                    source: self.mentions.clone(),
                    drafts: self.drafts.clone(),
                    placeholder: self.placeholder(),
                    max_file_bytes: self.max_file_bytes(),
                    attachment_type_caps: self.attachment_type_caps(),
                    mode: semaphore_ui::composer::ComposerMode::Send,
                };
                let composer = cx.new(|cx| {
                    let mut composer = Composer::new(config, window, cx);
                    composer.set_gifs_enabled(self.media_gifs_enabled(), cx);
                    composer
                });
                self._subscriptions.push(cx.subscribe_in(
                    &composer,
                    window,
                    Self::on_composer_event,
                ));
                self.composer = Some(composer);
            }
        }
        self.apply_availability(window, cx);
        self.refresh_moderation(cx);
        self.refresh_unread(cx);

        self.reopen(conversation, how, window, cx);
        cx.notify();
    }

    /// Tells core whether what's under a phone's cover is being read, which it isn't. Uncovered,
    /// the list reports for itself again.
    fn set_covered(&mut self, covered: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.covered, covered) == covered {
            return;
        }
        if covered {
            self.report_unseen();
        } else if let Some(list) = &self.list {
            list.update(cx, |list, cx| list.report_again(cx));
        }
    }

    fn report_unseen(&self) {
        if let Some(conversation) = self.conversation.clone() {
            self.core.set_at_newest(conversation, self.landing, false);
        }
    }

    /// A jump whose message is waited for in `conversation` has core open there already.
    fn how(&self, conversation: &Conversation) -> Open {
        match &self.flash {
            Some((at, _)) if at == conversation => Open::Jumped,
            _ => Open::Visit,
        }
    }

    /// Opens `conversation` in core and hands the answer to the same settlement path, whether the
    /// conversation just opened, was shown again, or was retried.
    fn reopen(
        &mut self,
        conversation: Conversation,
        how: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let opening = conversation.clone();
        self.exec.run(
            window,
            cx,
            async move {
                match how {
                    Open::Visit => core.open_conversation_unread(opening).await,
                    Open::Jumped => core.open_conversation(opening).await,
                }
            },
            move |this, result, _, cx| this.open_settled(&conversation, result, cx),
        );
    }

    /// The first page's answer: ready, or the face that says why it couldn't load.
    fn open_settled(
        &mut self,
        conversation: &Conversation,
        result: Result<(), CoreError>,
        cx: &mut Context<Self>,
    ) {
        if self.conversation.as_ref() != Some(conversation) {
            return;
        }
        // Hidden while the open was on its way: it may have reached core after the hide, so core
        // is told again. Said twice, it changes nothing.
        match self.hidden {
            Some(Hidden::Left) => self.core.close_conversation(conversation.clone()),
            Some(Hidden::Covered) => self.core.cover_conversation(conversation.clone()),
            None => {}
        }
        // Success says nothing: the open may have been superseded, its rows still to come.
        // `Landed` and `MessagesChanged` make the list ready.
        if let Err(error) = result {
            log::warn!("opening {conversation:?} failed: {error}");
            // The failure face is for a conversation with nothing to show.
            if self.rows.is_empty()
                && let Some(list) = &self.list
            {
                let status = ListStatus::Failed(open_failure(&error));
                list.update(cx, |list, cx| list.set_status(status, cx));
            }
        }
        self.flash_if_loaded(cx);
        cx.notify();
    }

    /// Try again on a failed first page: back to the skeleton, then open it again.
    pub(crate) fn retry_load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation.clone() else {
            return;
        };
        if let Some(list) = &self.list {
            list.update(cx, |list, cx| list.set_status(ListStatus::Loading, cx));
        }
        cx.notify();
        self.reopen(conversation, Open::Visit, window, cx);
    }

    /// A jump failed: core has its target on screen now. The conversation still shown is taken
    /// back, where it was; with the pane hidden, core is told so again.
    pub(crate) fn take_back(
        &mut self,
        jumped_to: &Conversation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (self.conversation.clone(), self.hidden) {
            (Some(conversation), None) if conversation != *jumped_to => {
                self.reopen(conversation, Open::Visit, window, cx);
            }
            (Some(conversation), Some(Hidden::Covered)) if conversation == *jumped_to => {
                self.core.cover_conversation(conversation);
            }
            (Some(conversation), None) if conversation == *jumped_to => {}
            _ => self.core.close_conversation(jumped_to.clone()),
        }
    }

    /// The failure face the list is showing, if the first page failed with no rows.
    fn load_failure(&self, cx: &App) -> Option<OpenFailure> {
        let list = self.list.as_ref()?;
        let list = list.read(cx);
        if list.row_count() == 0 {
            list.failure()
        } else {
            None
        }
    }

    fn placeholder(&self) -> SharedString {
        match (&self.channel, &self.conversation, &self.dm_placeholder) {
            (Some(channel), _, _) => format!("Message #{}", channel.name).into(),
            (None, Some(Conversation::DirectMessage { .. }), Some(name)) => name.clone().into(),
            _ => "Type a message...".into(),
        }
    }

    /// The DM on screen's placeholder, from its row (`None` while the row loads).
    pub fn set_dm_placeholder(
        &mut self,
        placeholder: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dm_placeholder == placeholder {
            return;
        }
        self.dm_placeholder = placeholder;
        let placeholder = self.placeholder();
        if let Some(composer) = &self.composer {
            composer.update(cx, |composer, cx| {
                composer.set_placeholder(placeholder, window, cx)
            });
        }
    }

    /// `useComposerAvailability`: what this user may do here, failing open while permissions load.
    /// W5: whether the composer is locked by a timeout, for the rig.
    pub fn timed_out(&self, cx: &App) -> bool {
        matches!(self.availability(cx), Availability::TimedOut { .. })
    }

    /// The account's "Recently used" emoji, as the settings have it.
    pub fn with_recent_emoji(mut self, recent: Vec<String>) -> Self {
        self.recent_emoji = recent;
        self
    }

    /// W5: tells the timeout lock by core's clock, as the server's times are (a rig holds it).
    pub fn with_clock(mut self, clock: Arc<dyn semaphore_core::platform::Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    fn now_ms(&self) -> i64 {
        self.clock
            .as_ref()
            .map_or_else(now_ms, |clock| clock.now_ms() as i64)
    }

    fn availability(&self, cx: &App) -> Availability {
        self.availability_of(Which::Main, cx)
    }

    /// The thread's composer and what it may do, when its thread belongs to the open conversation.
    /// Today's server rules for a thread reply are the channel's, with `thread_reply` as the flag.
    fn thread_availability(&self, cx: &App) -> Option<(Entity<Composer>, Availability)> {
        let thread = self.thread.as_ref()?;
        (self.conversation.as_ref() == Some(&thread.in_conversation)).then(|| {
            (
                thread.composer.clone(),
                self.availability_of(Which::Thread, cx),
            )
        })
    }

    fn availability_of(&self, which: Which, cx: &App) -> Availability {
        // A 1:1 DM with someone I blocked: the notice with Unblock (core reads the block list).
        if let Some(Conversation::DirectMessage { id }) = &self.conversation
            && let Some(partner) = self.core.dm_blocked_partner(id.clone())
        {
            return Availability::Blocked {
                user_id: partner.id,
            };
        }
        let channel_name = self.channel.as_ref().map(|row| row.name.clone());
        let Some(permissions) = self
            .channel
            .as_ref()
            .and_then(|row| row.permissions.as_ref())
        else {
            // Fail open while permissions load, as the web does: the server enforces them.
            return Availability::Open {
                can_attach: true,
                channel_name,
            };
        };
        availability_for(
            permissions,
            match which {
                Which::Main => permissions.post,
                Which::Thread => permissions.thread_reply,
            },
            channel_name,
            self.now_ms(),
            cx.background_executor().now(),
        )
    }

    fn apply_availability(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let availability = self.availability(cx);
        self.end_edit_if_blocked(&availability, window, cx);
        let slowmode = self.channel.as_ref().map(|row| row.slowmode_seconds);
        // The thread first and the main composer last: opening a closed composer takes focus.
        self.apply_thread_availability(window, cx);
        if let Some(composer) = &self.composer {
            composer.update(cx, |composer, cx| {
                composer.set_availability(availability, window, cx);
                composer.set_slowmode(slowmode, cx);
            });
        }
    }

    /// The thread box follows the channel's rules and slow mode, as the main composer does.
    pub(crate) fn apply_thread_availability(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((composer, availability)) = self.thread_availability(cx) else {
            return;
        };
        let slowmode = self.channel.as_ref().map(|row| row.slowmode_seconds);
        composer.update(cx, |composer, cx| {
            composer.set_availability(availability, window, cx);
            composer.set_slowmode(slowmode, cx);
        });
    }

    fn on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation.clone() else {
            return;
        };
        match event {
            CoreEvent::MessagesChanged {
                conversation: changed,
                ops,
            } if *changed == conversation => {
                if let Some(list) = &self.list {
                    let ops = ops.clone();
                    list.update(cx, |list, cx| {
                        for op in ops {
                            list.apply(op, cx);
                        }
                    });
                }
                if self.apply_to_mirror(ops)
                    && let Some(list) = &self.list
                {
                    let replies = self.replies.clone();
                    list.update(cx, |list, cx| list.set_replies(replies, cx));
                }
                let detached = !self.core.at_live_edge(conversation);
                if let Some(list) = &self.list {
                    let was = list.read(cx).is_detached();
                    let empty = self.rows.is_empty();
                    list.update(cx, |list, cx| {
                        list.set_detached(detached, cx);
                        // An empty change doesn't take "Try again" away.
                        if !(empty && list.failure().is_some()) {
                            list.set_status(ListStatus::Ready, cx);
                        }
                    });
                    if list.read(cx).is_detached() != was {
                        // The pane draws the jump control outside the list.
                        cx.notify();
                    }
                }
                // The divider's row may have just arrived, gone, or come back.
                if self
                    .list
                    .as_ref()
                    .is_some_and(|list| !list.read(cx).unread_row_loaded())
                {
                    self.refresh_unread(cx);
                }
                self.parent_changed(cx);
                self.flash_if_loaded(cx);
            }
            CoreEvent::Landed {
                conversation: landed,
                id,
                at,
            } if *landed == conversation => {
                self.landing = *id;
                if self.covered {
                    self.report_unseen();
                }
                // The divider first: its row is taller with it.
                self.refresh_unread(cx);
                let detached = !self.core.at_live_edge(conversation);
                if let Some(list) = &self.list {
                    let (id, at) = (*id, at.clone());
                    list.update(cx, |list, cx| {
                        list.set_detached(detached, cx);
                        list.set_status(ListStatus::Ready, cx);
                        list.land(id, &at, cx);
                    });
                }
                self.flash_if_loaded(cx);
                cx.notify();
            }
            CoreEvent::MessagesChanged {
                conversation: changed,
                ops,
            } if self
                .thread
                .as_ref()
                .is_some_and(|thread| thread.conversation == *changed) =>
            {
                self.thread_rows_changed(ops, cx);
                self.flash_if_loaded(cx);
            }
            // A failed first page isn't in a resync (the window never loaded): retry it when
            // the connection returns, as the old app does. Not while the pane is hidden: that
            // would open the channel in core as the one on screen; `show` reopens it.
            CoreEvent::ConnectionChanged {
                state: ConnectionState::Connected,
            } => {
                if self.hidden.is_none() && self.load_failure(cx) == Some(OpenFailure::Other) {
                    let window = self.window;
                    let this = cx.entity().downgrade();
                    cx.defer(move |cx| {
                        window
                            .update(cx, |_, window, cx| {
                                this.update(cx, |this, cx| this.retry_load(window, cx)).ok();
                            })
                            .ok();
                    });
                }
            }
            CoreEvent::ViewChanged {
                view: ViewKey::RoleStyles { community_id },
            } if self.community_id.as_ref() == Some(community_id) => self.read_author_colours(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::UnreadMarker { conversation: of },
            } if *of == conversation => self.refresh_unread(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::ChannelModeration { channel_id },
            } if self.channel_id().as_ref() == Some(channel_id) => self.refresh_moderation(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Pins { channel_id },
            } if self.channel_id().as_ref() == Some(channel_id) => self.refresh_pins(cx),
            CoreEvent::ViewChanged {
                view: ViewKey::Thread { parent_message_id },
            } => self.refresh_thread_info(parent_message_id, cx),
            CoreEvent::ViewChanged {
                view: ViewKey::ReactionUsers { message_id, emoji },
            } => self.refresh_reaction_users(message_id, emoji, cx),
            // Mention candidates arrive after the query that asked: show them. Custom emoji ride
            // the same view, so the list draws them now too.
            CoreEvent::ViewChanged {
                view: ViewKey::Mentionables { .. } | ViewKey::Members { .. },
            } => {
                self.refresh_composer(cx);
                self.refresh_picker_emoji(cx);
                for which in [Which::Main, Which::Thread] {
                    if let Some(list) = self.list_of(which) {
                        list.update(cx, |_, cx| cx.notify());
                    }
                }
            }
            // A community's mention groups arrived, or who sees the channel on screen:
            // suggestions the composer asked for and found missing.
            CoreEvent::ViewChanged { view }
                if suggestions_arrived(view, self.channel_id().as_deref()) =>
            {
                self.refresh_composer(cx)
            }
            // A DM's members, or my block list: suggestions, and whether the partner is blocked.
            CoreEvent::ViewChanged {
                view: ViewKey::DirectMessages | ViewKey::Friends,
            } if self.mentions.dm_id.borrow().is_some() => self.refresh_composer(cx),
            _ => {}
        }
        self.seen_on_core(event, cx);
    }

    /// Re-reads the composer's suggestions and availability, in a frame of its own.
    fn refresh_composer(&mut self, cx: &mut Context<Self>) {
        let (Some(composer), window) = (self.composer.clone(), self.window) else {
            return;
        };
        let availability = self.availability(cx);
        let thread = self.thread_availability(cx);
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.end_edit_if_blocked(&availability, window, cx)
                    })
                    .ok();
                    // The thread first, the main composer last (a reopened box takes focus).
                    if let Some((composer, availability)) = thread {
                        composer.update(cx, |composer, cx| {
                            composer.set_availability(availability, window, cx)
                        });
                    }
                    composer.update(cx, |composer, cx| {
                        composer.set_availability(availability, window, cx)
                    });
                })
                .ok();
        });
    }

    /// A block landing while a message is being edited in place closes the editor: nothing can
    /// be sent to that DM any more.
    fn end_edit_if_blocked(
        &mut self,
        availability: &Availability,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(availability, Availability::Blocked { .. }) && self.editing.is_some() {
            self.finish_edit(window, cx);
        }
    }

    /// Applies ops to the mirror. True if the reply quotes changed.
    fn apply_to_mirror(&mut self, ops: &[ListOp]) -> bool {
        let mut replies_changed = false;
        let note = |rows: &[MessageRow], replies: &mut HashMap<i64, ReplyPreview>| -> bool {
            let mut noted = false;
            for row in rows {
                if let Some(reply) = &row.reply_to {
                    replies.insert(row.seq, ReplyPreview::from(reply));
                    noted = true;
                }
            }
            noted
        };
        for op in ops {
            match op {
                ListOp::Reset { rows } => {
                    self.replies.clear();
                    note(rows, &mut self.replies);
                    replies_changed = true;
                    self.rows.clone_from(rows);
                }
                ListOp::Insert { index, rows } => {
                    replies_changed |= note(rows, &mut self.replies);
                    let at = (*index as usize).min(self.rows.len());
                    self.rows.splice(at..at, rows.iter().cloned());
                }
                ListOp::Remove { index, count } => {
                    let start = (*index as usize).min(self.rows.len());
                    let end = (start + *count as usize).min(self.rows.len());
                    self.rows.drain(start..end);
                }
                ListOp::Replace { index, rows } => {
                    replies_changed |= note(rows, &mut self.replies);
                    for (offset, row) in rows.iter().enumerate() {
                        if let Some(slot) = self.rows.get_mut(*index as usize + offset) {
                            slot.clone_from(row);
                        }
                    }
                }
            }
        }
        replies_changed
    }

    /// Escape that the list, the composer, the search field and every dialog left alone:
    /// `EscapePane`. One thing per press, as the web's `handleEscape` does: the side panel's top
    /// layer (a thread over the search or pins, else the panel) closes, else the conversation is marked
    /// read to its newest message, whatever is on screen.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One layer per press: a thread closes to what it was opened from (a thread over the
        // search goes back to the search, focus on its result; else the caret goes back to the
        // composer), and the pins or the search alone close to More, which opened them.
        if self.thread.is_some() {
            self.close_thread(window, cx);
            return;
        }
        if self.side.is_some() {
            self.close_side_by_hand(cx);
            return;
        }
        self.mark_read(window, cx);
    }

    /// Escape and the unread bar's "Mark as read": read to the newest message, whatever is on
    /// screen, and the divider and the bar go.
    pub(crate) fn mark_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conversation) = self.conversation.clone() else {
            return;
        };
        let core = self.core.clone();
        // The web announces "Marked as read", and only when something was unread (`Ok(true)`).
        self.exec.run(
            window,
            cx,
            async move {
                let marked = core.mark_conversation_read(conversation.clone()).await;
                // `Ok(false)`: already read elsewhere, so the divider is out of date too.
                if marked.is_ok() {
                    core.clear_unread_marker(conversation);
                }
                marked
            },
            |this, result, _, cx| match result {
                Ok(true) => {
                    this.announce.say("Marked as read");
                    cx.notify();
                }
                Ok(false) => {}
                Err(error) => this.report("marking the conversation read", &error, cx),
            },
        );
    }

    /// Who is typing here, by name, for the kit's `TypingLine`.
    fn typing_names(&self) -> Vec<String> {
        let Some(conversation) = self.conversation.clone() else {
            return Vec::new();
        };
        self.core
            .typing_users(conversation)
            .into_iter()
            .map(|user| {
                user.display_name
                    .filter(|name| !name.is_empty())
                    .unwrap_or(user.username)
            })
            .collect()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// `useComposerAvailability` over a channel's permissions. `now` is the app clock the composer
/// counts a timeout down on.
pub fn availability_for(
    permissions: &ChannelPermissions,
    // `post` for the main composer, `thread_reply` for a thread's.
    may_post: bool,
    channel_name: Option<String>,
    now_ms: i64,
    now: Instant,
) -> Availability {
    match post_refusal(permissions, may_post, now_ms) {
        Some(PostRefusal::TimedOut { left }) => {
            return Availability::TimedOut {
                until: Some(now + left),
                reason: None,
            };
        }
        Some(PostRefusal::NoPermission) => return Availability::NoPermission { channel_name },
        Some(PostRefusal::ReadOnly) => {
            return Availability::ReadOnly {
                channel_name,
                posting_roles: permissions.posting_role_names.clone(),
            };
        }
        None => {}
    }
    Availability::Open {
        can_attach: permissions.attach,
        channel_name,
    }
}

/// A composer file, as it can cross to a blocking thread.
enum FileSource {
    Path(String, std::path::PathBuf),
    Bytes(String, Vec<u8>),
}

/// The composer's files as core takes them. A file on disk is only opened and measured here, and
/// read as it uploads. Fails the send, with the composer's draft put back, if one can't be opened.
fn read_files(files: Vec<FileSource>) -> Result<Vec<OutgoingFile>, semaphore_core::CoreError> {
    files
        .into_iter()
        .map(|file| {
            let (name, body) = match file {
                FileSource::Path(name, path) => {
                    // Looked at before it is opened: opening a FIFO waits for a writer.
                    let regular = std::fs::metadata(&path)
                        .and_then(|meta| {
                            meta.is_file()
                                .then_some(())
                                .ok_or_else(|| std::io::Error::other("not a file"))
                        })
                        .and_then(|()| std::fs::File::open(&path).map(drop));
                    if let Err(error) = regular {
                        return Err(semaphore_core::CoreError::Failed {
                            message: format!("couldn't read {name}: {error}"),
                        });
                    }
                    (
                        name,
                        FileBody::Path {
                            path,
                            delete_when_done: false,
                        },
                    )
                }
                FileSource::Bytes(name, bytes) => (name, FileBody::Bytes(bytes)),
            };
            Ok(OutgoingFile {
                mime_type: mime_for(&name),
                name,
                body,
            })
        })
        .collect()
}

impl Render for ConversationPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The pickers opened at a point, which a zoom moves.
        if semaphore_ui::zoom::changed(&mut self.zoom, window) {
            self.close_picker(cx);
            self.gif = None;
        }
        let notice = self.notice_element(cx);
        let picker = self.picker_element(cx);
        // A failed load has no conversation to write in: the old app hides the composer.
        let failed = self.load_failure(cx).is_some();
        let composer = (!failed).then(|| {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .children(notice)
                .children(self.composer.clone())
        });
        let drop_composer = if failed { None } else { self.composer.clone() };
        // A phone's thread is a cover over the channel: the channel stays mounted underneath,
        // its scroll and its composer's draft kept, and nothing of it is painted or reachable.
        let cover: Option<AnyView> = WidthRange::current(window)
            .is_phone()
            .then(|| self.thread.as_ref().map(|thread| thread.pane.clone()))
            .flatten()
            .map(Into::into);
        // A phone's thread is the screen: whenever the cover is up and the caret is not in it
        // (a width change into phone width left it in the channel), it goes to the composer.
        let focus_thread = self.thread.as_ref().and_then(|thread| {
            (WidthRange::current(window).is_phone() && !thread.pane.read(cx).has_focus(window, cx))
                .then(|| thread.composer.clone())
        });
        if let Some(composer) = focus_thread {
            window.defer(cx, move |window, cx| {
                composer.update(cx, |composer, cx| composer.focus(window, cx));
            });
        }
        let full_screen = WidthRange::current(window).is_phone()
            && (self.thread.is_some() || self.side.is_some());
        self.set_covered(full_screen, cx);
        let jump = self.list.as_ref().and_then(|list| jump_control(list, cx));
        let mut pane = ChatPane::new("conversation-chat")
            .typing(TypingLine::new(self.typing_names()))
            .when_some(composer, |pane, composer| pane.composer(composer))
            // Toasts sit at the foot of the messages, above the composer.
            .list_foot(semaphore_ui::kit::ToastAnchor::new())
            .when_some(self.list.clone(), |pane, list| pane.list(list))
            .when_some(cover, |pane, thread| pane.cover(thread))
            // Files dropped anywhere on the conversation go to its composer, which is drawn as
            // the drop target (or says why they can't go) while they are over it.
            .when_some(drop_composer, |pane, composer| {
                let over = composer.clone();
                pane.on_drop_files(move |paths, window, cx| {
                    let files = paths
                        .iter()
                        .map(|path| semaphore_ui::composer::PendingAttachment::from_path(path))
                        .collect();
                    composer.update(cx, |composer, cx| {
                        composer.add_attachments(files, window, cx)
                    });
                })
                .on_files_over(move |inside, _, cx| {
                    over.update(cx, |composer, cx| composer.set_dropping(inside, cx));
                })
            });
        if let Some(jump) = jump {
            pane = pane.jump(jump);
        }
        div()
            .id("conversation")
            .key_context("ConversationPane")
            .on_action(cx.listener(|pane, _: &EscapePane, window, cx| {
                // A layer open over the pane (focus elsewhere in it) closes first.
                if !semaphore_ui::kit::escape_open_layer(window, cx) {
                    pane.escape(window, cx)
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(pane)
            .children(picker)
            .children(self.announce.node("pane-announcer", Live::Polite))
    }
}

/// Whether a changed view may answer suggestions the composer asked for and found missing.
fn suggestions_arrived(view: &ViewKey, channel: Option<&str>) -> bool {
    match view {
        ViewKey::AliasGroups { .. } => true,
        ViewKey::PrivateMembers { channel_id } => channel == Some(channel_id.as_str()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::side::tests::{PaneRig, pane_rig, pane_rig_with};
    use super::*;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;
    use semaphore_core::model::{AttachmentKind, MessageDraft};
    use semaphore_ui::messages::MessageListEvent;
    use std::prelude::rust_2024::test;

    /// Opening a FIFO waits for a writer, so it must be turned away before that.
    #[cfg(unix)]
    #[test]
    fn a_fifo_is_refused_without_being_opened() {
        let path = std::env::temp_dir().join(format!("semaphore-app-fifo-{}", std::process::id()));
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        let (answer, answered) = std::sync::mpsc::channel();
        let source = FileSource::Path("pipe".into(), path.clone());
        std::thread::spawn(move || answer.send(read_files(vec![source]).map(drop)));
        let result = answered.recv_timeout(std::time::Duration::from_secs(10));
        // Lets a blocked open go.
        let _writer = result
            .is_err()
            .then(|| std::fs::File::options().write(true).open(&path));
        let _ = std::fs::remove_file(&path);
        let error = result.expect("read_files returns").expect_err("not a file");
        assert!(error.to_string().contains("not a file"), "{error}");
    }

    fn message_row(seq: i64, id: &str) -> MessageRow {
        MessageRow {
            seq,
            id: Some(id.into()),
            ..MessageRow::default()
        }
    }

    fn open_with_rows(
        rig: &PaneRig,
        cx: &mut TestAppContext,
        conversation: Conversation,
        rows: Vec<MessageRow>,
    ) {
        open(rig, cx, conversation.clone());
        rig.send_core(
            cx,
            CoreEvent::MessagesChanged {
                conversation,
                ops: vec![ListOp::Reset { rows }],
            },
        );
        rig.draw(cx);
    }

    fn open_pane_thread(
        rig: &PaneRig,
        cx: &mut TestAppContext,
        parent_id: &str,
        channel: Conversation,
    ) {
        rig.open_thread(cx, parent_id, channel);
        rig.thread_ready(cx);
        rig.draw(cx);
    }

    fn start_pane_edit(
        rig: &PaneRig,
        cx: &mut TestAppContext,
        which: Which,
        message_id: &str,
        text: &str,
        attachments: Vec<AttachmentView>,
    ) -> Entity<Composer> {
        let draft = MessageDraft {
            text: text.to_owned(),
            ..MessageDraft::default()
        };
        let composer = cx
            .update_window(rig.window, |_, window, cx| {
                rig.pane.update(cx, |pane, cx| {
                    pane.begin_edit_for_test(which, message_id, draft, attachments, window, cx)
                })
            })
            .expect("window");
        cx.run_until_parked();
        rig.draw(cx);
        composer
    }

    fn composer_focus(rig: &PaneRig, cx: &mut TestAppContext, composer: &Entity<Composer>) -> bool {
        with(rig, cx, |window, cx| {
            composer.read(cx).has_focus(window, cx)
        })
    }

    fn focus_composer(rig: &PaneRig, cx: &mut TestAppContext, composer: &Entity<Composer>) {
        with(rig, cx, |window, cx| {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        });
    }

    fn slowmode_left(cx: &mut TestAppContext, composer: &Entity<Composer>) -> Option<Duration> {
        cx.update(|cx| composer.read(cx).slowmode_left(cx))
    }

    // ---- Typing signals: a start at most every 3 s, a stop after 5 s idle or at once on
    // sending, clearing, leaving and the window going to the background. ----

    type TypingLog = Rc<RefCell<Vec<(Conversation, bool)>>>;

    fn channel(id: &str) -> Conversation {
        Conversation::Channel { id: id.into() }
    }

    /// The pane in a window, with the typing it sends kept instead of going to core's socket.
    fn typing_rig(cx: &mut TestAppContext) -> (PaneRig, TypingLog) {
        let rig = pane_rig(cx, 900.);
        let sent = Rc::new(RefCell::new(Vec::new()));
        rig.pane.update(cx, |pane, _| {
            let sent = sent.clone();
            pane.typing_out = Rc::new(move |conversation, started| {
                sent.borrow_mut().push((conversation, started));
            });
        });
        (rig, sent)
    }

    /// Shows `conversation` as the shell does, and draws the composer's frame.
    fn open(rig: &PaneRig, cx: &mut TestAppContext, conversation: Conversation) {
        cx.update_window(rig.window, |_, window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.show(conversation, None, None, window, cx)
            });
            window.render_frame(cx);
        })
        .expect("window");
        cx.run_until_parked();
    }

    fn with<R>(
        rig: &PaneRig,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        let out = cx
            .update_window(rig.window, |_, window, cx| {
                window.render_frame(cx);
                let out = f(window, cx);
                window.render_frame(cx);
                out
            })
            .expect("window");
        cx.run_until_parked();
        out
    }

    fn type_text(rig: &PaneRig, cx: &mut TestAppContext, text: &str) {
        with(rig, cx, |window, cx| window.input(text, cx));
    }

    fn press(rig: &PaneRig, cx: &mut TestAppContext, key: &str) {
        with(rig, cx, |window, cx| window.press(key, cx));
    }

    fn idle(cx: &mut TestAppContext, duration: Duration) {
        cx.executor().advance_clock(duration);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn stopped_typing_goes_out_after_five_seconds_without_a_keystroke(cx: &mut TestAppContext) {
        let (rig, sent) = typing_rig(cx);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        type_text(&rig, cx, "h");
        assert_eq!(*sent.borrow(), [(here.clone(), true)]);

        idle(cx, Duration::from_secs(4));
        assert_eq!(
            *sent.borrow(),
            [(here.clone(), true)],
            "still typing, just inside the idle time"
        );

        idle(cx, Duration::from_secs(1));
        assert_eq!(
            *sent.borrow(),
            [(here.clone(), true), (here.clone(), false)],
            "stopped at 5 s"
        );

        idle(cx, Duration::from_secs(30));
        assert_eq!(sent.borrow().len(), 2, "the countdown ended with the stop");
    }

    #[gpui_kit::test]
    fn a_keystroke_restarts_the_idle_countdown(cx: &mut TestAppContext) {
        let (rig, sent) = typing_rig(cx);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        type_text(&rig, cx, "h");

        idle(cx, Duration::from_secs(4));
        type_text(&rig, cx, "e");
        idle(cx, Duration::from_secs(4));
        assert!(
            sent.borrow().iter().all(|(_, started)| *started),
            "no stop while the keys keep coming"
        );

        idle(cx, Duration::from_secs(1));
        assert_eq!(
            sent.borrow().last(),
            Some(&(here, false)),
            "stopped 5 s after the last keystroke"
        );
    }

    #[gpui_kit::test]
    fn sending_stops_typing_at_once(cx: &mut TestAppContext) {
        let (rig, sent) = typing_rig(cx);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        type_text(&rig, cx, "hello");
        press(&rig, cx, "enter");
        assert_eq!(
            *sent.borrow(),
            [(here.clone(), true), (here.clone(), false)]
        );

        idle(cx, Duration::from_secs(30));
        assert_eq!(sent.borrow().len(), 2, "no second stop");
    }

    #[gpui_kit::test]
    fn clearing_the_field_stops_typing_at_once(cx: &mut TestAppContext) {
        let (rig, sent) = typing_rig(cx);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        type_text(&rig, cx, "h");
        press(&rig, cx, "backspace");
        assert_eq!(
            *sent.borrow(),
            [(here.clone(), true), (here.clone(), false)]
        );

        idle(cx, Duration::from_secs(30));
        assert_eq!(sent.borrow().len(), 2, "no second stop");
    }

    #[gpui_kit::test]
    fn switching_conversation_stops_typing_at_once(cx: &mut TestAppContext) {
        let (rig, sent) = typing_rig(cx);
        let first = channel("first");
        open(&rig, cx, first.clone());
        type_text(&rig, cx, "h");
        open(&rig, cx, channel("second"));
        assert_eq!(*sent.borrow(), [(first.clone(), true), (first, false)]);

        idle(cx, Duration::from_secs(30));
        assert_eq!(sent.borrow().len(), 2, "no second stop");
    }

    #[gpui_kit::test]
    fn leaving_the_screen_stops_typing_at_once(cx: &mut TestAppContext) {
        let (rig, sent) = typing_rig(cx);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        type_text(&rig, cx, "h");
        rig.pane.update(cx, |pane, cx| pane.hide(Hidden::Left, cx));
        assert_eq!(*sent.borrow(), [(here.clone(), true), (here, false)]);

        idle(cx, Duration::from_secs(30));
        assert_eq!(sent.borrow().len(), 2, "no second stop");
    }

    #[gpui_kit::test]
    fn a_failed_load_shows_the_failure_face_hides_the_composer_and_retries(
        cx: &mut TestAppContext,
    ) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        rig.pane.update(cx, |pane, cx| {
            pane.open_settled(
                &here,
                Err(CoreError::Server {
                    code: "FORBIDDEN".into(),
                    status: 403,
                    message: "Missing permission".into(),
                    retryable: false,
                    retry_after_ms: None,
                }),
                cx,
            );
        });
        rig.draw(cx);
        let failure = rig.pane.read_with(cx, |pane, cx| {
            pane.list.as_ref().unwrap().read(cx).failure()
        });
        assert_eq!(failure, Some(OpenFailure::NoAccess));
        cx.update_window(rig.window, |_, window, _| {
            assert!(
                window.try_find("composer").is_none(),
                "the composer is hidden while the load failed"
            );
            assert!(window.try_find("messages-no-access").is_some());
        })
        .expect("window");

        cx.update_window(rig.window, |_, window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.on_list_event(Which::Main, &MessageListEvent::RetryLoad, window, cx)
            });
        })
        .expect("window");
        rig.draw(cx);
        let status = rig
            .pane
            .read_with(cx, |pane, cx| pane.list.as_ref().unwrap().read(cx).status());
        assert_eq!(status, ListStatus::Loading);
        cx.update_window(rig.window, |_, window, _| {
            assert!(
                window.try_find("composer").is_some(),
                "the composer comes back while the retry loads"
            );
        })
        .expect("window");
    }

    #[gpui_kit::test]
    fn a_retryable_failed_load_retries_on_reconnect_but_a_missing_channel_does_not(
        cx: &mut TestAppContext,
    ) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        rig.pane.update(cx, |pane, cx| {
            pane.open_settled(
                &here,
                Err(CoreError::Unavailable {
                    what: "the backend".into(),
                }),
                cx,
            );
        });
        rig.pane.update(cx, |pane, cx| {
            pane.on_core(
                &CoreEvent::ConnectionChanged {
                    state: ConnectionState::Connected,
                },
                cx,
            );
        });
        rig.draw(cx);
        let status = rig
            .pane
            .read_with(cx, |pane, cx| pane.list.as_ref().unwrap().read(cx).status());
        assert_eq!(status, ListStatus::Loading, "retries Other on reconnect");

        rig.pane.update(cx, |pane, cx| {
            pane.open_settled(
                &here,
                Err(CoreError::Server {
                    code: "NOT_FOUND".into(),
                    status: 404,
                    message: "Channel not found".into(),
                    retryable: false,
                    retry_after_ms: None,
                }),
                cx,
            );
        });
        rig.pane.update(cx, |pane, cx| {
            pane.on_core(
                &CoreEvent::ConnectionChanged {
                    state: ConnectionState::Connected,
                },
                cx,
            );
        });
        rig.draw(cx);
        let failure = rig.pane.read_with(cx, |pane, cx| {
            pane.list.as_ref().unwrap().read(cx).failure()
        });
        assert_eq!(
            failure,
            Some(OpenFailure::NotFound),
            "a missing channel is not retried on reconnect"
        );
    }

    #[gpui_kit::test]
    fn a_retry_that_succeeds_shows_the_rows(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        rig.pane.update(cx, |pane, cx| {
            pane.open_settled(
                &here,
                Err(CoreError::Unavailable {
                    what: "the backend".into(),
                }),
                cx,
            );
        });
        cx.update_window(rig.window, |_, window, cx| {
            rig.pane.update(cx, |pane, cx| pane.retry_load(window, cx));
        })
        .expect("window");
        let status = |cx: &mut TestAppContext| {
            rig.pane
                .read_with(cx, |pane, cx| pane.list.as_ref().unwrap().read(cx).status())
        };
        assert_eq!(status(cx), ListStatus::Loading);
        // Core's answer: the rows, then where to land.
        rig.send_core(
            cx,
            CoreEvent::MessagesChanged {
                conversation: here.clone(),
                ops: vec![ListOp::Reset {
                    rows: vec![message_row(1, "m-1")],
                }],
            },
        );
        rig.send_core(
            cx,
            CoreEvent::Landed {
                conversation: here.clone(),
                id: 1,
                at: semaphore_core::model::Landing::Newest,
            },
        );
        assert_eq!(status(cx), ListStatus::Ready);
        let failure = rig.pane.read_with(cx, |pane, cx| {
            pane.list.as_ref().unwrap().read(cx).failure()
        });
        assert_eq!(failure, None);
    }

    #[gpui_kit::test]
    fn a_hidden_pane_does_not_retry_a_failed_load_on_reconnect(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        rig.pane.update(cx, |pane, cx| {
            pane.open_settled(
                &here,
                Err(CoreError::Unavailable {
                    what: "the backend".into(),
                }),
                cx,
            );
            pane.hide(Hidden::Left, cx);
            pane.on_core(
                &CoreEvent::ConnectionChanged {
                    state: ConnectionState::Connected,
                },
                cx,
            );
        });
        rig.draw(cx);
        let (status, failure) = rig.pane.read_with(cx, |pane, cx| {
            let list = pane.list.as_ref().unwrap().read(cx);
            (list.status(), list.failure())
        });
        assert_ne!(status, ListStatus::Loading, "no retry while hidden");
        assert_eq!(failure, Some(OpenFailure::Other));
    }

    type Opened = Rc<RefCell<Vec<(Vec<String>, usize, OpenHow)>>>;

    fn attachment(id: &str, kind: AttachmentKind) -> AttachmentView {
        AttachmentView {
            file_id: id.into(),
            filename: id.into(),
            mime_type: String::new(),
            size_bytes: 0,
            kind,
            has_thumbnail: false,
            width: None,
            height: None,
        }
    }

    /// A message with a picture, a PDF and a picture, and one with a lone picture, in a pane whose
    /// app records what a pressed attachment asks it to open.
    fn press_attachment(
        cx: &mut TestAppContext,
        file_id: &str,
        event: fn(String) -> MessageListEvent,
    ) -> Vec<(Vec<String>, usize, OpenHow)> {
        let opened: Opened = Rc::default();
        let sink = opened.clone();
        let rig = pane_rig_with(
            cx,
            900.,
            Rc::new(move |set, index, how, _, _| {
                let ids = set.iter().map(|a| a.file_id.clone()).collect();
                sink.borrow_mut().push((ids, index, how));
            }),
        );
        let mixed = MessageRow {
            seq: 1,
            id: Some("m1".into()),
            attachments: vec![
                attachment("p1", AttachmentKind::Image),
                attachment("doc", AttachmentKind::Document),
                attachment("p2", AttachmentKind::Image),
            ],
            ..MessageRow::default()
        };
        let other = MessageRow {
            seq: 2,
            id: Some("m2".into()),
            attachments: vec![attachment("solo", AttachmentKind::Image)],
            ..MessageRow::default()
        };
        rig.start(cx, channel("ch"), vec![mixed, other]);
        cx.update_window(rig.window, |_, window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.on_list_event(Which::Main, &event(file_id.into()), window, cx)
            });
        })
        .expect("window");
        opened.borrow().clone()
    }

    fn view(file_id: String) -> MessageListEvent {
        MessageListEvent::OpenAttachment { file_id }
    }

    fn externally(file_id: String) -> MessageListEvent {
        MessageListEvent::OpenExternally { file_id }
    }

    #[gpui_kit::test]
    fn a_picture_opens_with_its_messages_pictures_and_its_place_among_them(
        cx: &mut TestAppContext,
    ) {
        assert_eq!(
            press_attachment(cx, "p2", view),
            [(vec!["p1".to_owned(), "p2".to_owned()], 1, OpenHow::View)],
            "the PDF beside them is not in the set"
        );
        assert_eq!(
            press_attachment(cx, "p1", view),
            [(vec!["p1".to_owned(), "p2".to_owned()], 0, OpenHow::View)]
        );
        assert_eq!(
            press_attachment(cx, "solo", view),
            [(vec!["solo".to_owned()], 0, OpenHow::View)],
            "another message's pictures are not in it"
        );
    }

    #[gpui_kit::test]
    fn a_pdf_and_an_external_open_are_the_one_file_alone(cx: &mut TestAppContext) {
        assert_eq!(
            press_attachment(cx, "doc", view),
            [(vec!["doc".to_owned()], 0, OpenHow::View)]
        );
        assert_eq!(
            press_attachment(cx, "p2", externally),
            [(vec!["p2".to_owned()], 0, OpenHow::Externally)]
        );
        assert!(press_attachment(cx, "gone", view).is_empty());
    }

    #[gpui_kit::test]
    fn a_channel_mention_navigation_event_goes_to_the_shell(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|cx| {
            cx.subscribe(&rig.pane, move |_, event: &PaneEvent, _| {
                sink.borrow_mut().push(event.clone())
            })
            .detach();
        });
        cx.update_window(rig.window, |_, window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.on_list_event(
                    Which::Main,
                    &MessageListEvent::OpenChannel {
                        community_id: "comm".into(),
                        channel_id: "c-general".into(),
                    },
                    window,
                    cx,
                );
            });
        })
        .expect("window");
        assert!(events.borrow().iter().any(|event| matches!(
            event,
            PaneEvent::Navigate {
                community_id,
                channel_id
            } if community_id == "comm" && channel_id == "c-general"
        )));
    }

    #[gpui_kit::test]
    fn the_window_going_to_the_background_stops_typing_at_once(cx: &mut TestAppContext) {
        let (rig, sent) = typing_rig(cx);
        let here = channel("ch");
        open(&rig, cx, here.clone());
        type_text(&rig, cx, "h");
        rig.pane.update(cx, |pane, cx| pane.set_focused(false, cx));
        assert_eq!(*sent.borrow(), [(here.clone(), true), (here, false)]);

        idle(cx, Duration::from_secs(30));
        assert_eq!(sent.borrow().len(), 2, "no second stop");
    }

    fn permissions() -> ChannelPermissions {
        ChannelPermissions {
            post: true,
            ..ChannelPermissions::default()
        }
    }

    #[gpui_kit::test]
    fn a_refused_edit_save_keeps_the_editor_text_and_reason(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open_with_rows(&rig, cx, here, vec![message_row(1, "m1")]);
        let editor = start_pane_edit(&rig, cx, Which::Main, "m1", "old", Vec::new());
        type_text(&rig, cx, " new");
        press(&rig, cx, "enter");
        with(&rig, cx, |window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.save_edit_settled(
                    &editor,
                    Err(CoreError::Failed {
                        message: "You can't edit that.".into(),
                    }),
                    window,
                    cx,
                )
            });
        });
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.editing_message().map(str::to_owned)),
            Some("m1".into()),
            "the refused editor stays open"
        );
        assert_eq!(
            cx.update(|cx| editor.read(cx).value(cx).to_string()),
            "old new"
        );
        assert_eq!(
            cx.update(|cx| editor.read(cx).error().map(|error| error.to_string())),
            Some("You can't edit that.".into())
        );
    }

    #[gpui_kit::test]
    fn escape_then_a_late_refusal_shows_the_pane_notice(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open_with_rows(&rig, cx, here, vec![message_row(1, "m1")]);
        let editor = start_pane_edit(&rig, cx, Which::Main, "m1", "old", Vec::new());
        press(&rig, cx, "enter");
        press(&rig, cx, "escape");
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.editing_message().map(str::to_owned)),
            None
        );
        with(&rig, cx, |window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.save_edit_settled(
                    &editor,
                    Err(CoreError::Failed {
                        message: "late refusal".into(),
                    }),
                    window,
                    cx,
                )
            });
        });
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.notice().map(str::to_owned)),
            Some("late refusal".into())
        );
    }

    #[gpui_kit::test]
    fn switching_conversation_then_a_late_refusal_shows_the_notice(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let first = channel("a");
        open_with_rows(&rig, cx, first, vec![message_row(1, "m1")]);
        let editor = start_pane_edit(&rig, cx, Which::Main, "m1", "old", Vec::new());
        press(&rig, cx, "enter");
        open(&rig, cx, channel("b"));
        let main = rig
            .pane
            .read_with(cx, |pane, _| pane.composer().cloned())
            .expect("the main composer");
        let text = cx.update(|cx| main.read(cx).value(cx).to_string());
        let focused = composer_focus(&rig, cx, &main);
        with(&rig, cx, |window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.save_edit_settled(
                    &editor,
                    Err(CoreError::Failed {
                        message: "late refusal".into(),
                    }),
                    window,
                    cx,
                )
            });
        });
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.notice().map(str::to_owned)),
            Some("late refusal".into())
        );
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.editing_message().map(str::to_owned)),
            None
        );
        assert_eq!(cx.update(|cx| main.read(cx).value(cx).to_string()), text);
        assert_eq!(
            composer_focus(&rig, cx, &main),
            focused,
            "the new conversation's composer is left alone"
        );
    }

    /// The edited row leaves the list while its save is out, then the server refuses.
    fn refuse_with_the_row_gone(cx: &mut TestAppContext, ops: Vec<ListOp>) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open_with_rows(
            &rig,
            cx,
            here.clone(),
            vec![message_row(1, "m1"), message_row(2, "m2")],
        );
        let editor = start_pane_edit(&rig, cx, Which::Main, "m1", "typed", Vec::new());
        press(&rig, cx, "enter");
        rig.send_core(
            cx,
            CoreEvent::MessagesChanged {
                conversation: here,
                ops,
            },
        );
        rig.draw(cx);
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.editing_message().map(str::to_owned)),
            Some("m1".into()),
            "it may only have left the window: the edit stays"
        );
        with(&rig, cx, |window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.save_edit_settled(
                    &editor,
                    Err(CoreError::Failed {
                        message: "late refusal".into(),
                    }),
                    window,
                    cx,
                )
            });
        });
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.notice().map(str::to_owned)),
            Some("late refusal".into()),
            "the editor is not on screen to show it"
        );
        assert_eq!(
            cx.update(|cx| editor.read(cx).value(cx).to_string()),
            "typed",
            "nothing typed is lost"
        );
    }

    #[gpui_kit::test]
    fn a_refusal_after_the_edited_row_is_removed_shows_the_notice(cx: &mut TestAppContext) {
        refuse_with_the_row_gone(cx, vec![ListOp::Remove { index: 0, count: 1 }]);
    }

    #[gpui_kit::test]
    fn a_refusal_after_a_reload_without_the_edited_row_shows_the_notice(cx: &mut TestAppContext) {
        refuse_with_the_row_gone(
            cx,
            vec![ListOp::Reset {
                rows: vec![message_row(2, "m2")],
            }],
        );
    }

    #[gpui_kit::test]
    fn a_successful_save_while_the_thread_box_has_focus_leaves_focus_there(
        cx: &mut TestAppContext,
    ) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open_with_rows(&rig, cx, here.clone(), vec![message_row(1, "p")]);
        open_pane_thread(&rig, cx, "p", here);
        let editor = start_pane_edit(&rig, cx, Which::Main, "p", "old", Vec::new());
        press(&rig, cx, "enter");
        let (main, thread) = rig.pane.read_with(cx, |pane, _| {
            (
                pane.composer().cloned().expect("main"),
                pane.thread.as_ref().expect("thread").composer.clone(),
            )
        });
        with(&rig, cx, |window, cx| {
            thread.update(cx, |thread, cx| thread.focus(window, cx));
        });
        with(&rig, cx, |window, cx| {
            rig.pane.update(cx, |pane, cx| {
                pane.save_edit_settled(&editor, Ok(()), window, cx)
            });
        });
        assert_eq!(
            rig.pane
                .read_with(cx, |pane, _| pane.editing_message().map(str::to_owned)),
            None,
            "the accepted edit closes"
        );
        assert!(
            composer_focus(&rig, cx, &thread),
            "the thread box keeps the caret"
        );
        assert!(!composer_focus(&rig, cx, &main));
    }

    #[gpui_kit::test]
    fn slow_mode_wait_from_the_main_box_reaches_the_thread_box(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open_with_rows(&rig, cx, here.clone(), vec![message_row(1, "p")]);
        open_pane_thread(&rig, cx, "p", here);
        let (main, thread) = rig.pane.read_with(cx, |pane, _| {
            (
                pane.composer().cloned().expect("main"),
                pane.thread.as_ref().expect("thread").composer.clone(),
            )
        });
        with(&rig, cx, |_, cx| {
            main.update(cx, |main, cx| main.set_slowmode(Some(30), cx));
            thread.update(cx, |thread, cx| thread.set_slowmode(Some(30), cx));
        });
        focus_composer(&rig, cx, &main);
        type_text(&rig, cx, "hello");
        press(&rig, cx, "enter");
        with(&rig, cx, |window, cx| {
            main.update(cx, |main, cx| main.send_settled(Ok(()), window, cx));
        });
        let left = slowmode_left(cx, &main).expect("main waits");
        assert!(left <= Duration::from_secs(30) && left > Duration::from_secs(29));
        let sibling = slowmode_left(cx, &thread).expect("thread waits too");
        assert!(sibling <= Duration::from_secs(30) && sibling > Duration::from_secs(29));
    }

    #[gpui_kit::test]
    fn slow_mode_wait_from_the_thread_box_reaches_the_main_box(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 390.);
        let here = channel("ch");
        open_with_rows(&rig, cx, here.clone(), vec![message_row(1, "p")]);
        open_pane_thread(&rig, cx, "p", here);
        let (main, thread) = rig.pane.read_with(cx, |pane, _| {
            (
                pane.composer().cloned().expect("main"),
                pane.thread.as_ref().expect("thread").composer.clone(),
            )
        });
        with(&rig, cx, |_, cx| {
            main.update(cx, |main, cx| main.set_slowmode(Some(30), cx));
            thread.update(cx, |thread, cx| thread.set_slowmode(Some(30), cx));
        });
        focus_composer(&rig, cx, &thread);
        type_text(&rig, cx, "reply");
        press(&rig, cx, "enter");
        with(&rig, cx, |window, cx| {
            thread.update(cx, |thread, cx| thread.send_settled(Ok(()), window, cx));
        });
        let left = slowmode_left(cx, &thread).expect("thread waits");
        assert!(left <= Duration::from_secs(30) && left > Duration::from_secs(29));
        let sibling = slowmode_left(cx, &main).expect("main waits too");
        assert!(sibling <= Duration::from_secs(30) && sibling > Duration::from_secs(29));
    }

    /// An edit has its own box in its row, so a reply takes no typed words from it.
    #[gpui_kit::test]
    fn a_reply_leaves_the_edited_words_alone(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let rows = vec![message_row(1, "p"), message_row(2, "q")];
        open_with_rows(&rig, cx, channel("ch"), rows);
        let edit = start_pane_edit(&rig, cx, Which::Main, "p", "old", Vec::new());
        focus_composer(&rig, cx, &edit);
        type_text(&rig, cx, " and new");
        let list = rig
            .pane
            .read_with(cx, |pane, _| pane.list.clone().expect("a list"));
        list.update(cx, |_, cx| {
            cx.emit(MessageListEvent::Reply {
                message_id: "q".into(),
            })
        });
        rig.draw(cx);
        let value = cx.update(|cx| edit.read(cx).value(cx));
        assert_eq!(value.as_ref(), "old and new");
        rig.pane
            .read_with(cx, |pane, _| assert!(pane.editing.is_some()));
    }

    #[gpui_kit::test]
    fn opening_a_thread_mid_wait_gives_it_the_remaining_time(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open_with_rows(&rig, cx, here.clone(), vec![message_row(1, "p")]);
        let main = rig
            .pane
            .read_with(cx, |pane, _| pane.composer().cloned())
            .expect("main");
        with(&rig, cx, |window, cx| {
            main.update(cx, |main, cx| {
                main.start_slowmode_wait(Duration::from_secs(30), window, cx)
            });
        });
        cx.executor().advance_clock(Duration::from_secs(10));
        cx.run_until_parked();
        open_pane_thread(&rig, cx, "p", here);
        let thread = rig
            .pane
            .read_with(cx, |pane, _| {
                pane.thread.as_ref().map(|thread| thread.composer.clone())
            })
            .expect("thread");
        let left = slowmode_left(cx, &thread).expect("the thread box has the remaining wait");
        assert!(
            left <= Duration::from_secs(20) && left > Duration::from_secs(19),
            "remaining wait was {left:?}"
        );
    }

    #[gpui_kit::test]
    fn reopening_after_a_timeout_does_not_steal_focus_from_the_sibling(cx: &mut TestAppContext) {
        let rig = pane_rig(cx, 900.);
        let here = channel("ch");
        open_with_rows(&rig, cx, here.clone(), vec![message_row(1, "p")]);
        open_pane_thread(&rig, cx, "p", here);
        let (main, thread) = rig.pane.read_with(cx, |pane, _| {
            (
                pane.composer().cloned().expect("main"),
                pane.thread.as_ref().expect("thread").composer.clone(),
            )
        });
        let timed_out = Availability::TimedOut {
            until: Some(Instant::now() + Duration::from_secs(60)),
            reason: None,
        };
        with(&rig, cx, |window, cx| {
            main.update(cx, |main, cx| {
                main.set_availability(timed_out.clone(), window, cx)
            });
            thread.update(cx, |thread, cx| {
                thread.set_availability(timed_out, window, cx)
            });
        });
        let outsider = cx.update(|cx| cx.focus_handle());
        with(&rig, cx, |window, cx| window.focus(&outsider, cx));
        with(&rig, cx, |window, cx| {
            thread.update(cx, |thread, cx| {
                thread.set_availability(Availability::default(), window, cx)
            });
        });
        assert!(
            composer_focus(&rig, cx, &thread),
            "the thread box reopens and takes focus"
        );
        with(&rig, cx, |window, cx| {
            main.update(cx, |main, cx| {
                main.set_availability(Availability::default(), window, cx)
            });
        });
        assert!(
            composer_focus(&rig, cx, &thread),
            "the main box reopens without stealing focus"
        );
        assert!(!composer_focus(&rig, cx, &main));
    }

    #[test]
    fn suggestions_that_arrive_late_reach_the_composer() {
        let viewers = |channel: &str| ViewKey::PrivateMembers {
            channel_id: channel.into(),
        };
        assert!(suggestions_arrived(&viewers("ch1"), Some("ch1")));
        assert!(!suggestions_arrived(&viewers("ch2"), Some("ch1")));
        assert!(!suggestions_arrived(&viewers("ch1"), None));
        let groups = ViewKey::AliasGroups {
            community_id: "c1".into(),
        };
        assert!(suggestions_arrived(&groups, Some("ch1")));
    }

    #[test]
    fn availability_follows_the_permissions() {
        let now = Instant::now();
        assert!(matches!(
            availability_for(&permissions(), permissions().post, None, 1_000, now),
            Availability::Open {
                can_attach: false,
                ..
            }
        ));
        let attach = ChannelPermissions {
            attach: true,
            ..permissions()
        };
        assert!(matches!(
            availability_for(&attach, attach.post, None, 1_000, now),
            Availability::Open {
                can_attach: true,
                ..
            }
        ));
        assert_eq!(mime_for("Photo.JPG"), "image/jpeg");
        assert_eq!(mime_for("notes"), "application/octet-stream");
        let read_only = ChannelPermissions {
            post: false,
            posting_role_names: vec!["Mods".into()],
            ..ChannelPermissions::default()
        };
        assert!(matches!(
            availability_for(&read_only, read_only.post, None, 1_000, now),
            Availability::ReadOnly { posting_roles, .. } if posting_roles == ["Mods"]
        ));
        let none = ChannelPermissions::default();
        assert!(matches!(
            availability_for(&none, none.post, None, 1_000, now),
            Availability::NoPermission { .. }
        ));
        let timed_out = ChannelPermissions {
            timed_out_until_ms: Some(61_000),
            ..permissions()
        };
        let Availability::TimedOut {
            until: Some(until), ..
        } = availability_for(&timed_out, timed_out.post, None, 1_000, now)
        else {
            panic!("expected a timeout");
        };
        assert_eq!(until - now, Duration::from_secs(60));
        // A timeout in the past is over.
        let over = ChannelPermissions {
            timed_out_until_ms: Some(500),
            ..permissions()
        };
        assert!(matches!(
            availability_for(&over, over.post, None, 1_000, now),
            Availability::Open { .. }
        ));
    }
}
