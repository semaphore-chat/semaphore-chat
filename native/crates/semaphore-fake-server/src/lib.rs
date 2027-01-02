//! A deterministic in-process backend that speaks the real protocols over real loopback
//! sockets.
//!
//! It is a dev tool: the app never links it. [`FakeServer`] serves the scenarios in
//! `native/fixtures/scenarios/` over HTTP and Socket.IO framing, from an in-memory state
//! with a settable clock, and exposes faults for tests.

mod accounts;
mod actions;
mod admin;
mod appearance;
mod calls;
pub mod chat_rules;
mod e2ee;
mod gifs;
mod http;
pub mod livekit;
mod media;
mod messages;
mod png;
mod presence;
mod push;
mod rbac;
pub mod scenario;
mod social;
mod socket;
mod w6;

use axum::Json;
use axum::response::{IntoResponse, Response};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;

pub use accounts::{InviteSeed, ProfileOrder, SeededSession};
pub use scenario::{ScenarioError, ScenarioSource, entity_uuid, load_named, message_uuid};
pub use semaphore_wire::enums::PresenceStatus;

/// One thing the server saw, in the order it finished handling it.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Record {
    Http {
        method: String,
        path: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        operation: Option<&'static str>,
        status: u16,
    },
    Socket {
        event: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        payload: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        protocol: Option<Value>,
    },
}

/// A frame for one connection's writer task.
pub(crate) enum Outbound {
    Text(String),
    Close,
}

/// One in-flight send failure, from [`FakeServer::fail_next_send`].
#[derive(Clone, Debug)]
pub(crate) struct SendFault {
    pub code: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
}

/// One route failure, from [`FakeServer::fail_route`].
#[derive(Clone, Debug)]
pub(crate) struct RouteFault {
    pub status: u16,
    pub code: String,
    pub retry_after_ms: Option<u64>,
}

/// What `set_channel_caps` overrides in a channel's capabilities: `None` leaves it as computed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ChannelCaps {
    pub post: Option<bool>,
    pub thread_reply: Option<bool>,
}

/// A route `hold_route` is holding. Dropping it (a release, a `reset`) lets every waiter go.
pub(crate) struct RouteHold {
    released: watch::Sender<()>,
    /// When the hold ends by itself, so a forgotten one can't hang a test run.
    until: tokio::time::Instant,
}

#[derive(Default)]
pub(crate) struct Faults {
    pub refuse_connections: bool,
    pub delay_acks: Option<Duration>,
    pub drop_acks: bool,
    /// `large_images`: the generated image of every full file (not thumbnails, not uploads) is
    /// this many pixels square, as originals users upload are: avatars and attachments without a
    /// thumbnail at a size nothing draws them at.
    pub large_images: Option<u32>,
    pub fail_next_send: Option<SendFault>,
    pub fail_routes: HashMap<String, RouteFault>,
    /// Bytes to cut off the next file downloads after, once each.
    pub file_cuts: VecDeque<u64>,
    /// A server that ignores `Range` on file downloads, answering the whole file.
    pub ignore_file_range: bool,
    /// How long a named operation's handler waits after its request arrives.
    pub delay_routes: HashMap<String, Duration>,
    /// `hold_route`: named operations whose requests wait, as `delay_routes` does, until released.
    pub held_routes: HashMap<String, RouteHold>,
    /// `set_channel_caps`: capabilities a channel reports, overriding what the roles say.
    pub channel_caps: HashMap<String, ChannelCaps>,
    /// How long a named operation's response is held after its handler has run: the server has
    /// acted, the client hasn't heard yet.
    pub hold_responses: HashMap<String, Duration>,
    /// `lose_route_answers`: this many responses of an operation are lost after its handler ran.
    pub lose_answers: HashMap<String, u32>,
    /// `rotate_refresh_tokens`: every refresh rotates, and unknown refresh tokens are refused.
    pub rotate_refresh: bool,
    /// Refresh tokens rotated so far, under `rotate_refresh`.
    pub rotations: u64,
    /// Set by `expire_access_token`: the only access token the server still accepts.
    pub required_token: Option<String>,
    pub token_generation: u64,
}

/// A nonce a message was created with, so a retry can find it again.
#[derive(Clone, Debug)]
pub(crate) struct NonceEntry {
    pub message_id: String,
    pub target: messages::SendTarget,
}

/// The mutable part of the scenario: new messages, reactions, unread counts and voice
/// presence. Kept under one lock so a send is atomic.
pub(crate) struct Data {
    pub channel_messages: std::collections::BTreeMap<String, Vec<semaphore_wire::MessageDto>>,
    pub dm_messages: std::collections::BTreeMap<String, Vec<semaphore_wire::MessageDto>>,
    pub threads: std::collections::BTreeMap<String, Vec<semaphore_wire::MessageDto>>,
    /// Thread subscriptions the signed-in user set or cleared, and when, by parent. Otherwise, or
    /// once they reply after that, the backend's default: subscribed if they wrote the parent or
    /// a reply.
    pub thread_subscriptions: std::collections::BTreeMap<String, (bool, Timestamp)>,
    pub voice: std::collections::BTreeMap<String, Vec<semaphore_wire::VoicePresenceUserDto>>,
    pub unread: std::collections::BTreeMap<String, (i64, i64)>,
    /// When each user last read a channel or a DM, by (context id, user id). One map for both:
    /// the ids differ across the two.
    pub receipts: std::collections::BTreeMap<(String, String), Timestamp>,
    pub nonces: HashMap<(String, String), NonceEntry>,
    /// What clients uploaded, by file id: served back from the file routes.
    pub files: HashMap<String, StoredFile>,
    /// DMs, friendships and notifications.
    pub social: social::Social,
}

impl Data {
    /// The state the scenario starts with.
    fn seed(scenario: &scenario::Scenario) -> Self {
        let mut files = HashMap::new();
        http::seed_sound_files(scenario, &mut files);
        Self {
            channel_messages: scenario.channel_messages.clone(),
            dm_messages: scenario.dm_messages.clone(),
            threads: scenario.threads.clone(),
            thread_subscriptions: Default::default(),
            voice: scenario.voice.clone(),
            unread: scenario.unread.clone(),
            receipts: Default::default(),
            nonces: HashMap::new(),
            files,
            social: social::Social::seed(scenario),
        }
    }
}

/// What arrived of an upload made while `set_count_uploads` was on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadDigest {
    pub filename: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// An uploaded file, kept in memory for the server's life.
