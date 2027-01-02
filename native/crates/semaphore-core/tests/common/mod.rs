//! Fakes for what core talks to, and a mirror that applies `ListOp`s the way a UI must.
#![allow(dead_code)]

// W1: each part's fakes in a file of its own, so the two don't edit the same lines.
mod actions;
pub mod e2ee;
pub mod journal;
mod reading;
pub mod w2;
pub mod w3;
pub mod w4;
pub mod w5a;
pub mod w5b;
pub mod w6_content;
pub mod w6_instance;
pub mod w6_roles;
pub mod w6_storage;
pub mod w6_users;
pub mod w7_gifs;
#[allow(unused_imports)]
pub use actions::refusal;

use async_trait::async_trait;
use semaphore_core::backend::{
    BackendError, BackendResult, CommunitiesBackend, FilesBackend, MessagesBackend, SessionBackend,
    VoiceBackend,
};
use semaphore_core::model::{
    Conversation, ListOp, MessageRow, ScreenShareRequest, VideoDemand, VoiceView, WatchedStream,
};
use semaphore_core::platform::{
    Clock, CoreError, CoreEvent, EventSink, MediaEngine, MicStart, ScreenShareStarted,
};
use semaphore_core::realtime::{Realtime, RealtimeError, RealtimeEvent};
use semaphore_core::{Core, Services};
use semaphore_wire::enums::{ErrorCode, MessagePageDirection};
use semaphore_wire::types::{self as wire, MessageDto};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

pub const CHANNEL: &str = "chan";
pub const ME: &str = "me";

pub fn channel() -> Conversation {
    Conversation::Channel { id: CHANNEL.into() }
}

pub struct FakeClock(pub AtomicU64);

impl FakeClock {
    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
pub struct Recorder(pub Mutex<Vec<CoreEvent>>, pub Hook);

/// Run once, inside the next event's delivery.
pub type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

impl EventSink for Recorder {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
        let hook = self.1.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
    }
}

