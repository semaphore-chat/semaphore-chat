//! A community's soundboard (W4): the list, from fixture sounds every community has. Their files
//! are stored at start, so `GET /api/file/{fileId}` serves their bytes. Managing sounds is W5's.
//! Playing and stopping (#1309) tell the channel, as the backend; everyone here plays events, so
//! the carrier is `event` unless the `sound_carrier` control says `track`. Its rate limits aren't
//! kept: the fake's clock stands still.

use super::{bearer_token, invalid, json_response, typed};
use crate::scenario::{Scenario, entity_uuid};
use crate::{Inner, StoredFile, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use semaphore_wire::types::{
    EntranceSoundDto, PlaySoundboardSoundDto, SetEntranceSoundDto, SoundboardSoundDto,
    SoundboardSoundPlayedPayloadDto, SoundboardSoundPlayedPayloadDtoCarrier,
    StopSoundboardSoundDto,
};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn routes() -> Router<Arc<Inner>> {
    Router::new()
        .route(
            "/api/soundboard/community/{communityId}",
            get(list).post(super::community_admin::create_sound),
        )
        .route(
            "/api/soundboard/community/{communityId}/entrance",
            get(get_entrance).put(set_entrance),
        )
        .route("/api/soundboard/channel/{channelId}/play", post(play))
        .route("/api/soundboard/channel/{channelId}/stop", post(stop))
}

pub(super) fn operation_id(method: &Method, route: &str) -> Option<&'static str> {
    Some(match (method.as_str(), route) {
        ("GET", "/api/soundboard/community/{communityId}") => {
            "SoundboardController_listCommunitySounds"
        }
        ("GET", "/api/soundboard/community/{communityId}/entrance") => {
            "SoundboardController_getEntranceSound"
        }
        ("PUT", "/api/soundboard/community/{communityId}/entrance") => {
            "SoundboardController_setEntranceSound"
        }
        ("POST", "/api/soundboard/channel/{channelId}/play") => "SoundboardController_playSound",
        ("POST", "/api/soundboard/channel/{channelId}/stop") => "SoundboardController_stopSound",
        _ => return None,
    })
}

/// Name, emoji, file name, MIME type and bytes of each fixture sound (1 s of a 440 Hz sine).
/// Name, emoji, file name, MIME type and bytes.
type Sound = (
    &'static str,
    Option<&'static str>,
    &'static str,
    &'static str,
    &'static [u8],
);

const SOUNDS: &[Sound] = &[
    (
        "Airhorn",
        Some("📯"),
        "airhorn.mp3",
        "audio/mpeg",
        include_bytes!("../../fixtures/sound-airhorn.mp3"),
    ),
    (
        "Rimshot",
        Some("🥁"),
        "rimshot.ogg",
        "audio/ogg",
        include_bytes!("../../fixtures/sound-rimshot.ogg"),
    ),
    ("Silence", None, "silence.wav", "audio/wav", SILENCE_WAV),
];

/// 0.1 s of 8 kHz mono 16-bit silence, a whole WAV file.
const SILENCE_WAV: &[u8] = &{
    const DATA: usize = 1600;
    let mut wav = [0u8; 44 + DATA];
    let header: [u8; 44] = [
        b'R', b'I', b'F', b'F', 0x64, 0x06, 0, 0, b'W', b'A', b'V', b'E', b'f', b'm', b't', b' ',
        16, 0, 0, 0, 1, 0, 1, 0, 0x40, 0x1f, 0, 0, 0x80, 0x3e, 0, 0, 2, 0, 16, 0, b'd', b'a', b't',
        b'a', 0x40, 0x06, 0, 0,
    ];
    let mut i = 0;
    while i < 44 {
        wav[i] = header[i];
        i += 1;
    }
    wav
};

/// A community's fixture sounds' ids: the same on every run (`entity_uuid` of the community and
/// the name), so a test can name one.
pub(crate) fn sound_ids(community_id: &str, name: &str) -> (String, String) {
    (
        entity_uuid(&format!("sound:{community_id}:{name}")),
        entity_uuid(&format!("sound-file:{community_id}:{name}")),
    )
}

/// Every community's sounds, sorted by name as `listCommunitySounds` orders them.
fn sounds_of(scenario: &Scenario, community_id: &str) -> Option<Vec<SoundboardSoundDto>> {
    let community = scenario.community(community_id)?;
    Some(
        SOUNDS
            .iter()
            .map(|(name, emoji, _, _, _)| {
                let (id, file_id) = sound_ids(community_id, name);
                SoundboardSoundDto {
                    community_id: community_id.to_owned(),
                    created_at: community.created_at,
                    created_by: None,
                    emoji: emoji.map(str::to_owned),
                    file_id,
                    id,
                    name: (*name).to_owned(),
                }
            })
            .collect(),
    )
}

