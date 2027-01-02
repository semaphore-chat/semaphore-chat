//! What to refetch after a gap, from the web client's `handleReconnect` table, including the reset
//! for a window detached from the live edge.
//!
//! The server has no event sequence numbers, so anything cached before a gap may have missed
//! events. `RealtimeEvent::Resumed` is the one exception: the socket survived, so nothing was lost.
//!
//! The web refetches every page of a window and swaps them in. Here a refetch merges by id instead,
//! so each surviving row keeps its `seq`, and a selection survives a reconnect.

use crate::backend::BackendError;
use crate::cache::{QueryKey, keys};
use crate::client::{Core, Effect, State, window_key};
use crate::commands::messages::{OpenFailure, open_failure};
use crate::commands::reading::{OPEN_AT_UNREAD_FROM, OPEN_COUNTS_WAIT_MS};
use crate::commands::{AROUND_LIMIT, Step, Want};
use crate::lifecycle::ConnectionState;
use crate::model::{Conversation, Landing, ViewKey, VoiceRoom};
use crate::platform::CoreError;
use crate::retry::{CAP_MS, RetryClass};
use crate::store::{
    LoadTarget, MAX_ROWS, PAGE_SIZE, Presence, ResyncFloor, ResyncOutcome, THREAD_PAGE_SIZE,
    read_failure_class,
};
use semaphore_wire::enums::MessagePageDirection;
use semaphore_wire::types::{AnchoredMessagesResponseDto, MessageDto};
use std::collections::HashSet;
use std::time::Duration;

/// `handleReconnect`'s queries, besides the message windows. `fixtures/cache/socket-rules.json`
/// is the web's list, and a test holds this to it.
pub const RECONNECT_INVALIDATES: &[&str] = &[
    "dmVoicePresenceControllerGetDmPresence",
    "notificationsControllerGetChannelOverride",
    "notificationsControllerGetChannelOverrides",
    "notificationsControllerGetNotifications",
    "notificationsControllerGetSettings",
    "notificationsControllerGetUnreadCount",
    "presenceControllerGetBulkPresence",
    "presenceControllerGetCommunityPresence",
    "readReceiptsControllerGetDmPeerReads",
    "readReceiptsControllerGetUnreadCounts",
    "voicePresenceControllerGetChannelPresence",
];

/// What the web keeps fresh some other way, and this client caches: both miss events during a gap.
const NATIVE_RECONNECT_INVALIDATES: &[&str] = &[
    keys::MEMBERS,
    // Role and membership events patch or refetch these; a gap may have hidden some.
    keys::ROLE_STYLES,
    keys::ONLINE_MEMBERS,
    // A channel's readers advance with no event (its receipts stay private), so a gap may have
    // missed them. A DM's are in the web's table above.
    keys::MESSAGE_READERS,
    // Friendship events missed during the gap: nothing else reads the list again.
    keys::FRIENDS,
    // Settings changed on another device send no event (keeping your voice out of replays).
    keys::APPEARANCE,
    // The web refetches its lists after a reconnect; soundboard changes missed in the gap would
    // otherwise stay until the next sound event.
    keys::SOUNDBOARD,
    keys::ENTRANCE_SOUND,
];

/// Fetched again at once on reconnect, used or not: no view's read asks for these (the call bar
/// and an incoming ring read DM call presence straight from the cache), so a stale one would stay.
/// Muted dimming and local notifications read the settings without asking for them, likewise.
const RECONNECT_FETCHES_NOW: &[&str] = &[keys::DM_VOICE_PRESENCE, keys::NOTIFY_SETTINGS];

/// Pages a resync may read past the ones the loaded rows fill (the web's `messageSync.ts`): room
/// for about 100 missed messages before it gives up and reads the window anew.
const SPARE_RESYNC_PAGES: usize = 4;
/// From this page on a resync waits before each one, so that the server's rate limit (100 requests
/// in 10 s) doesn't refuse a long one every time it starts over.
const PACED_AFTER_PAGES: usize = 10;
const PAGE_PACE: Duration = Duration::from_millis(150);
/// A reset whose reads around the first unread have failed this often reads the newest instead.
const TRIES_AROUND_UNREAD: u32 = 3;

/// What a new or changed message shows up in, besides the message windows: the web's
/// `handleFirstConnect`.
const FIRST_CONNECT_INVALIDATES: &[&str] = &[
    keys::UNREAD,
    keys::DM_PEER_READS,
    keys::NOTIFICATION_COUNT,
    keys::NOTIFICATIONS,
    keys::DMS,
    // Changes of who allows being recorded went unheard until the rooms were joined.
    keys::VOICE_PRESENCE,
    keys::DM_VOICE_PRESENCE,
];

impl State {
    /// The first connection is in its rooms. Nothing waited for it to load, so what was asked
    /// before may miss a message: the windows, and the counts messages move, are read again.
    /// A load still on its way is left to finish, and read again after.
    pub(crate) fn catch_up_first_connection(&mut self) {
        let conversations: Vec<Conversation> = self.windows.keys().cloned().collect();
        let mut marked: Vec<QueryKey> = conversations.iter().map(window_key).collect();
        for conversation in conversations {
            self.catch_up_live_edge(&conversation);
        }
        for op in FIRST_CONNECT_INVALIDATES {
            marked.extend(self.invalidate(&keys::op(op)));
        }
        self.note_invalidated(marked);
    }