impl Recorder {
    pub fn take(&self) -> Vec<CoreEvent> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// Applies ops as a UI must, so a test sees what a user would.
pub fn apply(rows: &mut Vec<MessageRow>, ops: &[ListOp]) {
    for op in ops {
        match op {
            ListOp::Reset { rows: new } => *rows = new.clone(),
            ListOp::Insert { index, rows: new } => {
                rows.splice(*index as usize..*index as usize, new.clone());
            }
            ListOp::Remove { index, count } => {
                rows.drain(*index as usize..(*index + *count) as usize);
            }
            ListOp::Replace { index, rows: new } => {
                for (offset, row) in new.iter().enumerate() {
                    rows[*index as usize + offset] = row.clone();
                }
            }
        }
    }
}

pub fn message(id: &str, author: &str, text: &str) -> MessageDto {
    serde_json::from_value(message_json(id, author, text)).unwrap()
}

/// Sent `seconds` after the first message of a history.
pub fn sent_at(seconds: u32) -> String {
    format!(
        "2026-09-22T{:02}:{:02}:{:02}.000Z",
        10 + seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// Sent as many seconds in as the number its id ends in, so that dates and order agree. One
/// without a number is newer than those.
pub fn message_json(id: &str, author: &str, text: &str) -> Value {
    json!({
        "id": id,
        "channelId": CHANNEL,
        "authorId": author,
        "spans": [{ "type": "PLAINTEXT", "text": text }],
        "attachments": [],
        "reactions": [],
        "pinned": false,
        "replyCount": 0,
        "sentAt": sent_at(number(id).unwrap_or(8 * 3600)),
    })
}

pub fn new_message(id: &str, author: &str, text: &str) -> RealtimeEvent {
    RealtimeEvent::Event {
        name: "newMessage".into(),
        payload: json!({ "message": message_json(id, author, text) }),
    }
}

pub fn echo(id: &str, nonce: &str, text: &str) -> RealtimeEvent {
    let mut message = message_json(id, ME, text);
    message["clientNonce"] = json!(nonce);
    RealtimeEvent::Event {
        name: "newMessage".into(),
        payload: json!({ "message": message }),
    }
}

pub fn event(name: &str, payload: Value) -> RealtimeEvent {
    RealtimeEvent::Event {
        name: name.into(),
        payload,
    }
}

pub fn connected() -> RealtimeEvent {
    RealtimeEvent::Connected { sid: "s".into() }
}

/// The server answering `subscribeAll`: what a (re)connect re-reads, it re-reads now.
pub fn subscribed() -> RealtimeEvent {
    RealtimeEvent::Subscribed
}

pub fn dropped() -> RealtimeEvent {
    RealtimeEvent::Disconnected {
        reason: "transport close".into(),
    }
}

/// `count` messages `prefix-0` (oldest) to `prefix-{count-1}` (newest), newest first as the server
/// pages them.
pub fn history(prefix: &str, count: usize) -> Vec<MessageDto> {
    (0..count)
        .rev()
        .map(|n| {
            message(
                &format!("{prefix}-{n}"),
                "someone",
                &format!("{prefix} {n}"),
            )
        })
        .collect()
}

fn not_found() -> BackendError {
    BackendError {
        status: 404,
        code: ErrorCode::Unknown("NOT_FOUND".into()),
        message: "not scripted".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

pub fn refused() -> BackendError {
    BackendError {
        status: 401,
        code: ErrorCode::Unknown("UNAUTHENTICATED".into()),
        message: "bad password".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

/// An error the API wrote: its `ErrorResponseDto`, parsed, with this code.
pub fn api_error(status: u16, code: ErrorCode, message: &str) -> BackendError {
    BackendError {
        status,
        code,
        message: message.into(),
        retryable: status >= 500,
        retry_after_ms: None,
    }
}

/// What `semaphore_api` makes of a body that isn't the API's (a proxy's page, a dropped request):
/// the status kept, the code `UNKNOWN`, the body as the message.
pub fn unparsed_error(status: u16, body: &str) -> BackendError {
    api_error(status, ErrorCode::Unknown("UNKNOWN".into()), body)
}

pub fn user_json(id: &str) -> Value {
    json!({ "id": id, "username": id, "role": "USER", "displayName": null })
}

/// The number an id such as `m-12` ends in.
fn number(id: &str) -> Option<u32> {
    id.rsplit_once('-')?.1.parse().ok()
}

/// Serves messages the way the backend does: newest first, the token a message id.
#[derive(Default)]
pub struct FakeBackend {
    /// Encrypted chats: the device calls and the setting, `common/e2ee.rs`.
    pub e2ee: e2ee::E2eeFakes,
    /// Newest first, by channel.
    pub messages: Mutex<HashMap<String, Vec<MessageDto>>>,
    pub thread_replies: Mutex<HashMap<String, Vec<MessageDto>>>,
    /// W1 part B's scripted threads and search: `common/reading.rs`.
    pub reading: reading::ReadingFakes,
    /// W2's scripted DMs, friends and notifications: `common/w2.rs`.
    pub w2: w2::W2Fakes,
    /// W3's scripted account and onboarding calls: `common/w3.rs`.
    pub w3: w2::W2Fakes,
    /// W4's scripted DM calls, moderator voice actions, replay and soundboard: `common/w4.rs`.
    pub w4: w2::W2Fakes,
    /// W5-B's scripted roles, overrides and moderation: `common/w5b.rs`.
    pub w5b: w5b::W5bFakes,
    /// File bytes by id, for `file_controller_get_file`; each read is counted in `w4` as `file <id>`.
    pub files: Mutex<HashMap<String, Vec<u8>>>,
    /// W4: the next channel presence join waits for this.
    pub join_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next channel voice token waits for this.
    pub token_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next connection-info read fails with this (a join that fails before the engine
    /// connects), while set.
    pub connection_info_error: Mutex<Option<BackendError>>,
    /// Role colours (#1285): the styles and online answers, `None` as an older server's 404, or
    /// an error while set. Calls are counted in `w5b`.
    pub role_styles: Mutex<Option<Value>>,
    pub online_members: Mutex<Option<Value>>,
    pub role_styles_error: Mutex<Option<BackendError>>,
    /// Who `GET /presence/community` lists.
    pub community_online: Mutex<Vec<String>>,
    /// The next styles read waits for this.
    pub styles_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next online-members read waits for this.
    pub online_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next `GET /presence/community` fails with this.
    pub community_presence_error: Mutex<Option<BackendError>>,
    pub page_requests: AtomicU64,
    /// Holds the next page until this fires, to test what happens while one is in flight.
    pub gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next channel page fails with this, after its gate.
    pub page_error: Mutex<Option<BackendError>>,
    /// Holds the next thread replies read.
    pub replies_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next thread replies read fails with this.
    pub replies_error: Mutex<Option<BackendError>>,
    /// Likewise for the next around-page.
    pub around_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next read around a message fails with this, after its gate.
    pub around_error: Mutex<Option<BackendError>>,
    pub around_failures: AtomicU64,
    pub around_requests: AtomicU64,
    pub unread: Mutex<Vec<Value>>,
    pub unread_requests: AtomicU64,
    /// What the unread-counts read fails with, while set.
    pub unread_error: Mutex<Option<BackendError>>,
    /// The next unread-counts read waits for this.
    pub unread_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub channels: Mutex<Vec<Value>>,
    /// What the next channel-list read fails with, while set.
    pub channels_error: Mutex<Option<BackendError>>,
    /// Holds the next channel-list read until this fires.
    pub channels_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub channel_requests: AtomicU64,
    /// Holds the next read of one channel until this fires.
    pub channel_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub presence_requests: AtomicU64,
    pub user_requests: AtomicU64,
    pub login_fails: Mutex<bool>,
    pub access_token: Mutex<String>,
    pub server_url: Mutex<Option<String>>,
    pub logged_out: AtomicU64,
    /// How many times core told the backend to abandon a sign-in.
    pub abandoned: AtomicU64,
    pub refreshes: AtomicU64,
    /// Every member, in order. Served a page at a time, with a token while more remain.
    pub members: Mutex<Vec<Value>>,
    /// What member search answers when set; otherwise one member, ava.
    pub member_search_results: Mutex<Option<Vec<Value>>>,
    pub member_page_requests: AtomicU64,
    /// A broken server: every member page is empty and says more follow.
    pub endless_member_pages: Mutex<bool>,
    pub member_search_requests: AtomicU64,
    pub bulk_presence: Mutex<HashMap<String, bool>>,
    /// Ids the bulk presence read reports as idle (a subset of the online ones).
    pub bulk_idle: Mutex<HashSet<String>>,
    /// What the bulk presence read fails with, while set.
    pub presence_error: Mutex<Option<BackendError>>,
    /// Holds the next bulk presence answer (taken as the request arrives) until it's released.
    pub presence_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub bulk_presence_requests: AtomicU64,
    pub notification_count: Mutex<i64>,
    pub notification_requests: AtomicU64,
    /// The next notification-count read waits for this.
    pub notification_count_gate: Mutex<Option<oneshot::Receiver<()>>>,
    pub capabilities: Mutex<Option<Value>>,
    /// What the capabilities read fails with, while set (before `capabilities` is looked at).
    pub capabilities_error: Mutex<Option<BackendError>>,
    pub capability_requests: AtomicU64,
    pub voice_users: Mutex<Vec<Value>>,
    /// The banner file id of the one community.
    pub community_banner: Mutex<Option<String>>,
    /// Fails every channel presence read while set.
    pub voice_presence_error: Mutex<Option<BackendError>>,
    pub tokens_minted: AtomicU64,
    /// What a channel voice token request fails with, while set.
    pub token_error: Mutex<Option<BackendError>>,
    /// #1309: the server has the play endpoint, and says so with its tokens.
    pub sound_events: std::sync::atomic::AtomicBool,
    /// What each channel or DM token request said of `soundEvents`.
    pub asked_sound_events: Mutex<Vec<Option<bool>>>,
    pub asked_replay_notice: Mutex<Vec<Option<bool>>>,
    /// What each voice presence call was, in order: `join`, `refresh`, `leave`, `deafen`.
    pub voice_calls: Mutex<Vec<String>>,
    /// What the server was told about keeping voices: the room and `recording`, in order.
    pub replay_voices: Mutex<Vec<(String, bool)>>,
    /// The next such requests fail with these, in order.
    pub replay_voice_errors: Mutex<std::collections::VecDeque<BackendError>>,
    /// The next such request waits for this before it answers.
    pub hold_replay_voices: Mutex<Option<oneshot::Receiver<()>>>,
    pub emojis: Mutex<Vec<Value>>,
    /// How many emoji-list reads were served.
    pub emoji_requests: AtomicU64,
    /// What the communities read fails with, while set.
    pub communities_error: Mutex<Option<BackendError>>,
    pub community_requests: AtomicU64,
    /// A session survives from an earlier run.
    pub stored_session: Mutex<bool>,
    /// What the secret store last did, as `session_storage` says.
    pub storage: Mutex<semaphore_core::backend::SessionStorage>,
    /// What a refresh fails with, while set.
    pub refresh_error: Mutex<Option<BackendError>>,
    /// Each upload: name, size, resource id.
    pub uploads: Mutex<Vec<(String, usize, Option<String>)>>,
    /// Holds the next upload after it starts until this fires.
    pub upload_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// Holds the next attach until this fires.
    pub attach_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The last upload's progress callback, to call after it was cancelled.
    pub upload_progress: Mutex<Option<semaphore_core::backend::UploadProgress>>,
    /// The next upload fails with this.
    pub upload_error: Mutex<Option<BackendError>>,
    /// With `upload_error`: let this many uploads succeed first (one-shot).
    pub upload_error_after: Mutex<Option<usize>>,
    /// The next clip registrations fail with these, first first.
    pub register_errors: Mutex<Vec<BackendError>>,
    /// Every clip registration, in order.
    pub clip_registers: Mutex<Vec<wire::RegisterClipDto>>,
    /// Why the next registrations don't post.
    pub clip_not_posted: Mutex<Option<String>>,
    /// Each attach: message id, file id (none releases a slot).
    pub attaches: Mutex<Vec<(String, Option<String>)>>,
    /// The next attach fails with this.
    pub attach_error: Mutex<Option<BackendError>>,
    /// W1 part A's calls: `actions.rs`.
    pub actions: actions::ActionsFake,
    /// W4: each join-failure report, as it was sent.
    pub join_failure_reports: Mutex<Vec<wire::ReportJoinFailureDto>>,
    /// The next join-failure report waits for this (a sign-out before the answer).
    pub join_failure_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next join-failure report fails with this (the server refusing it).
    pub join_failure_error: Mutex<Option<BackendError>>,
}

impl FakeBackend {
    pub fn set_messages(&self, rows: Vec<MessageDto>) {
        self.messages.lock().unwrap().insert(CHANNEL.into(), rows);
    }

    async fn replay_voices_told(&self, room: &str, recording: bool) -> BackendResult<()> {
        self.replay_voices
            .lock()
            .unwrap()
            .push((room.to_owned(), recording));
        // Decided as it arrives, so a held answer is its own.
        let error = self.replay_voice_errors.lock().unwrap().pop_front();
        let hold = self.hold_replay_voices.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.await;
        }
        match error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn voice_call(
        &self,
        what: &str,
        channel: String,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        self.voice_calls.lock().unwrap().push(what.to_owned());
        self.w4
            .calls
            .lock()
            .unwrap()
            .push(format!("presence {what} {channel}"));
        decoded(json!({ "channelId": channel, "message": "ok", "success": true }))
    }

    /// The backend's `findAround`: half on each side, newest first, a token only if a side is full.
    pub fn around(
        &self,
        channel: &str,
        message_id: &str,
        limit: Option<i64>,
    ) -> BackendResult<wire::AnchoredMessagesResponseDto> {
        let rows = self
            .messages
            .lock()
            .unwrap()
            .get(channel)
            .cloned()
            .unwrap_or_default();
        let index = rows
            .iter()
            .position(|row| row.id == message_id)
            .ok_or_else(not_found)?;
        let half = (limit.unwrap_or(50) / 2) as usize;
        let start = index.saturating_sub(half);
        let end = (index + 1 + half).min(rows.len());
        Ok(wire::AnchoredMessagesResponseDto {
            newer_continuation_token: (index - start == half && start < index)
                .then(|| rows[start].id.clone()),
            older_continuation_token: (end - index - 1 == half && end - 1 > index)
                .then(|| rows[end - 1].id.clone()),
            messages: rows[start..end].to_vec(),
        })
    }

    /// Rows after the token, nearest the token first, then newest first as the backend returns them.
    pub fn newer_page(
        &self,
        channel: &str,
        token: Option<String>,
        limit: Option<i64>,
    ) -> wire::PaginatedMessagesResponseDto {
        let rows = self
            .messages
            .lock()
            .unwrap()
            .get(channel)
            .cloned()
            .unwrap_or_default();
        let end = token
            .and_then(|token| {
                rows.iter().position(|row| row.id == token).or_else(|| {
                    let gone = number(&token)?;
                    rows.iter()
                        .position(|row| number(&row.id).is_some_and(|n| n < gone))
                })
            })
            .unwrap_or(rows.len());
        let limit = limit.unwrap_or(25) as usize;
        let start = end.saturating_sub(limit);
        let page = rows[start..end].to_vec();
        wire::PaginatedMessagesResponseDto {
            continuation_token: (page.len() == limit)
                .then(|| page.first().map(|row| row.id.clone()))
                .flatten(),
            messages: page,
        }
    }

    pub fn page(
        &self,
        channel: &str,
        token: Option<String>,
        limit: Option<i64>,
    ) -> wire::PaginatedMessagesResponseDto {
        let rows = self
            .messages
            .lock()
            .unwrap()
            .get(channel)
            .cloned()
            .unwrap_or_default();
        let start = token
            .and_then(|token| {
                rows.iter()
                    .position(|row| row.id == token)
                    .map(|index| index + 1)
                    // The token's message was deleted: carry on from where it was.
                    .or_else(|| {
                        let gone = number(&token)?;
                        rows.iter()
                            .position(|row| number(&row.id).is_some_and(|n| n < gone))
                            .or(Some(rows.len()))
                    })
            })
            .unwrap_or(0);
        let limit = limit.unwrap_or(25) as usize;
        let page: Vec<MessageDto> = rows.iter().skip(start).take(limit).cloned().collect();
        let more = start + page.len() < rows.len();
        wire::PaginatedMessagesResponseDto {
            continuation_token: if more {
                page.last().map(|row| row.id.clone())
            } else {
                Some(String::new())
            },
            messages: page,
        }
    }
}

fn decoded<T: serde::de::DeserializeOwned>(value: Value) -> BackendResult<T> {
    Ok(serde_json::from_value(value).expect("fake response matches the wire type"))
}

#[async_trait]
impl SessionBackend for FakeBackend {
    fn set_server_url(&self, server_url: String) {
        *self.server_url.lock().unwrap() = Some(server_url);
    }

    fn has_stored_session(&self) -> bool {
        *self.stored_session.lock().unwrap()
    }

    fn session_storage(&self) -> semaphore_core::backend::SessionStorage {
        *self.storage.lock().unwrap()
    }

    fn abandon_sign_in(&self) {
        self.abandoned.fetch_add(1, Ordering::SeqCst);
    }

    /// Scripted like the sign-in screen's probe, under its own op name (`probe_other`), and it
    /// records the address asked but never `server_url`: the other server is not the one in use.
    async fn probe_other(
        &self,
        server_url: String,
    ) -> BackendResult<semaphore_core::model::ServerInfo> {
        let settings: wire::PublicSettingsResponseDto =
            self.w3.run("probe_other", &[server_url.as_str()]).await?;
        Ok(semaphore_core::model::ServerInfo::from_settings(
            server_url, &settings, false,
        ))
    }

    async fn auth_controller_login(
        &self,
        _: wire::LoginRequestDto,
    ) -> BackendResult<wire::LoginResponseDto> {
        // Only a held login is recorded (`w3.hold("login")`), so a test can wait for it to start.
        let gate = self.w3.gates.lock().unwrap().remove("login");
        if let Some(gate) = gate {
            self.w3.calls.lock().unwrap().push("login".into());
            let _ = gate.await;
        }
        if let Some(error) = self.w3.errors.lock().unwrap().remove("login") {
            return Err(error);
        }
        if *self.login_fails.lock().unwrap() {
            return Err(refused());
        }
        decoded(json!({ "accessToken": self.access_token.lock().unwrap().clone() }))
    }

    async fn auth_controller_refresh(
        &self,
        _: wire::RefreshRequestDto,
    ) -> BackendResult<wire::LoginResponseDto> {
        self.refreshes.fetch_add(1, Ordering::SeqCst);
        let gate = self.w3.gates.lock().unwrap().remove("refresh");
        if let Some(gate) = gate {
            self.w3.calls.lock().unwrap().push("refresh".into());
            let _ = gate.await;
        }
        if let Some(error) = self.refresh_error.lock().unwrap().clone() {
            return Err(error);
        }
        decoded(json!({ "accessToken": self.access_token.lock().unwrap().clone() }))
    }

    async fn auth_controller_logout(
        &self,
        _: wire::LogoutRequestDto,
    ) -> BackendResult<wire::LogoutResponseDto> {
        let gate = self.w3.gates.lock().unwrap().remove("logout");
        if let Some(gate) = gate {
            self.w3.calls.lock().unwrap().push("logout".into());
            let _ = gate.await;
        }
        self.logged_out.fetch_add(1, Ordering::SeqCst);
        decoded(json!({ "message": "bye" }))
    }

    async fn user_controller_get_profile(&self) -> BackendResult<wire::UserEntity> {
        if self.w3.answers.lock().unwrap().contains_key("profile") {
            return self.w3.run("profile", &[]).await;
        }
        decoded(user_json(ME))
    }

    async fn auth_controller_redeem_desktop_login(
        &self,
        body: wire::DesktopLoginTokenRequestDto,
    ) -> BackendResult<wire::LoginResponseDto> {
        self.w3
            .run("redeem", &[body.code.as_str(), body.code_verifier.as_str()])
            .await
    }

    async fn instance_controller_get_public_settings(
        &self,
    ) -> BackendResult<wire::PublicSettingsResponseDto> {
        if self.e2ee.settings_hang() {
            std::future::pending::<()>().await;
        }
        match self.e2ee.settings() {
            Some(answer) => answer,
            None => self.w3.run("public_settings", &[]).await,
        }
    }

    async fn device_link_controller_start(
        &self,
        body: wire::StartDeviceLinkRequestDto,
    ) -> BackendResult<wire::StartDeviceLinkResponseDto> {
        let body = serde_json::to_string(&body).unwrap();
        self.w3.run("link_start", &[&body]).await
    }
    async fn device_link_controller_status(
        &self,
        id: String,
    ) -> BackendResult<wire::DeviceLinkResponseDto> {
        self.w3.run("link_status", &[&id]).await
    }
    async fn device_link_controller_approve(&self, id: String) -> BackendResult<()> {
        self.w3.run("link_approve", &[&id]).await
    }
    async fn device_link_controller_refuse(&self, id: String) -> BackendResult<()> {
        let server = self.e2ee.server.lock().unwrap().clone();
        if let Some(server) = server {
            server.passes("link_refuse").await;
        }
        self.w3.run("link_refuse", &[&id]).await
    }
    async fn device_link_controller_claim(
        &self,
        body: wire::ClaimDeviceLinkRequestDto,
    ) -> BackendResult<wire::ClaimDeviceLinkResponseDto> {
        let body = serde_json::to_string(&body).unwrap();
        self.w3.run("link_claim", &[&body]).await
    }
    async fn device_link_controller_poll(
        &self,
        body: wire::PollDeviceLinkRequestDto,
    ) -> BackendResult<wire::PollDeviceLinkResponseDto> {
        self.w3
            .run("link_poll", &[&body.code, &body.code_verifier])
            .await
    }

    async fn user_controller_get_user_by_id(&self, id: String) -> BackendResult<wire::UserEntity> {
        self.user_requests.fetch_add(1, Ordering::SeqCst);
        decoded(user_json(&id))
    }
}

#[async_trait]
impl CommunitiesBackend for FakeBackend {
    async fn community_controller_find_all_mine(
        &self,
    ) -> BackendResult<Vec<wire::CommunityResponseDto>> {
        journal::record("community_controller_find_all_mine", &[], None);
        self.community_requests.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.communities_error.lock().unwrap().clone() {
            return Err(error);
        }
        decoded(json!([{
            "id": "comm", "name": "Community", "description": null, "avatar": null,
            "banner": self.community_banner.lock().unwrap().clone(),
            "createdAt": "2026-09-22T18:00:00.000Z",
        }]))
    }

    async fn channels_controller_find_all_for_community(
        &self,
        _: String,
    ) -> BackendResult<Vec<wire::ChannelDto>> {
        journal::record("channels_controller_find_all_for_community", &[], None);
        self.channel_requests.fetch_add(1, Ordering::SeqCst);
        let channels = self.channels.lock().unwrap().clone();
        let gate = self.channels_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if let Some(error) = self.channels_error.lock().unwrap().clone() {
            return Err(error);
        }
        decoded(Value::Array(channels))
    }

    async fn channel_permissions_controller_get_my_community_channel_permissions(
        &self,
        _: String,
    ) -> BackendResult<wire::CommunityChannelCapabilitiesDto> {
        journal::record(
            "channel_permissions_controller_get_my_community_channel_permissions",
            &[],
            None,
        );
        self.capability_requests.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.capabilities_error.lock().unwrap().clone() {
            return Err(error);
        }
        match self.capabilities.lock().unwrap().clone() {
            Some(capabilities) => decoded(capabilities),
            None => Err(not_found()),
        }
    }

    async fn read_receipts_controller_get_unread_counts(
        &self,
    ) -> BackendResult<Vec<wire::UnreadCountDto>> {
        journal::record("read_receipts_controller_get_unread_counts", &[], None);
        self.unread_requests.fetch_add(1, Ordering::SeqCst);
        // Answered from the counts as they were when the read came in, even if it's held.
        let counts = self.unread.lock().unwrap().clone();
        let error = self.unread_error.lock().unwrap().clone();
        let gate = self.unread_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if let Some(error) = error {
            return Err(error);
        }
        decoded(Value::Array(counts))
    }

    async fn membership_controller_find_online(
        &self,
        id: String,
    ) -> BackendResult<wire::OnlineMembersDto> {
        journal::record("membership_controller_find_online", &[], None);
        self.w5b.note(format!("online {id}"));
        // What the server held when asked, even if the answer is slow.
        let answer = self.online_members.lock().unwrap().clone();
        let gate = self.online_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        match answer {
            Some(value) => decoded(value),
            None => Err(w5b::refusal(404, "Cannot GET")),
        }
    }

    async fn presence_controller_get_community_presence(
        &self,
        id: String,
    ) -> BackendResult<wire::CommunityPresenceResponseDto> {
        journal::record("presence_controller_get_community_presence", &[], None);
        self.w5b.note(format!("community_presence {id}"));
        if let Some(error) = self.community_presence_error.lock().unwrap().take() {
            return Err(error);
        }
        let online = self.community_online.lock().unwrap().clone();
        decoded(json!({
            "communityId": id, "onlineCount": online.len(), "memberCount": 2000,
            "onlineUserIds": online, "idleUserIds": [],
        }))
    }

    async fn membership_controller_find_viewers_for_channel(
        &self,
        channel_id: String,
        limit: Option<i64>,
        token: Option<String>,
    ) -> BackendResult<wire::PaginatedMembershipsResponseDto> {
        journal::record("membership_controller_find_viewers_for_channel", &[], None);
        let limit = limit.map(|n| n.to_string()).unwrap_or_default();
        let token = token.unwrap_or_default();
        self.w4.run("viewers", &[&channel_id, &limit, &token]).await
    }

    async fn membership_controller_find_all_for_community(
        &self,
        _: String,
        limit: Option<i64>,
        token: Option<String>,
    ) -> BackendResult<wire::PaginatedMembershipsResponseDto> {
        journal::record("membership_controller_find_all_for_community", &[], None);
        self.member_page_requests.fetch_add(1, Ordering::SeqCst);
        if *self.endless_member_pages.lock().unwrap() {
            // A real server takes time to answer; without a yield a client that loops on this
            // would never let a test's timeout run.
            tokio::task::yield_now().await;
            return decoded(json!({ "members": [], "continuationToken": "again" }));
        }
        let members = self.members.lock().unwrap().clone();
        let start = token.map_or(0, |token| {
            members
                .iter()
                .position(|member| member["id"] == token.as_str())
                .map_or(members.len(), |index| index + 1)
        });
        let limit = limit.unwrap_or(100) as usize;
        let page: Vec<Value> = members.iter().skip(start).take(limit).cloned().collect();
        let more = start + page.len() < members.len();
        let token = more
            .then(|| page.last().map(|member| member["id"].clone()))
            .flatten();
        decoded(json!({ "members": page, "continuationToken": token }))
    }

    async fn presence_controller_get_bulk_presence(
        &self,
    ) -> BackendResult<wire::BulkPresenceResponseDto> {
        journal::record("presence_controller_get_bulk_presence", &[], None);
        self.bulk_presence_requests.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.presence_error.lock().unwrap().clone() {
            return Err(error);
        }
        let presence = self.bulk_presence.lock().unwrap().clone();
        let idle_user_ids = self.bulk_idle.lock().unwrap().iter().cloned().collect();
        let gate = self.presence_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        Ok(wire::BulkPresenceResponseDto {
            presence,
            idle_user_ids,
        })
    }

    async fn notifications_controller_get_unread_count(
        &self,
    ) -> BackendResult<wire::UnreadCountResponseDto> {
        journal::record("notifications_controller_get_unread_count", &[], None);
        self.notification_requests.fetch_add(1, Ordering::SeqCst);
        // Answered from the count as it was when the read came in, even if it's held.
        let count = *self.notification_count.lock().unwrap();
        let gate = self.notification_count_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        Ok(wire::UnreadCountResponseDto { count })
    }

    async fn membership_controller_search_community_members(
        &self,
        _: String,
        _: String,
        _: Option<i64>,
    ) -> BackendResult<Vec<wire::MembershipResponseDto>> {
        journal::record("membership_controller_search_community_members", &[], None);
        self.member_search_requests.fetch_add(1, Ordering::SeqCst);
        if let Some(results) = self.member_search_results.lock().unwrap().clone() {
            return decoded(Value::Array(results));
        }
        decoded(json!([{
            "id": "m1", "userId": "ava", "communityId": "comm", "joinedAt": "2026-09-22T18:00:00.000Z",
            "roles": [], "user": user_json("ava"),
        }]))
    }

    async fn channels_controller_get_mentionable_channels(
        &self,
        _: String,
    ) -> BackendResult<Vec<wire::ChannelDto>> {
        journal::record("channels_controller_get_mentionable_channels", &[], None);
        decoded(Value::Array(self.channels.lock().unwrap().clone()))
    }

    async fn custom_emoji_controller_list_community_emojis(
        &self,
        _: String,
    ) -> BackendResult<Vec<wire::CustomEmojiDto>> {
        journal::record("custom_emoji_controller_list_community_emojis", &[], None);
        self.emoji_requests.fetch_add(1, Ordering::SeqCst);
        decoded(Value::Array(self.emojis.lock().unwrap().clone()))
    }
}

#[async_trait]
impl MessagesBackend for FakeBackend {
    async fn messages_controller_find_all_for_channel(
        &self,
        channel_id: String,
        token: Option<String>,
        direction: Option<MessagePageDirection>,
        limit: Option<i64>,
    ) -> BackendResult<wire::PaginatedMessagesResponseDto> {
        journal::record(
            "messages_controller_find_all_for_channel",
            &[&channel_id, token.as_deref().unwrap_or("-")],
            None,
        );
        self.page_requests.fetch_add(1, Ordering::SeqCst);
        // The snapshot is taken as the request arrives: the gate only delays the answer.
        let page = if direction == Some(MessagePageDirection::Newer) {
            self.newer_page(&channel_id, token, limit)
        } else {
            self.page(&channel_id, token, limit)
        };
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if let Some(error) = self.page_error.lock().unwrap().take() {
            return Err(error);
        }
        Ok(page)
    }

    async fn messages_controller_find_around_for_channel(
        &self,
        channel_id: String,
        message_id: String,
        limit: Option<i64>,
    ) -> BackendResult<wire::AnchoredMessagesResponseDto> {
        journal::record(
            "messages_controller_find_around_for_channel",
            &[&channel_id, &message_id],
            None,
        );
        self.around_requests.fetch_add(1, Ordering::SeqCst);
        let page = self.around(&channel_id, &message_id, limit);
        let gate = self.around_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if let Some(error) = self.around_error.lock().unwrap().take() {
            self.around_failures.fetch_add(1, Ordering::SeqCst);
            return Err(error);
        }
        page
    }

    async fn messages_controller_find_all_for_group(
        &self,
        group_id: String,
        token: Option<String>,
        direction: Option<MessagePageDirection>,
        limit: Option<i64>,
    ) -> BackendResult<wire::PaginatedMessagesResponseDto> {
        journal::record(
            "messages_controller_find_all_for_group",
            &[&group_id, token.as_deref().unwrap_or("-")],
            None,
        );
        Ok(if direction == Some(MessagePageDirection::Newer) {
            self.newer_page(&group_id, token, limit)
        } else {
            self.page(&group_id, token, limit)
        })
    }

    async fn threads_controller_get_replies(
        &self,
        parent: String,
        token: Option<String>,
        limit: Option<i64>,
    ) -> BackendResult<wire::ThreadRepliesResponseDto> {
        journal::record(
            "threads_controller_get_replies",
            &[&parent, token.as_deref().unwrap_or("-")],
            None,
        );
        let gate = self.replies_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if let Some(error) = self.replies_error.lock().unwrap().take() {
            return Err(error);
        }
        let rows = self
            .thread_replies
            .lock()
            .unwrap()
            .get(&parent)
            .cloned()
            .unwrap_or_default();
        let start = token
            .and_then(|token| {
                rows.iter()
                    .position(|row| row.id == token)
                    .map(|index| index + 1)
            })
            .unwrap_or(0);
        let limit = limit.unwrap_or(50) as usize;
        let page: Vec<MessageDto> = rows.iter().skip(start).take(limit).cloned().collect();
        let more = start + page.len() < rows.len();
        Ok(wire::ThreadRepliesResponseDto {
            continuation_token: if more {
                page.last().map(|row| row.id.clone())
            } else {
                None
            },
            file_metadata: HashMap::new(),
            replies: page,
        })
    }

    async fn messages_controller_find_around_for_group(
        &self,
        group_id: String,
        message_id: String,
        limit: Option<i64>,
    ) -> BackendResult<wire::AnchoredMessagesResponseDto> {
        journal::record(
            "messages_controller_find_around_for_group",
            &[&group_id, &message_id],
            None,
        );
        self.around(&group_id, &message_id, limit)
    }

    async fn messages_controller_add_reaction(
        &self,
        body: wire::AddReactionDto,
    ) -> BackendResult<wire::MessageReactionsDto> {
        journal::record(
            "messages_controller_add_reaction",
            &[],
            journal::body(&body),
        );
        let emoji = String::from(body.emoji.clone());
        let carried = format!("{} {emoji}", body.message_id);
        self.e2ee.sent("add_reaction", carried);
        self.e2ee.takes_content(&body.message_id.to_string())?;
        self.fake_react(
            "add_reaction",
            body.message_id.to_string(),
            String::from(body.emoji),
            true,
        )
        .await
    }

    async fn messages_controller_remove_reaction(
        &self,
        body: wire::RemoveReactionDto,
    ) -> BackendResult<wire::MessageReactionsDto> {
        journal::record(
            "messages_controller_remove_reaction",
            &[],
            journal::body(&body),
        );
        self.fake_react(
            "remove_reaction",
            body.message_id.to_string(),
            String::from(body.emoji),
            false,
        )
        .await
    }

    // W1 part A: in `actions.rs`.
    async fn messages_controller_update(
        &self,
        id: String,
        body: wire::UpdateMessageDto,
    ) -> BackendResult<MessageDto> {
        journal::record("messages_controller_update", &[&id], journal::body(&body));
        match self.e2ee.readable_edit(&id, &body) {
            Some(answer) => answer,
            None => self.fake_update(id, body).await,
        }
    }

    async fn messages_controller_remove(&self, id: String) -> BackendResult<()> {
        journal::record("messages_controller_remove", &[&id], None);
        self.fake_remove(id).await
    }

    async fn messages_controller_find_one(&self, id: String) -> BackendResult<MessageDto> {
        journal::record("messages_controller_find_one", &[&id], None);
        self.fake_find_one(id).await
    }

    async fn read_receipts_controller_mark_as_read(
        &self,
        body: wire::MarkAsReadDto,
    ) -> BackendResult<wire::ReadReceiptDto> {
        journal::record(
            "read_receipts_controller_mark_as_read",
            &[],
            journal::body(&body),
        );
        Err(not_found())
    }

    async fn read_receipts_controller_mark_community_as_read(
        &self,
        community_id: String,
    ) -> BackendResult<Vec<wire::ChannelReadPositionDto>> {
        journal::record(
            "read_receipts_controller_mark_community_as_read",
            &[&community_id],
            None,
        );
        self.w2.run("mark_community", &[&community_id]).await
    }

    async fn read_receipts_controller_get_dm_peer_reads(
        &self,
        dm_group_id: String,
    ) -> BackendResult<Vec<wire::DmPeerReadDto>> {
        journal::record(
            "read_receipts_controller_get_dm_peer_reads",
            &[&dm_group_id],
            None,
        );
        self.w4.run("w9_peer_reads", &[&dm_group_id]).await
    }

    async fn read_receipts_controller_get_message_readers(
        &self,
        message_id: String,
        channel_id: Option<String>,
        dm_group_id: Option<String>,
    ) -> BackendResult<Vec<wire::MessageReaderDto>> {
        journal::record(
            "read_receipts_controller_get_message_readers",
            &[&message_id],
            None,
        );
        let channel = channel_id.unwrap_or_default();
        let dm = dm_group_id.unwrap_or_default();
        self.w4
            .run("w9_readers", &[&message_id, &channel, &dm])
            .await
    }
}

#[async_trait]
impl VoiceBackend for FakeBackend {
    async fn voice_presence_controller_update_replay_voices(
        &self,
        channel: String,
        body: wire::UpdateReplayVoicesDto,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        journal::record("voice_presence_controller_update_replay_voices", &[], None);
        self.replay_voices_told(&channel, body.recording).await?;
        decoded(json!({ "channelId": channel, "message": "ok", "success": true }))
    }

    async fn dm_voice_presence_controller_update_dm_replay_voices(
        &self,
        dm_group_id: String,
        body: wire::UpdateReplayVoicesDto,
    ) -> BackendResult<wire::RefreshDmPresenceResponseDto> {
        journal::record(
            "dm_voice_presence_controller_update_dm_replay_voices",
            &[],
            None,
        );
        self.replay_voices_told(&dm_group_id, body.recording)
            .await?;
        decoded(json!({ "dmGroupId": dm_group_id, "message": "ok", "success": true }))
    }

    async fn livekit_controller_get_connection_info(
        &self,
    ) -> BackendResult<wire::ConnectionInfoResponseDto> {
        journal::record("livekit_controller_get_connection_info", &[], None);
        if let Some(error) = self.connection_info_error.lock().unwrap().take() {
            return Err(error);
        }
        decoded(json!({ "url": "ws://livekit" }))
    }

    async fn livekit_controller_generate_token(
        &self,
        body: wire::CreateTokenDto,
    ) -> BackendResult<wire::TokenResponseDto> {
        journal::record("livekit_controller_generate_token", &[], None);
        let gate = self.token_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if let Some(error) = self.token_error.lock().unwrap().clone() {
            return Err(error);
        }
        let minted = self.tokens_minted.fetch_add(1, Ordering::SeqCst) + 1;
        self.asked_sound_events
            .lock()
            .unwrap()
            .push(body.sound_events);
        self.asked_replay_notice
            .lock()
            .unwrap()
            .push(body.replay_notice);
        let mut token = json!({
            "token": format!("token-{minted}"), "identity": body.identity, "roomId": body.room_id,
        });
        if self.sound_events.load(Ordering::SeqCst) {
            token["soundEvents"] = json!(true);
        }
        decoded(token)
    }

    async fn voice_presence_controller_get_channel_presence(
        &self,
        channel_id: String,
    ) -> BackendResult<wire::ChannelVoicePresenceResponseDto> {
        journal::record("voice_presence_controller_get_channel_presence", &[], None);
        self.presence_requests.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.voice_presence_error.lock().unwrap().clone() {
            return Err(error);
        }
        let users = self.voice_users.lock().unwrap().clone();
        decoded(json!({ "channelId": channel_id, "count": users.len(), "users": users }))
    }

    async fn voice_presence_controller_join_presence(
        &self,
        channel: String,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        journal::record("voice_presence_controller_join_presence", &[], None);
        let gate = self.join_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        self.voice_call("join", channel)
    }

    async fn voice_presence_controller_refresh_presence(
        &self,
        channel: String,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        journal::record("voice_presence_controller_refresh_presence", &[], None);
        let gate = self.w4.gates.lock().unwrap().remove("refresh_presence");
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        self.voice_call("refresh", channel)
    }

    async fn voice_presence_controller_leave_presence(
        &self,
        channel: String,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        journal::record("voice_presence_controller_leave_presence", &[], None);
        self.voice_call("leave", channel)
    }

    async fn voice_presence_controller_update_deafen_state(
        &self,
        channel: String,
        _: wire::UpdateDeafenStateDto,
    ) -> BackendResult<wire::RefreshPresenceResponseDto> {
        journal::record("voice_presence_controller_update_deafen_state", &[], None);
        self.voice_call("deafen", channel)
    }

    async fn livekit_controller_generate_dm_token(
        &self,
        body: wire::CreateTokenDto,
    ) -> BackendResult<wire::TokenResponseDto> {
        journal::record("livekit_controller_generate_dm_token", &[], None);
        self.asked_replay_notice
            .lock()
            .unwrap()
            .push(body.replay_notice);
        let minted = self.tokens_minted.fetch_add(1, Ordering::SeqCst) + 1;
        self.w4.answers.lock().unwrap().insert(
            "dm_token",
            json!({ "token": format!("dm-token-{minted}"), "identity": body.identity, "roomId": body.room_id }),
        );
        self.w4.run("dm_token", &[&body.room_id]).await
    }

    async fn dm_voice_presence_controller_get_dm_presence(
        &self,
        dm_group_id: String,
    ) -> BackendResult<wire::DmVoicePresenceResponseDto> {
        journal::record("dm_voice_presence_controller_get_dm_presence", &[], None);
        let users = self.w4.answers.lock().unwrap().get("dm_users").cloned();
        let users = users.unwrap_or_else(|| json!([]));
        self.w4.answers.lock().unwrap().insert(
            "dm_presence",
            json!({ "dmGroupId": dm_group_id, "count": users.as_array().map_or(0, Vec::len), "users": users }),
        );
        self.w4.run("dm_presence", &[&dm_group_id]).await
    }

    async fn dm_voice_presence_controller_refresh_dm_presence(
        &self,
        dm_group_id: String,
    ) -> BackendResult<wire::RefreshDmPresenceResponseDto> {
        journal::record(
            "dm_voice_presence_controller_refresh_dm_presence",
            &[],
            None,
        );
        self.w4.answers.lock().unwrap().insert(
            "dm_refresh",
            json!({ "dmGroupId": dm_group_id, "message": "ok", "success": true }),
        );
        self.w4.run("dm_refresh", &[&dm_group_id]).await
    }

    async fn dm_voice_presence_controller_decline_dm_voice_call(
        &self,
        dm_group_id: String,
    ) -> BackendResult<wire::DeclineDmVoiceCallResponseDto> {
        journal::record(
            "dm_voice_presence_controller_decline_dm_voice_call",
            &[],
            None,
        );
        self.w4.answers.lock().unwrap().insert(
            "dm_decline",
            json!({ "dmGroupId": dm_group_id, "message": "Call declined", "success": true }),
        );
        self.w4.run("dm_decline", &[&dm_group_id]).await
    }

    async fn dm_voice_presence_controller_update_dm_deafen_state(
        &self,
        dm_group_id: String,
        body: wire::UpdateDeafenStateDto,
    ) -> BackendResult<wire::RefreshDmPresenceResponseDto> {
        journal::record(
            "dm_voice_presence_controller_update_dm_deafen_state",
            &[],
            None,
        );
        self.w4.answers.lock().unwrap().insert(
            "dm_deafen",
            json!({ "dmGroupId": dm_group_id, "message": "ok", "success": true }),
        );
        let deafened = body.is_deafened.to_string();
        self.w4.run("dm_deafen", &[&dm_group_id, &deafened]).await
    }

    async fn livekit_controller_mute_participant(
        &self,
        channel_id: String,
        body: wire::MuteParticipantDto,
    ) -> BackendResult<wire::SuccessResponseDto> {
        journal::record("livekit_controller_mute_participant", &[], None);
        self.w4
            .answers
            .lock()
            .unwrap()
            .insert("mute", json!({ "success": true }));
        let mute = body.mute.to_string();
        self.w4
            .run("mute", &[&channel_id, &body.participant_identity, &mute])
            .await
    }

    async fn livekit_controller_remove_participant(
        &self,
        channel_id: String,
        body: wire::RemoveParticipantDto,
    ) -> BackendResult<wire::SuccessResponseDto> {
        journal::record("livekit_controller_remove_participant", &[], None);
        self.w4
            .answers
            .lock()
            .unwrap()
            .insert("remove", json!({ "success": true }));
        self.w4
            .run("remove", &[&channel_id, &body.participant_identity])
            .await
    }

    async fn voice_diagnostics_controller_report_join_failure(
        &self,
        body: wire::ReportJoinFailureDto,
    ) -> BackendResult<()> {
        journal::record(
            "voice_diagnostics_controller_report_join_failure",
            &[],
            None,
        );
        self.join_failure_reports.lock().unwrap().push(body);
        let gate = self.join_failure_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        match self.join_failure_error.lock().unwrap().take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[async_trait]
impl FilesBackend for FakeBackend {
    async fn file_upload_controller_upload_file(
        &self,
        file: semaphore_core::backend::FileUpload,
        progress: semaphore_core::backend::UploadProgress,
    ) -> BackendResult<wire::FileUploadResponseDto> {
        let size = match &file.source {
            semaphore_core::backend::UploadSource::Bytes(bytes) => bytes.len(),
            semaphore_core::backend::UploadSource::File(local) => {
                std::fs::metadata(&local.path).map_or(0, |meta| meta.len() as usize)
            }
        };
        let bytes = match &file.source {
            semaphore_core::backend::UploadSource::Bytes(bytes) => bytes.to_vec(),
            semaphore_core::backend::UploadSource::File(local) => {
                std::fs::read(&local.path).unwrap_or_default()
            }
        };
        journal::record(
            "file_upload_controller_upload_file",
            &[],
            journal::sorted(&json!({
                "filename": file.filename,
                "mimeType": file.mime_type,
                "resourceType": file.resource_type,
                "resourceId": file.resource_id,
                "content": String::from_utf8_lossy(&bytes),
            })),
        );
        self.e2ee.sent("upload", file.filename.clone());
        *self.upload_progress.lock().unwrap() = Some(progress.clone());
        self.uploads
            .lock()
            .unwrap()
            .push((file.filename.clone(), size, file.resource_id.clone()));
        let gate = self.upload_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        let fail_now = {
            let mut after = self.upload_error_after.lock().unwrap();
            match after.as_mut() {
                Some(left) if *left == 0 => {
                    *after = None;
                    true
                }
                Some(left) => {
                    *left -= 1;
                    false
                }
                None => true,
            }
        };
        if fail_now && let Some(error) = self.upload_error.lock().unwrap().take() {
            return Err(error);
        }
        progress(size as u64 / 2);
        progress(size as u64);
        let id = uuid::Uuid::new_v4().to_string();
        decoded(json!({
            "id": id, "checksum": "c", "deletedAt": null, "fileCommunityId": null,
            "fileMessageId": file.resource_id, "fileType": "DOCUMENT", "fileUserId": null,
            "filename": file.filename, "mimeType": file.mime_type, "resourceType": "MESSAGE_ATTACHMENT",
            "size": size, "hasThumbnail": false, "storageType": "LOCAL",
            "uploadedAt": "2026-09-22T18:00:00.000Z", "uploadedById": null,
        }))
    }

    async fn messages_controller_add_attachment(
        &self,
        id: String,
        body: wire::AddAttachmentDto,
    ) -> BackendResult<wire::MessageDto> {
        journal::record(
            "messages_controller_add_attachment",
            &[&id],
            journal::body(&body),
        );
        let carried = format!("{id} {:?}", body.file_id);
        self.e2ee.sent("add_attachment", carried);
        if body.file_id.is_some() {
            self.e2ee.takes_file(&id)?;
        }
        self.attaches
            .lock()
            .unwrap()
            .push((id.clone(), body.file_id.map(|id| id.to_string())));
        let gate = self.attach_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if let Some(error) = self.attach_error.lock().unwrap().take() {
            return Err(error);
        }
        Ok(message(&id, ME, "with files"))
    }

    async fn file_controller_get_file(&self, id: String) -> BackendResult<Vec<u8>> {
        journal::record("file_controller_get_file", &[], None);
        let gate = self.w4.gates.lock().unwrap().remove("file");
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        let bytes = self.files.lock().unwrap().get(&id).cloned();
        match bytes {
            Some(bytes) => {
                self.w4.calls.lock().unwrap().push(format!("file {id}"));
                Ok(bytes)
            }
            None => Err(not_found()),
        }
    }

    async fn file_controller_get_file_thumbnail(&self, _: String) -> BackendResult<Vec<u8>> {
        journal::record("file_controller_get_file_thumbnail", &[], None);
        Err(not_found())
    }

    async fn file_controller_get_file_range(
        &self,
        id: String,
        start: u64,
        end: u64,
    ) -> BackendResult<semaphore_core::model::FileRange> {
        journal::record("file_controller_get_file_range", &[], None);
        if id == "no-range" {
            return Err(semaphore_core::backend::BackendError {
                status: 0,
                code: semaphore_wire::enums::ErrorCode::Unknown("CLIENT_NO_RANGE".into()),
                message: "No ranges here".into(),
                retryable: false,
                retry_after_ms: None,
            });
        }
        let bytes = self.files.lock().unwrap().get(&id).cloned();
        let Some(bytes) = bytes else {
            return Err(not_found());
        };
        let size = bytes.len() as u64;
        let end = end.min(size.saturating_sub(1));
        if start > end {
            return Err(not_found());
        }
        self.w4
            .calls
            .lock()
            .unwrap()
            .push(format!("file {id} {start}-{end}"));
        Ok(semaphore_core::model::FileRange {
            bytes: bytes[start as usize..=end as usize].to_vec(),
            size: Some(size),
        })
    }
}

pub enum Ack {
    Now(Result<Vec<Value>, RealtimeError>),
    Later(oneshot::Receiver<Result<Vec<Value>, RealtimeError>>),
}

#[derive(Default)]
pub struct FakeRealtime {
    pub acks: Mutex<VecDeque<Ack>>,
    pub sent: Mutex<Vec<(String, Value)>>,
    pub emitted: Mutex<Vec<(String, Value)>>,
    /// Holds the next emit, before it succeeds or fails.
    pub emit_gate: Mutex<Option<oneshot::Receiver<()>>>,
    /// Every `emit` fails while set.
    pub emit_fails: Mutex<bool>,
    pub calls: Mutex<Vec<String>>,
    /// A server with encrypted chats and who this socket is: it then takes the direct messages
    /// and answers their acks, ahead of `acks`.
    pub chats: Mutex<Option<(Arc<e2ee::Server>, String)>>,
}

impl FakeRealtime {
    pub fn ack(&self, ack: Ack) {
        self.acks.lock().unwrap().push_back(ack);
    }

    pub fn ack_ok(&self, message_id: &str) {
        self.ack(Ack::Now(Ok(vec![
            json!({ "ok": true, "messageId": message_id }),
        ])));
    }

    pub fn ack_later(&self) -> oneshot::Sender<Result<Vec<Value>, RealtimeError>> {
        let (send, receive) = oneshot::channel();
        self.ack(Ack::Later(receive));
        send
    }

    pub fn sent_nonces(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(_, payload)| payload["clientNonce"].as_str().map(str::to_owned))
            .collect()
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, what: impl Into<String>) {
        self.calls.lock().unwrap().push(what.into());
    }
}

#[async_trait]
impl Realtime for FakeRealtime {
    fn connect(&self) {
        self.call("connect");
    }
    fn disconnect(&self) {
        self.call("disconnect");
    }
    fn restart_transport(&self) {
        self.call("restart_transport");
    }
    fn suspend(&self) {
        self.call("suspend");
    }
    fn resume(&self, refresh: bool) {
        self.call(format!("resume({refresh})"));
    }
    fn set_idle(&self, idle: bool) {
        self.call(format!("set_idle({idle})"));
    }
    async fn emit(&self, event: String, payload: Value) -> Result<(), RealtimeError> {
        journal::record(&format!("emit {event}"), &[], journal::sorted(&payload));
        let chats = self.chats.lock().unwrap().clone();
        if let Some((server, _)) = chats {
            server.note("socket", &format!("{event} {payload}"));
        }
        self.emitted.lock().unwrap().push((event, payload));
        let gate = self.emit_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        if *self.emit_fails.lock().unwrap() {
            return Err(RealtimeError::Closed);
        }
        Ok(())
    }
    async fn emit_with_ack(
        &self,
        event: String,
        payload: Value,
        _wait_ms: u64,
    ) -> Result<Vec<Value>, RealtimeError> {
        journal::record(
            &format!("emit_with_ack {event}"),
            &[],
            journal::sorted(&payload),
        );
        self.sent
            .lock()
            .unwrap()
            .push((event.clone(), payload.clone()));
        let chats = self.chats.lock().unwrap().clone();
        if let Some((server, user)) = chats {
            if event == "sendDirectMessage" {
                return server.socket_dm(&user, &payload).await;
            }
            server.note("socket", &format!("{event} {payload}"));
        }
        let ack = self.acks.lock().unwrap().pop_front();
        match ack {
            None => Err(RealtimeError::AckTimedOut),
            Some(Ack::Now(result)) => result,
            Some(Ack::Later(receive)) => receive.await.unwrap_or(Err(RealtimeError::Closed)),
        }
    }
}

/// A media engine that records what it's asked. A test plays its reports with `Core::ingest_media`.
#[derive(Default)]
pub struct FakeMedia {
    /// Every `set_replay_rules`, in order.
    pub replay_rules: Mutex<Vec<semaphore_core::model::ReplayVoiceRules>>,
    /// Every `delete_replay_voices`, in order.
    pub replay_deletes: Mutex<Vec<semaphore_core::model::ReplayVoiceRules>>,
    /// Everything asked of it, in order, for example `connect token-1`, `muted true`.
    pub calls: Mutex<Vec<String>>,
    pub demands: Mutex<Vec<VideoDemand>>,
    /// The channel bitrate of the last `start_with`.
    pub started_kbps: Mutex<Option<u32>>,
    pub connect_fails: Mutex<bool>,
    /// The number `connect` was last given.
    pub last_call: Mutex<u64>,
    /// The number of the last `start_with` that no `connect` has had yet.
    pub started: Mutex<Option<u64>>,
    /// The slot this engine is behind, for what it reports by itself.
    pub slot: Mutex<Option<std::sync::Weak<semaphore_core::servers::CallSlot>>>,
    /// Reported to `core` while `connect` runs, as an engine whose call drops at once would.
    pub report_during_connect: Mutex<Option<VoiceView>>,
    /// `connect` leaves the call through `core` before it returns, as a user who hangs up while
    /// the room is still connecting would.
    pub leave_during_connect: Mutex<bool>,
    /// The next camera or screen start fails with this, as a busy camera or a cancelled picker.
    pub camera_fails: Mutex<Option<String>>,
    pub screen_fails: Mutex<Option<String>>,
    /// The next start's picker is closed: `CoreError::Cancelled`.
    pub screen_cancels: Mutex<bool>,
    /// The screen starts, but its system audio fails with this.
    pub screen_audio_fails: Mutex<Option<String>>,
    /// The next screen start waits for this before it returns, as an open picker does.
    pub hold_screen: Mutex<Option<oneshot::Receiver<()>>>,
    /// Run once, inside the next `set_deafened`.
    pub on_deafen: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The next camera start waits for this, as a camera slow to give its first frame does.
    pub hold_camera: Mutex<Option<oneshot::Receiver<()>>>,
    pub core: Mutex<Option<Core>>,
    /// W4: the next soundboard play fails with this.
    pub soundboard_fails: Mutex<Option<String>>,
    /// #1309: the engine plays sound events (false, as an engine that never learnt to).
    pub plays_events: std::sync::atomic::AtomicBool,
    /// The room lets us send a `soundboard` track.
    pub can_send_track: std::sync::atomic::AtomicBool,
    /// The next event sound waits for this, as one slow to decode.
    pub hold_sound: Mutex<Option<oneshot::Receiver<()>>>,
    /// How long every event sound is, when not 5 s.
    pub sound_ms: Mutex<Option<u32>>,
    /// The next event sound fails with this.
    pub sound_event_fails: Mutex<Option<String>>,
    /// W4: what `diagnostics` answers.
    pub diagnostics: Mutex<Option<semaphore_core::model::MediaDiagnostics>>,
    /// W4: the next `connect`, and the next `diagnostics`, wait for these.
    pub hold_connect: Mutex<Option<oneshot::Receiver<()>>>,
    /// The next `disconnect` waits for this, as a room slow to close.
    pub hold_disconnect: Mutex<Option<oneshot::Receiver<()>>>,
    pub hold_diagnostics: Mutex<Option<oneshot::Receiver<()>>>,
    /// What `connectivity_changed` was told, in order.
    pub connectivity: Mutex<Vec<bool>>,
    /// The next `connectivity_changed` says it's in, then waits before it takes the value.
    pub hold_connectivity:
        Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
}

#[async_trait]
impl MediaEngine for FakeMedia {
    fn set_replay_rules(&self, rules: &semaphore_core::model::ReplayVoiceRules) {
        self.replay_rules.lock().unwrap().push(rules.clone());
    }

    fn delete_replay_voices(&self, rules: &semaphore_core::model::ReplayVoiceRules) {
        self.replay_deletes.lock().unwrap().push(rules.clone());
    }

    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), CoreError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("connect {url} {token}"));
        assert_eq!(
            self.started.lock().unwrap().take(),
            Some(call),
            "connect has the number of its start_with"
        );
        let last = std::mem::replace(&mut *self.last_call.lock().unwrap(), call);
        assert!(call > last, "call {call} connected after call {last}");
        let hold = self.hold_connect.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.await;
        }
        let report = self.report_during_connect.lock().unwrap().take();
        if let Some(report) = report {
            let slot = self
                .slot
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|slot| slot.upgrade());
            if let Some(slot) = slot {
                slot.ingest_media(call, report);
            }
        }
        let leave = *self.leave_during_connect.lock().unwrap();
        let core = self.core.lock().unwrap().clone();
        if leave && let Some(core) = core {
            let _ = core.leave_voice().await;
        }
        if *self.connect_fails.lock().unwrap() {
            return Err(CoreError::Failed {
                message: "no room".into(),
            });
        }
        Ok(())
    }
    async fn disconnect(&self) {
        self.calls.lock().unwrap().push("disconnect".into());
        let hold = self.hold_disconnect.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.await;
        }
    }
    fn set_muted(&self, muted: bool) {
        self.calls.lock().unwrap().push(format!("muted {muted}"));
    }
    fn set_room_muted(&self) {
        self.calls.lock().unwrap().push("room muted".into());
    }
    /// Recorded as the setters it amounts to, which is what the join tests read.
    fn start_with(&self, call: u64, start: MicStart) {
        *self.started.lock().unwrap() = Some(call);
        *self.started_kbps.lock().unwrap() = start.channel_kbps;
        self.set_deafened(start.deafened);
        self.set_muted(start.muted);
        if start.room_muted && !start.muted {
            self.set_room_muted();
        }
    }
    fn set_deafened(&self, deafened: bool) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("deafened {deafened}"));
        let hook = self.on_deafen.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
    }
    fn set_channel_bitrate(&self, kbps: Option<u32>) {
        self.calls.lock().unwrap().push(format!("bitrate {kbps:?}"));
    }
    fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        *self.demands.lock().unwrap() = demands;
    }
    fn set_watched_streams(&self, _watched: Vec<WatchedStream>) {}
    fn connectivity_changed(&self, available: bool) {
        let hold = self.hold_connectivity.lock().unwrap().take();
        if let Some((entered, release)) = hold {
            let _ = entered.send(());
            let _ = release.recv_timeout(std::time::Duration::from_secs(30));
        }
        self.connectivity.lock().unwrap().push(available);
    }
    async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        self.calls.lock().unwrap().push(format!("camera {on}"));
        let hold = on
            .then(|| self.hold_camera.lock().unwrap().take())
            .flatten();
        if let Some(hold) = hold {
            let _ = hold.await;
        }
        match self.camera_fails.lock().unwrap().take() {
            Some(message) if on => Err(CoreError::Failed { message }),
            _ => Ok(()),
        }
    }
    async fn start_screen_share(
        &self,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        self.calls.lock().unwrap().push(format!(
            "screen {} {:?} {} audio {}",
            request.source_id.as_deref().unwrap_or("picker"),
            request.resolution,
            request.fps,
            request.audio
        ));
        let hold = self.hold_screen.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.await;
        }
        if let Some(message) = self.screen_fails.lock().unwrap().take() {
            return Err(CoreError::Failed { message });
        }
        if std::mem::take(&mut *self.screen_cancels.lock().unwrap()) {
            return Err(CoreError::Cancelled {
                what: "screen share".into(),
            });
        }
        let audio = request
            .audio
            .then(|| match self.screen_audio_fails.lock().unwrap().take() {
                Some(message) => Err(message),
                None => Ok(()),
            });
        Ok(ScreenShareStarted {
            audio,
            codec: semaphore_core::model::ShareVideoCodec::H264,
            vp8_reason: None,
        })
    }
    async fn stop_screen_share(&self) {
        self.calls.lock().unwrap().push("screen stop".into());
    }
    async fn play_soundboard(&self, sound_id: String, bytes: Vec<u8>) -> Result<(), CoreError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("soundboard {sound_id} {}", bytes.len()));
        match self.soundboard_fails.lock().unwrap().take() {
            Some(message) => Err(CoreError::Failed { message }),
            None => Ok(()),
        }
    }
    fn stop_soundboard(&self) {
        self.calls.lock().unwrap().push("soundboard stop".into());
    }
    fn plays_sound_events(&self) -> bool {
        self.plays_events.load(Ordering::SeqCst)
    }
    async fn play_sound_event(
        &self,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        start_within_ms: u64,
    ) -> Result<Option<u32>, CoreError> {
        assert!(start_within_ms <= 2_000);
        self.calls.lock().unwrap().push(format!(
            "event {play_id} {identity} {file_id} {}",
            bytes.len()
        ));
        let hold = self.hold_sound.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.await;
        }
        match self.sound_event_fails.lock().unwrap().take() {
            Some(message) => Err(CoreError::Failed { message }),
            // A fake sound is 5 s long unless a test says.
            None => Ok(Some(self.sound_ms.lock().unwrap().unwrap_or(5_000))),
        }
    }
    fn stop_sound_event(&self, play_id: String) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("event stop {play_id}"));
    }
    fn set_soundboard_volume(&self, percent: u32) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("board-volume {percent}"));
    }
    fn set_soundboard_muted(&self, identity: String, muted: bool) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("board-muted {identity} {muted}"));
    }
    fn can_send_soundboard_track(&self) -> bool {
        self.can_send_track.load(Ordering::SeqCst)
    }
    fn set_participant_volume(&self, identity: String, percent: u32) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("volume {identity} {percent}"));
    }
    fn set_screen_share_volume(&self, identity: String, percent: u32) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("share-volume {identity} {percent}"));
    }
    async fn diagnostics(&self) -> Option<semaphore_core::model::MediaDiagnostics> {
        let hold = self.hold_diagnostics.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.await;
        }
        self.diagnostics.lock().unwrap().clone()
    }
}