/// The sounds' files, for the file routes.
pub(crate) fn seed_files(scenario: &Scenario, files: &mut HashMap<String, StoredFile>) {
    for community in &scenario.communities {
        for (name, _, filename, mime, bytes) in SOUNDS {
            let (_, file_id) = sound_ids(&community.id, name);
            files.insert(
                file_id,
                StoredFile {
                    uploaded_by: scenario.me.id.clone(),
                    resource_type: "SOUNDBOARD_SOUND".to_owned(),
                    community_id: Some(community.id.clone()),
                    message_id: None,
                    filename: (*filename).to_owned(),
                    mime_type: (*mime).to_owned(),
                    bytes: bytes.to_vec(),
                    width: None,
                    height: None,
                    thumbnail: None,
                },
            );
        }
    }
}

/// `GET /soundboard/community/{communityId}`: `ParseUUIDPipe` on the id (a scenario's own
/// readable ids pass), then the RBAC guard, which stops a community the user isn't in.
async fn list(State(inner): State<Arc<Inner>>, Path(community_id): Path<String>) -> Response {
    let known = inner.scenario.community(&community_id).is_some();
    if !crate::social::valid_id(&community_id, known) {
        return super::dms::bad_id(&inner, "uuid");
    }
    match sounds_of(&inner.scenario, &community_id) {
        // W5-A: with the sounds added and deleted since.
        Some(sounds) => json_response(
            StatusCode::OK,
            serde_json::to_value(crate::admin::sounds(&inner, &community_id, sounds))
                .expect("sounds serialize"),
        ),
        // The guard's `false`, which Nest answers as its default 403.
        None => inner.error(403, "FORBIDDEN", "Forbidden resource", false),
    }
}

/// W5-A: the community's sounds now, for its create and delete checks.
pub(crate) fn listed(inner: &Inner, community_id: &str) -> Vec<SoundboardSoundDto> {
    let sounds = sounds_of(&inner.scenario, community_id).unwrap_or_default();
    crate::admin::sounds(inner, community_id, sounds)
}

/// `GET /soundboard/community/{communityId}/entrance`: the caller's own choice.
async fn get_entrance(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(community_id): Path<String>,
) -> Response {
    if inner.scenario.community(&community_id).is_none() {
        return inner.error(404, "NOT_FOUND", "Community not found", false);
    }
    let user = inner.user_of(bearer_token(&headers));
    let sounds = listed(&inner, &community_id);
    let stored = lock(&inner.admin)
        .entrance_sounds
        .get(&(community_id.clone(), user))
        .cloned();
    let dto = match stored {
        Some(id) if sounds.iter().any(|sound| sound.id == id) => EntranceSoundDto {
            community_id,
            sound_id: Some(id),
            sound_deleted: false,
        },
        Some(_) => EntranceSoundDto {
            community_id,
            sound_id: None,
            sound_deleted: true,
        },
        None => EntranceSoundDto {
            community_id,
            sound_id: None,
            sound_deleted: false,
        },
    };
    json_response(
        StatusCode::OK,
        serde_json::to_value(dto).expect("dto serializes"),
    )
}

/// `PUT /soundboard/community/{communityId}/entrance`: pick a sound, or clear it with null.
async fn set_entrance(
    State(inner): State<Arc<Inner>>,
    headers: HeaderMap,
    Path(community_id): Path<String>,
    body: Bytes,
) -> Response {
    if inner.scenario.community(&community_id).is_none() {
        return inner.error(404, "NOT_FOUND", "Community not found", false);
    }
    let user = inner.user_of(bearer_token(&headers));
    let Ok(dto) = typed::<SetEntranceSoundDto>(&body) else {
        return inner.error(400, "BAD_REQUEST", "soundId must be a UUID or null", false);
    };
    let dto = match dto.sound_id.map(|id| id.to_string()) {
        Some(sound_id) => {
            if !crate::rbac::allows(&inner, &user, &community_id, "READ_SOUNDBOARD_SOUND") {
                return inner.error(
                    403,
                    "FORBIDDEN",
                    "You cannot use the soundboard in this community",
                    false,
                );
            }
            if !listed(&inner, &community_id)
                .iter()
                .any(|sound| sound.id == sound_id)
            {
                return inner.error(404, "NOT_FOUND", "Soundboard sound not found", false);
            }
            lock(&inner.admin)
                .entrance_sounds
                .insert((community_id.clone(), user.clone()), sound_id.clone());
            EntranceSoundDto {
                community_id,
                sound_id: Some(sound_id),
                sound_deleted: false,
            }
        }
        None => {
            lock(&inner.admin)
                .entrance_sounds
                .remove(&(community_id.clone(), user.clone()));
            EntranceSoundDto {
                community_id,
                sound_id: None,
                sound_deleted: false,
            }
        }
    };
    let payload = serde_json::to_value(dto).expect("dto serializes");
    inner.emit_to_user(&user, "entranceSoundUpdated", payload.clone());
    json_response(StatusCode::OK, payload)
}