    /// The server is not known to have joined this connection's rooms yet.
    fn awaits_rooms(&self) -> bool {
        self.rooms.is_some_and(|rooms| !rooms.joined)
    }

    /// A connection came back after a gap, and is in its rooms. `mark_window_stale` marked the
    /// windows when it connected. Returns what it marked.
    pub fn start_resync(&mut self) -> Vec<QueryKey> {
        let mut marked = Vec::new();
        // As TanStack Query's `invalidateQueries` does for queries with no active observer: they
        // go stale and are fetched when next read. Every view that reads one is told to read
        // again, so what is on screen is fetched now, and nothing else is.
        for op in RECONNECT_INVALIDATES
            .iter()
            .chain(NATIVE_RECONNECT_INVALIDATES)
            .filter(|op| !RECONNECT_FETCHES_NOW.contains(op))
        {
            marked.extend(self.mark_stale(&keys::op(op)));
        }
        for op in RECONNECT_FETCHES_NOW
            .iter()
            // W5-A's views without socket events, as that lane asked.
            .chain(crate::commands::community_admin::admin_keys::RECONNECT)
            // W6's views without socket events, per lane.
            .chain(
                crate::commands::instance_admin::RECONNECT
                    .iter()
                    .copied()
                    .flatten(),
            )
            // W7-A's GIF lists: no socket event tells a client they changed.
            .chain(crate::commands::gifs::keys::RECONNECT)
        {
            marked.extend(self.invalidate(&keys::op(op)));
        }
        // In a channel's call, the block list says whose entrance sounds are silent.
        if matches!(self.voice.room, Some(VoiceRoom::Channel { .. })) {
            self.ensure_query(keys::op(keys::FRIENDS));
        }
        let conversations: Vec<Conversation> = self.windows.keys().cloned().collect();
        let windows = conversations.len();
        for conversation in conversations {
            marked.push(window_key(&conversation));
            self.catch_up_live_edge(&conversation);
        }
        // An open that failed for want of a connection left nothing to resync: open it again.
        if let Some(main) = self.main_conversation.clone()
            && self.windows.get(&main).is_some_and(|window| {
                !window.is_loaded() && window.load.is_none() && window.retry_on_connect
            })
        {
            self.push_effect(Effect::ResetWindow(main, LoadTarget::Visit));
        }
        // An alert on screen may be for a request that ended during the gap: read the list
        // now, though nothing may be showing it.
        if !self.w2.friend_alerts.is_empty() {
            self.ensure_query(keys::op(keys::FRIENDS));
        }
        self.w2.level_gaps += 1;
        // Read now, not when a community is next shown: notifications follow the held levels.
        if !self.cache.keys_with_op(keys::CHANNEL_LEVEL).is_empty() {
            self.push_effect(Effect::ReadChannelLevels);
        }
        self.note_invalidated(marked.clone());
        log::debug!("resync start queries={} windows={}", marked.len(), windows);
        marked
    }

    /// The composer's rights and the user's timeout, read again for every community whose
    /// capabilities core holds. A gap hides `channelPermissionsUpdated`, role changes and
    /// `userTimedOut`, all of which invalidate this query on the web; running it on the first
    /// connection too costs one query per community already on screen.
    /// A first read still on its way counts too: it may have been answered during the gap.
    pub fn refresh_channel_capabilities(&mut self) {
        self.invalidate(&keys::op(keys::CAPABILITIES));
    }

    /// Marks matching queries stale without fetching them, and tells the views that read them.
    /// A fetch already on its way is marked dirty, so it is fetched again when it lands.
    pub(crate) fn mark_stale(&mut self, prefix: &QueryKey) -> Vec<QueryKey> {
        self.mark_fetches_dirty(prefix);
        let marked = self.cache.invalidate_prefix(prefix);
        for key in &marked {
            for view in self.views_reading(key) {
                self.view_changed(view);
            }
        }
        marked
    }

