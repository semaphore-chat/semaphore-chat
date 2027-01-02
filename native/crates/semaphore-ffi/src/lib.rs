//! UniFFI exports over `semaphore_core`: the surface a SwiftUI or Compose app holds `Core` through.
//!
//! The records and enums are declared with `#[uniffi::remote]`, which repeats each definition and
//! fails to compile if it stops matching core's. That is the point: a change to the frozen view
//! models that UniFFI can't express, such as a generic or a lifetime, breaks this crate at once.
//!
//! What isn't here: `Backend` and `Realtime`. Their signatures use wire types, and the real ones
//! live in `semaphore-net`, which compiles C (ring) for every target. So this crate stays
//! core-only: `SemaphoreCore::new` builds a core with no services (state and lifecycle work,
//! commands fail with `CoreError::Unavailable`), and a host crate that links `semaphore-net`
//! (`semaphore-mobile`) builds a networked core and hands it over with
//! [`SemaphoreCore::with_runtime`].
//!
//! # Where the work runs
//!
//! A networked core needs a Tokio runtime: reqwest and the socket spawn onto, and register their
//! I/O with, whatever runtime they run in. A foreign caller has none, so every export goes through
//! one of two helpers, and nothing else touches the core:
//!
//! - [`SemaphoreCore::run`] (async exports) spawns the command onto the host's runtime and awaits
//!   its result. Dropping the awaiting future, as a cancelled Kotlin coroutine or Swift task does,
//!   leaves the command running to the end. A command cut in half could leave a sign-in stuck
//!   half way, or drop a rotated refresh token before it is stored. It returns once the listener
//!   has had every event the command caused, so an app that queues events and results in the order
//!   they arrive applies a command's rows before its result. A listener must therefore never block
//!   on an async export.
//! - [`SemaphoreCore::sync`] (sync exports) runs on the caller's thread inside the runtime's
//!   context, because `resume` and `network_changed` reach the socket, which spawns.
//!
//! Without a runtime (a core from `new`) both run the call in place, as before.

use semaphore_core::backend::SessionStorage;
use semaphore_core::cache::QueryKey;
use semaphore_core::model::{
    AttachmentKind, AttachmentView, ChannelKind, ChannelModeration, ChannelModerationView,
    ChannelPermissions, ChannelRow, CommunityRow, ConnectionQuality, Conversation, DisplayRole,
    DraftFile, DraftLength, DraftMention, EmojiView, ErrorView, FileBody, FileRange, InboxUnread,
    Landing, LinkPreviewView, ListOp, LoadState, LocalMediaView, LocalShare, MemberList,
    MemberView, MentionCandidate, MentionKind, MessageDraft, MessageLink, MessageRow, OutgoingFile,
    OutgoingFileView, OutgoingState, OutgoingView, ParticipantView, PinnedList, PinnedRow,
    RailCounts, ReactionUsers, ReactionView, ReplyToView, SealedRow, SealedState, SearchHit,
    SearchScope, SegKind, SendState, SessionState, ShareVideoCodec, ShareVideoFormat,
    ShareVp8Reason, TextSeg, TextStyle, ThreadInfo, UnreadMarker, UploadView, UserView,
    VideoDemand, VideoTrackView, ViewKey, VoiceEndReason, VoiceEnded, VoiceJoinOptions,
    VoiceStatus, VoiceView, WebhookView,
};
use semaphore_core::model::{ChannelPreset, RemovalCause, RestoreOutcome, SignOutReason};
use semaphore_core::model::{
    PlayingSoundView, ReplayNotice, ReplayState, ShareTracks, SoundCue, VoiceRoom, WatchedStream,
};
use semaphore_core::platform::{Clock, EventSink, ReadMark};
use semaphore_core::{ConnectionState, Core, CoreError, CoreEvent, NetworkState, ResyncPlan};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

uniffi::setup_scaffolding!("semaphore");

// W1: each part exports its commands in an `#[uniffi::export] impl SemaphoreCore` block of its own
// file. UniFFI takes any number of such blocks for one object.
mod account;
mod actions;
mod admin_w5a;
mod admin_w5b;
mod admin_w6;
mod call_words;
mod chat;
mod composer;
pub use composer::*;
mod design;
mod device_link;
mod dms;
mod e2ee;
mod emoji;
mod gifs_w7;
mod inbox;
mod media;
mod notify;
mod onboarding;
mod profile;
mod reading;
mod reception;
mod servers;
mod social;
mod themes;
mod voice_w4;
mod wording;

/// The host's voice engine (Kotlin or Swift), plugged into a networked core as its media engine
/// (`semaphore-mobile`'s `start`). `SemaphoreCallSlot` takes what it sees.
pub use media::{ForeignMedia, MediaEngineHost, SemaphoreCallSlot};

#[uniffi::remote(Enum)]
pub enum Conversation {
    Channel { id: String },
    DirectMessage { id: String },
    Thread { parent_message_id: String },
}

#[uniffi::remote(Record)]
pub struct UserView {
    pub id: String,
    pub username: String,
    pub display_name: Option<String>,
    pub avatar_file_id: Option<String>,
}

#[uniffi::remote(Record)]
pub struct ErrorView {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
}

#[uniffi::remote(Enum)]
pub enum SessionState {
    SignedOut,
    SigningIn,
    SignedIn { me: UserView },
    SignInFailed { error: ErrorView },
}

#[uniffi::remote(Record)]
pub struct CommunityRow {
    pub id: String,
    pub name: String,
    pub avatar_file_id: Option<String>,
    pub unread_count: u32,
    pub mention_count: u32,
}

#[uniffi::remote(Enum)]
pub enum ChannelKind {
    Text,
    Voice,
    Unknown,
}

#[uniffi::remote(Record)]
pub struct ChannelRow {
    pub id: String,
    pub community_id: String,
    pub name: String,
    pub kind: ChannelKind,
    pub is_private: bool,
    pub position: i32,
    pub unread_count: u32,
    pub mention_count: u32,
    pub voice_users: Vec<UserView>,
    pub voice_deafened: Vec<String>,
    pub voice_server_muted: Vec<String>,
    #[uniffi(default = [])]
    pub voice_replays: Vec<ReplayNotice>,
    pub slowmode_seconds: u32,
    pub permissions: Option<ChannelPermissions>,
    pub preset: ChannelPreset,
    #[uniffi(default = None)]
    pub voice_bitrate_kbps: Option<u32>,
}

#[uniffi::remote(Record)]
pub struct ChannelPermissions {
    pub post: bool,
    pub attach: bool,
    pub react: bool,
    pub thread_reply: bool,
    pub connect: bool,
    pub speak: bool,
    pub video: bool,
    pub share: bool,
    pub manage_permissions: bool,
    pub posting_role_names: Vec<String>,
    pub timed_out_until_ms: Option<i64>,
}

