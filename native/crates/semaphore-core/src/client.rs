//! `Core`: the facade a UI or binding layer holds, and the one place state changes.
//!
//! **Single writer.** Every change runs through [`Core::write`], under one lock, and no lock is
//! held across an `await` or while calling out. A change leaves events in an outbox. One caller at
//! a time delivers them, in order, outside the lock, so a sink can call straight back into core
//! and still sees events in the order state changed. A caller that makes a change meanwhile leaves
//! its events to that one and returns before they are out: [`Core::events_delivered`] waits for
//! them.
//!
//! **Coalescing.** Changes made in one `write` become one set of events: list changes as the
//! smallest ops between what the UI has and what's there now, views once each.
//!
//! **Background work.** A command can't wait on what an event sets off, and core owns no runtime,
//! so work queues up as [`Effect`]s for [`Core::drive`], which a host runs on its own executor.

use crate::backend::{Backend, BackendError};
use crate::cache::{QueryCache, QueryKey, keys};
use crate::lifecycle::{ConnectionState, NetworkState, ResyncPlan};
use crate::model::{
    Conversation, JoinFailureClass, LocalShare, SessionState, SignOutReason, UserView, ViewKey,
    VoiceView,
};
use crate::platform::{Clock, CoreEvent, EventSink, MediaEngine};
use crate::realtime::Realtime;
use crate::retry::FailedQueries;
use crate::send::PendingSend;
use crate::store::{LoadTarget, Presence, Window, channel_ref, project};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Poll, Waker};

/// The server sends `tokenExpiring` this long before expiry. While suspended we can miss
/// that event, so on the way back we compare against the wall clock using the same margin.
pub(crate) const TOKEN_REFRESH_MARGIN_MS: u64 = 120_000;

/// Conversations kept loaded, besides those on screen, held or still sending.
const KEPT_WINDOWS: usize = 8;

/// What a working core talks to. Without these, commands fail with `CoreError::Unavailable`.
#[derive(Clone)]
pub struct Services {
    pub backend: Arc<dyn Backend>,
    pub realtime: Arc<dyn Realtime>,
    /// Voice is optional: without it, `join_voice` is unavailable.
    pub media: Option<Arc<dyn MediaEngine>>,
}

/// Background work for [`Core::drive`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    FetchQuery(QueryKey),
    /// A DM send is over: the encryption rules drop what they keep of it.
    DmDone(String),
    /// Tell the engine the call's channel changed its bitrate.
    ChannelBitrate,
    /// A join went ahead without its channel's bitrate: read it for the running call.
    ReadChannelBitrate,
    /// W2: read the channel levels held again, after a gap.
    ReadChannelLevels,
    /// Ask again for online member lists, once their turn comes (`commands::role_styles`).
    RefetchOnline,
    /// Send the words kept on the device to a server that has gained the dictionary, in this
    /// session (`commands::dictionary`).
    UploadDeviceDictionary(u64),
    ResyncWindow(Conversation),
    ResetWindow(Conversation, LoadTarget),
    /// Mark a conversation read up to this message: the reader is at the newest.
    MarkRead(Conversation, String),
    Send(String),
    /// The media engine ended the call, so the server should hear this client has left it.
    LeavePresence(String),
    /// The server should hear whether I'm deafened (`commands::voice`, the one sender of it).
    SendDeafen,
    /// Tells the server whether this app keeps voices, until it has the latest.
    SendReplayVoices,
    /// Hands the engine who may be recorded.
    ReplayRules,
    /// The session ended under a live call: the engine leaves the room. No presence call, because
    /// the session that would make it is gone.
    /// Carries the number of the call that ended: a join since has the engine now.
    EndCall(u64),
    /// Upload this send's waiting files.
    Upload(String),
    /// Release a pending attachment slot on this message: a file the user gave up on. The upload
    /// id makes each removal its own effect, so two quick removals aren't taken for one.
    ReleaseSlot {
        message_id: String,
        upload_id: u64,
    },
    /// Delete a message left empty when its last file was removed.
    DropEmptyMessage {
        message_id: String,
        upload_id: u64,
    },
    /// Read a message again after a `deleteMessage`, for a reader who may see removed ones: a
    /// moderator's removal keeps the row, a delete takes it away.
    RefetchMessage(String),
    /// W2: tell the server the user went idle or came back, without waiting for the heartbeat.
    Idle(bool),
    /// W2: read these notifications, as the web's auto-mark does when their conversation is open.
    AutoReadNotifications(Vec<String>),
    /// W3: wait for the browser on this sign-in attempt's listener, then redeem its code.
    BrowserSignIn(u64),
    /// Time out this app-link sign-in attempt at its deadline, unless it ends first.
    AppSignInDeadline(u64),
    /// Watch the code this session shows, numbered so (`commands::device_link`).
    ShowCodeWatch(u64),
    /// Sign in with a code: connect, claim, wait and redeem.
    CodeSignIn(u64),
    /// W3: read this invite, before anyone signs in.
    FetchInvite(String),
    /// Soundboard (#1309): fetch and start the play numbered so (`commands/soundboard_events.rs`).
    PlaySound(u64),
    /// Its badge's 2 s, and how long it is kept while it doesn't sound here.
    SoundBadge(u64),
    /// It ends, this many ms after it started.
    SoundEnds(u64, u64),
    /// A held entrance's limit (`soundboard_events.rs`): the play.
    CutSound(u64),
    /// The engine stops an event sound.
    StopSound(String),
    /// The engine stops its own `soundboard` track's sound.
    StopSoundTrack,
    /// Tell the server I stopped my sound.
    PostSoundStop {
        channel_id: String,
        play_id: String,
    },
    /// The 429's wait is over.
    SoundCooldownEnds(u64),
    /// Read the call's community's sounds ahead of the first play, after this long.
    PreloadSounds {
        call: u64,
        delay_ms: u64,
    },
    /// W4: hold off sleep, or stop holding it. `n` numbers each change, so a quick on-off-on isn't
    /// taken for a repeat and dropped.
    KeepAwake {
        on: bool,
        n: u64,
    },
    /// W4: start the replay buffer of the share in this call.
    StartReplay(u64),
    /// W4: stop the replay buffer.
    StopReplay,
    /// W4: tell the server this user declined the ringing DM call. Best-effort: the ring has
    /// already stopped, and only `epoch`'s session sends it.
    DeclineDmCall {
        dm_group_id: String,
        epoch: u64,
    },
    /// W4: one failed join, for the server's log (`POST /voice/diagnostics/join-failure`).
    /// Best-effort: a failed send changes nothing the user sees.
    ReportJoinFailure(JoinFailureReport),
}

