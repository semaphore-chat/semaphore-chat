//! Voice media, supplied by the host: a Swift or Kotlin `MediaEngineHost` behind core's
//! `MediaEngine`, and the report it hands back with `SemaphoreCore::ingest_media_report`.
//!
//! Core asks the engine to join, mute, publish a camera or a share, and never sees a frame: the
//! host's LiveKit SDK keeps the tracks. What core needs from it is [`MediaReport`], which says what
//! the call looks like now (status, who speaks, what we send). It carries only the fields the
//! engine owns; core keeps the room, the replay buffer and what a call's end leaves behind.

use crate::SemaphoreCore;
use semaphore_core::model::{
    ConnectionQuality, LocalMediaView, LocalShare, ParticipantView, ScreenShareRequest,
    ShareTracks, UserView, VideoDemand, VideoTrackView, VoiceStatus, VoiceView,
};
use semaphore_core::platform::{CoreError, MediaEngine, ScreenShareStarted};
use std::sync::Arc;

/// Why a host's voice engine couldn't do what core asked. A callback can't return core's
/// `CoreError` (it is a remote type), so this is the error it returns instead, mapped into core's
/// by [`ForeignMedia`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum MediaError {
    #[error("{reason}")]
    Failed { reason: String },
    #[error("not available on this platform: {what}")]
    Unavailable { what: String },
}

/// A failed callback: a panic in the host, or a return UniFFI couldn't lift.
impl From<uniffi::UnexpectedUniFFICallbackError> for MediaError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            reason: error.reason,
        }
    }
}

impl From<MediaError> for CoreError {
    fn from(error: MediaError) -> Self {
        match error {
            MediaError::Failed { reason } => CoreError::Failed { message: reason },
            MediaError::Unavailable { what } => CoreError::Unavailable { what },
        }
    }
}

/// How a screen share's system audio went, for [`MediaEngineHost::start_screen_share`]: core's
/// `ScreenShareStarted.audio` is an `Option<Result<(), String>>`, which no FFI can express.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ShareStarted {
    /// The share started and its audio wasn't asked for.
    NotAsked,
    /// The share started, and its audio too.
    Started,
    /// The share started, but its audio didn't, and why: the screen is shared either way.
    Failed { message: String },
}

impl From<ShareStarted> for ScreenShareStarted {
    fn from(started: ShareStarted) -> Self {
        let audio = match started {
            ShareStarted::NotAsked => None,
            ShareStarted::Started => Some(Ok(())),
            ShareStarted::Failed { message } => Some(Err(message)),
        };
        Self { audio }
    }
}

/// The host's voice engine: core's `MediaEngine`, over UniFFI.
///
/// The setters are called from a UI's thread and must not block. `connect` numbers each join with
/// `call`; every [`MediaReport`] handed to `SemaphoreCore::ingest_media_report` carries the number
/// of the `connect` it belongs to. A dropped connection is the engine's to rejoin: core hands it
/// `SemaphoreCore::voice_token` for the fresh token that takes.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait MediaEngineHost: Send + Sync {
    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), MediaError>;
    async fn disconnect(&self);
    fn set_muted(&self, muted: bool);
    /// Deafening mutes the mic too. Undeafening restores what the mic was.
    fn set_deafened(&self, deafened: bool);
    /// Replaces what's on screen. An SDK that chooses layers by itself can use this for pausing
    /// alone.
    fn set_video_demands(&self, demands: Vec<VideoDemand>);
    /// Sends the camera, or stops it. Only during a call; a rejoin republishes it.
    async fn set_camera(&self, on: bool) -> Result<(), MediaError>;
    /// Starts sharing a screen or window, replacing any share. Returns once it's published, which
    /// with the platform's own picker is after the user chose; a cancelled picker is an error.
    async fn start_screen_share(
        &self,
        request: ScreenShareRequest,
    ) -> Result<ShareStarted, MediaError>;
    async fn stop_screen_share(&self);
    /// How loud this participant plays here, 0 to 200 percent (100 is as sent). Remembered across
    /// calls.
    fn set_participant_volume(&self, identity: String, percent: u32);
    /// The same for the audio of their screen share, which is kept apart from the mic's.
    fn set_screen_share_volume(&self, identity: String, percent: u32);
}