#[uniffi::remote(Record)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
}

#[uniffi::remote(Enum)]
pub enum SegKind {
    Text,
    Link {
        url: String,
    },
    UserMention {
        user_id: String,
    },
    SpecialMention {
        kind: String,
    },
    CommunityMention {
        community_id: String,
    },
    AliasMention {
        alias_id: String,
    },
    ChannelMention {
        channel_id: String,
        community_id: Option<String>,
    },
    Emoji {
        emoji_id: String,
        name: String,
    },
    CodeBlock,
}

#[uniffi::remote(Record)]
pub struct TextSeg {
    pub end: u32,
    pub kind: SegKind,
    pub style: TextStyle,
}

#[uniffi::remote(Enum)]
pub enum AttachmentKind {
    Image,
    Video,
    Audio,
    Document,
    Other,
}

#[uniffi::remote(Record)]
pub struct AttachmentView {
    pub file_id: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub kind: AttachmentKind,
    pub has_thumbnail: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[uniffi::remote(Record)]
pub struct ReactionView {
    pub emoji: String,
    pub count: u32,
    pub me: bool,
    pub user_ids: Vec<String>,
    pub custom_emoji_id: Option<String>,
}

#[uniffi::remote(Record)]
pub struct ReplyToView {
    pub message_id: String,
    pub author: UserView,
    pub author_name: String,
    pub author_mark: String,
    pub text: String,
    pub deleted: bool,
    #[uniffi(default = false)]
    pub closed: bool,
}

#[uniffi::remote(Enum)]
pub enum SealedState {
    Open,
    Waiting,
    TooNew,
    Damaged,
}

#[uniffi::remote(Record)]
pub struct SealedRow {
    pub state: SealedState,
    pub text: Option<String>,
    pub can_try_again: bool,
    pub newer_waits: bool,
    pub removed_device: bool,
    pub files: u32,
}

#[uniffi::remote(Record)]
pub struct WebhookView {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
}

#[uniffi::remote(Record)]
pub struct LinkPreviewView {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub image_host: Option<String>,
    pub site_name: Option<String>,
    pub favicon_url: Option<String>,
    pub author_name: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum SendState {
    Sent,
    Pending,
    Failed { error: ErrorView },
}

#[uniffi::remote(Record)]
pub struct MessageRow {
    pub seq: i64,
    pub id: Option<String>,
    pub client_nonce: Option<String>,
    pub author: UserView,
    pub sent_at_ms: i64,
    pub edited: bool,
    pub mine: bool,
    pub edit_pending: bool,
    pub removed: bool,
    pub removed_by: Option<UserView>,
    pub removed_reason: Option<String>,
    pub display: String,
    pub segs: Vec<TextSeg>,
    pub attachments: Vec<AttachmentView>,
    pub reactions: Vec<ReactionView>,
    pub reply_count: u32,
    pub last_reply_at_ms: Option<i64>,
    pub reply_to: Option<ReplyToView>,
    pub link_previews: Vec<LinkPreviewView>,
    pub gif: Option<semaphore_core::model::GifEmbed>,
    pub pinned: bool,
    pub pinned_by: Option<UserView>,
    pub pinned_at_ms: Option<i64>,
    pub webhook: Option<WebhookView>,
    pub send_state: SendState,
    pub pending_attachments: u32,
    pub uploads: Vec<UploadView>,
    pub revision: u64,
    pub author_name: String,
    pub mentions_me: bool,
    #[uniffi(default = None)]
    pub sealed: Option<SealedRow>,
}

#[uniffi::remote(Record)]
pub struct UploadView {
    pub id: u64,
    pub name: String,
    pub size_bytes: u64,
    pub sent_bytes: u64,
    pub failed: Option<ErrorView>,
}

#[uniffi::remote(Record)]
pub struct FileRange {
    pub bytes: Vec<u8>,
    pub size: Option<u64>,
}

#[uniffi::remote(Record)]
pub struct DraftFile {
    pub name: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

// Kotlin hands paths over as strings.
uniffi::custom_type!(PathBuf, String, {
    remote,
    lower: |path| path.to_string_lossy().into_owned(),
    try_lift: |path| Ok(PathBuf::from(path)),
});

#[uniffi::remote(Record)]
pub struct OutgoingView {
    pub pending_sends: u32,
    pub files: Vec<OutgoingFileView>,
}

#[uniffi::remote(Record)]
pub struct OutgoingFileView {
    pub client_nonce: String,
    pub upload_id: u64,
    pub link: MessageLink,
    pub parent_message_id: Option<String>,
    pub name: String,
    pub size_bytes: u64,
    pub sent_bytes: u64,
    pub state: OutgoingState,
}

#[uniffi::remote(Enum)]
pub enum OutgoingState {
    Waiting,
    Sending,
    Attaching,
    Failed { error: ErrorView },
}

#[uniffi::remote(Record)]
pub struct OutgoingFile {
    pub name: String,
    pub mime_type: String,
    pub body: FileBody,
}

#[uniffi::remote(Enum)]
pub enum FileBody {
    Bytes(Vec<u8>),
    Path {
        path: PathBuf,
        delete_when_done: bool,
    },
}

#[uniffi::remote(Enum)]
pub enum ListOp {
    Reset { rows: Vec<MessageRow> },
    Insert { index: u32, rows: Vec<MessageRow> },
    Remove { index: u32, count: u32 },
    Replace { index: u32, rows: Vec<MessageRow> },
}

#[uniffi::remote(Enum)]
pub enum MentionKind {
    User,
    Special,
    Alias,
    Channel,
    Community,
    Emoji,
}

#[uniffi::remote(Record)]
pub struct MentionCandidate {
    pub kind: MentionKind,
    pub id: String,
    pub label: String,
    pub insert_text: String,
    pub avatar_file_id: Option<String>,
}

#[uniffi::remote(Record)]
pub struct DraftMention {
    pub start: u32,
    pub end: u32,
    pub kind: MentionKind,
    pub id: String,
}

#[uniffi::remote(Record)]
pub struct DraftLength {
    pub count: u32,
    pub limit: u32,
    pub remaining: i64,
    pub show_counter: bool,
    pub over: bool,
}

#[uniffi::remote(Record)]
pub struct MessageDraft {
    pub text: String,
    pub mentions: Vec<DraftMention>,
    pub reply_to_message_id: Option<String>,
    pub files: Vec<OutgoingFile>,
}

#[uniffi::remote(Record)]
pub struct EmojiView {
    pub id: String,
    pub name: String,
    pub file_id: String,
}

#[uniffi::remote(Record)]
pub struct DisplayRole {
    pub id: String,
    pub name: String,
    pub position: i32,
    pub colour: Option<String>,
}

#[uniffi::remote(Record)]
pub struct MemberView {
    pub user: UserView,
    pub status: Option<String>,
    pub online: bool,
    pub idle: bool,
    pub display_role: Option<DisplayRole>,
    pub colour: Option<String>,
    pub roles: Vec<DisplayRole>,
    pub joined_at_ms: Option<i64>,
}

#[uniffi::remote(Record)]
pub struct MemberList {
    pub members: Vec<MemberView>,
    pub truncated: bool,
    pub online_total: Option<u32>,
    pub online_truncated: bool,
}

#[uniffi::remote(Record)]
pub struct RailCounts {
    pub dm_unread: u32,
    pub notifications_unread: u32,
}

#[uniffi::remote(Enum)]
pub enum VoiceStatus {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
}

#[uniffi::remote(Record)]
pub struct VideoTrackView {
    pub track_sid: String,
    pub width: u32,
    pub height: u32,
}

#[uniffi::remote(Enum)]
pub enum ConnectionQuality {
    Unknown,
    Excellent,
    Good,
    Poor,
    Lost,
}

#[uniffi::remote(Record)]
pub struct VideoDemand {
    pub track_sid: String,
    pub width_px: u32,
    pub height_px: u32,
    pub focused: bool,
}

#[uniffi::remote(Record)]
pub struct ParticipantView {
    pub identity: String,
    pub user: UserView,
    pub is_self: bool,
    pub speaking: bool,
    pub muted: bool,
    pub deafened: bool,
    pub camera: Option<VideoTrackView>,
    pub screen_share: Option<VideoTrackView>,
    pub screen_share_audio: bool,
    pub quality: ConnectionQuality,
    pub server_muted: bool,
    pub volume_percent: u32,
    pub screen_share_volume_percent: u32,
    pub can_moderate: Option<bool>,
    #[uniffi(default = false)]
    pub voice_in_replays: bool,
    #[uniffi(default = None)]
    pub replay_label: Option<String>,
}

#[uniffi::remote(Record)]
pub struct ReplayNotice {
    pub user_id: String,
    pub name: String,
    pub text: String,
}

#[uniffi::remote(Record)]
pub struct VoiceView {
    #[uniffi(default = [])]
    pub sounds_playing: Vec<PlayingSoundView>,
    pub status: VoiceStatus,
    pub channel_id: Option<String>,
    pub room: Option<VoiceRoom>,
    pub muted: bool,
    #[uniffi(default = false)]
    pub mic_off: bool,
    #[uniffi(default = false)]
    pub rights_known: bool,
    pub deafened: bool,
    pub participants: Vec<ParticipantView>,
    pub reconnect_attempt: Option<u32>,
    pub error: Option<String>,
    pub local: LocalMediaView,
    pub server_muted: bool,
    pub replay: ReplayState,
    pub replay_audio_wait_until_ms: Option<u64>,
    pub ended: Option<VoiceEnded>,
    #[uniffi(default = [])]
    pub replay_notices: Vec<ReplayNotice>,
}

#[uniffi::remote(Record)]
pub struct VoiceEnded {
    pub room: VoiceRoom,
    pub reason: VoiceEndReason,
    pub while_reconnecting: bool,
    pub error: Option<String>,
    pub options: VoiceJoinOptions,
}

#[uniffi::remote(Enum)]
pub enum VoiceEndReason {
    DuplicateIdentity,
    ParticipantRemoved,
    RoomDeleted,
    ReconnectFailed,
    AccessLost,
    ChannelNotFound,
    SessionExpired,
    CallDeclined,
    Other,
}

#[uniffi::remote(Enum)]
pub enum LocalShare {
    Off,
    Starting,
    On,
    Failed { message: String },
}

#[uniffi::remote(Enum)]
pub enum ShareVideoCodec {
    H264,
    Vp8,
}

#[uniffi::remote(Enum)]
pub enum ShareVp8Reason {
    SettingOff,
    OpenH264Unavailable,
    NextCall,
    NoEncoder,
    EncoderFailed,
}

#[uniffi::remote(Record)]
pub struct ShareVideoFormat {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[uniffi::remote(Record)]
pub struct LocalMediaView {
    pub camera: LocalShare,
    pub screen: LocalShare,
    // No default: 0.32's Kotlin bindings can't render an enum variant as a record field's default
    // (there is no enum literal in the proc-macro attribute grammar), so Kotlin callers pass it.
    pub screen_codec: ShareVideoCodec,
    #[uniffi(default = None)]
    pub screen_vp8_reason: Option<ShareVp8Reason>,
    #[uniffi(default = None)]
    pub screen_video: Option<ShareVideoFormat>,
    pub screen_audio: LocalShare,
    pub may_camera: bool,
    pub may_share: bool,
    pub may_speak: bool,
    pub screen_tracks: Option<ShareTracks>,
    pub soundboard: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum ViewKey {
    Session,
    Communities,
    Channels {
        community_id: String,
    },
    Mentionables {
        community_id: String,
    },
    Members {
        community_id: String,
    },
    RoleStyles {
        community_id: String,
    },
    Rail,
    Voice,
    Outgoing,
    Typing {
        conversation: Conversation,
    },
    Pins {
        channel_id: String,
    },
    ReactionUsers {
        message_id: String,
        emoji: String,
    },
    Thread {
        parent_message_id: String,
    },
    UnreadMarker {
        conversation: Conversation,
    },
    ChannelModeration {
        channel_id: String,
    },
    DirectMessages,
    Friends,
    Notifications,
    NotificationSettings,
    ChannelNotifyLevel {
        channel_id: String,
    },
    Badge,
    Profile {
        user_id: String,
    },
    ProfileEdit,
    Sessions,
    Appearance,
    Dictionary,
    InvitePreview {
        code: String,
    },
    BrowserSignIn,
    ShowCode,
    CodeSignIn,
    E2ee,
    InstancePermissions,
    IncomingCall,
    Soundboard {
        community_id: String,
    },
    EntranceSound {
        community_id: String,
    },
    Clips,
    UserClips {
        user_id: String,
    },
    ReplaySession,
    Search {
        scope: SearchScope,
        query: String,
    },
    DmPeerReads {
        dm_group_id: String,
    },
    SeenBy {
        conversation: Conversation,
        message_id: String,
    },
    VoiceDiagnostics,
    CommunitySettings {
        community_id: String,
    },
    PrivateMembers {
        channel_id: String,
    },
    AliasGroups {
        community_id: String,
    },
    AliasGroup {
        group_id: String,
    },
    CustomEmoji {
        community_id: String,
    },
    Webhooks {
        channel_id: String,
    },
    Invites {
        community_id: String,
    },
    CommunityPermissions {
        community_id: String,
    },
    Roles {
        community_id: String,
    },
    RoleMembers {
        community_id: String,
        role_id: String,
    },
    MemberRoles {
        community_id: String,
        user_id: String,
    },
    ChannelOverwrites {
        channel_id: String,
    },
    ModerationTarget {
        community_id: String,
        user_id: String,
    },
    Bans {
        community_id: String,
    },
    Timeouts {
        community_id: String,
    },
    ModerationLog {
        community_id: String,
    },
    AdminDashboard,
    InstanceSettings,
    AdminUsers {
        query: semaphore_core::model::AdminUserQuery,
    },
    AdminUser {
        user_id: String,
    },
    AdminUserRoles {
        user_id: String,
    },
    AdminStorage {
        min_percent: u32,
    },
    AdminCommunities {
        search: String,
    },
    AdminCommunity {
        community_id: String,
    },
    AdminInvites,
    InstanceRoles,
    InstanceRoleUsers {
        role_id: String,
    },
    Gifs {
        query: String,
    },
}

#[uniffi::remote(Record)]
pub struct ChannelModeration {
    pub pin: bool,
    pub unpin: bool,
    pub remove_any: bool,
}

#[uniffi::remote(Record)]
pub struct ChannelModerationView {
    pub state: LoadState,
    pub allowed: ChannelModeration,
}

#[uniffi::remote(Enum)]
pub enum LoadState {
    Loading,
    Ready,
    Failed { error: ErrorView },
}

#[uniffi::remote(Record)]
pub struct ReactionUsers {
    pub users: Vec<UserView>,
    pub more: u32,
}

#[uniffi::remote(Record)]
pub struct PinnedRow {
    pub row: MessageRow,
    pub parent_message_id: Option<String>,
}

#[uniffi::remote(Record)]
pub struct PinnedList {
    pub state: LoadState,
    pub rows: Vec<PinnedRow>,
}

#[uniffi::remote(Record)]
pub struct ThreadInfo {
    pub state: LoadState,
    pub subscribed: bool,
    pub reply_count: u32,
    pub last_reply_at_ms: Option<i64>,
}

#[uniffi::remote(Enum)]
pub enum SearchScope {
    Channel { id: String },
    DirectMessage { id: String },
    Community { id: String },
}

#[uniffi::remote(Record)]
pub struct SearchHit {
    pub row: MessageRow,
    pub conversation: Conversation,
    pub parent_message_id: Option<String>,
    pub channel_name: Option<String>,
}

#[uniffi::remote(Record)]
pub struct UnreadMarker {
    pub after_message_id: String,
    pub after_seq: Option<i64>,
    pub unread_count: u32,
    pub mention_count: u32,
}

#[uniffi::remote(Enum)]
pub enum Landing {
    Kept,
    Newest,
    Unread { after_seq: i64 },
    Message { message_id: String },
}

#[uniffi::remote(Record)]
pub struct MessageLink {
    pub community_id: Option<String>,
    pub conversation: Conversation,
    pub message_id: Option<String>,
}

#[uniffi::remote(Record)]
pub struct QueryKey {
    pub segments: Vec<String>,
}

#[uniffi::remote(Enum)]
pub enum ConnectionState {
    Disconnected,
    Connected,
    Suspended,
    Offline,
}

/// Why the last session ended, for the sign-in screen to say (`sign_out_notice`).
#[uniffi::remote(Enum)]
pub enum SignOutReason {
    SignedOut,
    Expired,
    PasswordChanged,
    Banned,
    Deleted,
    SignedOutElsewhere,
}

#[uniffi::remote(Enum)]
pub enum RestoreOutcome {
    SignedIn,
    NoSession,
    Refused,
    Unreachable { error: ErrorView },
    TooOld { url: String, name: Option<String> },
}

#[uniffi::remote(Enum)]
pub enum SessionStorage {
    Unknown,
    Stored,
    Unavailable,
}

#[uniffi::remote(Enum)]
pub enum NetworkState {
    Available,
    Unavailable,
}

#[uniffi::remote(Record)]
pub struct ResyncPlan {
    pub reconnect_socket: bool,
    pub refresh_token: bool,
}

#[uniffi::remote(Record)]
pub struct ReadMark {
    pub message_id: String,
    pub at_ms: i64,
}

#[uniffi::remote(Enum)]
pub enum CoreEvent {
    ConnectionChanged {
        state: ConnectionState,
    },
    QueriesInvalidated {
        keys: Vec<QueryKey>,
    },
    ViewChanged {
        view: ViewKey,
    },
    MessagesChanged {
        conversation: Conversation,
        ops: Vec<ListOp>,
    },
    Landed {
        conversation: Conversation,
        id: u64,
        at: Landing,
    },
    Notify {
        notification: semaphore_core::model::OsNotification,
    },
    FriendRequestNotify {
        request: semaphore_core::model::FriendRequestAlert,
    },
    NotificationSound {
        sound: semaphore_core::model::NotifySound,
    },
    WithdrawNotifications {
        tag: String,
        read: Option<ReadMark>,
    },
    DesktopSignedIn {
        user_id: String,
        ip_address: Option<String>,
        at_ms: i64,
        provider_linked: bool,
    },
    Sound {
        cue: SoundCue,
    },
    CommunityRemoved {
        community_id: String,
        name: String,
        cause: RemovalCause,
    },
    ChannelRemoved {
        community_id: String,
        channel_id: String,
    },
    ReplayClipFinished {
        job_id: String,
        result: semaphore_core::model::ReplayClipResult,
    },
    ReplayBusy {
        busy: bool,
    },
}

#[uniffi::remote(Error)]
pub enum CoreError {
    Unavailable {
        what: String,
    },
    Failed {
        message: String,
    },
    Cancelled {
        what: String,
    },
    Refused {
        code: String,
        message: String,
    },
    RoleChanged {
        message: String,
        colour: Option<String>,
        hoist: Option<bool>,
    },
    Server {
        code: String,
        status: u16,
        message: String,
        retryable: bool,
        retry_after_ms: Option<u64>,
    },
}

/// Pushed out of core to the app, across the language boundary.
#[uniffi::export(with_foreign)]
pub trait CoreListener: Send + Sync {
    fn on_event(&self, event: CoreEvent);
}

/// Wall clock in Unix milliseconds, from the platform.
#[uniffi::export(with_foreign)]
pub trait WallClock: Send + Sync {
    fn now_ms(&self) -> u64;
}

struct ListenerSink(Arc<dyn CoreListener>);

impl EventSink for ListenerSink {
    fn on_event(&self, event: CoreEvent) {
        self.0.on_event(event);
    }
}

struct ForeignClock(Arc<dyn WallClock>);

impl Clock for ForeignClock {
    fn now_ms(&self) -> u64 {
        self.0.now_ms()
    }
}

/// `Core`, as a foreign language holds it.
#[derive(uniffi::Object)]
pub struct SemaphoreCore {
    core: Core,
    /// The host's runtime, for a networked core. `None` for a core from `new`.
    runtime: Option<tokio::runtime::Handle>,
}

/// What an async export returns when its command can't run, because the host's runtime has shut
/// down. A runtime that shuts down never runs a task it was handed after that.
pub trait Abandoned {
    fn abandoned() -> Self;
}

impl<T> Abandoned for Result<T, CoreError> {
    fn abandoned() -> Self {
        Err(CoreError::Unavailable {
            what: "the core has shut down".to_owned(),
        })
    }
}

/// A command that says whether it did something: it didn't.
impl Abandoned for bool {
    fn abandoned() -> Self {
        false
    }
}

impl Abandoned for () {
    fn abandoned() -> Self {}
}

impl<T> Abandoned for Option<T> {
    fn abandoned() -> Self {
        None
    }
}

/// The views some async exports return: what each shows with nothing loaded.
macro_rules! abandoned_by_default {
    ($($view:ty),* $(,)?) => {
        $(impl Abandoned for $view {
            fn abandoned() -> Self {
                <$view>::default()
            }
        })*
    };
}

abandoned_by_default!(
    semaphore_core::model::RoleMembersView,
    semaphore_core::model::NotificationSettingsView,
    semaphore_core::model::InvitePreviewView,
    semaphore_core::model::InstanceRoleUsersView,
    semaphore_core::model::InstanceRolesView,
    semaphore_core::model::InstancePermissionsView,
    semaphore_core::model::ClipsView,
    semaphore_core::model::AliasGroupsView,
    semaphore_core::model::AdminUserView,
    semaphore_core::model::AdminInvitesView,
    semaphore_core::model::AdminCommunityView,
    semaphore_core::model::AdminCommunitiesView,
);

impl SemaphoreCore {
    /// A networked core for a host that links the transports (`semaphore-mobile`), which has
    /// opened it with `semaphore_net::open_server`: that runs core's driver and retry timer on
    /// `runtime`, so the exported `drive` does nothing for this core. Every command runs there
    /// too (see the module docs).
    ///
    /// Not exported: a foreign caller can't hold a `Core` or a runtime.
    pub fn with_runtime(core: Core, runtime: tokio::runtime::Handle) -> Arc<Self> {
        Arc::new(Self {
            core,
            runtime: Some(runtime),
        })
    }