/// A failed join on its way to the server's log: what the web's `reportJoinFailure` sends, with
/// nothing else (no token, no URL, no DM group id). Built when the failure is recorded, so the
/// `epoch` and the redacted message are the ones the debug panel keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JoinFailureReport {
    pub(crate) class: JoinFailureClass,
    /// Already through [`crate::redact`] and capped to the backend's 500 characters.
    pub(crate) message: String,
    pub(crate) duration_ms: u64,
    /// The channel for a channel join; a DM call sends none.
    pub(crate) channel_id: Option<String>,
    pub(crate) is_dm: bool,
    /// The session that failed the join: a report from before a sign-out is dropped.
    pub(crate) epoch: u64,
}

/// How far the server is with joining this connection's rooms.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rooms {
    /// It follows a gap: an earlier connection was lost.
    pub after_gap: bool,
    /// `RealtimeEvent::Subscribed` came. Nothing is caught up before that.
    pub joined: bool,
}

pub(crate) struct State {
    pub cache: QueryCache,
    /// True while a fetch for this key runs and the answer is already out of date.
    pub fetching: HashMap<QueryKey, bool>,
    /// Queries whose last fetch failed, shown by a view or not: each waits out a backoff before
    /// it's fetched again, so a UI that reads on every frame can't turn one failure into a stream
    /// of requests (`crate::retry`).
    pub failed_queries: FailedQueries,
    /// Seeds the retry jitter: this core's start time, so clients that failed together spread out.
    pub retry_seed: u64,
    pub online_refetch: crate::commands::role_styles::OnlineRefetch,
    /// Role styles and online lists that have failed this session: a member list drawn without
    /// them doesn't go back to waiting when they are asked again.
    pub failed_extras: HashSet<QueryKey>,
    /// Each community's role styles, indexed (`commands::role_styles`).
    pub style_indexes: HashMap<String, Arc<crate::commands::role_styles::StyleIndex>>,
    /// Why the last session ended. Cleared by the next sign-in.
    pub sign_out_reason: Option<SignOutReason>,
    /// Why the server said it is ending the live session (`sessionTerminated`), until the session
    /// ends and takes it (`end_session`). The reason only picks which of our sentences is shown;
    /// it ends nothing. Forgotten by a connect, a sign-in and a sign-out, so a reason the session
    /// survived is never shown later.
    pub termination: Option<SignOutReason>,
    /// Numbers every way a session starts (sign-in, restore, browser redeem), and ends with a
    /// sign-out or `cancel_restore`: a result that finds another number here is stale and writes
    /// nothing.
    pub sign_in_attempt: u64,
    /// Whether the attempt numbered `sign_in_attempt` is a new sign-in (password, registration
    /// that signs in, or browser redeem), not a restore. Superseding it abandons any login the
    /// backend holds; a restore's rotated token must be kept.
    pub sign_in_is_new: bool,
    pub windows: HashMap<Conversation, Window>,
    pub main_conversation: Option<Conversation>,
    pub thread_conversation: Option<Conversation>,
    pub use_counter: u64,
    /// Numbers every load, across sessions.
    pub next_load: u64,
    /// Numbers every landing, across sessions.
    pub next_landing: u64,
    /// Landings to send after this change's rows.
    pub landings: Vec<CoreEvent>,
    pub focused: bool,
    /// The host's own "notify on this device" switch ([`Core::set_device_notifications`]).
    pub device_notifications: Option<bool>,
    pub sends: HashMap<String, PendingSend>,
    /// How many sends were begun: each takes its number from this.
    pub(crate) send_count: u64,
    /// Held by the DM send whose turn it is, per conversation. Waiters are served in the order
    /// they came, so a later message doesn't overtake one that still waits to leave.
    pub(crate) send_turns: HashMap<Conversation, Arc<tokio::sync::Mutex<()>>>,
    /// Slow-mode waits, by channel.
    pub slowmode: crate::commands::slowmode::SlowmodeMarks,
    /// Sends that were still unsettled when a session ended: gone from [`Self::sends`] without
    /// being delivered, so `send_state` reports them failed rather than gone. Bounded.
    pub ended_sends: std::collections::VecDeque<String>,
    /// Files on their way to messages this client sent, by the send's nonce.
    pub uploads: HashMap<String, crate::uploads::UploadJob>,
    pub next_upload_id: u64,
    /// What `ViewKey::Outgoing` last announced.
    outgoing: crate::model::OutgoingView,
    /// Counts the network coming back or changing: an upload that got no answer on an earlier
    /// one is tried again.
    pub(crate) network_epoch: u64,
    pub typing: HashMap<Conversation, Vec<(String, u64)>>,
    /// Unread mention notifications, so one being read can take its count back off.
    pub mention_notifications: HashMap<String, Conversation>,
    /// Edit, delete, pin and react: `commands/actions.rs`.
    pub actions: crate::commands::actions::ActionsState,
    /// Threads, search, the unread divider and links: `commands/reading.rs`.
    pub reading: crate::commands::reading::ReadingState,
    /// W2's DMs, friends and notifications.
    pub w2: crate::commands::notify::W2State,
    /// W3's profile edits, sessions and appearance: gone with the session.
    pub w3: crate::commands::account::W3State,
    /// The spelling dictionary's pending changes and device words: gone with the session.
    pub dictionary: crate::commands::dictionary::DictionaryState,
    /// W4's incoming call: gone with the session.
    pub w4: crate::commands::calls::W4State,
    /// W5-A's pending changes and errors: gone with the session.
    pub w5a: crate::commands::community_admin::W5aState,
    /// W5-B's pending changes, the removals already announced, the moderation log's paging.
    pub w5b: crate::commands::moderation::W5bState,
    /// W6's lanes' state (`commands/instance_admin/`): gone with the session.
    pub w6: crate::commands::instance_admin::W6State,
    /// W7-A's state (`commands/gifs.rs`): gone with the session.
    pub w7: crate::commands::gifs::GifsState,
    /// This install's choices the views depend on (`commands/local.rs`): they outlive sessions.
    pub local: crate::commands::local::LocalState,
    /// W4's platform seams (the sleep inhibitor): they outlive sessions.
    pub w4_platform: crate::commands::calls::W4Platform,
    /// W3's signed-out work (the server in use, invites, sign in with browser): it outlives sessions.
    pub auth: crate::commands::browser_sign_in::AuthState,
    /// Signing in with a code, both halves: the signed-in one is gone with the session.
    pub device_link: crate::commands::device_link::DeviceLinkState,
    /// Encrypted chats' device engine (`e2ee`): what wakes it and what it shows.
    pub(crate) e2ee: crate::e2ee::Signals,
    /// Sealed messages and what was opened of them: gone with the session.
    pub(crate) sealed: crate::e2ee::chat::opened::Chats,
    /// Numbers each session: bumped at sign-out, so work begun in one session can tell, when it
    /// finishes, that the session it belonged to is over.
    pub session_epoch: u64,
    /// Numbers every optimistic change, across sessions: never reset, so a change of one session
    /// can't be taken for a change of the next.
    next_change: u64,
    pub session: SessionState,
    pub me: Option<UserView>,
    pub voice: VoiceView,
    /// What the media engine last reported about the call in `voice`.
    pub media: Option<VoiceView>,
    /// The number of the last `join_voice`: reports carrying another are from some other call.
    pub call: u64,
    /// The server a call of this app's is on, when that isn't this core's
    /// ([`Core::set_call_elsewhere`]): its name.
    pub call_elsewhere: Option<String>,
    /// The one sender of my deafen state is at work.
    pub deafen_sending: bool,
    /// A deafen change the server hasn't confirmed.
    pub deafen_unsent: bool,
    /// Raised with every [`Effect::SendDeafen`]: the sender stops only if it hasn't moved since it
    /// built its request.
    pub deafen_change: u64,
    /// The engine said this call ended before `join_voice` had finished, with why.
    pub call_ended_early: Option<Option<String>>,
    /// Numbers the camera and screen share commands, so one that finishes after a newer one
    /// changes nothing.
    pub camera_ask: u64,
    /// A camera failure the engine newly reported, the latest report still saying so: a start
    /// that answers afterwards shows it.
    pub camera_new_failure: Option<LocalShare>,
    /// The same for the screen share.
    pub screen_new_failure: Option<LocalShare>,
    /// And for the screen share's audio.
    pub screen_audio_new_failure: Option<LocalShare>,
    pub screen_ask: u64,
    pub connection: ConnectionState,
    pub network: NetworkState,
    /// A connection has been up, so the next one follows a gap: the web's `hasConnectedRef`.
    pub had_connection: bool,
    /// The connection that is up, if any.
    pub rooms: Option<Rooms>,
    pub token_expires_at_ms: Option<u64>,
    pub effects: VecDeque<Effect>,
    pub driver: Option<Waker>,
    pub shutdown: bool,
    invalidated: Vec<QueryKey>,
    views: Vec<ViewKey>,
    outbox: Vec<CoreEvent>,
    delivering: bool,
    /// Batches of the outbox handed to the sink so far.
    delivered: u64,
    pub(crate) has_services: bool,
    /// A session was established while suspended, so its socket was never asked to connect:
    /// the next reconnect that `resume` or `network_changed` decides on connects it instead.
    pub(crate) connect_on_resume: bool,
}