/// W4: a sleep inhibitor that records each set.
#[derive(Default)]
pub struct FakeKeepAwake(pub Mutex<Vec<bool>>);

impl semaphore_core::platform::KeepAwake for FakeKeepAwake {
    fn set(&self, on: bool) -> Result<(), CoreError> {
        self.0.lock().unwrap().push(on);
        Ok(())
    }
}

pub struct Rig {
    pub core: Core,
    pub clock: Arc<FakeClock>,
    pub events: Arc<Recorder>,
    pub backend: Arc<FakeBackend>,
    pub realtime: Arc<FakeRealtime>,
    pub media: Arc<FakeMedia>,
    pub rows: Vec<MessageRow>,
    /// The call slot a `with_media` rig's engine is behind.
    pub slot: Option<Arc<semaphore_core::servers::CallSlot>>,
}

impl Rig {
    pub fn new() -> Self {
        Self::build(None)
    }

    /// A core and its engine as an app has them: through a call slot, with one handle.
    pub fn with_media() -> Self {
        let media = Arc::new(FakeMedia::default());
        let slot = semaphore_core::servers::CallSlot::new(media.clone() as Arc<dyn MediaEngine>);
        let mut rig = Self::through(&slot);
        *media.core.lock().unwrap() = Some(rig.core.clone());
        *media.slot.lock().unwrap() = Some(Arc::downgrade(&slot));
        rig.media = media;
        rig.slot = Some(slot);
        rig
    }