    /// The core itself, for the host crate's own Rust code.
    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Runs an async command on the host's runtime and waits for it; see the module docs. The
    /// task outlives the returned future: dropping that only stops waiting. Returns after the
    /// listener has had the command's events, even those another thread is delivering.
    /// A runtime shut down during that wait drops the task, so the caller sees the command as
    /// abandoned even when its work was done: the same answer as a shutdown during the command.
    pub(crate) async fn run<F, Fut, R>(&self, command: F) -> R
    where
        F: FnOnce(Core) -> Fut,
        Fut: std::future::Future<Output = R> + Send + 'static,
        R: Abandoned + Send + 'static,
    {
        let core = self.core.clone();
        let command = move |core: Core| {
            let running = command(core.clone());
            async move {
                let result = running.await;
                core.events_delivered().await;
                result
            }
        };
        match &self.runtime {
            None => command(core).await,
            Some(runtime) => {
                let task = {
                    // Building the future may itself reach the runtime.
                    let _entered = runtime.enter();
                    runtime.spawn(command(core))
                };
                match task.await {
                    Ok(result) => result,
                    Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
                    Err(_) => R::abandoned(),
                }
            }
        }
    }

    /// Runs a sync call on the caller's thread, inside the host's runtime when there is one.
    pub(crate) fn sync<R>(&self, call: impl FnOnce(&Core) -> R) -> R {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Handle::enter);
        call(&self.core)
    }
}

#[uniffi::export]
impl SemaphoreCore {
    #[uniffi::constructor]
    pub fn new(clock: Arc<dyn WallClock>, listener: Arc<dyn CoreListener>) -> Arc<Self> {
        Arc::new(Self {
            core: Core::new(
                Arc::new(ForeignClock(clock)),
                Arc::new(ListenerSink(listener)),
            ),
            runtime: None,
        })
    }