#[derive(Clone, Debug)]
pub(crate) struct StoredFile {
    /// Who uploaded it and as what (`resourceType`): a profile or community image must be one's own.
    pub uploaded_by: String,
    pub resource_type: String,
    /// The community the upload named as its `resourceId`, for the community resource types
    /// (`COMMUNITY_AVATAR`, `COMMUNITY_BANNER`, `CUSTOM_EMOJI`, `SOUNDBOARD_SOUND`): the backend's
    /// `File.fileCommunityId`.
    pub community_id: Option<String>,
    /// The message the upload named as its `resourceId` (`MESSAGE_ATTACHMENT`): the backend's
    /// `File.fileMessageId`, which the file routes resolve access through.
    pub message_id: Option<String>,
    pub filename: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
    /// Display dimensions of a raster image, or null when it has none (the backend's
    /// `File.width`/`height`).
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// The encoded thumbnail bytes (PNG here), when one was generated (`File.thumbnailPath`
    /// exists).
    pub thumbnail: Option<Vec<u8>>,
}

impl StoredFile {
    /// `File.thumbnailPath` exists exactly when a thumbnail does.
    pub(crate) fn has_thumbnail(&self) -> bool {
        self.thumbnail.is_some()
    }
}

pub(crate) struct Inner {
    pub base_url: String,
    /// A real LiveKit to mint tokens for, instead of the placeholder.
    pub livekit: Mutex<Option<livekit::LiveKit>>,
    pub scenario: scenario::Scenario,
    /// Held by a send, a sealed post or edit and a change of records, as the real server locks
    /// the DM's row, so none passes another. Taken before any other lock.
    chat_writes: Mutex<()>,
    pub data: Mutex<Data>,
    pub clock: Mutex<Timestamp>,
    pub records: Mutex<Vec<Record>>,
    pub sockets: Mutex<HashMap<u64, mpsc::UnboundedSender<Outbound>>>,
    /// Online, idle and offline users, for `bulk` and the presence events.
    pub presence: Mutex<presence::Presence>,
    /// Whose socket each is: the handshake's `userId` (a fake-only extension, so a test can
    /// connect as someone else), otherwise the signed-in user.
    pub socket_users: Mutex<HashMap<u64, String>>,
    /// The access token each socket connected with, to tell a session's sockets apart.
    pub socket_tokens: Mutex<HashMap<u64, String>>,
    /// Accounts, sessions, invites, grants, appearance and created communities (W3).
    pub accounts: Mutex<accounts::Accounts>,
    /// Encrypted DMs: devices, lists and handover notes.
    pub e2ee: Mutex<e2ee::E2ee>,
    /// DM calls, server mutes, kicks, the replay buffer, clips and join failures (W4). Never held
    /// with `data`.
    pub calls: Mutex<calls::Calls>,
    /// W5-A: channels made, moved and changed, private members, mention groups, emoji, sounds,
    /// webhooks and invites. Never held with `data` or `rbac`.
    #[allow(dead_code)]
    pub admin: Mutex<admin::Admin>,
    /// W5-B: roles, assignments, overrides, bans, timeouts and the moderation log. Never held with
    /// `data` or `admin`.
    pub rbac: Mutex<rbac::Rbac>,
    /// W6, one lock per lane (`w6/`). Never held with `data`, `admin` or `rbac`, nor with each
    /// other.
    #[allow(dead_code)]
    pub w6_instance: Mutex<w6::instance::Instance>,
    #[allow(dead_code)]
    pub w6_users: Mutex<w6::users::Users>,
    #[allow(dead_code)]
    pub w6_storage: Mutex<w6::storage::Storage>,
    #[allow(dead_code)]
    pub w6_content: Mutex<w6::content::Content>,
    #[allow(dead_code)]
    pub w6_roles: Mutex<w6::roles::Roles>,
    /// W7-A's fixture GIFs.
    #[allow(dead_code)]
    pub gifs: Mutex<gifs::Gifs>,
    /// D8's Web Push subscriptions, and the messages a test has built for one.
    pub push: Mutex<push::Push>,
    /// Bumped each time a stored file's bytes change, so its ETag changes.
    pub file_versions: Mutex<HashMap<String, u64>>,
    pub faults: Mutex<Faults>,
    /// The latest control calls' answers, for one that is sent again.
    pub control_ids: http::ControlIds,
    next_sid: std::sync::atomic::AtomicU64,
    next_message: std::sync::atomic::AtomicU64,
    next_receipt: std::sync::atomic::AtomicU64,
    /// `set_count_uploads`: uploads are hashed as they arrive and not kept.
    pub count_uploads: std::sync::atomic::AtomicBool,
    pub upload_digests: Mutex<Vec<UploadDigest>>,
    /// `set_refuse_before_reading`, and what then came of the refused body.
    pub refuse_before_reading: std::sync::atomic::AtomicBool,
    pub refused_bytes: std::sync::atomic::AtomicU64,
    pub refused_ended: std::sync::atomic::AtomicBool,
    inflight: AtomicUsize,
    /// Responses whose handler has run and that `hold_responses` is holding now.
    held: AtomicUsize,
    /// `release_responses`: ends the holds of now.
    release: Notify,
    queued: AtomicUsize,
    notify: Notify,
    close: watch::Sender<u64>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Takes one off a counter when dropped (and wakes the idle waiters, for the in-flight count).
pub struct Counted<'a> {
    counter: &'a AtomicUsize,
    notify: Option<&'a Notify>,
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
        if let Some(notify) = self.notify {
            notify.notify_waiters();
        }
    }
}

impl Inner {
    /// Puts everything a client or a control can change back as the server started (the `reset`
    /// control), so one test's changes don't reach the next on a shared server. Live connections
    /// stay, so do the id counters (an id is never given out twice), and so do the controls' answers
    /// (a repeat that comes after the reset must not run).
    pub(crate) fn reset(&self) {
        // Every field is named, so a new one has to be put on one side or the other.
        let Inner {
            scenario,
            data,
            clock,
            records,
            presence,
            accounts,
            e2ee,
            calls,
            admin,
            rbac,
            w6_instance,
            w6_users,
            w6_storage,
            w6_content,
            w6_roles,
            gifs,
            push,
            file_versions,
            faults,
            count_uploads,
            upload_digests,
            refuse_before_reading,
            refused_bytes,
            refused_ended,
            // Kept.
            control_ids: _,
            base_url: _,
            livekit: _,
            sockets: _,
            socket_users: _,
            socket_tokens: _,
            next_sid: _,
            next_message: _,
            next_receipt: _,
            inflight: _,
            held: _,
            release: _,
            queued: _,
            notify: _,
            close: _,
            chat_writes: _,
        } = self;
        *lock(data) = Data::seed(scenario);
        *lock(clock) = scenario.epoch;
        lock(records).clear();
        *lock(presence) = presence::Presence::seed(scenario);
        *lock(accounts) = accounts::Accounts::new();
        *lock(e2ee) = e2ee::E2ee::new();
        *lock(calls) = Default::default();
        lock(file_versions).clear();
        *lock(admin) = Default::default();
        *lock(rbac) = Default::default();
        *lock(w6_instance) = Default::default();
        *lock(w6_users) = Default::default();
        *lock(w6_storage) = Default::default();
        *lock(w6_content) = Default::default();
        *lock(w6_roles) = Default::default();
        *lock(gifs) = Default::default();
        *lock(push) = push::Push::new();
        *lock(faults) = Faults::default();
        count_uploads.store(false, Ordering::SeqCst);
        lock(upload_digests).clear();
        refuse_before_reading.store(false, Ordering::SeqCst);
        refused_bytes.store(0, Ordering::SeqCst);
        refused_ended.store(false, Ordering::SeqCst);
    }