impl State {
    fn new(has_services: bool) -> Self {
        Self {
            cache: QueryCache::default(),
            fetching: HashMap::new(),
            failed_queries: FailedQueries::default(),
            retry_seed: 0,
            online_refetch: Default::default(),
            failed_extras: Default::default(),
            style_indexes: Default::default(),
            sign_out_reason: None,
            termination: None,
            sign_in_attempt: 0,
            sign_in_is_new: false,
            windows: HashMap::new(),
            main_conversation: None,
            thread_conversation: None,
            use_counter: 0,
            next_load: 0,
            next_landing: 0,
            landings: Vec::new(),
            focused: true,
            device_notifications: None,
            sends: HashMap::new(),
            send_count: 0,
            send_turns: HashMap::new(),
            slowmode: Default::default(),
            ended_sends: Default::default(),
            uploads: HashMap::new(),
            next_upload_id: 0,
            outgoing: Default::default(),
            network_epoch: 0,
            typing: HashMap::new(),
            mention_notifications: HashMap::new(),
            actions: Default::default(),
            reading: Default::default(),
            w2: Default::default(),
            w3: Default::default(),
            dictionary: Default::default(),
            w4: Default::default(),
            w5a: Default::default(),
            w5b: Default::default(),
            w6: Default::default(),
            w7: Default::default(),
            local: Default::default(),
            w4_platform: Default::default(),
            auth: Default::default(),
            device_link: Default::default(),
            e2ee: Default::default(),
            sealed: Default::default(),
            session_epoch: 0,
            next_change: 0,
            session: SessionState::SignedOut,
            me: None,
            voice: VoiceView::default(),
            media: None,
            call: 0,
            call_elsewhere: None,
            deafen_sending: false,
            deafen_unsent: false,
            deafen_change: 0,
            call_ended_early: None,
            camera_ask: 0,
            camera_new_failure: None,
            screen_new_failure: None,
            screen_audio_new_failure: None,
            screen_ask: 0,
            connection: ConnectionState::Disconnected,
            network: NetworkState::Available,
            had_connection: false,
            rooms: None,
            token_expires_at_ms: None,
            effects: VecDeque::new(),
            driver: None,
            shutdown: false,
            invalidated: Vec::new(),
            views: Vec::new(),
            outbox: Vec::new(),
            delivering: false,
            delivered: 0,
            has_services,
            connect_on_resume: false,
        }
    }

    /// A new change number, unique for the life of this core.
    pub fn next_change(&mut self) -> u64 {
        self.next_change += 1;
        self.next_change
    }

    pub fn me_id(&self) -> &str {
        self.me.as_ref().map_or("", |me| me.id.as_str())
    }

    pub fn set_connection(&mut self, connection: ConnectionState) {
        if self.connection != connection {
            // Suspending and resuming stop and start the engine's calls.
            self.e2ee.wake();
            log::debug!("connection state={connection:?}");
            self.connection = connection;
            if connection == ConnectionState::Connected {
                self.retry_failed_marks();
                self.resend_deafen();
            }
            self.outbox
                .push(CoreEvent::ConnectionChanged { state: connection });
        }
    }

    /// An event other than a view change or a list change, such as `CoreEvent::Notify`.
    pub(crate) fn push_event(&mut self, event: CoreEvent) {
        self.outbox.push(event);
    }

    pub fn view_changed(&mut self, view: ViewKey) {
        if !self.views.contains(&view) {
            self.views.push(view);
        }
    }

    pub fn note_invalidated(&mut self, keys: Vec<QueryKey>) {
        for key in keys {
            if !self.invalidated.contains(&key) {
                self.invalidated.push(key);
            }
        }
    }