    pub fn connection(&self) -> ConnectionState {
        self.sync(move |core| core.connection())
    }

    pub fn suspend(&self) {
        self.sync(move |core| {
            core.suspend();
        })
    }

    pub fn resume(&self) -> ResyncPlan {
        self.sync(move |core| core.resume())
    }

    pub fn network_changed(&self, network: NetworkState) -> ResyncPlan {
        self.sync(move |core| core.network_changed(network))
    }

    pub fn set_focused(&self, focused: bool) {
        self.sync(move |core| {
            core.set_focused(focused);
        })
    }

    /// This device's own notification switch, in place of the account's `desktopEnabled`.
    pub fn set_device_notifications(&self, on: bool) {
        self.sync(move |core| {
            core.set_device_notifications(on);
        })
    }

    pub fn session(&self) -> SessionState {
        self.sync(move |core| core.session())
    }

    pub fn communities(&self) -> Vec<CommunityRow> {
        self.sync(move |core| core.communities())
    }

    pub fn channels(&self, community_id: String) -> Vec<ChannelRow> {
        self.sync(move |core| core.channels(community_id))
    }

    /// Whether the message is known to be deleted or removed, not merely unloaded.
    pub fn message_deleted(&self, message_id: String) -> bool {
        self.sync(move |core| core.message_deleted(message_id))
    }