/// The call's state, as the engine sees it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MediaStatus {
    /// Joining. `ingest_media_report` before `connect` returns is fine, and a `Disconnected`
    /// while joining fails the join with its reason.
    Connecting,
    Connected,
    /// The connection dropped and the engine is rejoining. `attempt` is which try this is, for
    /// "Reconnecting voice (3)...".
    Reconnecting {
        attempt: u32,
    },
    /// The call is over. `reason` is why, when the SDK said.
    Disconnected {
        reason: Option<String>,
    },
}

/// One person in the call, as the engine sees them.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MediaParticipant {
    /// The LiveKit identity: core's user id.
    pub identity: String,
    /// Their display name as the engine knows it, or empty. Core shows its own when presence lists
    /// them, and this otherwise.
    pub name: String,
    pub speaking: bool,
    pub muted: bool,
    pub deafened: bool,
    pub camera: Option<VideoTrackView>,
    pub screen_share: Option<VideoTrackView>,
    /// Whether they're sending the audio that goes with their screen.
    pub screen_share_audio: bool,
    pub quality: ConnectionQuality,
}

/// What this client sends, and what the room lets it send.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MediaLocal {
    /// The camera is published.
    pub camera_on: bool,
    /// The screen is published.
    pub screen_on: bool,
    /// The screen's system audio is published too. Its absence leaves the screen on.
    pub screen_audio_on: bool,
    /// The room's publish permissions. False until the engine has heard otherwise.
    pub may_camera: bool,
    pub may_share: bool,
    /// Whether the room lets us send the mic: false while server-muted or without SPEAK.
    pub may_speak: bool,
    /// Our published screen share's tracks while one runs, for the replay buffer. The audio sid
    /// can come later than the video's.
    pub screen_tracks: Option<ShareTracks>,
}

/// The engine's view of the call, handed to `SemaphoreCore::ingest_media_report`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MediaReport {
    pub status: MediaStatus,
    /// The mic is muted: the voice bar's mute button.
    pub muted: bool,
    pub deafened: bool,
    pub participants: Vec<MediaParticipant>,
    pub local: MediaLocal,
}

fn share(on: bool) -> LocalShare {
    if on { LocalShare::On } else { LocalShare::Off }
}

impl MediaParticipant {
    fn into_view(self) -> ParticipantView {
        ParticipantView {
            identity: self.identity.clone(),
            user: UserView {
                id: self.identity,
                username: self.name,
                display_name: None,
                avatar_file_id: None,
            },
            is_self: false,
            speaking: self.speaking,
            muted: self.muted,
            deafened: self.deafened,
            camera: self.camera,
            screen_share: self.screen_share,
            screen_share_audio: self.screen_share_audio,
            quality: self.quality,
            server_muted: false,
            volume_percent: 100,
            screen_share_volume_percent: 100,
        }
    }
}

impl MediaReport {
    /// Core's view of this report. The fields core owns (the room, the replay buffer, `ended`,
    /// the server mute) keep their empty defaults: `Core::ingest_media` leaves its own in place.
    fn into_voice_view(self) -> VoiceView {
        let (status, reconnect_attempt, error) = match self.status {
            MediaStatus::Connecting => (VoiceStatus::Connecting, None, None),
            MediaStatus::Connected => (VoiceStatus::Connected, None, None),
            MediaStatus::Reconnecting { attempt } => {
                (VoiceStatus::Reconnecting, Some(attempt), None)
            }
            MediaStatus::Disconnected { reason } => (VoiceStatus::Disconnected, None, reason),
        };
        VoiceView {
            status,
            muted: self.muted,
            deafened: self.deafened,
            participants: self
                .participants
                .into_iter()
                .map(MediaParticipant::into_view)
                .collect(),
            reconnect_attempt,
            error,
            local: LocalMediaView {
                camera: share(self.local.camera_on),
                screen: share(self.local.screen_on),
                screen_audio: share(self.local.screen_audio_on),
                may_camera: self.local.may_camera,
                may_share: self.local.may_share,
                may_speak: self.local.may_speak,
                screen_tracks: self.local.screen_tracks,
                soundboard: None,
            },
            ..VoiceView::default()
        }
    }
}