    pub fn push_effect(&mut self, effect: Effect) {
        if !self.effects.contains(&effect) {
            self.effects.push_back(effect);
        }
    }

    /// Fetches a query that's missing or stale, unless a fetch is already running. A read asks for
    /// what it needs, as `useQuery` does on mount.
    pub fn ensure_query(&mut self, key: QueryKey) {
        if !self.has_services || self.me.is_none() {
            return;
        }
        let fresh = self.cache.get(&key).is_some_and(|entry| !entry.stale);
        let waiting = self.failed_queries.waiting(&key, self.w4_platform.now_ms);
        if !fresh && !self.fetching.contains_key(&key) && !waiting {
            log::debug!("cache miss op={}", key.op());
            self.fetching.insert(key.clone(), false);
            self.push_effect(Effect::FetchQuery(key));
        }
    }

    /// Marks matching queries and windows stale and refetches those in use. Keeps the data, so a
    /// UI can show it meanwhile.
    pub fn invalidate(&mut self, prefix: &QueryKey) -> Vec<QueryKey> {
        // A read on its way may have been answered before the change. One whose key has no entry
        // yet (its first read) has nothing for the cache to mark, so it is marked here (#1062).
        // Before the retries below: a read started now is answered after the change.
        self.mark_fetches_dirty(prefix);
        // Failures under it may be asked again at once: the data they failed on has changed. One a
        // view shows is fetched now; the rest wait for their next read.
        let mut retried = Vec::new();
        for key in self.failed_queries.release_prefix(prefix) {
            if self.has_services && self.me.is_some() && !self.fetching.contains_key(&key) {
                self.fetching.insert(key.clone(), false);
                self.effects.push_back(Effect::FetchQuery(key.clone()));
                retried.push(key);
            }
        }
        let mut marked = self.cache.invalidate_prefix(prefix);
        for key in &marked {
            match self.fetching.get_mut(key) {
                Some(_) if retried.contains(key) => {}
                Some(dirty) => *dirty = true,
                None if self.has_services && self.me.is_some() => {
                    self.fetching.insert(key.clone(), false);
                    self.effects.push_back(Effect::FetchQuery(key.clone()));
                }
                None => {}
            }
        }
        let conversations: Vec<Conversation> = self
            .windows
            .keys()
            .filter(|conversation| window_key(conversation).starts_with(prefix))
            .cloned()
            .collect();
        for conversation in conversations {
            marked.push(window_key(&conversation));
            self.mark_window_stale(&conversation);
        }
        self.note_invalidated(marked.clone());
        marked
    }

    /// Every read on its way under `prefix`, cached or not, is fetched again when it lands: its
    /// answer may be from before whatever made the caller invalidate.
    pub(crate) fn mark_fetches_dirty(&mut self, prefix: &QueryKey) {
        for (key, dirty) in &mut self.fetching {
            if key.starts_with(prefix) {
                *dirty = true;
            }
        }
    }

    /// A direct update to a query being fetched: the answer on its way is already old.
    pub fn note_direct_update(&mut self, key: &QueryKey) {
        if let Some(dirty) = self.fetching.get_mut(key) {
            *dirty = true;
        }
    }

    pub fn is_on_screen(&self, conversation: &Conversation) -> bool {
        self.main_conversation.as_ref() == Some(conversation)
            || self.thread_conversation.as_ref() == Some(conversation)
    }

    /// Forgets the conversations least recently used that nothing depends on.
    pub fn trim_windows(&mut self) {
        self.trim_sealed();
        let mut idle: Vec<(u64, Conversation)> = self
            .windows
            .iter()
            .filter(|(conversation, window)| {
                !self.is_on_screen(conversation)
                    && !window.is_held()
                    && !window.has_unsettled_rows()
            })
            .map(|(conversation, window)| (window.last_used, conversation.clone()))
            .collect();
        if idle.len() <= KEPT_WINDOWS {
            return;
        }
        // The ones still underneath the screen go last.
        idle.sort_by_key(|(used, conversation)| {
            let covered = self.windows[conversation].place == Presence::Covered;
            (covered, *used)
        });
        let excess = idle.len() - KEPT_WINDOWS;
        for (_, conversation) in idle.into_iter().take(excess) {
            self.windows.remove(&conversation);
        }
    }

    /// Turns what this change did into events.
    fn collect_events(&mut self) {
        self.w4_settle();
        if !self.invalidated.is_empty() {
            self.outbox.push(CoreEvent::QueriesInvalidated {
                keys: std::mem::take(&mut self.invalidated),
            });
        }
        // Compared here, so no path that changes a send or an upload can forget to say so.
        let outgoing = self.outgoing_view();
        if outgoing != self.outgoing {
            self.outgoing = outgoing;
            self.view_changed(ViewKey::Outgoing);
        }
        for view in std::mem::take(&mut self.views) {
            self.outbox.push(CoreEvent::ViewChanged { view });
        }

        let me_id = self.me_id().to_owned();
        let me = self.me.clone();
        let mut missing_authors = Vec::new();
        let cache = &self.cache;
        let mut author = |id: &str| -> Option<UserView> {
            if id == me_id {
                return me.clone();
            }
            let view = cache.user(&keys::scoped(keys::USER, id)).map(user_view);
            if view.is_none() {
                missing_authors.push(id.to_owned());
            }
            view
        };
        let uploads = self.upload_views();
        let editing = &self.actions.pending_edits;
        let channels = |id: &str| channel_ref(cache, id);
        let sealed = &self.sealed;
        let mut changes = Vec::new();
        for (conversation, window) in &mut self.windows {
            let ops = window.take_ops(|row, window| {
                let mut view = project(
                    row,
                    &me_id,
                    &mut author,
                    &uploads,
                    &channels,
                    sealed,
                    Some(window),
                );
                view.edit_pending = editing.contains_key(&row.message.dto.id);
                view
            });
            if window.take_edge_change() || !ops.is_empty() {
                changes.push(CoreEvent::MessagesChanged {
                    conversation: conversation.clone(),
                    ops,
                });
            }
        }
        // More than one conversation can change in a batch. Order them the same way every time.
        changes.sort_by(|a, b| match (a, b) {
            (
                CoreEvent::MessagesChanged {
                    conversation: a, ..
                },
                CoreEvent::MessagesChanged {
                    conversation: b, ..
                },
            ) => a.cmp(b),
            _ => std::cmp::Ordering::Equal,
        });
        self.outbox.append(&mut changes);
        self.outbox.append(&mut self.landings);
        for id in missing_authors {
            self.ensure_query(keys::scoped(keys::USER, &id));
        }
    }
}