    /// The views whose reads ask for the reconnect table's queries.
    pub(crate) fn views_reading(&self, key: &QueryKey) -> Vec<ViewKey> {
        let community_views = || {
            self.cache
                .keys_with_op(keys::CHANNELS)
                .into_iter()
                .filter_map(|key| key.segments.get(1).cloned())
                .map(|community_id| ViewKey::Channels { community_id })
        };
        match key.op() {
            keys::VOICE_PRESENCE => {
                let channel_id = key.segments.get(1).map(String::as_str).unwrap_or_default();
                let community = self
                    .cache
                    .keys_with_op(keys::CHANNELS)
                    .into_iter()
                    .find(|key| {
                        self.cache
                            .channels(key)
                            .is_some_and(|channels| channels.iter().any(|c| c.id == channel_id))
                    });
                let mut views = vec![ViewKey::Voice];
                views.extend(
                    community
                        .and_then(|key| key.segments.get(1).cloned())
                        .map(|community_id| ViewKey::Channels { community_id }),
                );
                views
            }
            keys::DM_VOICE_PRESENCE => vec![ViewKey::Voice],
            keys::UNREAD => {
                let mut views = vec![
                    ViewKey::Badge,
                    ViewKey::Communities,
                    ViewKey::Rail,
                    ViewKey::DirectMessages,
                ];
                views.extend(community_views());
                views
            }
            keys::NOTIFICATION_COUNT => vec![ViewKey::Badge, ViewKey::Rail],
            keys::NOTIFICATIONS => vec![ViewKey::Notifications],
            // The channel list too: it dims muted channels, and its UI asks `load_channel_levels`
            // again when it changes.
            keys::CHANNEL_LEVEL => key
                .segments
                .get(1)
                .into_iter()
                .flat_map(|channel_id| {
                    let channel = ViewKey::ChannelNotifyLevel {
                        channel_id: channel_id.clone(),
                    };
                    let list = self
                        .community_of_channel(channel_id)
                        .map(|community_id| ViewKey::Channels { community_id });
                    std::iter::once(channel).chain(list)
                })
                .collect(),
            keys::FRIENDS => vec![ViewKey::Friends, ViewKey::Badge],
            keys::ROLE_STYLES => key
                .segments
                .get(1)
                .into_iter()
                .flat_map(|community_id| {
                    [
                        ViewKey::RoleStyles {
                            community_id: community_id.clone(),
                        },
                        ViewKey::Members {
                            community_id: community_id.clone(),
                        },
                    ]
                })
                .collect(),
            keys::MEMBERS | keys::ONLINE_MEMBERS => key
                .segments
                .get(1)
                .cloned()
                .map(|community_id| ViewKey::Members { community_id })
                .into_iter()
                .collect(),
            keys::PRESENCE => {
                let mut views = vec![ViewKey::DirectMessages, ViewKey::Friends];
                views.extend(
                    self.cache
                        .keys_with_op(keys::MEMBERS)
                        .into_iter()
                        .filter_map(|key| key.segments.get(1).cloned())
                        .map(|community_id| ViewKey::Members { community_id }),
                );
                views
            }
            keys::SOUNDBOARD => key
                .segments
                .get(1)
                .cloned()
                .map(|community_id| ViewKey::Soundboard { community_id })
                .into_iter()
                .collect(),
            keys::ENTRANCE_SOUND => key
                .segments
                .get(1)
                .cloned()
                .map(|community_id| ViewKey::EntranceSound { community_id })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// A window that may have missed events. A window detached from the live edge can't be recovered
    /// by a refetch, because its cursors no longer include the edge, so it's reset. One not on
    /// screen waits until it's opened.
    pub fn mark_window_stale(&mut self, conversation: &Conversation) {
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        if let Some(load) = &mut window.load {
            load.gapped = true;
        }
        // A mark sent as the socket went may never have arrived, and nothing says which: the
        // newest is marked again once the rows are current. The server only moves a mark forwards.
        window.marked = None;
        self.fall_behind(conversation);
    }

    /// The server joined the rooms, or is about to: what was read before may miss a message. Only
    /// rows that end at the newest can, so history loaded since the connection came stays as it
    /// is, and no answer, however late, takes a reader away from a jump or their first unread.
    /// History from before a gap is stale already, and reloads.
    pub(crate) fn catch_up_live_edge(&mut self, conversation: &Conversation) {
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        if let Some(load) = &mut window.load {
            load.before_rooms = true;
        }
        if window.is_detached_from_live_edge() && !window.stale {
            // Tells a page on its way, which may reach the newest (`Core::load_newer`).
            window.gaps += 1;
        } else {
            self.fall_behind(conversation);
        }
    }

    /// Marks loaded rows stale, and has them read again now if they're on screen and the server
    /// has joined the rooms (`RealtimeEvent::Subscribed`).
    fn fall_behind(&mut self, conversation: &Conversation) {
        let on_screen = self.is_on_screen(conversation);
        let waits = self.awaits_rooms();
        let Some(window) = self
            .windows
            .get_mut(conversation)
            .filter(|window| window.is_loaded())
        else {
            return;
        };
        window.mark_stale();
        window.gaps += 1;
        if !on_screen || waits {
            return;
        }
        if window.is_detached_from_live_edge() {
            self.request_reset(conversation, LoadTarget::Visit);
        } else {
            self.push_effect(Effect::ResyncWindow(conversation.clone()));
        }
    }

    /// Tries again the catch-up of a conversation on screen that is behind with nothing reading
    /// it. It asks what is true now rather than remembering failures, so no path can lose one.
    /// Returns how long until the next is due.
    pub(crate) fn retry_due_windows(&mut self, now: u64) -> Option<u64> {
        if self.connection != ConnectionState::Connected || self.awaits_rooms() {
            return None;
        }
        let mut next: Option<u64> = None;
        let conversations: Vec<Conversation> = [&self.main_conversation, &self.thread_conversation]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        for conversation in conversations {
            let Some(window) = self.windows.get_mut(&conversation) else {
                continue;
            };
            if window.place != Presence::Shown
                || !window.is_loaded()
                || !window.stale
                || window.catch_up.ended
                || window.catch_up.reading.is_some()
                || window.load.is_some()
                || window.reset_deferred.is_some()
            {
                continue;
            }
            let due = window
                .catch_up
                .retry_at_ms
                .max(window.catch_up.server_wait_until_ms);
            if now < due {
                next = Some(next.map_or(due - now, |next| next.min(due - now)));
                continue;
            }
            // A lease, so the next tick starts no second read. The read's end overwrites it.
            window.catch_up.retry_at_ms = now + CAP_MS;
            if window.is_detached_from_live_edge() {
                self.request_reset(&conversation, LoadTarget::Visit);
            } else {
                self.push_effect(Effect::ResyncWindow(conversation));
            }
        }
        next
    }

    /// Books a failed read of a stale window, and tidies up after a server that says the
    /// conversation is no longer there for this user.
    fn catch_up_failed(&mut self, conversation: &Conversation, failure: Option<&BackendError>) {
        let now = self.w4_platform.now_ms;
        let seed = self.retry_seed;
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        let Some(status) = window.catch_up_failed(failure, now, &window_key(conversation), seed)
        else {
            return;
        };
        // The list that says whether the conversation still exists.
        match conversation {
            Conversation::Thread { .. } => {
                if status == 404 {
                    // Emptied, but not current: opened again, it reads again.
                    window.apply_thread(Vec::new());
                    window.set_behind();
                    window.catch_up.ended = true;
                }
            }
            Conversation::Channel { id } => {
                if let Some(community_id) = self.community_of_channel(id) {
                    self.invalidate(&keys::scoped(keys::CHANNELS, &community_id));
                }
            }
            Conversation::DirectMessage { .. } => {
                self.invalidate(&keys::op(keys::DMS));
            }
        }
    }

    /// Opens a stale window again as a visit, as its rows can't be joined up with what it missed.
    /// They count as the detached rows they are: nothing new lands here until the reset, and
    /// neither it nor its retry settles for them, or reads the same catch-up again.
    fn reset_unbridged(&mut self, conversation: &Conversation) {
        if let Some(window) = self.windows.get_mut(conversation) {
            window.mark_detached();
        }
        // Off screen, it waits for the next open.
        if self.is_on_screen(conversation) {
            self.request_reset(conversation, LoadTarget::Visit);
        }
    }

    /// New rows for a window (`Newest` or `Visit`), unless a selection holds these: then when it
    /// lets go, and `Newest` wins if both were asked.
    pub(crate) fn request_reset(&mut self, conversation: &Conversation, target: LoadTarget) {
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        if window.is_held() {
            if window.reset_deferred != Some(LoadTarget::Newest) {
                window.reset_deferred = Some(target);
            }
        } else {
            self.push_effect(Effect::ResetWindow(conversation.clone(), target));
        }
    }
}

impl Core {
    /// A page of a conversation, newest first. A thread's replies come oldest first with a forward
    /// cursor, so they're not a page of this kind: see [`Core::fetch_thread`].
    pub(crate) async fn fetch_page(
        &self,
        conversation: &Conversation,
        token: Option<String>,
    ) -> Result<(Vec<MessageDto>, Option<String>), CoreError> {
        self.fetch_page_toward(conversation, token, None).await
    }

    /// As [`Core::fetch_page`], in a direction. Rows come newest first either way.
    pub(crate) async fn fetch_page_toward(
        &self,
        conversation: &Conversation,
        token: Option<String>,
        direction: Option<MessagePageDirection>,
    ) -> Result<(Vec<MessageDto>, Option<String>), CoreError> {
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        let session = self.read(|state| state.session_epoch);
        let page = match conversation {
            Conversation::Channel { id } => {
                services
                    .backend
                    .messages_controller_find_all_for_channel(
                        id.clone(),
                        token,
                        direction,
                        Some(PAGE_SIZE),
                    )
                    .await
            }
            Conversation::DirectMessage { id } => {
                services
                    .backend
                    .messages_controller_find_all_for_group(
                        id.clone(),
                        token,
                        direction,
                        Some(PAGE_SIZE),
                    )
                    .await
            }
            Conversation::Thread { .. } => {
                return Err(CoreError::Failed {
                    message: "a thread has no pages".into(),
                });
            }
        }
        .map_err(|error| self.read_failed(session, error))?;
        // An empty string and no token both mean the start.
        let token = page.continuation_token.filter(|token| !token.is_empty());
        Ok((page.messages, token))
    }

    /// Every reply in a thread, up to the row cap, oldest first.
    pub(crate) async fn fetch_thread(&self, parent: &str) -> Result<Vec<MessageDto>, CoreError> {
        self.fetch_thread_while(parent, &|| true).await
    }

    /// As [`Core::fetch_thread`], stopping early (with what it has) once `wanted` says no.
    async fn fetch_thread_while(
        &self,
        parent: &str,
        wanted: &(impl Fn() -> bool + Sync),
    ) -> Result<Vec<MessageDto>, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        let mut replies = Vec::new();
        let mut token = None;
        let session = self.read(|state| state.session_epoch);
        while wanted() {
            let page = services
                .backend
                .threads_controller_get_replies(parent.to_owned(), token, Some(THREAD_PAGE_SIZE))
                .await
                .map_err(|error| self.read_failed(session, error))?;
            replies.extend(page.replies);
            token = page.continuation_token.filter(|token| !token.is_empty());
            if token.is_none() || replies.len() >= MAX_ROWS {
                break;
            }
        }
        Ok(replies)
    }

    /// Runs a reload that fell due (`State::request_reset`). Seqs don't carry over: this is the
    /// reset the model warns about, so nothing does it while a span is held.
    pub(crate) async fn reset_window(&self, conversation: Conversation, target: LoadTarget) {
        let session = self.read(|state| state.session_epoch);
        if target == LoadTarget::Visit {
            // Where it lands depends on what arrived during the gap.
            self.fresh_counts().await;
        }
        let step = self.write(|state, now| {
            if state.session_epoch != session {
                return Step::Done;
            }
            // The server asked to be left alone: the timer reads it later.
            if state.windows.get(&conversation).is_some_and(|window| {
                window.is_loaded() && window.stale && now < window.catch_up.server_wait_until_ms
            }) {
                return Step::Done;
            }
            match target {
                LoadTarget::Newest => state.begin_open(&conversation, Want::Newest),
                LoadTarget::Visit => state.begin_reset_visit(&conversation),
                LoadTarget::Around(id) => state.begin_reload(&conversation, id),
            }
        });
        // Anything else is another call's load, or nothing to read.
        if let Step::Load(id) = step
            && let Err(error) = self.run_load(&conversation, id).await
        {
            log::warn!("resetting {conversation:?} failed: {error}");
        }
    }

    /// Reads the unread counts again if they're stale, and waits for them as an open does: at
    /// most [`OPEN_COUNTS_WAIT_MS`], and not while offline.
    async fn fresh_counts(&self) {
        let counts = keys::op(keys::UNREAD);
        let ended = self.counts_read_ended().notified();
        let mut ended = std::pin::pin!(ended);
        ended.as_mut().enable();
        let reading = self.write(|state, _| {
            if matches!(
                state.connection,
                ConnectionState::Offline | ConnectionState::Suspended
            ) {
                return false;
            }
            state.ensure_query(counts.clone());
            state.fetching.contains_key(&counts)
        });
        if reading {
            let wait = std::time::Duration::from_millis(OPEN_COUNTS_WAIT_MS);
            let _ = tokio::time::timeout(wait, ended).await;
        }
    }

    /// Fetches what the window's load asks for, then applies it and lands, unless another load
    /// has taken its place.
    pub(crate) async fn run_load(
        &self,
        conversation: &Conversation,
        id: u64,
    ) -> Result<(), CoreError> {
        // If this call is dropped mid-load, the guard still ends the load for any waiter.
        let mut guard = LoadGuard {
            core: self.clone(),
            conversation: conversation.clone(),
            id,
            settled: false,
        };
        let asked = self.write(|state, _| {
            let window = state.windows.get_mut(conversation)?;
            let mark = window.touch_mark();
            let given_up = window.is_loaded() && window.catch_up.attempts >= TRIES_AROUND_UNREAD;
            let load = window.load.as_mut()?;
            if load.id == id && load.reset && load.visit && given_up {
                load.target = LoadTarget::Newest;
            }
            (load.id == id).then(|| {
                load.asked_at = mark;
                (load.target.clone(), load.visit)
            })
        });
        // Superseded before it began: nothing to fetch.
        let Some((target, as_visit)) = asked else {
            return guard.settle(Err(cancelled()), None);
        };
        // Records the REST failure behind an error, which says when to ask again.
        let probe = self.probing();
        let mut fetched = probe.fetch_target(conversation, &target).await;
        // A jump's message that can't be read, though a visit which joined it goes on.
        let mut jump_failed = None;
        let mut failure = probe.take_probed_failure();
        if let Err(error) = &fetched
            && matches!(target, LoadTarget::Around(_))
        {
            let error = error.clone();
            let refused = failure
                .as_ref()
                .is_some_and(|error| matches!(error.status, 403 | 404));
            let permanent =
                refused || read_failure_class(failure.as_ref()) == RetryClass::Permanent;
            // A visit that can't read around its first unread reads the newest instead. A reset
            // whose rows still show is tried again first: the newest hides the unread.
            let again = self.write(|state, _| {
                let window = state.windows.get_mut(conversation)?;
                let loaded = window.is_loaded();
                let load = window.load.as_mut()?;
                let later = load.reset && loaded && !load.hides_rows && !permanent;
                (load.id == id && load.visit && !later).then(|| load.target = LoadTarget::Newest)
            });
            if again.is_some() {
                jump_failed = (!as_visit).then_some(error);
                fetched = probe.fetch_target(conversation, &LoadTarget::Newest).await;
                failure = probe.take_probed_failure();
            }
        }
        let settled = guard.settle(fetched, failure);
        jump_failed.map_or(settled, Err)
    }

    async fn fetch_target(
        &self,
        conversation: &Conversation,
        target: &LoadTarget,
    ) -> Result<Fetched, CoreError> {
        let session = self.read(|state| state.session_epoch);
        let LoadTarget::Around(message_id) = target else {
            let fetched = match conversation {
                Conversation::Thread { parent_message_id } => self
                    .fetch_thread(parent_message_id)
                    .await
                    .map(Fetched::Thread),
                _ => self
                    .fetch_page(conversation, None)
                    .await
                    .map(|(rows, token)| Fetched::Newest(rows, token)),
            }?;
            self.await_keys(fetched.rows(), session, &mut None).await;
            return Ok(fetched);
        };
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        let page = match conversation {
            Conversation::Channel { id } => {
                services
                    .backend
                    .messages_controller_find_around_for_channel(
                        id.clone(),
                        message_id.clone(),
                        Some(AROUND_LIMIT),
                    )
                    .await
            }
            Conversation::DirectMessage { id } => {
                services
                    .backend
                    .messages_controller_find_around_for_group(
                        id.clone(),
                        message_id.clone(),
                        Some(AROUND_LIMIT),
                    )
                    .await
            }
            Conversation::Thread { .. } => {
                return Err(CoreError::Failed {
                    message: "a thread has no pages".into(),
                });
            }
        }
        .map_err(|error| self.read_failed(session, error))?;
        self.await_keys(&page.messages, session, &mut None).await;
        Ok(Fetched::Around(page))
    }

    /// Reads from the live edge down to where the loaded rows begin, then merges.
    pub(crate) async fn resync_window(&self, conversation: Conversation) {
        let begun = self.write(|state, now| {
            let session = state.session_epoch;
            let window = state.windows.get_mut(&conversation)?;
            // A load on its way replaces these rows. One read per gap, and none before the server
            // allows it or after it refused.
            if !window.is_loaded()
                || window.load.is_some()
                || window.catch_up.ended
                || window.catch_up.reading == Some(window.gaps)
                || now < window.catch_up.server_wait_until_ms
            {
                return None;
            }
            window.catch_up.reading = Some(window.gaps);
            let floor = window.resync_floor();
            // At most the web's page cap: the pages that fill the row cap.
            let most = window.max_rows() / PAGE_SIZE as usize;
            // Past the row limit too: a reader up in the history keeps the oldest rows, so those
            // have to be read back, and they may have gone up there by the time it answers.
            let pages = (window.len().div_ceil(PAGE_SIZE as usize) + SPARE_RESYNC_PAGES)
                .min(most + SPARE_RESYNC_PAGES);
            let asked_at = window.touch_mark();
            let epoch = window.begin_fetch();
            Some((session, epoch, window.gaps, floor, (pages, most), asked_at))
        });
        let Some((session, epoch, gaps, floor, (pages, most), asked_at)) = begun else {
            return;
        };
        log::debug!("resync window start");
        // Outdated by a newer gap, new rows or another session: its answer would be dropped.
        let wanted_in = |state: &State| {
            state.session_epoch == session
                && state
                    .windows
                    .get(&conversation)
                    .is_some_and(|window| window.epoch == epoch && window.gaps == gaps)
        };
        let wanted = || self.read(wanted_in);
        let probe = self.probing();
        let fetched = probe
            .fetch_until(&conversation, &floor, pages, most, &wanted)
            .await;
        let failure = probe.take_probed_failure();
        if let Ok(read) = &fetched {
            self.await_keys(&read.rows, session, &mut None).await;
        }
        // Enough missed by a reader at the newest to take them to the first of it, which the counts
        // say. A client that follows its newest row would show, and read, only the end.
        let far_behind = |state: &State, rows: &[MessageDto]| {
            let window = state.windows.get(&conversation)?;
            let missed = window.missed_in(rows, state.me_id());
            let far = window.at_end && missed.count >= OPEN_AT_UNREAD_FROM as usize;
            let main = !matches!(conversation, Conversation::Thread { .. });
            (main && far && state.is_on_screen(&conversation)).then_some(missed)
        };
        if let Ok(read) = &fetched
            && wanted()
            && self.read(|state| far_behind(state, &read.rows).is_some())
        {
            self.fresh_counts().await;
        }
        self.write(|state, _| {
            if state.session_epoch != session {
                return;
            }
            let behind = match &fetched {
                Ok(read) if wanted_in(state) => far_behind(state, &read.rows),
                _ => None,
            };
            if let Some(missed) = &behind {
                state.count_missed(&conversation, missed.count);
            }
            if let Ok(read) = &fetched
                && wanted_in(state)
            {
                state.take_rows(&read.rows);
            }
            let (mut added, mut replaced) = (false, false);
            // Rows the server no longer has.
            let mut deleted: Vec<String> = Vec::new();
            let current;
            let unbridged = {
                let Some(window) = state
                    .windows
                    .get_mut(&conversation)
                    .filter(|window| window.is_own_read(epoch))
                else {
                    return;
                };
                if window.epoch == epoch && window.catch_up.reading == Some(gaps) {
                    window.catch_up.reading = None;
                }
                current = window.epoch == epoch && window.gaps == gaps;
                if let Ok(read) = &fetched
                    && current
                {
                    let before: HashSet<String> = window
                        .rows()
                        .map(|row| row.message.dto.id.clone())
                        .collect();
                    // Stopped at the cap short of the loaded rows: those it didn't reach may
                    // have changed unheard, so there's nothing to merge around. Nor is there
                    // when so much was missed that merging it would push out where it begins.
                    let no_room = behind.as_ref().is_some_and(|missed| {
                        missed.count + PAGE_SIZE as usize > window.max_rows()
                    });
                    let unread_rows = !read.complete && !window.at_end;
                    let outcome = if read.short || no_room || unread_rows {
                        ResyncOutcome::NeedsReset
                    } else {
                        // A thread can't page back down to its newest reply.
                        let stays =
                            !window.at_end && !matches!(conversation, Conversation::Thread { .. });
                        window.apply_resync(read.rows.clone(), read.token.is_none(), stays)
                    };
                    let gone = before.iter().filter(|id| window.is_tombstoned(id));
                    deleted.extend(gone.cloned());
                    match outcome {
                        ResyncOutcome::Merged => {
                            log::debug!("resync window outcome=merged rows={}", read.rows.len());
                            // Rows the reader may not have seen: a fresh report is needed.
                            added = window
                                .rows()
                                .any(|row| !before.contains(&row.message.dto.id));
                            false
                        }
                        // Rows that a selection holds, or an answer that may stop short of the
                        // first unread.
                        ResyncOutcome::NeedsReset
                            if window.is_held() || !read.complete || no_room =>
                        {
                            log::debug!("resync window outcome=reload rows={}", read.rows.len());
                            true
                        }
                        ResyncOutcome::NeedsReset => {
                            log::debug!("resync window outcome=reset rows={}", read.rows.len());
                            window.apply_live_page(read.rows.clone(), read.token.clone());
                            window.drop_before(asked_at);
                            replaced = true;
                            false
                        }
                    }
                } else {
                    false
                }
            };
            if let Conversation::DirectMessage { id: chat } = &conversation {
                for id in &deleted {
                    state.forget_sealed(chat, id);
                }
            }
            if unbridged {
                state.reset_unbridged(&conversation);
            }
            if let Some(window) = state.windows.get_mut(&conversation) {
                window.end_fetch();
            }
            if current && fetched.is_err() {
                state.catch_up_failed(&conversation, failure.as_ref());
            }
            if replaced {
                state.retake_marker(&conversation);
                let at = state.newest_landing(&conversation);
                state.land_reset(&conversation, at);
            } else if added && let Some(missed) = behind {
                state.land_after_gap(&conversation, missed.after);
            } else if added {
                state.land(&conversation, Landing::Kept);
            }
        });
        if let Err(error) = fetched {
            log::warn!("resync of {conversation:?} failed: {error}");
        }
    }

    /// Pages back until `floor` is reached, at most `pages` pages. Older rows may be loaded while
    /// this reads, so reaching it doesn't say the rows cover everything loaded.
    async fn fetch_until(
        &self,
        conversation: &Conversation,
        floor: &ResyncFloor,
        pages: usize,
        most: usize,
        wanted: &(impl Fn() -> bool + Sync),
    ) -> Result<CaughtUp, CoreError> {
        if let Conversation::Thread { parent_message_id } = conversation {
            let mut replies = self.fetch_thread_while(parent_message_id, wanted).await?;
            replies.reverse();
            return Ok(CaughtUp {
                rows: replies,
                token: None,
                complete: true,
                short: false,
            });
        }
        let mut rows = Vec::new();
        let mut token = None;
        let mut reached = false;
        for page in 0..pages {
            if page >= PACED_AFTER_PAGES {
                tokio::time::sleep(PAGE_PACE).await;
            }
            if !wanted() {
                break;
            }
            let (answer, next) = self.fetch_page(conversation, token).await?;
            reached = floor.is_reached_by(&answer);
            rows.extend(answer);
            token = next;
            if reached || token.is_none() {
                break;
            }
        }
        // At the full row cap the newest rows merge and the oldest are evicted, as before.
        let complete = reached || token.is_none();
        Ok(CaughtUp {
            rows,
            token,
            complete,
            short: !complete && pages < most,
        })
    }
}

/// What a resync read.
struct CaughtUp {
    /// Newest first, from the live edge.
    rows: Vec<MessageDto>,
    /// The token after them: `None` when they reach the start of the history.
    token: Option<String>,
    /// They reach the loaded rows' oldest, or the start.
    complete: bool,
    /// The page cap stopped it before that, with room for more rows.
    short: bool,
}

/// What a load read.
enum Fetched {
    Around(AnchoredMessagesResponseDto),
    /// Newest first, and the token after them.
    Newest(Vec<MessageDto>, Option<String>),
    Thread(Vec<MessageDto>),
}

impl Fetched {
    fn rows(&self) -> &[MessageDto] {
        match self {
            Self::Around(page) => &page.messages,
            Self::Newest(rows, _) | Self::Thread(rows) => rows,
        }
    }
}

/// Ends a load exactly once: with what it read, or as a failure if its call is dropped first.
struct LoadGuard {
    core: Core,
    conversation: Conversation,
    id: u64,
    settled: bool,
}

impl LoadGuard {
    fn settle(
        &mut self,
        fetched: Result<Fetched, CoreError>,
        failure: Option<BackendError>,
    ) -> Result<(), CoreError> {
        self.settled = true;
        self.core.write(|state, _| {
            state.finish_load(&self.conversation, self.id, fetched, failure.as_ref())
        })
    }
}

impl Drop for LoadGuard {
    fn drop(&mut self) {
        if !self.settled {
            let _ = self.settle(Err(cancelled()), None);
        }
    }
}

fn cancelled() -> CoreError {
    CoreError::Failed {
        message: "the load was canceled".into(),
    }
}

impl State {
    /// The end of load `id`. Only the window's current load may replace its rows or land.
    fn finish_load(
        &mut self,
        conversation: &Conversation,
        id: u64,
        fetched: Result<Fetched, CoreError>,
        failure: Option<&BackendError>,
    ) -> Result<(), CoreError> {
        let Some(window) = self.windows.get_mut(conversation) else {
            return fetched.map(|_| ());
        };
        // A window made since: the one this load was for is gone.
        if window.predates(id) {
            return Ok(());
        }
        let Some(load) = window.load.take_if(|load| load.id == id) else {
            // Superseded or cancelled: whoever did that answers for the rows.
            window.end_fetch();
            return Ok(());
        };
        let fetched = match fetched {
            Ok(fetched) => fetched,
            Err(error) => {
                let attached = !window.is_detached_from_live_edge();
                // Rows hidden for this load that still end at the newest are only behind: they
                // show again, and catch up. History that was to be replaced goes.
                let shown_again = load.hides_rows && window.is_loaded() && attached;
                if load.hides_rows && !attached {
                    window.unload();
                }
                if shown_again {
                    window.set_behind();
                }
                let loaded = window.is_loaded();
                if !loaded {
                    window.retry_on_connect = !matches!(
                        open_failure(&error),
                        OpenFailure::NotFound | OpenFailure::NoAccess
                    );
                }
                let stale = window.stale;
                window.end_fetch();
                load.done.send_replace(Some(Err(error.clone())));
                // A 404 around a message is about that message, not the conversation.
                let about_the_message = matches!(load.target, LoadTarget::Around(_))
                    && failure.is_some_and(|error| error.status == 404);
                if loaded && stale && !about_the_message {
                    self.catch_up_failed(conversation, failure);
                }
                if loaded {
                    if stale && attached {
                        self.push_effect(Effect::ResyncWindow(conversation.clone()));
                    } else if stale
                        && (load.gapped || load.before_rooms)
                        && self.is_on_screen(conversation)
                    {
                        // The reload this gap asked for gave way to this load.
                        self.request_reset(conversation, LoadTarget::Visit);
                    }
                    let at = if shown_again {
                        self.newest_landing(conversation)
                    } else {
                        Landing::Kept
                    };
                    self.land(conversation, at);
                }
                return Err(error);
            }
        };
        self.take_rows(fetched.rows());
        let Some(window) = self.windows.get_mut(conversation) else {
            return Ok(());
        };
        match fetched {
            Fetched::Around(page) => {
                let present = |token: Option<String>| token.filter(|token| !token.is_empty());
                window.apply_around_page(
                    page.messages,
                    present(page.older_continuation_token),
                    present(page.newer_continuation_token).is_some(),
                );
            }
            Fetched::Newest(rows, token) => window.apply_live_page(rows, token),
            Fetched::Thread(replies) => window.apply_thread(replies),
        }
        window.drop_before(load.asked_at);
        window.end_fetch();
        load.done.send_replace(Some(Ok(())));
        let detached = window.is_detached_from_live_edge();
        if load.reset {
            // The counts may have moved while it loaded.
            self.retake_marker(conversation);
        }
        let at = match &load.target {
            LoadTarget::Around(id) => self.landing_at(conversation, id.clone()),
            // A visit's newest page still lands at the divider when it holds the first unread.
            _ if load.visit => self.newest_landing(conversation),
            _ => Landing::Newest,
        };
        if load.reset && load.visit {
            self.land_reset(conversation, at);
        } else {
            self.land(conversation, at);
        }
        if load.gapped {
            match load.target {
                // A jump's history is read again where it is, so the gap doesn't undo the jump.
                LoadTarget::Around(id) if detached && self.is_on_screen(conversation) => {
                    if let Some(window) = self.windows.get_mut(conversation) {
                        window.set_behind();
                    }
                    self.request_reset(conversation, LoadTarget::Around(id));
                }
                _ => self.mark_window_stale(conversation),
            }
        } else if load.before_rooms {
            self.catch_up_live_edge(conversation);
        }
        Ok(())
    }

    /// Where rows ending at the newest put a reader: at the divider if they hold the first
    /// unread, else at the newest.
    pub(crate) fn newest_landing(&self, conversation: &Conversation) -> Landing {
        let unread = self.unread_target(conversation, true);
        let window = self.windows.get(conversation);
        unread
            .zip(window)
            .filter(|((anchor, _), window)| window.holds_row_after(anchor))
            .and_then(|((anchor, _), window)| window.seq_of(&anchor))
            .map_or(Landing::Newest, |after_seq| Landing::Unread { after_seq })
    }
}

pub(crate) fn unavailable(what: &str) -> CoreError {
    CoreError::Unavailable { what: what.into() }
}

pub(crate) fn failed(error: crate::backend::BackendError) -> CoreError {
    CoreError::Server {
        code: error.code.as_str().into_owned(),
        status: error.status,
        message: error.message,
        retryable: error.retryable,
        retry_after_ms: error.retry_after_ms,
    }
}