    /// The engine's report of the call it was told to number `call`.
    pub fn report(&self, call: u64, media: VoiceView) {
        self.slot
            .as_ref()
            .expect("a with_media rig")
            .ingest_media(call, media);
    }

    /// A core whose engine is its own handle on `slot`, as an app builds each server's. `media`
    /// is not wired to it: the slot's engine is the test's.
    pub fn through(slot: &Arc<semaphore_core::servers::CallSlot>) -> Self {
        let handle = slot.handle();
        let rig = Self::build(Some(handle.clone() as Arc<dyn MediaEngine>));
        handle.attach(&rig.core);
        rig
    }

    fn build(engine: Option<Arc<dyn MediaEngine>>) -> Self {
        let media = Arc::new(FakeMedia::default());
        let clock = Arc::new(FakeClock(AtomicU64::new(1_000_000)));
        let events = Arc::new(Recorder::default());
        let backend = Arc::new(FakeBackend::default());
        let realtime = Arc::new(FakeRealtime::default());
        let core = Core::with_services(
            clock.clone(),
            events.clone(),
            Services {
                backend: backend.clone(),
                realtime: realtime.clone(),
                media: engine,
            },
        );
        Self {
            core,
            clock,
            events,
            backend,
            realtime,
            media,
            rows: Vec::new(),
            slot: None,
        }
    }