    /// The slow-mode line while this person may not send in the channel yet.
    /// Whether this server's voice channels can set a bitrate: the editor offers it only then.
    pub fn takes_channel_bitrate(&self) -> bool {
        self.sync(move |core| core.takes_channel_bitrate())
    }

    pub fn slowmode_wait(&self, community_id: String, channel_id: String) -> Option<String> {
        self.sync(move |core| core.slowmode_wait(&community_id, &channel_id))
    }

    pub fn channel_mention_candidates(
        &self,
        community_id: String,
        channel_id: String,
        query: String,
    ) -> Vec<MentionCandidate> {
        self.sync(move |core| core.channel_mention_candidates(community_id, channel_id, query))
    }

    pub fn mention_candidates(&self, community_id: String, query: String) -> Vec<MentionCandidate> {
        self.sync(move |core| core.mention_candidates(community_id, query))
    }

    pub fn typing_users(&self, conversation: Conversation) -> Vec<UserView> {
        self.sync(move |core| core.typing_users(conversation))
    }

    pub fn voice(&self) -> VoiceView {
        self.sync(move |core| core.voice())
    }

    /// When my community timeout ends, while I'm in a channel's call and one runs; `None` once it
    /// has passed. Core keeps no timer, so the app sets its own for this time.
    pub fn voice_timed_out_until_ms(&self) -> Option<i64> {
        self.sync(|core| core.voice_timed_out_until_ms())
    }

