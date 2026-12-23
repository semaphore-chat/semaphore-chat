//! What to refetch after a gap, from the web client's `handleReconnect` table, including the reset
//! for a window detached from the live edge.
//!
//! The server has no event sequence numbers, so anything cached before a gap may have missed
//! events. `RealtimeEvent::Resumed` is the one exception: the socket survived, so nothing was lost.
//!
//! The web refetches every page of a window and swaps them in. Here a refetch merges by id instead,
//! so each surviving row keeps its `seq`, and a selection survives a reconnect.

use crate::cache::{QueryKey, keys};
use crate::client::{Core, Effect, State, window_key};
use crate::commands::messages::{OpenFailure, open_failure};
use crate::commands::reading::OPEN_COUNTS_WAIT_MS;
use crate::commands::{AROUND_LIMIT, Step, Want};
use crate::lifecycle::ConnectionState;
use crate::model::{Conversation, Landing, ViewKey};
use crate::platform::CoreError;
use crate::store::{LoadTarget, MAX_ROWS, PAGE_SIZE, ResyncOutcome, THREAD_PAGE_SIZE};
use semaphore_wire::enums::MessagePageDirection;
use semaphore_wire::types::{AnchoredMessagesResponseDto, MessageDto};
use std::collections::HashSet;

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
];

/// Fetched again at once on reconnect, used or not: no view's read asks for these (the call bar
/// and an incoming ring read DM call presence straight from the cache), so a stale one would stay.
/// Muted dimming and local notifications read the settings without asking for them, likewise.
const RECONNECT_FETCHES_NOW: &[&str] = &[keys::DM_VOICE_PRESENCE, keys::NOTIFY_SETTINGS];

/// The most pages a resync reads looking for where the loaded rows begin: the web's page cap.
const MAX_RESYNC_PAGES: usize = MAX_ROWS / PAGE_SIZE as usize;

