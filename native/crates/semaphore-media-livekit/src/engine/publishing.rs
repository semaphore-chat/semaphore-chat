//! What every publication goes through: permissions, publish errors and unpublishing.

use super::*;

/// The SDK's own words for a publish the server didn't answer.
pub(super) const UNANSWERED_FOR_TEST: &str =
    "engine: internal error: track publication timed out, no response received from the server";

/// Why a camera, screen or share audio publish failed.
pub(super) struct PublishError {
    pub(super) message: String,
    /// The room is closed or closing, which says nothing about what was published.
    pub(super) room_closed: bool,
}

impl PublishError {
    /// The server never answered. Read from the text, as above.
    pub(super) fn unanswered(&self) -> bool {
        self.message.contains("track publication timed out")
    }
}

impl From<livekit::RoomError> for PublishError {
    /// Read from the error's text: the SDK doesn't export the type to match on.
    fn from(error: livekit::RoomError) -> Self {
        let message = error.to_string();
        Self {
            room_closed: message.contains("engine is closed"),
            message,
        }
    }
}

/// Whether the room lets us send `kind` right now.
pub(super) fn may_send(room: &Room, kind: TrackSource) -> bool {
    may_publish_source(room.local_participant().permission().as_ref(), kind)
}

pub(super) fn not_allowed(kind: TrackSource) -> &'static str {
    if kind == TrackSource::Camera {
        CAMERA_NOT_ALLOWED
    } else {
        SCREEN_NOT_ALLOWED
    }
}

pub(super) fn not_republished(kind: TrackSource) -> &'static str {
    if kind == TrackSource::Camera {
        CAMERA_NOT_REPUBLISHED
    } else {
        SCREEN_NOT_REPUBLISHED
    }
}

pub(super) async fn publish_video(
    room: &Room,
    name: &str,
    source: NativeVideoSource,
    options: TrackPublishOptions,
    sid: &Mutex<Option<String>>,
) -> Result<LocalTrackPublication, PublishError> {
    let track = LocalVideoTrack::create_video_track(name, RtcVideoSource::Native(source));
    let publication = room
        .local_participant()
        .publish_track(LocalTrack::Video(track), options)
        .await?;
    *lock(sid) = Some(publication.sid().to_string());
    Ok(publication)
}

/// For the `*_for_test` calls: `TrackSource` is the SDK's, which the tests don't see.
pub(super) fn camera_or_screen(screen: bool) -> TrackSource {
    if screen {
        TrackSource::Screenshare
    } else {
        TrackSource::Camera
    }
}

pub(super) fn has_publication(room: &Room, source: TrackSource) -> bool {
    !publication_sids(room, source).is_empty()
}

pub(super) fn publication_sids(room: &Room, source: TrackSource) -> Vec<TrackSid> {
    room.local_participant()
        .track_publications()
        .values()
        .filter(|publication| publication.source() == source)
        .map(|publication| publication.sid())
        .collect()
}

/// Whether the room lets us publish `source`. The soundboard's track has no source (`Unknown`),
/// which the server checks like any other: the backend's grant lists it only for a member who
/// may speak.
pub(super) fn may_publish_source(
    permission: Option<&livekit_protocol::ParticipantPermission>,
    source: TrackSource,
) -> bool {
    let source = match source {
        TrackSource::Unknown => ProtoSource::Unknown,
        TrackSource::Camera => ProtoSource::Camera,
        TrackSource::Microphone => ProtoSource::Microphone,
        TrackSource::Screenshare => ProtoSource::ScreenShare,
        TrackSource::ScreenshareAudio => ProtoSource::ScreenShareAudio,
    };
    may_publish(permission, source)
}

/// Our publications that `permission` doesn't allow.
pub(super) fn refused_publications(
    local: &livekit::participant::LocalParticipant,
    permission: Option<&livekit_protocol::ParticipantPermission>,
) -> Vec<TrackSid> {
    local
        .track_publications()
        .values()
        .filter(|publication| !may_publish_source(permission, publication.source()))
        .map(|publication| publication.sid())
        .collect()
}

/// Takes down our publications the room doesn't let us have, and the `refused` ones it didn't at
/// some point since. The SDK keeps them (it drops the server's "track unpublished"), so they'd sit
/// there dead, and `soundboard_published` and the mic would take them for working ones.
pub(super) async fn drop_refused_publications(
    local: &livekit::participant::LocalParticipant,
    refused: &[TrackSid],
) {
    let mut dead = refused_publications(local, local.permission().as_ref());
    dead.extend_from_slice(refused);
    for publication in local.track_publications().into_values() {
        let (sid, source) = (publication.sid(), publication.source());
        if !dead.contains(&sid) {
            continue;
        }
        log::info!("dropping our {source:?} track {sid}: the room no longer lets us publish it");
        if let Err(error) = local.unpublish_track(&sid).await {
            log::warn!("dropping {source:?} failed: {error}");
        }
    }
}

pub(super) async fn unpublish_source(room: &Room, source: TrackSource) {
    let local = room.local_participant();
    for sid in publication_sids(room, source) {
        if let Err(error) = local.unpublish_track(&sid).await {
            log::warn!("unpublishing {source:?} failed: {error}");
        }
    }
}

impl Inner {
    /// Runs a publish into `room`, given up (`None`) once `room` is no longer the call's: in a
    /// room that is gone it can hang for 10 s, and its result is about nothing any more. The next
    /// room's setup publishes what is running.
    pub(super) async fn while_in<T>(
        &self,
        room: &Arc<Room>,
        publish: impl std::future::Future<Output = T>,
    ) -> Option<T> {
        let mut room_changes = self.room_changes.subscribe();
        if !self.is_current(room) {
            return None;
        }
        tokio::select! {
            biased;
            _ = room_changes.changed() => None,
            published = publish => Some(published),
        }
    }

    /// Whether `error` is `room`'s answer, rather than a sign that it is going away: a closing
    /// room is still the engine's until its close is done, and fails every publish. Nor is silence
    /// an answer while a `rejoin` sets the room up: the network can drop again under it, and the
    /// SDK's reconnect, which waits for the publish to give up, hasn't said so yet.
    pub(super) fn refused_by(&self, room: &Arc<Room>, error: &PublishError, rejoin: bool) -> bool {
        !error.room_closed && !(rejoin && error.unanswered()) && self.room_there(room)
    }
}