    pub fn members(&self, community_id: String) -> Option<MemberList> {
        self.sync(move |core| core.members(community_id))
    }

    /// The stored colour of each coloured person, by user id; pass it through `role_colour`.
    pub fn author_colours(&self, community_id: String) -> HashMap<String, String> {
        self.sync(move |core| core.author_colours(community_id))
    }

    /// Whether the online map `members` reads has loaded: until it has, everyone but the reader
    /// reads as offline, so a member list waits for it. `Failed` once its fetch failed.
    pub fn members_presence(&self) -> LoadState {
        self.sync(|core| core.members_presence())
    }

    pub fn rail_counts(&self) -> RailCounts {
        self.sync(move |core| core.rail_counts())
    }

    /// One server's counters, for `badge_total` over several.
    pub fn inbox_unread(&self) -> InboxUnread {
        self.sync(move |core| core.inbox_unread())
    }

    /// Mentions waiting in text channels, for the inbox's count beside `dm_unread`.
    pub fn inbox_mentions(&self) -> u32 {
        self.sync(move |core| core.inbox_mentions())
    }

    /// Whether a list has arrived (`Communities`, `Channels`, `Members`), so a UI can tell an
    /// empty list from one still loading. Anything else reads as `Ready`.
    pub fn load_state(&self, view: ViewKey) -> LoadState {
        self.sync(move |core| core.load_state(view))
    }

    pub fn custom_emojis(&self, community_id: String) -> Vec<EmojiView> {
        self.sync(move |core| core.custom_emojis(community_id))
    }

    pub fn at_live_edge(&self, conversation: Conversation) -> bool {
        self.sync(move |core| core.at_live_edge(conversation))
    }

    /// The conversation left the screen: no longer read as messages arrive, until opened again.
    pub fn close_conversation(&self, conversation: Conversation) {
        self.sync(move |core| core.close_conversation(conversation))
    }

    /// Something Back returns from is on top of the conversation: the next open moves nothing.
    pub fn cover_conversation(&self, conversation: Conversation) {
        self.sync(move |core| core.cover_conversation(conversation))
    }

    /// Whether the newest row is in view, for the `Landed` numbered `landing`.
    pub fn set_at_newest(&self, conversation: Conversation, landing: u64, at: bool) {
        self.sync(move |core| core.set_at_newest(conversation, landing, at))
    }

    pub fn at_history_start(&self, conversation: Conversation) -> bool {
        self.sync(move |core| core.at_history_start(conversation))
    }

    pub fn hold_rows(&self, conversation: Conversation, start: i64, end: i64) {
        self.sync(move |core| {
            core.hold_rows(conversation, Some((start, end)));
        })
    }

    pub fn release_rows(&self, conversation: Conversation) {
        self.sync(move |core| {
            core.hold_rows(conversation, None);
        })
    }

    /// Runs background work. An app calls this once, and leaves it running for the core's life.
    /// A networked core (`semaphore-mobile`'s) already drives itself: this returns at once.
    pub async fn drive(&self) {
        if self.runtime.is_none() {
            self.run(|core| async move { core.drive().await }).await;
        }
    }

    /// Ends `drive`. A networked core (`semaphore-mobile`'s) belongs to its host, whose own
    /// `shutdown` stops the driver, the socket and the runtime in order: here it is refused, so
    /// nothing is left half running.
    pub fn shutdown(&self) -> Result<(), CoreError> {
        if self.runtime.is_some() {
            return Err(CoreError::Unavailable {
                what: "shutting down a networked core: its host does (MobileHost.shutdown)".into(),
            });
        }
        self.sync(move |core| {
            core.shutdown();
        });
        Ok(())
    }

    pub async fn sign_in(
        &self,
        server_url: String,
        username: String,
        password: String,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.sign_in(server_url, username, password).await })
            .await
    }

    /// The ticket for starting a restore now, to pass to [`Self::restore_session_with`].
    pub fn restore_ticket(&self) -> u64 {
        self.sync(move |core| core.restore_ticket())
    }

    /// Resumes the session stored for `server_url` at an earlier run, with no password. A host
    /// that remembers the last server (`semaphore-mobile`) calls this at start.
    pub async fn restore_session(&self, server_url: String) -> Result<RestoreOutcome, CoreError> {
        self.run(move |core| async move { core.restore_session(server_url).await })
            .await
    }

    /// [`Self::restore_session`], starting only while the attempt number is still `ticket`
    /// ([`Self::restore_ticket`]); a cancel or new attempt since then changes nothing.
    pub async fn restore_session_with(
        &self,
        server_url: String,
        ticket: u64,
    ) -> Result<RestoreOutcome, CoreError> {
        self.run(move |core| async move { core.restore_session_with(server_url, ticket).await })
            .await
    }

    /// Whether the secret store's last read or write of the session worked. After a
    /// [`RestoreOutcome::NoSession`], `Unavailable` says the store couldn't be read, not that it
    /// holds no session.
    pub fn session_storage(&self) -> SessionStorage {
        self.sync(move |core| core.session_storage())
    }

    /// Reads the stored session for `server_url` again after such a `NoSession`. `Stored` when the
    /// store answered this time: then restore again.
    pub async fn reread_session(&self, server_url: String) -> Result<SessionStorage, CoreError> {
        self.run(move |core| async move { core.reread_session(server_url).await })
            .await
    }

    /// Stops waiting for a restore that is running: its result writes nothing, and the stored
    /// session is kept. Core is signed out afterwards.
    pub fn cancel_restore(&self) {
        self.sync(move |core| core.cancel_restore())
    }

    /// Why the last session ended, while signed out. `None` before any session has.
    pub fn last_sign_out(&self) -> Option<SignOutReason> {
        self.sync(move |core| core.last_sign_out())
    }

    pub async fn sign_out(&self) -> Result<(), CoreError> {
        self.run(move |core| async move { core.sign_out().await })
            .await
    }

    pub async fn open_conversation(&self, conversation: Conversation) -> Result<(), CoreError> {
        self.run(move |core| async move { core.open_conversation(conversation).await })
            .await
    }