/// Core's `MediaEngine`, over the host's [`MediaEngineHost`]. The methods core leaves to the
/// platform (`play_soundboard`, `diagnostics`, `stop_soundboard`) stay core's defaults.
pub struct ForeignMedia(Arc<dyn MediaEngineHost>);

impl ForeignMedia {
    pub fn new(host: Arc<dyn MediaEngineHost>) -> Self {
        Self(host)
    }
}

#[async_trait::async_trait]
impl MediaEngine for ForeignMedia {
    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), CoreError> {
        self.0
            .connect(url, token, call)
            .await
            .map_err(CoreError::from)
    }

    async fn disconnect(&self) {
        self.0.disconnect().await;
    }

    fn set_muted(&self, muted: bool) {
        self.0.set_muted(muted);
    }

    fn set_deafened(&self, deafened: bool) {
        self.0.set_deafened(deafened);
    }

    fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        self.0.set_video_demands(demands);
    }

    async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        self.0.set_camera(on).await.map_err(CoreError::from)
    }

    async fn start_screen_share(
        &self,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        let started = self
            .0
            .start_screen_share(request)
            .await
            .map_err(CoreError::from)?;
        Ok(started.into())
    }

    async fn stop_screen_share(&self) {
        self.0.stop_screen_share().await;
    }

    fn set_participant_volume(&self, identity: String, percent: u32) {
        self.0.set_participant_volume(identity, percent);
    }

    fn set_screen_share_volume(&self, identity: String, percent: u32) {
        self.0.set_screen_share_volume(identity, percent);
    }
}