    pub async fn signed_in(self) -> Self {
        self.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        self.core.run_until_idle().await;
        self.core.ingest(connected());
        self.core.ingest(subscribed());
        self.events.take();
        self
    }

    pub async fn open_channel(mut self, rows: Vec<MessageDto>) -> Self {
        self.backend.set_messages(rows);
        self.core.open_conversation(channel()).await.unwrap();
        self.sync();
        self
    }

    /// Applies every list change so far to `rows`, and returns all the events.
    /// Signs out, and in again as another user.
    pub async fn someone_else(&self) {
        self.core.sign_out().await.unwrap();
        self.backend.w3.answer("profile", user_json("other"));
        self.core
            .sign_in("http://server".into(), "other".into(), "pw".into())
            .await
            .unwrap();
        self.core.ingest(connected());
        self.core.ingest(subscribed());
    }

    pub fn sync(&mut self) -> Vec<CoreEvent> {
        let events = self.events.take();
        for event in &events {
            if let CoreEvent::MessagesChanged { conversation, ops } = event
                && *conversation == channel()
            {
                apply(&mut self.rows, ops);
            }
        }
        events
    }

    pub async fn settle(&mut self) -> Vec<CoreEvent> {
        self.core.run_until_idle().await;
        self.sync()
    }

    pub fn ids(&self) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| row.id.clone().unwrap_or_else(|| "<pending>".into()))
            .collect()
    }

    pub fn row(&self, id: &str) -> &MessageRow {
        self.rows
            .iter()
            .find(|row| row.id.as_deref() == Some(id))
            .expect(id)
    }
}

pub fn ops_of(events: &[CoreEvent]) -> Vec<Vec<ListOp>> {
    events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::MessagesChanged { ops, .. } => Some(ops.clone()),
            _ => None,
        })
        .collect()
}