    pub async fn load_older(&self, conversation: Conversation) -> Result<(), CoreError> {
        self.run(move |core| async move { core.load_older(conversation).await })
            .await
    }

    pub async fn load_newer(&self, conversation: Conversation) -> Result<(), CoreError> {
        self.run(move |core| async move { core.load_newer(conversation).await })
            .await
    }

    pub async fn jump_to_present(&self, conversation: Conversation) -> Result<(), CoreError> {
        self.run(move |core| async move { core.jump_to_present(conversation).await })
            .await
    }

    pub async fn open_conversation_unread(
        &self,
        conversation: Conversation,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.open_conversation_unread(conversation).await })
            .await
    }

    pub async fn open_conversation_at(
        &self,
        conversation: Conversation,
        message_id: String,
    ) -> Result<(), CoreError> {
        self.run(
            move |core| async move { core.open_conversation_at(conversation, message_id).await },
        )
        .await
    }

    pub async fn send_message(
        &self,
        conversation: Conversation,
        draft: MessageDraft,
    ) -> Result<String, CoreError> {
        self.run(move |core| async move { core.send_message(conversation, draft).await })
            .await
    }

    /// As `send_message`, but refused (nothing sent) unless the pending row shows at once: the
    /// conversation is loaded at its newest messages. A client that clears its field on send uses
    /// it so a send never leaves without a row to carry the text.
    pub async fn send_message_with_row(
        &self,
        conversation: Conversation,
        draft: MessageDraft,
    ) -> Result<String, CoreError> {
        self.run(move |core| async move { core.send_message_with_row(conversation, draft).await })
            .await
    }