/// My listing in the channel's call, if I'm in it.
fn my_presence(inner: &Inner, channel_id: &str) -> Option<semaphore_wire::VoicePresenceUserDto> {
    lock(&inner.data)
        .voice
        .get(channel_id)?
        .iter()
        .find(|user| user.id == inner.scenario.me.id)
        .cloned()
}

/// `SoundboardPlayService.play`: the channel and its community's sound exist, and I'm in the call,
/// not server muted and not deafened.
async fn play(
    State(inner): State<Arc<Inner>>,
    Path(channel_id): Path<String>,
    body: Bytes,
) -> Response {
    let Ok(dto) = typed::<PlaySoundboardSoundDto>(&body) else {
        return invalid("soundId must be a UUID");
    };
    let Some(community_id) = inner
        .scenario
        .channel(&channel_id)
        .map(|channel| channel.community_id.clone())
    else {
        return inner.error(404, "NOT_FOUND", "Voice channel not found", false);
    };
    let sound_id = dto.sound_id.to_string();
    let Some(sound) = listed(&inner, &community_id)
        .into_iter()
        .find(|sound| sound.id == sound_id)
    else {
        return inner.error(404, "NOT_FOUND", "Sound not found", false);
    };
    let Some(presence) = my_presence(&inner, &channel_id) else {
        return inner.error(
            409,
            "SOUNDBOARD_NOT_IN_CALL",
            "You are not in this call",
            false,
        );
    };
    if crate::calls::is_server_muted(&inner, &channel_id, &inner.scenario.me.id) {
        return inner.error(
            403,
            "SOUNDBOARD_SERVER_MUTED",
            "You are server-muted in this channel",
            false,
        );
    }
    if presence.is_deafened {
        return inner.error(
            409,
            "SOUNDBOARD_DEAFENED",
            "You can't play sounds while deafened",
            false,
        );
    }
    let played = SoundboardSoundPlayedPayloadDto {
        carrier: if lock(&inner.calls).track_sounds {
            SoundboardSoundPlayedPayloadDtoCarrier::Track
        } else {
            SoundboardSoundPlayedPayloadDtoCarrier::Event
        },
        play_id: entity_uuid(&format!("play:{}", next_play(&inner))),
        channel_id: channel_id.clone(),
        community_id,
        user_id: inner.scenario.me.id.clone(),
        sound_id: sound.id,
        file_id: sound.file_id,
        name: sound.name,
        emoji: sound.emoji,
        entrance: None,
    };
    let payload = serde_json::to_value(played).expect("a play serializes");
    inner.emit_to_users(
        &crate::admin::audience_of(&inner, &channel_id),
        "soundboardSoundPlayed",
        payload.clone(),
    );
    json_response(StatusCode::CREATED, payload)
}

/// `SoundboardPlayService.stop`: tells the channel, with the caller's own id; nothing from outside
/// the call.
async fn stop(
    State(inner): State<Arc<Inner>>,
    Path(channel_id): Path<String>,
    body: Bytes,
) -> Response {
    let Ok(dto) = typed::<StopSoundboardSoundDto>(&body) else {
        return invalid("playId must be a UUID");
    };
    if my_presence(&inner, &channel_id).is_some() {
        inner.emit_to_users(
            &crate::admin::audience_of(&inner, &channel_id),
            "soundboardSoundStopped",
            serde_json::json!({
                "playId": dto.play_id,
                "channelId": channel_id,
                "userId": inner.scenario.me.id,
            }),
        );
    }
    StatusCode::NO_CONTENT.into_response()
}

fn next_play(inner: &Inner) -> u64 {
    let mut calls = lock(&inner.calls);
    calls.plays += 1;
    calls.plays
}