    pub fn begin(&self) {
        self.inflight.fetch_add(1, Ordering::SeqCst);
    }

    pub fn end(&self) {
        self.inflight.fetch_sub(1, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Counts a request in flight until the guard drops, even if its future is dropped first.
    pub fn track(&self) -> Counted<'_> {
        self.begin();
        Counted {
            counter: &self.inflight,
            notify: Some(&self.notify),
        }
    }

    /// Holds a response whose handler has run for `hold`, counted in [`Inner::held_now`] until
    /// the hold ends, `release_responses` ends it, or the request is dropped.
    pub async fn hold_response(&self, hold: Duration) {
        // Listening before it is counted, so a release after seeing the count reaches it.
        let mut released = std::pin::pin!(self.release.notified());
        released.as_mut().enable();
        self.held.fetch_add(1, Ordering::SeqCst);
        let _held = Counted {
            counter: &self.held,
            notify: None,
        };
        let _ = tokio::time::timeout(hold, released).await;
    }

    /// How many responses `hold_responses` is holding now.
    pub fn held_now(&self) -> usize {
        self.held.load(Ordering::SeqCst)
    }

    pub fn frame_done(&self) {
        self.queued.fetch_sub(1, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Count a frame that is logically queued but not yet handed to a writer.
    pub fn reserve_frame(&self) {
        self.queued.fetch_add(1, Ordering::SeqCst);
    }

    /// Queue a frame, unless the connection is already gone.
    pub fn enqueue(&self, tx: &mpsc::UnboundedSender<Outbound>, frame: Outbound) {
        self.queued.fetch_add(1, Ordering::SeqCst);
        if tx.send(frame).is_err() {
            self.frame_done();
        }
    }

    pub fn enqueue_text(&self, tx: &mpsc::UnboundedSender<Outbound>, text: String) {
        self.enqueue(tx, Outbound::Text(text));
    }

    pub fn broadcast(&self, event: &str, payload: Value) {
        let frame = socket::event_frame(event, payload);
        let sockets: Vec<_> = lock(&self.sockets).values().cloned().collect();
        for socket in sockets {
            self.enqueue_text(&socket, frame.clone());
        }
    }

    /// Send an event to the sockets of one user.
    pub fn emit_to_user(&self, user_id: &str, event: &str, payload: Value) {
        self.emit_to_users(&[user_id.to_owned()], event, payload);
    }

    /// Send an event to the sockets of these users, once per socket.
    pub fn emit_to_users(&self, user_ids: &[String], event: &str, payload: Value) {
        let frame = socket::event_frame(event, payload);
        let targets: Vec<_> = {
            let users = lock(&self.socket_users);
            lock(&self.sockets)
                .iter()
                .filter(|(sid, _)| {
                    users
                        .get(sid)
                        .is_some_and(|user| user_ids.iter().any(|id| id == user))
                })
                .map(|(_, tx)| tx.clone())
                .collect()
        };
        for socket in targets {
            self.enqueue_text(&socket, frame.clone());
        }
    }

    /// Send an event to every socket but `user_id`'s.
    pub fn emit_to_others(&self, user_id: &str, event: &str, payload: Value) {
        let frame = socket::event_frame(event, payload);
        let targets: Vec<_> = {
            let users = lock(&self.socket_users);
            lock(&self.sockets)
                .iter()
                .filter(|(sid, _)| users.get(sid).is_none_or(|user| user != user_id))
                .map(|(_, tx)| tx.clone())
                .collect()
        };
        for socket in targets {
            self.enqueue_text(&socket, frame.clone());
        }
    }

    pub fn record(&self, record: Record) {
        lock(&self.records).push(record);
    }

    pub fn record_http(
        &self,
        method: &str,
        path: &str,
        operation: Option<&'static str>,
        status: u16,
    ) {
        self.record(Record::Http {
            method: method.to_owned(),
            path: path.to_owned(),
            operation,
            status,
        });
    }

    pub fn record_socket(&self, event: &str, payload: Option<Value>, protocol: Option<Value>) {
        self.record(Record::Socket {
            event: event.to_owned(),
            payload,
            protocol,
        });
    }

    pub fn now(&self) -> Timestamp {
        *lock(&self.clock)
    }

    pub fn next_sid(&self) -> u64 {
        self.next_sid.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn next_message_id(&self) -> String {
        let id = format!(
            "fake-msg-{:06}",
            self.next_message.fetch_add(1, Ordering::SeqCst) + 1
        );
        if self.scenario.uuid_message_ids {
            scenario::message_uuid(&id)
        } else {
            id
        }
    }

    pub fn next_receipt_id(&self) -> String {
        format!(
            "fake-receipt-{:06}",
            self.next_receipt.fetch_add(1, Ordering::SeqCst) + 1
        )
    }

    pub fn error_after(
        &self,
        status: u16,
        code: &str,
        message: impl Into<String>,
        retryable: bool,
        retry_after_ms: Option<u64>,
    ) -> Response {
        let body = error_body(status, code, message.into(), retryable, retry_after_ms);
        let mut response = (
            axum::http::StatusCode::from_u16(status)
                .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR),
            Json(body),
        )
            .into_response();
        if let Some(ms) = retry_after_ms
            && let Ok(value) = axum::http::HeaderValue::from_str(&format!("{}", ms as f64 / 1000.0))
        {
            response
                .headers_mut()
                .insert(axum::http::header::RETRY_AFTER, value);
        }
        response
    }

    pub fn error(
        &self,
        status: u16,
        code: &str,
        message: impl Into<String>,
        retryable: bool,
    ) -> Response {
        (
            axum::http::StatusCode::from_u16(status)
                .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR),
            Json(error_body(status, code, message.into(), retryable, None)),
        )
            .into_response()
    }

    pub fn take_send_fault(&self) -> Option<SendFault> {
        lock(&self.faults).fail_next_send.take()
    }

    pub fn take_route_fault(&self, operation: Option<&str>) -> Option<RouteFault> {
        let operation = operation?;
        lock(&self.faults).fail_routes.remove(operation)
    }

    /// Whether this answer is one `lose_route_answers` takes: the handler already ran.
    pub fn lose_answer(&self, operation: &str) -> bool {
        let mut faults = lock(&self.faults);
        let Some(count) = faults.lose_answers.get_mut(operation) else {
            return false;
        };
        if *count == 0 {
            faults.lose_answers.remove(operation);
            return false;
        }
        *count -= 1;
        let last = *count == 0;
        if last {
            faults.lose_answers.remove(operation);
        }
        true
    }

    pub fn take_file_cut(&self) -> Option<u64> {
        lock(&self.faults).file_cuts.pop_front()
    }

    pub fn ignores_file_range(&self) -> bool {
        lock(&self.faults).ignore_file_range
    }

    /// How long this operation's next requests wait before the handler runs.
    pub fn route_delay(&self, operation: Option<&str>) -> Option<Duration> {
        let operation = operation?;
        lock(&self.faults).delay_routes.get(operation).copied()
    }

    pub fn delay_route(&self, operation: &str, delay: Duration) {
        lock(&self.faults)
            .delay_routes
            .insert(operation.to_owned(), delay);
    }

    /// Makes this operation's requests wait before the handler runs, until
    /// [`Self::release_route`] or `limit`. Holding it again releases those waiting on the last hold.
    pub fn hold_route(&self, operation: &str, limit: Duration) {
        let hold = RouteHold {
            released: watch::channel(()).0,
            until: tokio::time::Instant::now() + limit,
        };
        lock(&self.faults)
            .held_routes
            .insert(operation.to_owned(), hold);
    }

    /// Lets the requests `hold_route` kept waiting go, and holds no more.
    pub fn release_route(&self, operation: &str) {
        lock(&self.faults).held_routes.remove(operation);
    }

    /// Waits while this operation is held.
    pub async fn wait_for_release(&self, operation: Option<&str>) {
        let held = operation.and_then(|operation| {
            let faults = lock(&self.faults);
            let hold = faults.held_routes.get(operation)?;
            Some((hold.released.subscribe(), hold.until))
        });
        if let Some((mut released, until)) = held {
            // Nothing is ever sent: `changed` ends when the sender is dropped.
            let _ = tokio::time::timeout_at(until, released.changed()).await;
        }
    }

    /// How long this operation's responses are held after the handler ran.
    pub fn response_hold(&self, operation: Option<&str>) -> Option<Duration> {
        let operation = operation?;
        lock(&self.faults).hold_responses.get(operation).copied()
    }

    pub fn refresh_rotates(&self) -> bool {
        lock(&self.faults).rotate_refresh
    }

    pub fn acks_delayed(&self) -> Option<Duration> {
        lock(&self.faults).delay_acks
    }

    pub fn acks_dropped(&self) -> bool {
        lock(&self.faults).drop_acks
    }

    pub fn refuse_connections(&self, refuse: bool) {
        lock(&self.faults).refuse_connections = refuse;
    }

    pub fn connections_refused(&self) -> bool {
        lock(&self.faults).refuse_connections
    }

    pub fn set_delay_acks(&self, delay: Option<Duration>) {
        lock(&self.faults).delay_acks = delay;
    }

    pub fn set_drop_acks(&self, drop: bool) {
        lock(&self.faults).drop_acks = drop;
    }

    pub fn set_fail_next_send(&self, fault: SendFault) {
        lock(&self.faults).fail_next_send = Some(fault);
    }

    pub fn fail_route(&self, operation: &str, status: u16, code: &str) {
        self.fail_route_with_retry_after(operation, status, code, None);
    }

    /// The next `count` responses of `operation` are lost after the handler ran: the change is
    /// made and the client gets a 502. Zero removes the fault.
    pub fn lose_route_answers(&self, operation: &str, count: u32) {
        let mut faults = lock(&self.faults);
        if count == 0 {
            faults.lose_answers.remove(operation);
        } else {
            faults.lose_answers.insert(operation.to_owned(), count);
        }
    }

    pub fn fail_route_with_retry_after(
        &self,
        operation: &str,
        status: u16,
        code: &str,
        retry_after_ms: Option<u64>,
    ) {
        lock(&self.faults).fail_routes.insert(
            operation.to_owned(),
            RouteFault {
                status,
                code: code.to_owned(),
                retry_after_ms,
            },
        );
    }

    /// Cuts the next file download after `after` bytes, once, closing the connection.
    pub fn cut_file_download(&self, after: u64) {
        lock(&self.faults).file_cuts.push_back(after);
    }

    /// Serves the whole file whatever `Range` asks, as a server that ignores ranges.
    pub fn ignore_file_range(&self, on: bool) {
        lock(&self.faults).ignore_file_range = on;
    }

    pub fn current_access_token(&self) -> String {
        lock(&self.faults)
            .required_token
            .clone()
            .unwrap_or_else(|| "fake-access-token".to_owned())
    }

    /// The bearer the server insists on after `expire_access_token`, if it was called.
    pub fn required_access_token(&self) -> Option<String> {
        lock(&self.faults).required_token.clone()
    }

    pub fn expire_access_token(&self) {
        let mut faults = lock(&self.faults);
        faults.token_generation += 1;
        faults.required_token = Some(format!("fake-access-token-{}", faults.token_generation));
    }

    pub fn advance_clock(&self, by: Duration) {
        let by = SignedDuration::try_from(by).unwrap_or(SignedDuration::MAX);
        *lock(&self.clock) += by;
    }

    pub fn requests(&self) -> Vec<Record> {
        lock(&self.records).clone()
    }

    pub fn close_connections(&self) {
        self.close
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    /// Resolve when no request is in flight and no frame is queued.
    pub async fn idle(&self) {
        loop {
            let notified = self.notify.notified();
            if self.inflight.load(Ordering::SeqCst) == 0 && self.queued.load(Ordering::SeqCst) == 0
            {
                tokio::task::yield_now().await;
                if self.inflight.load(Ordering::SeqCst) == 0
                    && self.queued.load(Ordering::SeqCst) == 0
                {
                    return;
                }
            }
            notified.await;
        }
    }
}

/// Resolve once no queued frame is left unwritten.
pub(crate) async fn wait_flushed(inner: &Inner) {
    loop {
        let notified = inner.notify.notified();
        if inner.queued.load(Ordering::SeqCst) == 0 {
            return;
        }
        notified.await;
    }
}

/// The HTTP body of an error, in `ErrorResponseDto` shape.
pub(crate) fn error_body(
    status: u16,
    code: &str,
    message: String,
    retryable: bool,
    retry_after_ms: Option<u64>,
) -> Value {
    let mut body = serde_json::json!({
        "statusCode": status,
        "message": message,
        "errorCode": code,
        "retryable": retryable,
    });
    if let Some(retry_after_ms) = retry_after_ms {
        body["retryAfterMs"] = Value::from(retry_after_ms);
    }
    body
}

/// A started fake backend.
pub struct FakeServer {
    inner: Arc<Inner>,
    task: JoinHandle<()>,
}

impl FakeServer {
    /// Start on an ephemeral loopback port.
    pub async fn start(source: ScenarioSource) -> Result<Self, ScenarioError> {
        Self::start_on(source, 0).await
    }

    /// Start on a chosen loopback port (`0` for ephemeral).
    pub async fn start_on(source: ScenarioSource, port: u16) -> Result<Self, ScenarioError> {
        Self::start_at(source, std::net::Ipv4Addr::LOCALHOST, port).await
    }

    /// Start on `ip`, for a server in a container that a client outside it uses: `0.0.0.0` there.
    /// `base_url` still says loopback; a client outside uses the container's own address.
    pub async fn start_at(
        source: ScenarioSource,
        ip: std::net::Ipv4Addr,
        port: u16,
    ) -> Result<Self, ScenarioError> {
        let scenario = scenario::Scenario::load(&source)?;
        let epoch = scenario.epoch;
        let presence = presence::Presence::seed(&scenario);
        let data = Data::seed(&scenario);
        let listener = tokio::net::TcpListener::bind((ip, port))
            .await
            .map_err(|error| ScenarioError(format!("cannot bind {ip}:{port}: {error}")))?;
        let address = listener
            .local_addr()
            .map_err(|error| ScenarioError(format!("cannot read the bound address: {error}")))?;
        let (close, _) = watch::channel(0u64);
        let inner = Arc::new(Inner {
            base_url: format!("http://127.0.0.1:{}", address.port()),
            livekit: Mutex::new(None),
            scenario,
            chat_writes: Mutex::default(),
            data: Mutex::new(data),
            clock: Mutex::new(epoch),
            records: Mutex::new(Vec::new()),
            sockets: Mutex::new(HashMap::new()),
            presence: Mutex::new(presence),
            socket_users: Mutex::new(HashMap::new()),
            socket_tokens: Mutex::new(HashMap::new()),
            accounts: Mutex::new(accounts::Accounts::new()),
            e2ee: Mutex::new(e2ee::E2ee::new()),
            calls: Mutex::new(calls::Calls::default()),
            admin: Mutex::new(admin::Admin::default()),
            rbac: Mutex::new(rbac::Rbac::default()),
            w6_instance: Mutex::new(Default::default()),
            w6_users: Mutex::new(Default::default()),
            w6_storage: Mutex::new(Default::default()),
            w6_content: Mutex::new(Default::default()),
            w6_roles: Mutex::new(Default::default()),
            gifs: Mutex::new(Default::default()),
            push: Mutex::new(push::Push::new()),
            faults: Mutex::new(Faults::default()),
            file_versions: Mutex::new(HashMap::new()),
            control_ids: Default::default(),
            next_sid: std::sync::atomic::AtomicU64::new(0),
            next_message: std::sync::atomic::AtomicU64::new(0),
            next_receipt: std::sync::atomic::AtomicU64::new(0),
            count_uploads: Default::default(),
            upload_digests: Mutex::new(Vec::new()),
            refuse_before_reading: Default::default(),
            refused_bytes: Default::default(),
            refused_ended: Default::default(),
            inflight: AtomicUsize::new(0),
            held: AtomicUsize::new(0),
            release: Notify::new(),
            queued: AtomicUsize::new(0),
            notify: Notify::new(),
            close,
        });
        let router = http::router(inner.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Ok(Self { inner, task })
    }

    /// Mint real tokens for this LiveKit from now on, instead of the placeholder.
    pub fn set_livekit(&self, livekit: livekit::LiveKit) {
        *lock(&self.inner.livekit) = Some(livekit);
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base_url(&self) -> String {
        self.inner.base_url.clone()
    }

    /// Set a user's presence, as the backend's own status change does: updates `bulk` and sends
    /// `userOnline` (online or idle) or `userOffline` with `status` to every socket when it
    /// changes. Returns whether it changed.
    pub fn set_presence(&self, user_id: &str, status: PresenceStatus) -> bool {
        presence::set_status(&self.inner, user_id, status)
    }

    /// Mark a user idle (`true`) or active again (`false`): `set_presence` with `Idle` or
    /// `Online`.
    pub fn set_idle(&self, user_id: &str, idle: bool) -> bool {
        self.set_presence(
            user_id,
            if idle {
                PresenceStatus::Idle
            } else {
                PresenceStatus::Online
            },
        )
    }

    /// D8: every Web Push message the `push_message` control built, in order: its id, the
    /// endpoint it was encrypted for, the plaintext JSON, and the RFC 8291 `aes128gcm` body. A
    /// device test reads these here, or the same bytes from the control's response.
    /// A decline token for `user_id` in `dm_group_id`'s call, as the `push_dm_call` control puts
    /// in a ring push, for a test that has no push subscription.
    pub fn issue_decline_token(&self, dm_group_id: &str, user_id: &str) -> String {
        lock(&self.inner.push).issue_decline_token(dm_group_id, user_id)
    }

    /// The DM call declines that came by push decline token, in order: (DM group, user).
    pub fn token_declines(&self) -> Vec<(String, String)> {
        lock(&self.inner.push).token_declines.clone()
    }

    pub fn push_messages(&self) -> Vec<(String, String, Vec<u8>, Vec<u8>)> {
        lock(&self.inner.push)
            .messages
            .iter()
            .map(|message| {
                (
                    message.id.clone(),
                    message.endpoint.clone(),
                    message.plaintext.clone(),
                    message.body.clone(),
                )
            })
            .collect()
    }

    /// Gives a stored message a new id, in place. Most scenarios' ids are readable (the showcase's
    /// are UUIDs: `message_uuid`), and a few routes type the id as a UUID, so a test that calls
    /// them renames its messages first.
    pub fn rename_message(&self, id: &str, new_id: &str) -> bool {
        let mut data = lock(&self.inner.data);
        match messages::find_message_mut(&mut data, id) {
            Some(message) => {
                message.id = new_id.to_owned();
                true
            }
            None => false,
        }
    }

    /// Gives a stored message these attachments (file ids), replacing any it has. For tests of
    /// what an edit keeps.
    pub fn set_attachments(&self, id: &str, file_ids: &[&str]) -> bool {
        let mut data = lock(&self.inner.data);
        let Some(message) = messages::find_message_mut(&mut data, id) else {
            return false;
        };
        message.attachments = file_ids
            .iter()
            .map(|file_id| semaphore_wire::types::AttachmentDto {
                file_type: semaphore_wire::enums::FileType::Document,
                filename: format!("{file_id}.txt"),
                has_thumbnail: false,
                height: None,
                id: (*file_id).to_owned(),
                mime_type: "text/plain".into(),
                size: 1,
                width: None,
            })
            .collect();
        true
    }

    /// A stored message as the server holds it.
    pub fn message(&self, id: &str) -> Option<semaphore_wire::types::MessageDto> {
        messages::find_message(&lock(&self.inner.data), id)
    }

    /// The messages in a channel or a DM group, oldest first.
    pub fn messages_in(&self, id: &str) -> Vec<semaphore_wire::types::MessageDto> {
        let data = lock(&self.inner.data);
        data.channel_messages
            .get(id)
            .or_else(|| data.dm_messages.get(id))
            .cloned()
            .unwrap_or_default()
    }

    /// Send a server event to every connected socket.
    pub async fn emit(&self, event: &str, payload: Value) {
        self.inner.broadcast(event, payload);
    }

    /// Send a server event to the sockets of one user.
    pub async fn emit_to_user(&self, user_id: &str, event: &str, payload: Value) {
        self.inner.emit_to_user(user_id, event, payload);
    }

    /// Drop every socket without a close frame, as a network failure would.
    pub async fn drop_connections(&self) {
        self.inner.close_connections();
    }

    /// Refuse new socket upgrades.
    pub fn refuse_connections(&self, refuse: bool) {
        self.inner.refuse_connections(refuse);
    }

    /// Hold every send ack for `delay`, while broadcasts still go out.
    pub async fn delay_acks(&self, delay: Duration) {
        self.inner.set_delay_acks(Some(delay));
    }

    /// Never ack a send; the broadcast still goes out.
    pub fn drop_acks(&self, drop: bool) {
        self.inner.set_drop_acks(drop);
    }

    /// Make the next send fail, without creating or broadcasting a message.
    pub fn fail_next_send(&self, code: &str, retryable: bool, retry_after_ms: Option<u64>) {
        self.inner.set_fail_next_send(SendFault {
            code: code.to_owned(),
            retryable,
            retry_after_ms,
        });
    }

    /// Make the next request with this operation id fail with `status` and `code`.
    pub fn fail_route(&self, operation: &str, status: u16, code: &str) {
        self.inner.fail_route(operation, status, code);
    }

    /// The next `count` responses of `operation` are lost after the handler ran: the change is
    /// made and the client receives `502 INTERNAL`. Zero removes the fault.
    pub fn lose_route_answers(&self, operation: &str, count: u32) {
        self.inner.lose_route_answers(operation, count);
    }

    /// [`Self::fail_route`] with a `Retry-After` header and `retryAfterMs` in the body.
    pub fn fail_route_with_retry_after(
        &self,
        operation: &str,
        status: u16,
        code: &str,
        retry_after_ms: u64,
    ) {
        self.inner
            .fail_route_with_retry_after(operation, status, code, Some(retry_after_ms));
    }

    /// Store an encrypted DM's sending key with its seals, each `(user id, device id, sealed
    /// key)`, as the newest key. Returns its ref, or `None` if `header` is not a header.
    pub fn put_sending_key(
        &self,
        dm_id: &str,
        header: &[u8],
        seals: &[(&str, &str, &[u8])],
    ) -> Option<String> {
        lock(&self.inner.e2ee).keys.put(dm_id, header, seals)
    }

    /// The stored on/off records of an encrypted DM, oldest first.
    pub fn chat_records(&self, dm_id: &str) -> Vec<Vec<u8>> {
        let e2ee = lock(&self.inner.e2ee);
        let records = e2ee.chats.get(dm_id).into_iter().flat_map(|c| &c.records);
        records.map(|r| r.record.bytes().to_vec()).collect()
    }

    /// Take readable messages and edits in an encrypted chat from now on, as a server that
    /// misbehaves would. Lost answers, refusals and delays are the route controls'.
    pub fn take_readable_in_encrypted_chats(&self, on: bool) {
        lock(&self.inner.e2ee).takes_readable = on;
    }

    /// Change the stored seal of `key_ref` for `device_id`, so that it no longer opens.
    pub fn damage_seal(&self, key_ref: &str, device_id: &str) -> bool {
        lock(&self.inner.e2ee).keys.damage_seal(key_ref, device_id)
    }

    /// Apply the real server's rate limits to the sending key routes (off until asked).
    pub fn throttle_sending_keys(&self, on: bool) {
        lock(&self.inner.e2ee).keys.throttle(on);
    }

    /// Cut the next file download after `after` bytes, once, as a dropped connection.
    pub fn cut_file_download(&self, after: u64) {
        self.inner.cut_file_download(after);
    }

    /// A server that ignores `Range` on file downloads, answering the whole file (200).
    pub fn ignore_file_range(&self, on: bool) {
        self.inner.ignore_file_range(on);
    }

    /// Store a file the file routes serve back, as an upload would. For a file larger than a test
    /// wants to send through multipart.
    pub fn put_file(
        &self,
        id: &str,
        filename: &str,
        mime_type: &str,
        resource_type: &str,
        bytes: Vec<u8>,
    ) {
        lock(&self.inner.data).files.insert(
            id.to_owned(),
            StoredFile {
                uploaded_by: self.inner.scenario.me.id.clone(),
                resource_type: resource_type.to_owned(),
                community_id: None,
                message_id: None,
                filename: filename.to_owned(),
                mime_type: mime_type.to_owned(),
                bytes,
                width: None,
                height: None,
                thumbnail: None,
            },
        );
    }

    /// Replace a stored file's bytes and bump its ETag, as a file changed on the server. `false`
    /// if no such file was stored.
    pub fn replace_file(&self, id: &str, bytes: Vec<u8>) -> bool {
        {
            let mut data = lock(&self.inner.data);
            let Some(file) = data.files.get_mut(id) else {
                return false;
            };
            file.bytes = bytes;
        }
        let mut versions = lock(&self.inner.file_versions);
        let version = versions.entry(id.to_owned()).or_insert(0);
        *version += 1;
        true
    }

    /// Rotate the refresh token on every refresh, and refuse (401) a refresh token this server
    /// never issued or has already rotated away, as the real backend's rotation and reuse
    /// detection do. Off by default: a refresh then answers any token, and returns the same one.
    pub fn rotate_refresh_tokens(&self, on: bool) {
        lock(&self.inner.faults).rotate_refresh = on;
    }

    /// Sessions made from now on get refresh tokens that start with `tag`, so that a test with
    /// several servers can tell whose each is.
    pub fn tag_refresh_tokens(&self, tag: &str) {
        lock(&self.inner.accounts).refresh_tag = Some(tag.to_owned());
    }

    /// How many refresh tokens `rotate_refresh_tokens` has rotated so far.
    pub fn refresh_rotations(&self) -> u64 {
        lock(&self.inner.faults).rotations
    }

    /// Hold this operation's responses for `delay` after its handler has run (`None` stops): a
    /// request the server has acted on whose answer the client hasn't had yet.
    pub fn hold_responses(&self, operation: &str, delay: Option<Duration>) {
        let mut faults = lock(&self.inner.faults);
        match delay {
            Some(delay) => faults.hold_responses.insert(operation.to_owned(), delay),
            None => faults.hold_responses.remove(operation),
        };
    }

    /// Send every answer `hold_responses` is holding now. Later ones are still held.
    pub fn release_responses(&self) {
        self.inner.release.notify_waiters();
    }

    /// How many answers `hold_responses` is holding now: their handler has run, so they say
    /// what the server held before anything done from here on.
    pub fn held_responses(&self) -> usize {
        self.inner.held_now()
    }

    /// Expire every access token handed out so far: calls and socket handshakes carrying one get
    /// `401 UNAUTHENTICATED` (or `AUTH_FAILED`) until a refresh returns the new one, which login
    /// returns too. Until this is called, any non-empty bearer is accepted.
    pub fn expire_access_token(&self) {
        self.inner.expire_access_token();
    }

    /// The public address a sign-in code's link names (`PUBLIC_APP_URL`); `None`: none.
    pub fn set_public_url(&self, url: Option<&str>) {
        lock(&self.inner.accounts).public_url = url.map(str::to_owned);
    }

    /// Signing in with a code: `Some(false)` switched off, `None` a server without it.
    pub fn set_device_link_sign_in(&self, on: Option<bool>) {
        lock(&self.inner.accounts)
            .public_settings
            .insert("deviceLinkSignIn".to_owned(), serde_json::json!(on));
    }

    /// Whether it is a server older than the apps work with (`old_server` on the control).
    pub fn set_old_server(&self, old: bool) {
        lock(&self.inner.accounts).old_server = old;
    }

    /// From now on an upload's bytes are only counted and hashed ([`Self::upload_digests`]), so a
    /// test can send a large file without this server holding it.
    pub fn set_count_uploads(&self, count: bool) {
        self.inner
            .count_uploads
            .store(count, std::sync::atomic::Ordering::Relaxed);
    }

    /// An expired token is then refused before the request's body is read, rather than after.
    pub fn set_refuse_before_reading(&self, early: bool) {
        self.inner
            .refuse_before_reading
            .store(early, std::sync::atomic::Ordering::Relaxed);
    }

    /// The bytes of a body refused early that arrived, and whether the sending of it is over.
    pub fn refused_body(&self) -> (u64, bool) {
        let order = std::sync::atomic::Ordering::Relaxed;
        (
            self.inner.refused_bytes.load(order),
            self.inner.refused_ended.load(order),
        )
    }

    /// The uploads received while counting, in order.
    pub fn upload_digests(&self) -> Vec<UploadDigest> {
        lock(&self.inner.upload_digests).clone()
    }

    /// Plays the browser's `POST /auth/desktop/authorize` for the signed-in fake user: mints the
    /// 43-character code bound to `code_challenge`, valid for 60 s of the server's clock (see
    /// `advance_clock`) and for one redeem.
    pub fn approve_desktop(&self, code_challenge: &str) -> String {
        self.approve(code_challenge, false)
    }

    /// Connects the user to the sign-in provider, with or without a password of their own.
    pub fn link_to_provider(&self, user_id: &str, has_password: bool) {
        let mut accounts = lock(&self.inner.accounts);
        accounts.provider_linked.insert(user_id.to_owned());
        if !has_password {
            accounts.no_password.insert(user_id.to_owned());
        }
    }

    /// As `approve_desktop`, but the approving session has since ended, so redeeming fails.
    pub fn approve_desktop_with_revoked_approver(&self, code_challenge: &str) -> String {
        self.approve(code_challenge, true)
    }

    fn approve(&self, code_challenge: &str, approver_revoked: bool) -> String {
        let now = self.inner.now();
        let me = self.inner.scenario.me.id.clone();
        lock(&self.inner.accounts).approve(code_challenge, &me, now, approver_revoked)
    }

    /// Tell every socket of the signed-in fake user that another device signed in, with this
    /// address (`desktopSignIn`).
    pub fn emit_desktop_sign_in(&self, ip: Option<&str>) {
        let me = self.inner.scenario.me.id.clone();
        self.inner.emit_to_user(
            &me,
            "desktopSignIn",
            serde_json::json!({ "ipAddress": ip, "signedInAt": self.inner.now() }),
        );
    }

    /// Plant an invite, for the public invite lookup, registration and joining with an account.
    pub fn seed_invite(&self, invite: InviteSeed) {
        lock(&self.inner.accounts).invites.push(accounts::Invite {
            code: invite.code,
            uses: invite.uses,
            max_uses: invite.max_uses,
            valid_until: invite.valid_until,
            disabled: invite.disabled,
            created_by: invite.created_by,
            community_ids: invite.community_ids,
        });
    }

    /// W5: the user (`None`: the scenario's `me`) holds exactly these roles in the community from
    /// now on (the `act_as` control). Panics on an unknown community or role, as a test's typo.
    pub fn act_as(&self, community_id: &str, user_id: Option<&str>, role_ids: &[&str]) {
        let user_id = user_id.unwrap_or(&self.inner.scenario.me.id).to_owned();
        let role_ids: Vec<String> = role_ids.iter().map(|id| (*id).to_owned()).collect();
        rbac::set_roles(&self.inner, community_id, &user_id, &role_ids).expect("act_as");
    }

    /// W5: a login as `username` (any password) becomes the scenario user `user_id` (the
    /// `sign_in_as` control), so a test's second session can be another member.
    pub fn sign_in_as(&self, username: &str, user_id: &str) {
        rbac::allow_sign_in_as(&self.inner, username, user_id);
    }

    /// Add a session of the signed-in fake user, as another device's sign-in would. Its tokens
    /// work as bearers and refresh tokens, and `DELETE /auth/sessions/{id}` ends them.
    pub fn add_session(&self, device_name: &str, ip: Option<&str>) -> SeededSession {
        let now = self.inner.now();
        let me = self.inner.scenario.me.id.clone();
        let mut accounts = lock(&self.inner.accounts);
        let index = accounts.start_session(&me, Some(device_name), ip, now, None, false);
        let session = &accounts.sessions[index];
        SeededSession {
            id: session.id.clone(),
            access_token: session.access.clone(),
            refresh_token: session.refresh.clone(),
        }
    }

    /// When `PATCH /api/users/profile` sends `userProfileUpdated` relative to its reply.
    pub fn set_profile_order(&self, order: ProfileOrder) {
        lock(&self.inner.accounts).profile_order = order;
    }

    /// Send the events `ProfileOrder::ReplyThenEvent` held back. How many were sent.
    pub fn release_held_events(&self) -> usize {
        let held = std::mem::take(&mut lock(&self.inner.accounts).held);
        let count = held.len();
        for event in held {
            self.inner
                .emit_to_users(&event.users, event.event, event.payload);
        }
        count
    }

    // ----- W4 ----------------------------------------------------------------------------------

    /// Another member joins the DM group's call, as LiveKit's `participant_joined` webhook
    /// registers them: the first in the call sends `dmVoiceCallStarted` to the group's members,
    /// later ones `dmVoiceUserJoined`. Already in the call: nothing. `false` if `user_id` isn't a
    /// member of the group.
    pub fn dm_call_join(&self, dm_group_id: &str, user_id: &str) -> bool {
        match calls::dm_members_for(&self.inner, dm_group_id, user_id) {
            Ok(members) => {
                calls::dm_join(&self.inner, dm_group_id, user_id, &members);
                true
            }
            Err(_) => false,
        }
    }

    /// A member leaves the DM group's call (LiveKit's `participant_left`): `dmVoiceUserLeft` to
    /// the group's members, and `dmVoiceCallEnded` when they were the last one in the call
    /// (`announceDmCallEndIfEmpty`). `false` if they weren't in it.
    pub fn dm_call_leave(&self, dm_group_id: &str, user_id: &str) -> bool {
        match calls::dm_members_for(&self.inner, dm_group_id, user_id) {
            Ok(members) => calls::dm_leave(&self.inner, dm_group_id, user_id, &members),
            Err(_) => false,
        }
    }

    /// A moderator server-mutes (or unmutes) `user_id` in the channel, as `mute-participant`
    /// does without its rank check: `voiceChannelUserUpdated` when they're in the call.
    pub fn server_mute(&self, channel_id: &str, user_id: &str, mute: bool) {
        calls::set_server_muted(&self.inner, channel_id, user_id, mute);
    }

    /// The running replay buffer now has `segments` complete 10 s segments, and its owner hears
    /// `egressSegmentsReady`. `false` if no buffer is running.
    pub fn emit_segments_ready(&self, segments: usize) -> bool {
        calls::segments_ready(&self.inner, segments)
    }

    /// Queued clips wait for [`Self::finish_clip_jobs`] (`true`) or end at once.
    pub fn hold_clip_jobs(&self, hold: bool) {
        lock(&self.inner.calls).hold_clip_jobs = hold;
    }

    /// Every held clip ends: made (`replayClipReady`), or failed with `error`
    /// (`replayClipFailed`). How many there were.
    pub fn finish_clip_jobs(&self, error: Option<&str>) -> usize {
        calls::finish_clip_jobs(&self.inner, error.map(str::to_owned))
    }

    /// LiveKit fails the running replay buffer's egress: `replayBufferFailed` with `error`.
    /// `false` if no buffer is running.
    pub fn emit_replay_failed(&self, error: &str) -> bool {
        calls::end_replay(&self.inner, Some(error.to_owned()))
    }

    /// LiveKit ends the running replay buffer's egress (the share ended): `replayBufferStopped`.
    /// `false` if no buffer is running.
    pub fn emit_replay_stopped(&self) -> bool {
        calls::end_replay(&self.inner, None)
    }

    /// The `clip_not_posted` control: registered clips aren't posted, for this reason.
    pub fn clip_not_posted(&self, reason: Option<&str>) {
        lock(&self.inner.calls).clip_not_posted = reason.map(str::to_owned);
    }

    /// The `lose_clip_answers` control: `count` registrations are done and answer 502.
    pub fn lose_clip_answers(&self, count: u32) {
        lock(&self.inner.calls).lose_clip_answers = count;
    }

    /// Turn encrypted DMs on or off: the public settings' `encryptedDms` and the shape of new
    /// access tokens. Off by default.
    pub fn set_encrypted_dms(&self, on: bool) {
        lock(&self.inner.accounts).set_encrypted_dms(on);
    }

    /// The `public_settings` control for one field.
    pub fn set_public_setting(&self, key: &str, value: serde_json::Value) {
        lock(&self.inner.accounts)
            .public_settings
            .insert(key.to_owned(), value);
    }

    /// Put a clip in `user_id`'s library (its file serves the fixture MP4). Its id and file id.
    pub fn seed_clip(
        &self,
        user_id: &str,
        is_public: bool,
        duration_seconds: i64,
    ) -> (String, String) {
        let clip = calls::store_clip(
            &self.inner,
            user_id,
            None,
            duration_seconds,
            is_public,
            None,
        );
        (clip.id, clip.file_id)
    }

    /// The valid join-failure reports received, in order, as the backend logs them.
    pub fn join_failures(&self) -> Vec<Value> {
        lock(&self.inner.calls).join_failures.clone()
    }

    /// The ids of a community's fixture soundboard sound (`Airhorn`, `Rimshot` or `Silence`):
    /// the sound's and its file's.
    pub fn sound_ids(community_id: &str, name: &str) -> (String, String) {
        http::sound_ids(community_id, name)
    }

    /// Every HTTP request and socket event seen so far, in order.
    pub fn requests(&self) -> Vec<Record> {
        self.inner.requests()
    }

    /// Move the clock the server stamps new messages with.
    pub fn advance_clock(&self, by: Duration) {
        self.inner.advance_clock(by);
    }

    /// Resolve when no request is in flight and no frame is queued.
    pub async fn idle(&self) {
        self.inner.idle().await;
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