/// The query key a window answers to.
pub(crate) fn window_key(conversation: &Conversation) -> QueryKey {
    match conversation {
        Conversation::Channel { id } => keys::scoped(keys::CHANNEL_MESSAGES, id),
        Conversation::DirectMessage { id } => keys::scoped(keys::DM_MESSAGES, id),
        Conversation::Thread { parent_message_id } => {
            keys::scoped(keys::THREAD_REPLIES, parent_message_id)
        }
    }
}

pub(crate) fn user_view(user: &semaphore_wire::types::UserEntity) -> UserView {
    UserView {
        id: user.id.clone(),
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        avatar_file_id: user.avatar_url.clone(),
    }
}

struct Inner {
    state: Mutex<State>,
    /// Orders the user's mic presses with a join handing the engine what the call starts with.
    mic_order: Mutex<()>,
    /// Orders what the engine is told about the network ([`Core::tell_media`]).
    network_order: Mutex<()>,
    clock: Arc<dyn Clock>,
    events: Arc<dyn EventSink>,
    services: Option<Services>,
    /// This build's version, for diagnostics (`semaphore-app` sets `SEMAPHORE_VERSION`).
    app_version: OnceLock<String>,
    /// When the last join-failure report was booked, in Unix ms; 0 for never. The web's one a
    /// minute, kept outside the session so a sign-out doesn't reset it.
    last_join_failure_report_ms: AtomicU64,
    /// Woken whenever a read of the unread counts ends, landed or failed: what
    /// [`Core::open_conversation_unread`] waits on.
    counts_read_ended: tokio::sync::Notify,
    /// One community is marked read at a time, so their pacing adds up.
    mark_turn: tokio::sync::Mutex<()>,
    /// One read of all the channel levels is out at a time.
    levels_turn: tokio::sync::Mutex<()>,
    /// `State::delivered`, for [`Core::events_delivered`] to wait on. Only sent outside the state
    /// lock, since it wakes whoever waits.
    delivered: tokio::sync::watch::Sender<u64>,
}

/// Cheap to clone: clones share one core.
#[derive(Clone)]
pub struct Core {
    inner: Arc<Inner>,
    /// Set on the copy a query fetch runs on: the REST failure behind its error, which says how
    /// long to wait before asking again (`crate::retry`). `None` everywhere else.
    failure_probe: Option<Arc<Mutex<Option<BackendError>>>>,
}

/// A core that doesn't keep it alive, for what the core itself holds (`servers::CallSlot`).
#[derive(Clone)]
pub(crate) struct WeakCore(std::sync::Weak<Inner>);

impl WeakCore {
    pub(crate) fn upgrade(&self) -> Option<Core> {
        Some(Core {
            inner: self.0.upgrade()?,
            failure_probe: None,
        })
    }
}

impl Core {
    pub(crate) fn downgrade(&self) -> WeakCore {
        WeakCore(Arc::downgrade(&self.inner))
    }
}

type Task = Pin<Box<dyn Future<Output = ()> + Send>>;

impl Core {
    /// A core with nothing to talk to: state and lifecycle only. Stories use this.
    pub fn new(clock: Arc<dyn Clock>, events: Arc<dyn EventSink>) -> Self {
        Self::build(clock, events, None)
    }

    pub fn with_services(
        clock: Arc<dyn Clock>,
        events: Arc<dyn EventSink>,
        services: Services,
    ) -> Self {
        Self::build(clock, events, Some(services))
    }

    fn build(
        clock: Arc<dyn Clock>,
        events: Arc<dyn EventSink>,
        services: Option<Services>,
    ) -> Self {
        let mut state = State::new(services.is_some());
        state.retry_seed = clock.now_ms();
        Self {
            failure_probe: None,
            inner: Arc::new(Inner {
                state: Mutex::new(state),
                mic_order: Mutex::default(),
                network_order: Mutex::default(),
                clock,
                events,
                services,
                app_version: OnceLock::new(),
                counts_read_ended: tokio::sync::Notify::new(),
                mark_turn: Default::default(),
                levels_turn: Default::default(),
                delivered: tokio::sync::watch::channel(0).0,
                last_join_failure_report_ms: AtomicU64::new(0),
            }),
        }
    }

    /// This build's version, as the app reports it (`semaphore-app`'s `SEMAPHORE_VERSION`), for
    /// diagnostics. Set once at start; core's crate version stands in until then.
    pub fn set_app_version(&self, version: String) {
        let _ = self.inner.app_version.set(version);
    }

    pub(crate) fn app_version(&self) -> &str {
        self.inner
            .app_version
            .get()
            .map_or(env!("CARGO_PKG_VERSION"), String::as_str)
    }

    /// Books one join-failure report for `now`, if the last was a minute ago or more, as the web's
    /// `reportJoinFailure` does: a rejoin backoff sends one. Booked whether the request then
    /// succeeds or not.
    pub(crate) fn claim_join_failure_report(&self, now: u64) -> bool {
        const INTERVAL_MS: u64 = crate::commands::calls::JOIN_FAILURE_REPORT_INTERVAL_MS;
        let last = self
            .inner
            .last_join_failure_report_ms
            .load(Ordering::Relaxed);
        if !join_failure_report_due(last, now, INTERVAL_MS) {
            return false;
        }
        self.inner
            .last_join_failure_report_ms
            .store(now, Ordering::Relaxed);
        true
    }

    /// Held while a mic press or a join's starting mic goes to the engine, so they reach it in the
    /// order they changed the state. Never across a wait.
    pub(crate) fn mic_order(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner
            .mic_order
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn services(&self) -> Option<&Services> {
        self.inner.services.as_ref()
    }

    pub(crate) fn mark_turn(&self) -> &tokio::sync::Mutex<()> {
        &self.inner.mark_turn
    }

    pub(crate) fn levels_turn(&self) -> &tokio::sync::Mutex<()> {
        &self.inner.levels_turn
    }

    /// Woken whenever a read of the unread counts ends (`fetch_query`).
    pub(crate) fn counts_read_ended(&self) -> &tokio::sync::Notify {
        &self.inner.counts_read_ended
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.inner.clock.now_ms()
    }

    /// This core, recording the REST failure its next calls end in: a query fetch runs on one, so
    /// its error says how long to wait (`crate::retry`).
    pub(crate) fn probing(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            failure_probe: Some(Arc::new(Mutex::new(None))),
        }
    }