#[uniffi::export]
impl SemaphoreCore {
    /// Hands core the engine's view of the call numbered `call`, the number its `connect` got.
    /// A report carrying another call's number is ignored: that call is over.
    pub fn ingest_media_report(&self, call: u64, report: MediaReport) {
        self.sync(move |core| core.ingest_media(call, report.into_voice_view()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use semaphore_core::backend::{
        AccountBackend, AdminContentBackend, AdminStorageBackend, AdminUsersBackend, BackendResult,
        CommunitiesBackend, CommunityAdminBackend, DmsBackend, FilesBackend, GifsBackend,
        InstanceAdminBackend, InstanceRolesBackend, MessagesBackend, ModerationBackend,
        NotifyBackend, OnboardingBackend, ReplayBackend, RolesBackend, SearchBackend,
        SessionBackend, SocialBackend, SoundboardBackend, ThreadsBackend, VoiceBackend,
    };
    use semaphore_core::model::ConnectionQuality;
    use semaphore_core::platform::{Clock, CoreEvent, EventSink};
    use semaphore_core::realtime::{Realtime, RealtimeError};
    use semaphore_core::{Core, Services};
    use semaphore_wire::enums::MessagePageDirection;
    use semaphore_wire::types as wire;
    use serde_json::json;
    use std::sync::Mutex;

    /// Every call core's join makes reaches the host, in order.
    #[derive(Default)]
    struct RecordingHost {
        connects: Mutex<Vec<(String, String, u64)>>,
        muted: Mutex<Vec<bool>>,
        deafened: Mutex<Vec<bool>>,
        connect_error: Mutex<Option<MediaError>>,
        camera_error: Mutex<Option<MediaError>>,
        share: Mutex<Option<ShareStarted>>,
    }

    #[async_trait]
    impl MediaEngineHost for RecordingHost {
        async fn connect(&self, url: String, token: String, call: u64) -> Result<(), MediaError> {
            self.connects.lock().unwrap().push((url, token, call));
            match self.connect_error.lock().unwrap().take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        async fn disconnect(&self) {}

        fn set_muted(&self, muted: bool) {
            self.muted.lock().unwrap().push(muted);
        }

        fn set_deafened(&self, deafened: bool) {
            self.deafened.lock().unwrap().push(deafened);
        }

        fn set_video_demands(&self, _demands: Vec<VideoDemand>) {}

        async fn set_camera(&self, _on: bool) -> Result<(), MediaError> {
            match self.camera_error.lock().unwrap().take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        async fn start_screen_share(
            &self,
            _request: ScreenShareRequest,
        ) -> Result<ShareStarted, MediaError> {
            Ok(self
                .share
                .lock()
                .unwrap()
                .take()
                .unwrap_or(ShareStarted::NotAsked))
        }

        async fn stop_screen_share(&self) {}

        fn set_participant_volume(&self, _identity: String, _percent: u32) {}

        fn set_screen_share_volume(&self, _identity: String, _percent: u32) {}
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn now_ms(&self) -> u64 {
            1_000_000
        }
    }

    struct NoEvents;

    impl EventSink for NoEvents {
        fn on_event(&self, _event: CoreEvent) {}
    }

    #[async_trait]
    impl Realtime for FakeRealtime {
        fn connect(&self) {}
        fn disconnect(&self) {}
        fn restart_transport(&self) {}
        fn suspend(&self) {}
        fn resume(&self, _refresh: bool) {}
        async fn emit(
            &self,
            _event: String,
            _payload: serde_json::Value,
        ) -> Result<(), RealtimeError> {
            Ok(())
        }
        async fn emit_with_ack(
            &self,
            _event: String,
            _payload: serde_json::Value,
            _wait_ms: u64,
        ) -> Result<Vec<serde_json::Value>, RealtimeError> {
            Ok(Vec::new())
        }
    }

    struct FakeRealtime;

    /// Only what signing in and joining a channel call touch; everything else is a default the
    /// call never reaches.
    struct FakeBackend;

    #[async_trait]
    impl SessionBackend for FakeBackend {
        fn set_server_url(&self, _server_url: String) {}

        async fn auth_controller_login(
            &self,
            body: wire::LoginRequestDto,
        ) -> BackendResult<wire::LoginResponseDto> {
            assert_eq!(body.username, "me");
            Ok(serde_json::from_value(json!({ "accessToken": "access-token" })).unwrap())
        }

        async fn auth_controller_refresh(
            &self,
            _body: wire::RefreshRequestDto,
        ) -> BackendResult<wire::LoginResponseDto> {
            unreachable!("a password sign-in doesn't refresh")
        }

        async fn auth_controller_logout(
            &self,
            _body: wire::LogoutRequestDto,
        ) -> BackendResult<wire::LogoutResponseDto> {
            unreachable!("the test never signs out")
        }

        async fn user_controller_get_profile(&self) -> BackendResult<wire::UserEntity> {
            Ok(
                serde_json::from_value(json!({ "id": "me", "username": "me", "role": "USER" }))
                    .unwrap(),
            )
        }

        async fn user_controller_get_user_by_id(
            &self,
            id: String,
        ) -> BackendResult<wire::UserEntity> {
            Ok(
                serde_json::from_value(json!({ "id": id, "username": id, "role": "USER" }))
                    .unwrap(),
            )
        }
    }

    #[async_trait]
    impl CommunitiesBackend for FakeBackend {
        async fn community_controller_find_all_mine(
            &self,
        ) -> BackendResult<Vec<wire::CommunityResponseDto>> {
            Ok(Vec::new())
        }
        async fn channels_controller_find_all_for_community(
            &self,
            _community_id: String,
        ) -> BackendResult<Vec<wire::ChannelDto>> {
            Ok(Vec::new())
        }
        async fn channel_permissions_controller_get_my_community_channel_permissions(
            &self,
            _community_id: String,
        ) -> BackendResult<wire::CommunityChannelCapabilitiesDto> {
            unreachable!("the test never reads channel permissions")
        }
        async fn read_receipts_controller_get_unread_counts(
            &self,
        ) -> BackendResult<Vec<wire::UnreadCountDto>> {
            Ok(Vec::new())
        }
        async fn membership_controller_find_all_for_community(
            &self,
            _community_id: String,
            _limit: Option<i64>,
            _continuation_token: Option<String>,
        ) -> BackendResult<wire::PaginatedMembershipsResponseDto> {
            unreachable!("the test never lists members")
        }
        async fn presence_controller_get_bulk_presence(
            &self,
        ) -> BackendResult<wire::BulkPresenceResponseDto> {
            unreachable!("the test never reads bulk presence")
        }
        async fn notifications_controller_get_unread_count(
            &self,
        ) -> BackendResult<wire::UnreadCountResponseDto> {
            unreachable!("the test never reads the notification count")
        }
        async fn membership_controller_search_community_members(
            &self,
            _community_id: String,
            _query: String,
            _limit: Option<i64>,
        ) -> BackendResult<Vec<wire::MembershipResponseDto>> {
            unreachable!("the test never searches members")
        }
        async fn channels_controller_get_mentionable_channels(
            &self,
            _community_id: String,
        ) -> BackendResult<Vec<wire::ChannelDto>> {
            unreachable!("the test never reads mentionable channels")
        }
        async fn custom_emoji_controller_list_community_emojis(
            &self,
            _community_id: String,
        ) -> BackendResult<Vec<wire::CustomEmojiDto>> {
            unreachable!("the test never reads emojis")
        }
    }

    #[async_trait]
    impl MessagesBackend for FakeBackend {
        async fn messages_controller_find_all_for_channel(
            &self,
            _channel_id: String,
            _continuation_token: Option<String>,
            _direction: Option<MessagePageDirection>,
            _limit: Option<i64>,
        ) -> BackendResult<wire::PaginatedMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn messages_controller_find_around_for_channel(
            &self,
            _channel_id: String,
            _message_id: String,
            _limit: Option<i64>,
        ) -> BackendResult<wire::AnchoredMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn messages_controller_find_around_for_group(
            &self,
            _group_id: String,
            _message_id: String,
            _limit: Option<i64>,
        ) -> BackendResult<wire::AnchoredMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn messages_controller_find_all_for_group(
            &self,
            _group_id: String,
            _continuation_token: Option<String>,
            _direction: Option<MessagePageDirection>,
            _limit: Option<i64>,
        ) -> BackendResult<wire::PaginatedMessagesResponseDto> {
            unreachable!("the test never reads messages")
        }
        async fn threads_controller_get_replies(
            &self,
            _parent_message_id: String,
            _continuation_token: Option<String>,
            _limit: Option<i64>,
        ) -> BackendResult<wire::ThreadRepliesResponseDto> {
            unreachable!("the test never reads a thread")
        }
        async fn messages_controller_create(
            &self,
            _body: wire::CreateMessageDto,
        ) -> BackendResult<wire::MessageDto> {
            unreachable!("the test never sends")
        }
        async fn messages_controller_create_direct_message(
            &self,
            _body: wire::CreateMessageDto,
        ) -> BackendResult<wire::MessageDto> {
            unreachable!("the test never sends")
        }
        async fn messages_controller_add_reaction(
            &self,
            _body: wire::AddReactionDto,
        ) -> BackendResult<wire::MessageReactionsDto> {
            unreachable!("the test never reacts")
        }
        async fn messages_controller_remove_reaction(
            &self,
            _body: wire::RemoveReactionDto,
        ) -> BackendResult<wire::MessageReactionsDto> {
            unreachable!("the test never reacts")
        }
        async fn read_receipts_controller_mark_as_read(
            &self,
            _body: wire::MarkAsReadDto,
        ) -> BackendResult<wire::ReadReceiptDto> {
            unreachable!("the test never marks read")
        }
    }

    #[async_trait]
    impl VoiceBackend for FakeBackend {
        async fn livekit_controller_get_connection_info(
            &self,
        ) -> BackendResult<wire::ConnectionInfoResponseDto> {
            Ok(serde_json::from_value(json!({ "url": "wss://livekit.test" })).unwrap())
        }

        async fn livekit_controller_generate_token(
            &self,
            body: wire::CreateTokenDto,
        ) -> BackendResult<wire::TokenResponseDto> {
            Ok(serde_json::from_value(json!({
                "token": "token-1",
                "identity": body.identity,
                "roomId": body.room_id,
            }))
            .unwrap())
        }

        async fn voice_presence_controller_get_channel_presence(
            &self,
            _channel_id: String,
        ) -> BackendResult<wire::ChannelVoicePresenceResponseDto> {
            unreachable!("joining a call doesn't read its presence")
        }

        async fn voice_presence_controller_join_presence(
            &self,
            channel_id: String,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            Ok(serde_json::from_value(json!({
                "channelId": channel_id,
                "message": "ok",
                "success": true,
            }))
            .unwrap())
        }

        async fn voice_presence_controller_refresh_presence(
            &self,
            _channel_id: String,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            unreachable!("the test never refreshes presence")
        }

        async fn voice_presence_controller_leave_presence(
            &self,
            _channel_id: String,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            unreachable!("the test never leaves")
        }

        async fn voice_presence_controller_update_deafen_state(
            &self,
            _channel_id: String,
            _body: wire::UpdateDeafenStateDto,
        ) -> BackendResult<wire::RefreshPresenceResponseDto> {
            unreachable!("the test never deafens through the server")
        }
    }

    #[async_trait]
    impl FilesBackend for FakeBackend {
        async fn file_controller_get_file(&self, _id: String) -> BackendResult<Vec<u8>> {
            unreachable!("the test never reads a file")
        }
        async fn file_controller_get_file_thumbnail(&self, _id: String) -> BackendResult<Vec<u8>> {
            unreachable!("the test never reads a thumbnail")
        }
    }

    // Every other area is wholly defaulted by core: nothing here can reach it.
    impl AccountBackend for FakeBackend {}
    impl AdminContentBackend for FakeBackend {}
    impl AdminStorageBackend for FakeBackend {}
    impl AdminUsersBackend for FakeBackend {}
    impl CommunityAdminBackend for FakeBackend {}
    impl DmsBackend for FakeBackend {}
    impl GifsBackend for FakeBackend {}
    impl InstanceAdminBackend for FakeBackend {}
    impl InstanceRolesBackend for FakeBackend {}
    impl ModerationBackend for FakeBackend {}
    impl NotifyBackend for FakeBackend {}
    impl OnboardingBackend for FakeBackend {}
    impl ReplayBackend for FakeBackend {}
    impl RolesBackend for FakeBackend {}
    impl SearchBackend for FakeBackend {}
    impl SocialBackend for FakeBackend {}
    impl SoundboardBackend for FakeBackend {}
    impl ThreadsBackend for FakeBackend {}

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// A core with the host as its media engine, through the adapter.
    fn core_over(host: Arc<RecordingHost>) -> SemaphoreCore {
        let media: Arc<dyn MediaEngine> = Arc::new(ForeignMedia::new(host));
        let core = Core::with_services(
            Arc::new(FixedClock),
            Arc::new(NoEvents),
            Services {
                backend: Arc::new(FakeBackend),
                realtime: Arc::new(FakeRealtime),
                media: Some(media),
            },
        );
        SemaphoreCore {
            core,
            runtime: None,
        }
    }

    fn participant(identity: &str) -> MediaParticipant {
        MediaParticipant {
            identity: identity.into(),
            name: identity.into(),
            speaking: true,
            quality: ConnectionQuality::Good,
            camera: Some(VideoTrackView {
                track_sid: "cam".into(),
                width: 640,
                height: 360,
            }),
            ..MediaParticipant::default()
        }
    }

    fn connected(participants: Vec<MediaParticipant>) -> MediaReport {
        MediaReport {
            status: MediaStatus::Connected,
            muted: false,
            deafened: false,
            participants,
            local: MediaLocal {
                camera_on: true,
                ..MediaLocal::default()
            },
        }
    }

    #[test]
    fn media_adapter_forwards_connect_and_reports() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let core = core_over(host.clone());
            core.sign_in("http://server".into(), "me".into(), "pw".into())
                .await
                .unwrap();
            core.join_voice("chan".into()).await.unwrap();

            // Core's join handed the engine the address, the token and the call's number, and the
            // mute state the call started with.
            let connects = host.connects.lock().unwrap().clone();
            assert_eq!(
                connects,
                vec![("wss://livekit.test".to_owned(), "token-1".to_owned(), 1)]
            );
            assert_eq!(*host.deafened.lock().unwrap(), vec![false]);
            assert_eq!(*host.muted.lock().unwrap(), vec![false]);

            // The engine's report shows in the view a UI reads.
            let mut report = connected(vec![participant("me")]);
            report.local.may_camera = true;
            report.local.screen_tracks = Some(ShareTracks {
                video_sid: "share-video".into(),
                audio_sid: None,
            });
            core.ingest_media_report(1, report);
            let voice = core.voice();
            assert_eq!(voice.status, VoiceStatus::Connected);
            assert_eq!(voice.participants.len(), 1);
            let me = &voice.participants[0];
            assert_eq!(me.identity, "me");
            assert!(me.speaking);
            assert_eq!(me.user.username, "me");
            assert_eq!(me.quality, ConnectionQuality::Good);
            assert_eq!(
                me.camera.as_ref().map(|track| track.track_sid.as_str()),
                Some("cam")
            );
            assert!(voice.local.may_camera);
            assert_eq!(
                voice
                    .local
                    .screen_tracks
                    .as_ref()
                    .map(|tracks| tracks.video_sid.as_str()),
                Some("share-video")
            );
        });
    }

    #[test]
    fn foreign_error_maps_to_core_error() {
        runtime().block_on(async {
            let failing = Arc::new(RecordingHost {
                connect_error: Mutex::new(Some(MediaError::Failed {
                    reason: "no room".into(),
                })),
                ..RecordingHost::default()
            });
            let media = ForeignMedia::new(failing);
            assert_eq!(
                media.connect("url".into(), "token".into(), 1).await,
                Err(CoreError::Failed {
                    message: "no room".into()
                })
            );

            let refusing = Arc::new(RecordingHost {
                camera_error: Mutex::new(Some(MediaError::Unavailable {
                    what: "camera".into(),
                })),
                ..RecordingHost::default()
            });
            let media = ForeignMedia::new(refusing);
            assert_eq!(
                media.set_camera(true).await,
                Err(CoreError::Unavailable {
                    what: "camera".into()
                })
            );
        });
    }

    #[test]
    fn stale_call_report_ignored() {
        runtime().block_on(async {
            let host = Arc::new(RecordingHost::default());
            let core = core_over(host);
            core.sign_in("http://server".into(), "me".into(), "pw".into())
                .await
                .unwrap();
            core.join_voice("chan".into()).await.unwrap();

            // Calls 0 and 2 are some other call's: this one is 1.
            let mut stale = connected(vec![participant("me")]);
            stale.muted = true;
            core.ingest_media_report(0, stale.clone());
            core.ingest_media_report(2, stale);

            let voice = core.voice();
            assert_eq!(voice.status, VoiceStatus::Connected);
            assert!(!voice.muted);
            assert!(voice.participants.is_empty());
        });
    }

    #[test]
    fn share_started_maps_each_case() {
        runtime().block_on(async {
            let cases = [
                (ShareStarted::NotAsked, ScreenShareStarted { audio: None }),
                (
                    ShareStarted::Started,
                    ScreenShareStarted {
                        audio: Some(Ok(())),
                    },
                ),
                (
                    ShareStarted::Failed {
                        message: "the picker was cancelled".into(),
                    },
                    ScreenShareStarted {
                        audio: Some(Err("the picker was cancelled".into())),
                    },
                ),
            ];
            for (started, expected) in cases {
                let host = Arc::new(RecordingHost {
                    share: Mutex::new(Some(started)),
                    ..RecordingHost::default()
                });
                let media = ForeignMedia::new(host);
                let report = media
                    .start_screen_share(ScreenShareRequest::default())
                    .await
                    .unwrap();
                assert_eq!(report, expected);
            }
        });
    }
}