    /// The user started typing here (`started`), or stopped. The app debounces, as the web does.
    pub async fn send_typing(
        &self,
        conversation: Conversation,
        started: bool,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.send_typing(conversation, started).await })
            .await
    }

    /// Where a send stands; `None` once it is gone (delivered, discarded) or unknown here.
    pub fn send_state(&self, client_nonce: String) -> Option<SendState> {
        self.sync(move |core| core.send_state(&client_nonce))
    }

    pub async fn retry_send(&self, client_nonce: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.retry_send(client_nonce).await })
            .await
    }

    pub async fn discard_failed_send(&self, client_nonce: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.discard_failed_send(client_nonce).await })
            .await
    }

    pub async fn retry_upload(
        &self,
        client_nonce: String,
        upload_id: u64,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.retry_upload(client_nonce, upload_id).await })
            .await
    }

    pub async fn remove_upload(
        &self,
        client_nonce: String,
        upload_id: u64,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.remove_upload(client_nonce, upload_id).await })
            .await
    }

    /// Unfinished sends and uploads, in every conversation: `ViewKey::Outgoing`.
    pub fn outgoing(&self) -> OutgoingView {
        self.sync(move |core| core.outgoing())
    }

    pub async fn cancel_uploads(&self, upload_ids: Vec<u64>) -> Result<(), CoreError> {
        self.run(move |core| async move { core.cancel_uploads(upload_ids).await })
            .await
    }

    pub async fn file(&self, file_id: String, thumbnail: bool) -> Result<Vec<u8>, CoreError> {
        self.run(move |core| async move { core.file(file_id, thumbnail).await })
            .await
    }

    /// Bytes `start..=end` of a file, and its whole size: a client writes an opened file out as the
    /// pieces arrive instead of holding it all.
    pub async fn file_range(
        &self,
        file_id: String,
        start: u64,
        end: u64,
    ) -> Result<FileRange, CoreError> {
        self.run(move |core| async move { core.file_range(file_id, start, end).await })
            .await
    }

    pub async fn join_voice(&self, channel_id: String) -> Result<(), CoreError> {
        self.run(move |core| async move { core.join_voice(channel_id).await })
            .await
    }

    pub async fn join_voice_with(
        &self,
        channel_id: String,
        options: semaphore_core::model::VoiceJoinOptions,
    ) -> Result<(), CoreError> {
        self.run(move |core| async move { core.join_voice_with(channel_id, options).await })
            .await
    }

    pub fn voice_prejoin(
        &self,
        community_id: String,
        channel_id: String,
    ) -> semaphore_core::model::VoicePreJoinView {
        self.sync(move |core| core.voice_prejoin(community_id, channel_id))
    }

    pub async fn leave_voice(&self) -> Result<(), CoreError> {
        self.run(move |core| async move { core.leave_voice().await })
            .await
    }

    pub fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        self.sync(move |core| {
            core.set_video_demands(demands);
        })
    }

    /// The streams the user watches (Watch / Stop watching), for the media engine: only those
    /// cameras and screens (and a watched screen's audio) are received.
    pub fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        self.sync(move |core| {
            core.set_watched_streams(watched);
        })
    }

    pub fn ingest_media(&self, call: u64, media: VoiceView) {
        self.sync(move |core| {
            core.ingest_media(call, media);
        })
    }

    pub fn room_close_ends_call(&self) -> bool {
        self.sync(move |core| core.room_close_ends_call())
    }

    pub async fn voice_token(&self) -> Result<String, CoreError> {
        self.run(move |core| async move { core.voice_token().await })
            .await
    }

    pub async fn refresh_voice_presence(&self) {
        self.run(move |core| async move {
            core.refresh_voice_presence().await;
        })
        .await
    }

    /// The server a call of this app's is on, by name, when it isn't this core's; `None` when
    /// there is no such call.
    pub fn set_call_elsewhere(&self, server: Option<String>) {
        self.sync(move |core| core.set_call_elsewhere(server))
    }

    pub async fn set_muted(&self, muted: bool) -> Result<(), CoreError> {
        self.run(move |core| async move { core.set_muted(muted).await })
            .await
    }

    /// A person's own press: as `set_muted`, and an unmute while deafened undeafens too.
    pub async fn press_mute(&self, muted: bool) -> Result<(), CoreError> {
        self.run(move |core| async move { core.press_mute(muted).await })
            .await
    }

    pub async fn set_deafened(&self, deafened: bool) -> Result<(), CoreError> {
        self.run(move |core| async move { core.set_deafened(deafened).await })
            .await
    }

    pub async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        self.run(move |core| async move { core.set_camera(on).await })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FixedClock;
    impl WallClock for FixedClock {
        fn now_ms(&self) -> u64 {
            1_000
        }
    }

    #[derive(Default)]
    struct Listener(Mutex<Vec<CoreEvent>>);
    impl CoreListener for Listener {
        fn on_event(&self, event: CoreEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    /// Every export goes through `run` or `sync`, so a networked core's commands run on its
    /// runtime: a direct `self.core.x()` would work in these tests (no runtime needed without
    /// services) and panic or race in the app. A source check, because no test of a service-less
    /// core can tell the difference.
    #[test]
    fn every_export_goes_through_run_or_sync() {
        let parts = [
            ("lib.rs", include_str!("lib.rs")),
            ("account.rs", include_str!("account.rs")),
            ("actions.rs", include_str!("actions.rs")),
            ("chat.rs", include_str!("chat.rs")),
            ("composer.rs", include_str!("composer.rs")),
            ("admin_w5a.rs", include_str!("admin_w5a.rs")),
            ("admin_w5b.rs", include_str!("admin_w5b.rs")),
            ("admin_w6.rs", include_str!("admin_w6.rs")),
            ("call_words.rs", include_str!("call_words.rs")),
            ("design.rs", include_str!("design.rs")),
            ("device_link.rs", include_str!("device_link.rs")),
            ("dms.rs", include_str!("dms.rs")),
            ("e2ee.rs", include_str!("e2ee.rs")),
            ("emoji.rs", include_str!("emoji.rs")),
            ("gifs_w7.rs", include_str!("gifs_w7.rs")),
            ("inbox.rs", include_str!("inbox.rs")),
            ("media.rs", include_str!("media.rs")),
            ("notify.rs", include_str!("notify.rs")),
            ("onboarding.rs", include_str!("onboarding.rs")),
            ("profile.rs", include_str!("profile.rs")),
            ("reading.rs", include_str!("reading.rs")),
            ("reception.rs", include_str!("reception.rs")),
            ("servers.rs", include_str!("servers.rs")),
            ("social.rs", include_str!("social.rs")),
            ("themes.rs", include_str!("themes.rs")),
            ("voice_w4.rs", include_str!("voice_w4.rs")),
            ("wording.rs", include_str!("wording.rs")),
        ];
        let listed = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))
            .unwrap()
            // Files only: a part's tests may sit in a folder of its name.
            .filter(|entry| {
                let path = entry.as_ref().unwrap().path();
                path.extension().is_some_and(|extension| extension == "rs")
            })
            .count();
        assert_eq!(listed, parts.len(), "a new part file must be listed here");
        let needle = ["self", ".core"].concat();
        // Split, so this file's own test doesn't match itself.
        let export = ["#[uniffi", "::export"].concat();
        let (mut asyncs, mut runs, mut syncs) = (0, 0, 0);
        for (name, source) in parts {
            // The tests below this line build cores of their own. Each file keeps them at its end,
            // so nothing exported is cut off with them.
            let (source, tests) = source.split_once("#[cfg(test)]").unwrap_or((source, ""));
            assert!(
                !tests.contains(export.as_str()),
                "{name}: an export after the test module is never checked; keep the tests last"
            );
            let direct = source.matches(needle.as_str()).count();
            // lib.rs: `run`'s clone, `sync`'s call and the `core()` accessor, all outside the
            // exported blocks.
            let allowed = if name == "lib.rs" { 3 } else { 0 };
            assert_eq!(direct, allowed, "{name} reaches the core directly");
            asyncs += source.matches("pub async fn ").count();
            runs += source.matches("self.run(").count();
            syncs += source.matches("self.sync(").count();
        }
        assert_eq!(asyncs, runs, "every async export awaits `self.run`");
        // The scan still finds the exports. A floor, not the exact number: that made every two
        // branches with a new export conflict here.
        assert!(asyncs >= 150, "only {asyncs} async exports found");
        assert!(syncs >= 130, "only {syncs} sync exports found");
    }

    #[test]
    fn events_reach_a_foreign_listener_through_the_exported_object() {
        let listener = Arc::new(Listener::default());
        let core = SemaphoreCore::new(Arc::new(FixedClock), listener.clone());
        core.suspend();
        assert_eq!(core.connection(), ConnectionState::Suspended);
        assert!(core.resume().reconnect_socket);
        let seen = listener.0.lock().unwrap();
        assert_eq!(
            *seen,
            vec![
                CoreEvent::ConnectionChanged {
                    state: ConnectionState::Suspended
                },
                CoreEvent::ConnectionChanged {
                    state: ConnectionState::Disconnected
                },
            ]
        );
    }

    /// Holds its first event until released, as a listener called on another thread may be slow.
    struct SlowListener {
        entered: std::sync::mpsc::Sender<()>,
        release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
        seen: Mutex<Vec<CoreEvent>>,
    }
    impl CoreListener for SlowListener {
        fn on_event(&self, event: CoreEvent) {
            if let Some(release) = self.release.lock().unwrap().take() {
                self.entered.send(()).unwrap();
                release.recv().unwrap();
            }
            self.seen.lock().unwrap().push(event);
        }
    }

    /// The apps apply a command's result after the events it caused (#1319): a command that ends
    /// while another thread is delivering must not return before its own events are out.
    #[test]
    fn a_command_returns_only_once_its_events_reached_the_listener() {
        use std::future::Future;
        let (entered, in_listener) = std::sync::mpsc::channel();
        let (go, release) = std::sync::mpsc::channel();
        let listener = Arc::new(SlowListener {
            entered,
            release: Mutex::new(Some(release)),
            seen: Mutex::default(),
        });
        let core = SemaphoreCore::new(Arc::new(FixedClock), listener.clone());
        let elsewhere = core.clone();
        let delivering = std::thread::spawn(move || elsewhere.suspend());
        in_listener.recv().unwrap();

        let mut command = std::pin::pin!(core.run(|core| async move {
            core.resume();
        }));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            command.as_mut().poll(&mut context).is_pending(),
            "the command returned with its event still undelivered"
        );
        assert_eq!(core.connection(), ConnectionState::Disconnected, "it ran");

        go.send(()).unwrap();
        delivering.join().unwrap();
        assert!(command.as_mut().poll(&mut context).is_ready());
        assert_eq!(listener.seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn members_presence_passes_core_through() {
        let core = SemaphoreCore::new(Arc::new(FixedClock), Arc::new(Listener::default()));
        let state = core.members_presence();
        assert_ne!(state, LoadState::Ready, "no presence map has loaded");
        assert_eq!(state, core.core().members_presence());
    }

    #[test]
    fn dm_presence_and_mentions_pass_core_through() {
        let core = SemaphoreCore::new(Arc::new(FixedClock), Arc::new(Listener::default()));
        assert_eq!(core.dm_presence("dm".into()), None, "no list has it");
        assert!(
            core.dm_mention_candidates("dm".into(), "a".into())
                .is_empty()
        );
    }

    #[test]
    fn with_no_services_a_read_is_empty() {
        let core = SemaphoreCore::new(Arc::new(FixedClock), Arc::new(Listener::default()));
        assert!(core.communities().is_empty());
        assert_eq!(core.session(), SessionState::SignedOut);
    }
}