    /// The REST failure recorded since [`Core::probing`], if any: the last one, which is the one
    /// a fetch's `?` returned.
    pub(crate) fn take_probed_failure(&self) -> Option<BackendError> {
        self.failure_probe
            .as_ref()?
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }

    pub(crate) fn probe_failure(&self, error: &BackendError) {
        if let Some(probe) = &self.failure_probe {
            *probe
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error.clone());
        }
    }

    /// Fetches again the failed queries a view shows whose wait is over, so the view recovers
    /// without being read, and reads again a conversation on screen whose catch-up after a gap
    /// failed. A host calls this on a timer; it returns how long until the next one is due, by core's clock, or `None` when none waits. The host sleeps at most
    /// [`crate::retry::MAX_TIMER_MS`] either way, to see failures recorded meanwhile.
    pub fn retry_due_queries(&self) -> Option<u64> {
        self.write(|state, now| {
            if !state.has_services || state.me.is_none() {
                return None;
            }
            for key in state.failed_queries.due_shown(now) {
                if !state.fetching.contains_key(&key) {
                    log::debug!("query retry due op={}", key.op());
                    state.fetching.insert(key.clone(), false);
                    state.push_effect(Effect::FetchQuery(key));
                }
            }
            let windows = state.retry_due_windows(now);
            let queries = state
                .failed_queries
                .next_shown_retry(now)
                .map(|at| at.saturating_sub(now));
            queries.into_iter().chain(windows).min()
        })
    }

    /// Messages whose files are still held. For tests.
    #[doc(hidden)]
    pub fn held_upload_jobs(&self) -> usize {
        self.read(|state| state.uploads.len())
    }

    /// Rows still shown as being sent, in any window, with no send behind them: nothing could
    /// ever settle one. For tests.
    #[doc(hidden)]
    pub fn orphaned_placeholders(&self) -> usize {
        self.read(|state| {
            state
                .windows
                .values()
                .flat_map(|window| window.rows())
                .filter(|row| {
                    row.message.is_placeholder()
                        && row
                            .message
                            .dto
                            .client_nonce
                            .as_ref()
                            .is_none_or(|nonce| !state.sends.contains_key(nonce))
                })
                .count()
        })
    }

    /// Chats whose next send may have to wait its turn. For tests.
    #[doc(hidden)]
    pub fn held_send_turns(&self) -> usize {
        self.read(|state| state.send_turns.len())
    }

    /// A row cap of its own for an open conversation. For tests.
    #[doc(hidden)]
    pub fn limit_rows(&self, conversation: &Conversation, cap: usize) {
        self.write(|state, _| {
            if let Some(window) = state.windows.get_mut(conversation) {
                window.row_cap = Some(cap);
            }
        });
    }

    /// Until when the server asked for no catch-up of this conversation. For tests.
    #[doc(hidden)]
    pub fn catch_up_waits_until(&self, conversation: &Conversation) -> u64 {
        self.read(|state| {
            state
                .windows
                .get(conversation)
                .map_or(0, |window| window.catch_up.server_wait_until_ms)
        })
    }

    /// When a failed query may be fetched again, by core's clock: `None` when its last fetch
    /// didn't fail. For tests and diagnostics.
    pub fn query_retry_at(&self, key: &QueryKey) -> Option<u64> {
        self.read(|state| state.failed_queries.retry_at(key))
    }

    /// The only way state changes. See the module docs.
    pub(crate) fn write<R>(&self, change: impl FnOnce(&mut State, u64) -> R) -> R {
        let now = self.now_ms();
        let (result, batch) = {
            let mut state = self.lock();
            state.w4_platform.now_ms = now;
            let result = change(&mut state, now);
            state.settle_loaded_sends(now);
            state.mark_if_reading();
            state.note_chat_on_screen();
            state.collect_events();
            if !state.effects.is_empty()
                && let Some(waker) = &state.driver
            {
                waker.wake_by_ref();
            }
            if state.delivering || state.outbox.is_empty() {
                return result;
            }
            state.delivering = true;
            (result, std::mem::take(&mut state.outbox))
        };
        self.deliver(batch);
        result
    }

    fn deliver(&self, mut batch: Vec<CoreEvent>) {
        /// A sink that panics (a foreign listener that threw) ends this delivery, and with it the
        /// rest of its batch; it must not leave `delivering` set, or every later event would wait
        /// in the outbox for good. The next change delivers what is queued.
        struct Unwinding<'a>(&'a Core);
        impl Drop for Unwinding<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    let delivered = {
                        let mut state = self
                            .0
                            .inner
                            .state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        state.delivering = false;
                        // This batch, and the one queued behind it, which waits for the next
                        // change: nobody waits for either any longer.
                        state.delivered += 2;
                        state.delivered
                    };
                    self.0.announce_delivered(delivered);
                }
            }
        }
        let _unwinding = Unwinding(self);
        loop {
            for event in batch {
                self.inner.events.on_event(event);
            }
            let (next, delivered) = {
                let mut state = self.lock();
                state.delivered += 1;
                let next = (!state.outbox.is_empty()).then(|| std::mem::take(&mut state.outbox));
                state.delivering = next.is_some();
                (next, state.delivered)
            };
            self.announce_delivered(delivered);
            let Some(next) = next else {
                return;
            };
            batch = next;
        }
    }

    /// Two deliveries, one right after the other on different threads, may get here out of order.
    fn announce_delivered(&self, delivered: u64) {
        self.inner
            .delivered
            .send_modify(|known| *known = delivered.max(*known));
    }

    /// Waits until the sink has had every event of the changes made so far. A change made while
    /// another thread is delivering returns at once and leaves its events to that thread; a
    /// command whose caller applies its result after its events awaits this before it returns.
    /// Never block on it inside [`EventSink::on_event`], which is what it waits for.
    /// After a sink panics it returns without the batch that panic lost: those events go out with
    /// the next change, so a waiter never hangs on them.
    pub async fn events_delivered(&self) {
        let mut delivered = self.inner.delivered.subscribe();
        let target = {
            let state = self.lock();
            if !state.delivering {
                return;
            }
            // The batch on its way now, and the next one if anything is queued for it.
            state.delivered + 1 + u64::from(!state.outbox.is_empty())
        };
        // Can't fail: the sender lives as long as this core.
        let _ = delivered.wait_for(|known| *known >= target).await;
    }

    /// Reads state. For a read that also starts a fetch, use [`Core::write`].
    pub(crate) fn read<R>(&self, read: impl FnOnce(&State) -> R) -> R {
        read(&self.lock())
    }

    /// Whether a panic left the state lock poisoned.
    pub(crate) fn state_poisoned(&self) -> bool {
        self.inner.state.is_poisoned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().expect("core state lock poisoned")
    }

    /// Runs background work until [`Core::shutdown`]. A host runs exactly one of these on its
    /// executor, for as long as the core lives. Sends, refetches and resyncs wait for it.
    pub async fn drive(&self) {
        self.run_tasks(false).await;
    }

    /// Runs background work until none is left. For tests, and for a host about to suspend.
    pub async fn run_until_idle(&self) {
        self.run_tasks(true).await;
    }

    /// Ends [`Core::drive`].
    pub fn shutdown(&self) {
        self.write(|state, _| {
            state.shutdown = true;
            state.e2ee.wake();
            if let Some(waker) = &state.driver {
                waker.wake_by_ref();
            }
        });
    }

    async fn run_tasks(&self, until_idle: bool) {
        // In the order queued, so two sends reach the transport in the order they were made.
        let mut tasks: Vec<Task> = Vec::new();
        poll_fn(|context| {
            loop {
                let (new, shutdown) = {
                    let mut state = self.lock();
                    state.driver = Some(context.waker().clone());
                    (state.effects.drain(..).collect::<Vec<_>>(), state.shutdown)
                };
                if shutdown {
                    return Poll::Ready(());
                }
                let had_new = !new.is_empty();
                for effect in new {
                    let core = self.clone();
                    tasks.push(Box::pin(async move { core.run_effect(effect).await }));
                }
                let before = tasks.len();
                tasks.retain_mut(|task| task.as_mut().poll(context).is_pending());
                if !had_new && before == tasks.len() {
                    break;
                }
            }
            let queue_empty = self.lock().effects.is_empty();
            if until_idle && tasks.is_empty() && queue_empty {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    async fn run_effect(&self, effect: Effect) {
        match effect {
            Effect::FetchQuery(key) => self.fetch_query(key).await,
            Effect::ReadChannelLevels => {
                self.read_all_channel_levels().await;
            }
            Effect::RefetchOnline => self.refetch_online().await,
            Effect::UploadDeviceDictionary(epoch) => self.upload_device_dictionary(epoch).await,
            Effect::ResyncWindow(conversation) => self.resync_window(conversation).await,
            Effect::ResetWindow(conversation, target) => {
                self.reset_window(conversation, target).await
            }
            Effect::MarkRead(conversation, message_id) => {
                self.send_read_mark(conversation, message_id).await
            }
            Effect::Send(nonce) => self.run_send(nonce).await,
            Effect::DmDone(id) => self.dm_answered(&id, false),
            Effect::LeavePresence(channel_id) => self.leave_presence(channel_id).await,
            Effect::ChannelBitrate => self.send_channel_bitrate(),
            Effect::ReadChannelBitrate => self.read_channel_bitrate().await,
            Effect::SendDeafen => self.send_deafen().await,
            Effect::SendReplayVoices => self.send_replay_voices().await,
            Effect::ReplayRules => self.hand_replay_rules(),
            Effect::Upload(nonce) => self.run_uploads(nonce).await,
            Effect::ReleaseSlot { message_id, .. } => self.release_slot(message_id).await,
            Effect::DropEmptyMessage { message_id, .. } => {
                self.drop_empty_message(message_id).await
            }
            Effect::RefetchMessage(message_id) => self.refetch_message(message_id).await,
            Effect::Idle(idle) => self.send_idle(idle).await,
            Effect::AutoReadNotifications(ids) => self.run_auto_read_notifications(ids).await,
            Effect::BrowserSignIn(attempt) => self.run_browser_sign_in(attempt).await,
            Effect::AppSignInDeadline(attempt) => self.run_app_sign_in_deadline(attempt).await,
            Effect::ShowCodeWatch(number) => self.run_show_code_watch(number).await,
            Effect::CodeSignIn(number) => self.run_code_sign_in(number).await,
            Effect::FetchInvite(code) => self.fetch_invite(code).await,
            Effect::PlaySound(play) => {
                // Someone else's: a failure is logged there, and shows as the badge alone.
                let _ = self.start_event_sound(play).await;
            }
            Effect::SoundBadge(play) => self.run_sound_badge(play).await,
            Effect::SoundEnds(play, ms) => self.run_sound_end(play, ms).await,
            Effect::CutSound(play) => self.run_sound_cut(play).await,
            Effect::StopSound(play_id) => {
                if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
                    media.stop_sound_event(play_id);
                }
            }
            Effect::StopSoundTrack => {
                if let Some(media) = self.services().and_then(|services| services.media.as_ref()) {
                    media.stop_soundboard();
                }
            }
            Effect::PostSoundStop {
                channel_id,
                play_id,
            } => self.post_sound_stop(channel_id, play_id).await,
            Effect::SoundCooldownEnds(until) => self.run_sound_cooldown(until).await,
            Effect::PreloadSounds { call, delay_ms } => self.preload_sounds(call, delay_ms).await,
            Effect::KeepAwake { on, .. } => self.set_awake(on),
            Effect::StartReplay(call) => self.start_replay(call).await,
            Effect::StopReplay => self.stop_replay().await,
            Effect::EndCall(call) => {
                if self.read(|state| state.call == call)
                    && let Some(media) = self.services().and_then(|services| services.media.clone())
                {
                    media.disconnect().await;
                }
            }
            Effect::DeclineDmCall { dm_group_id, epoch } => {
                self.decline_dm_call(dm_group_id, epoch).await
            }
            Effect::ReportJoinFailure(report) => self.send_join_failure_report(report).await,
        }
    }

    pub fn connection(&self) -> ConnectionState {
        self.read(|state| state.connection)
    }

    pub fn set_token_expiry(&self, expires_at_ms: u64) {
        self.write(|state, _| state.token_expires_at_ms = Some(expires_at_ms));
    }

    /// Whether the app window has focus. A message arriving in the conversation on screen doesn't
    /// count as unread while it does, and no conversation reads its notifications on its own while
    /// it doesn't: coming back to the window reads the one on screen (`w2_auto_read`).
    pub fn set_focused(&self, focused: bool) {
        self.write(|state, _| {
            if state.focused != focused {
                log::debug!("app focus active={focused}");
            }
            state.focused = focused;
            if focused {
                state.retry_failed_marks();
            }
            if focused && let Some(conversation) = state.main_conversation.clone() {
                state.w2_auto_read(&conversation);
                state.w2_withdraw_conversation(&conversation, None);
            }
        });
    }

    /// This device's own notification switch, for a host that keeps one (Android): from then on it
    /// decides in place of the account's `desktopEnabled` whether notifications and their sounds
    /// are raised here. Nothing is sent to the server.
    pub fn set_device_notifications(&self, on: bool) {
        self.write(|state, _| state.device_notifications = Some(on));
    }

    /// Whether a query is cached, and stale. For tests and diagnostics: a UI reads view models.
    pub fn query_state(&self, key: &QueryKey) -> Option<bool> {
        self.read(|state| state.cache.get(key).map(|entry| entry.stale))
    }

    /// Marks matching queries stale and refetches them.
    pub fn invalidate(&self, prefix: &QueryKey) -> Vec<QueryKey> {
        self.write(|state, _| state.invalidate(prefix))
    }

    /// The OS is about to suspend us. Safe to call twice.
    pub fn suspend(&self) {
        log::debug!("app lifecycle suspend");
        self.write(|state, _| state.set_connection(ConnectionState::Suspended));
        if let Some(services) = self.services() {
            services.realtime.suspend();
        }
    }

    /// The OS woke us. Timers did not run, so the token is rechecked by wall clock. Whether events
    /// were missed isn't known yet: the transport asks its socket, then reports `Resumed` (no gap,
    /// no resync) or a new `Connected` (a gap, so the resync runs then). If the network went away
    /// meanwhile, the socket is left for `network_changed(Available)`.
    ///
    /// With a `Realtime` attached core has already told it; the plan says what was decided.
    pub fn resume(&self) -> ResyncPlan {
        let plan = self.write(|state, now| {
            if state.connection != ConnectionState::Suspended {
                return ResyncPlan::default();
            }
            let reconnect_socket = match state.network {
                NetworkState::Available => {
                    state.set_connection(ConnectionState::Disconnected);
                    true
                }
                NetworkState::Unavailable => {
                    state.set_connection(ConnectionState::Offline);
                    state.fail_parked_sends();
                    false
                }
            };
            state.retry_unanswered_uploads();
            ResyncPlan {
                reconnect_socket,
                refresh_token: token_needs_refresh(state, now),
            }
        });
        log::debug!(
            "app lifecycle resume reconnect_socket={} refresh_token={}",
            plan.reconnect_socket,
            plan.refresh_token
        );
        self.tell_transport(&plan);
        // A call that dropped while asleep tries again now, not after what's left of its backoff.
        self.tell_media();
        plan
    }

    /// The OS reports a connectivity change. While suspended this is only recorded:
    /// `resume()` acts on it.
    pub fn network_changed(&self, network: NetworkState) -> ResyncPlan {
        let mut restart = false;
        let mut nudge = false;
        let plan = self.write(|state, now| {
            state.network = network;
            if network == NetworkState::Available {
                state.network_epoch += 1;
            }
            let plan = match (state.connection, network) {
                (ConnectionState::Suspended, _)
                | (ConnectionState::Offline, NetworkState::Unavailable) => ResyncPlan::default(),
                (_, NetworkState::Unavailable) => {
                    state.set_connection(ConnectionState::Offline);
                    state.fail_parked_sends();
                    ResyncPlan::default()
                }
                (ConnectionState::Offline, NetworkState::Available) => {
                    state.set_connection(ConnectionState::Disconnected);
                    ResyncPlan {
                        reconnect_socket: true,
                        refresh_token: token_needs_refresh(state, now),
                    }
                }
                // Wi-Fi to cellular: the old socket may be dead with nothing to say so until a
                // ping times out. Replace it; the new `Connected` runs the resync.
                (ConnectionState::Connected, NetworkState::Available) => {
                    restart = true;
                    ResyncPlan::default()
                }
                // Reconnecting already: skip what's left of the backoff.
                (ConnectionState::Disconnected, NetworkState::Available) => {
                    nudge = true;
                    ResyncPlan::default()
                }
            };
            state.retry_unanswered_uploads();
            plan
        });
        log::debug!(
            "network changed available={} reconnect_socket={} restart={restart} nudge={nudge}",
            matches!(network, NetworkState::Available),
            plan.reconnect_socket
        );
        self.tell_transport(&plan);
        if let Some(services) = self.services() {
            if restart {
                services.realtime.restart_transport();
            }
            if nudge {
                services.realtime.resume(false);
            }
        }
        self.tell_media();
        plan
    }

    /// The media engine hears the network as core knows it: a rejoin waits while it's down and
    /// tries at once when it comes back (the web's rejoin listens to `online` and to waking).
    fn tell_media(&self) {
        // Held from the read to the call: a wake and the platform's callback come on different
        // threads, and the older word must not arrive last. The engine's call only takes note.
        let _order = self
            .inner
            .network_order
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let available = self.read(|state| state.network == NetworkState::Available);
        if let Some(media) = self.services().and_then(|services| services.media.clone()) {
            media.connectivity_changed(available);
        }
    }

    fn tell_transport(&self, plan: &ResyncPlan) {
        if plan.reconnect_socket
            && let Some(services) = self.services()
        {
            // A session that started while suspended has no socket to resume yet.
            if std::mem::take(&mut self.lock().connect_on_resume) {
                services.realtime.connect();
            } else {
                services.realtime.resume(plan.refresh_token);
            }
        }
    }
}

pub(crate) fn token_needs_refresh(state: &State, now: u64) -> bool {
    state
        .token_expires_at_ms
        .is_some_and(|expiry| expiry <= now.saturating_add(TOKEN_REFRESH_MARGIN_MS))
}

/// Whether a join-failure report booked at `last` (0: never) leaves room for one at `now`. A
/// booking in the future (the wall clock went back) has expired: otherwise reports would stop
/// until the clock caught up again.
fn join_failure_report_due(last: u64, now: u64, interval_ms: u64) -> bool {
    last == 0 || now < last || now - last >= interval_ms
}

#[cfg(test)]
mod join_failure_report_tests {
    use super::join_failure_report_due;

    #[test]
    fn one_report_a_minute_and_a_clock_that_went_back_does_not_stop_them() {
        const MINUTE: u64 = 60_000;
        let booked = 1_800_000_000_000;
        assert!(join_failure_report_due(0, booked, MINUTE), "never booked");
        assert!(!join_failure_report_due(booked, booked, MINUTE));
        assert!(!join_failure_report_due(
            booked,
            booked + MINUTE - 1,
            MINUTE
        ));
        assert!(join_failure_report_due(booked, booked + MINUTE, MINUTE));
        // The clock went back an hour: the future booking has expired.
        assert!(join_failure_report_due(booked, booked - 3_600_000, MINUTE));
    }
}