impl State {
    /// A connection came back after a gap. Returns what it marked.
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
        let conversations: Vec<Conversation> = self.windows.keys().cloned().collect();
        let windows = conversations.len();
        for conversation in conversations {
            marked.push(window_key(&conversation));
            self.mark_window_stale(&conversation);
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
        self.w2.no_level_list = false;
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
            _ => Vec::new(),
        }
    }

    /// A window that may have missed events. A window detached from the live edge can't be recovered
    /// by a refetch, because its cursors no longer include the edge, so it's reset. One not on
    /// screen waits until it's opened.
    pub fn mark_window_stale(&mut self, conversation: &Conversation) {
        let on_screen = self.is_on_screen(conversation);
        let Some(window) = self.windows.get_mut(conversation) else {
            return;
        };
        if let Some(load) = &mut window.load {
            load.gapped = true;
        }
        if !window.is_loaded() {
            return;
        }
        window.mark_stale();
        window.gaps += 1;
        if !on_screen {
            return;
        }
        if window.is_detached_from_live_edge() {
            self.request_reset(conversation, LoadTarget::Visit);
        } else {
            self.push_effect(Effect::ResyncWindow(conversation.clone()));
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
        .map_err(|error| self.backend_failed(error))?;
        // An empty string and no token both mean the start.
        let token = page.continuation_token.filter(|token| !token.is_empty());
        Ok((page.messages, token))
    }

    /// Every reply in a thread, up to the row cap, oldest first.
    pub(crate) async fn fetch_thread(&self, parent: &str) -> Result<Vec<MessageDto>, CoreError> {
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        let mut replies = Vec::new();
        let mut token = None;
        loop {
            let page = services
                .backend
                .threads_controller_get_replies(parent.to_owned(), token, Some(THREAD_PAGE_SIZE))
                .await
                .map_err(|error| self.backend_failed(error))?;
            replies.extend(page.replies);
            token = page.continuation_token.filter(|token| !token.is_empty());
            if token.is_none() || replies.len() >= MAX_ROWS {
                return Ok(replies);
            }
        }
    }

    /// Runs a reload that fell due (`State::request_reset`). Seqs don't carry over: this is the
    /// reset the model warns about, so nothing does it while a span is held.
    pub(crate) async fn reset_window(&self, conversation: Conversation, target: LoadTarget) {
        if target == LoadTarget::Visit {
            // Where it lands depends on what arrived during the gap.
            self.fresh_counts().await;
        }
        let step = self.write(|state, _| match target {
            LoadTarget::Newest => state.begin_open(&conversation, Want::Newest),
            LoadTarget::Visit => state.begin_reset_visit(&conversation),
            LoadTarget::Around(id) => state.begin_reload(&conversation, id),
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
        let asked = self.read(|state| {
            let load = state.windows.get(conversation)?.load.as_ref()?;
            (load.id == id).then(|| (load.target.clone(), load.visit))
        });
        // Superseded before it began: nothing to fetch.
        let Some((target, as_visit)) = asked else {
            return guard.settle(Err(cancelled()));
        };
        let mut fetched = self.fetch_target(conversation, &target).await;
        // A jump's message that can't be read, though a visit which joined it goes on.
        let mut jump_failed = None;
        if let Err(error) = &fetched
            && matches!(target, LoadTarget::Around(_))
        {
            let error = error.clone();
            // A visit that can't read around its first unread reads the newest instead.
            let again = self.write(|state, _| {
                let load = state.windows.get_mut(conversation)?.load.as_mut()?;
                (load.id == id && load.visit).then(|| load.target = LoadTarget::Newest)
            });
            if again.is_some() {
                jump_failed = (!as_visit).then_some(error);
                fetched = self.fetch_target(conversation, &LoadTarget::Newest).await;
            }
        }
        let settled = guard.settle(fetched);
        jump_failed.map_or(settled, Err)
    }

    async fn fetch_target(
        &self,
        conversation: &Conversation,
        target: &LoadTarget,
    ) -> Result<Fetched, CoreError> {
        let LoadTarget::Around(message_id) = target else {
            return match conversation {
                Conversation::Thread { parent_message_id } => self
                    .fetch_thread(parent_message_id)
                    .await
                    .map(Fetched::Thread),
                _ => self
                    .fetch_page(conversation, None)
                    .await
                    .map(|(rows, token)| Fetched::Newest(rows, token)),
            };
        };
        let services = self.services().ok_or_else(|| unavailable("the backend"))?;
        match conversation {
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
        .map(Fetched::Around)
        .map_err(|error| self.backend_failed(error))
    }

    /// Reads from the live edge down to where the loaded rows begin, then merges.
    pub(crate) async fn resync_window(&self, conversation: Conversation) {
        let begun = self.write(|state, _| {
            let window = state.windows.get_mut(&conversation)?;
            // A load on its way replaces these rows.
            (window.is_loaded() && window.load.is_none()).then(|| {
                let epoch = window.begin_fetch();
                let oldest = window.oldest_settled_id().map(str::to_owned);
                (epoch, window.gaps, oldest)
            })
        });
        let Some((epoch, gaps, oldest)) = begun else {
            return;
        };
        log::debug!("resync window start");
        let fetched = self.fetch_until(&conversation, oldest.as_deref()).await;
        self.write(|state, _| {
            let (mut added, mut replaced) = (false, false);
            let held = {
                let Some(window) = state.windows.get_mut(&conversation) else {
                    return;
                };
                if let Ok((rows, token, reaches_oldest)) = &fetched
                    && window.epoch == epoch
                    && window.gaps == gaps
                {
                    let before: HashSet<String> = window
                        .rows()
                        .map(|row| row.message.dto.id.clone())
                        .collect();
                    match window.apply_resync(rows.clone(), *reaches_oldest) {
                        ResyncOutcome::Merged => {
                            log::debug!("resync window outcome=merged rows={}", rows.len());
                            // Rows the reader may not have seen: a fresh report is needed.
                            added = window
                                .rows()
                                .any(|row| !before.contains(&row.message.dto.id));
                            false
                        }
                        ResyncOutcome::NeedsReset if window.is_held() => {
                            log::debug!("resync window outcome=deferred rows={}", rows.len());
                            true
                        }
                        ResyncOutcome::NeedsReset => {
                            log::debug!("resync window outcome=reset rows={}", rows.len());
                            window.apply_live_page(rows.clone(), token.clone());
                            window.drop_before_gap();
                            replaced = true;
                            false
                        }
                    }
                } else {
                    false
                }
            };
            if held {
                // The gap is too big to bridge, and these rows can't go yet. Treat them as the
                // detached rows they are: nothing new lands here until the reset.
                if let Some(window) = state.windows.get_mut(&conversation) {
                    window.mark_detached();
                }
                state.request_reset(&conversation, LoadTarget::Newest);
            }
            if let Some(window) = state.windows.get_mut(&conversation) {
                window.end_fetch();
            }
            if replaced {
                state.retake_marker(&conversation);
                let at = state.newest_landing(&conversation);
                state.land(&conversation, at);
            } else if added {
                state.land(&conversation, Landing::Kept);
            }
        });
        if let Err(error) = fetched {
            log::warn!("resync of {conversation:?} failed: {error}");
        }
    }

    /// Pages back until `oldest` is read. `(rows newest first, the token after them, whether they
    /// reach the start of the history)`. Older rows may be loaded while this reads, so finding
    /// `oldest` doesn't say the rows cover everything loaded.
    async fn fetch_until(
        &self,
        conversation: &Conversation,
        oldest: Option<&str>,
    ) -> Result<(Vec<MessageDto>, Option<String>, bool), CoreError> {
        if let Conversation::Thread { parent_message_id } = conversation {
            let mut replies = self.fetch_thread(parent_message_id).await?;
            replies.reverse();
            return Ok((replies, None, true));
        }
        let mut rows = Vec::new();
        let mut token = None;
        for _ in 0..MAX_RESYNC_PAGES {
            let (page, next) = self.fetch_page(conversation, token).await?;
            rows.extend(page);
            token = next;
            let reached = oldest.is_some_and(|id| rows.iter().any(|row| row.id == id));
            if reached || token.is_none() {
                break;
            }
        }
        let reaches_oldest = token.is_none();
        Ok((rows, token, reaches_oldest))
    }
}

/// What a load read.
enum Fetched {
    Around(AnchoredMessagesResponseDto),
    /// Newest first, and the token after them.
    Newest(Vec<MessageDto>, Option<String>),
    Thread(Vec<MessageDto>),
}

/// Ends a load exactly once: with what it read, or as a failure if its call is dropped first.
struct LoadGuard {
    core: Core,
    conversation: Conversation,
    id: u64,
    settled: bool,
}

impl LoadGuard {
    fn settle(&mut self, fetched: Result<Fetched, CoreError>) -> Result<(), CoreError> {
        self.settled = true;
        self.core
            .write(|state, _| state.finish_load(&self.conversation, self.id, fetched))
    }
}

impl Drop for LoadGuard {
    fn drop(&mut self) {
        if !self.settled {
            let _ = self.settle(Err(cancelled()));
        }
    }
}

fn cancelled() -> CoreError {
    CoreError::Failed {
        message: "the load was cancelled".into(),
    }
}

impl State {
    /// The end of load `id`. Only the window's current load may replace its rows or land.
    fn finish_load(
        &mut self,
        conversation: &Conversation,
        id: u64,
        fetched: Result<Fetched, CoreError>,
    ) -> Result<(), CoreError> {
        let Some(window) = self.windows.get_mut(conversation) else {
            return fetched.map(|_| ());
        };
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
                window.stale |= shown_again;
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
                if loaded {
                    if stale && attached {
                        self.push_effect(Effect::ResyncWindow(conversation.clone()));
                    } else if stale && load.gapped && self.is_on_screen(conversation) {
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
        if !load.gapped {
            window.drop_before_gap();
        }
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
        self.land(conversation, at);
        if load.gapped {
            match load.target {
                // A jump's history is read again where it is, so the gap doesn't undo the jump.
                LoadTarget::Around(id) if detached && self.is_on_screen(conversation) => {
                    if let Some(window) = self.windows.get_mut(conversation) {
                        window.stale = true;
                    }
                    self.request_reset(conversation, LoadTarget::Around(id));
                }
                _ => self.mark_window_stale(conversation),
            }
        }
        Ok(())
    }

    /// Where rows ending at the newest put a reader: at the divider if they hold the first
    /// unread, else at the newest.
    fn newest_landing(&self, conversation: &Conversation) -> Landing {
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
    CoreError::Failed {
        message: error.to_string(),
    }
}
