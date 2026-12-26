//! Other people's tracks: subscribing, playing and drawing them.

use super::*;
use crate::replay::PersonTap;

pub(super) struct VideoPump {
    pub(super) identity: String,
    pub(super) is_screen_share: bool,
    pub(super) counters: Arc<TrackCounters>,
    pub(super) task: JoinHandle<()>,
}

pub(super) fn user_view(identity: &str, name: &str) -> UserView {
    UserView {
        id: identity.to_owned(),
        username: identity.to_owned(),
        display_name: (!name.is_empty()).then(|| name.to_owned()),
        avatar_file_id: None,
    }
}

fn remote_source(source: TrackSource) -> RemoteSource {
    match source {
        TrackSource::Microphone => RemoteSource::Microphone,
        TrackSource::Camera => RemoteSource::Camera,
        TrackSource::Screenshare => RemoteSource::ScreenShare,
        TrackSource::ScreenshareAudio => RemoteSource::ScreenShareAudio,
        TrackSource::Unknown => RemoteSource::Unknown,
    }
}

/// The mixer's gains: a person's mic, the audio of their screen share, and their `soundboard`
/// track (which the soundboard's volume and mute apply to). A track with no source plays as the
/// mic (nobody sets its volume).
pub(super) fn audio_source_of(name: &str, source: TrackSource) -> AudioSource {
    if name == soundboard::TRACK_NAME {
        return AudioSource::Soundboard;
    }
    match source {
        TrackSource::ScreenshareAudio => AudioSource::ScreenShare,
        _ => AudioSource::Microphone,
    }
}

pub(super) fn remote_view(
    participant: &RemoteParticipant,
    speaking: bool,
    identity: String,
) -> ParticipantView {
    let mut mic_live = false;
    let mut camera = None;
    let mut screen_share = None;
    let mut screen_share_audio = false;
    for (sid, publication) in participant.track_publications() {
        let TrackDimension(width, height) = publication.dimension();
        let video = || VideoTrackView {
            track_sid: sid.to_string(),
            width,
            height,
        };
        match publication.source() {
            TrackSource::Microphone => mic_live = !publication.is_muted(),
            TrackSource::Camera if !publication.is_muted() => camera = Some(video()),
            TrackSource::Screenshare if !publication.is_muted() => screen_share = Some(video()),
            TrackSource::ScreenshareAudio if !publication.is_muted() => screen_share_audio = true,
            _ => {}
        }
    }
    let deafened = serde_json::from_str::<serde_json::Value>(&participant.metadata())
        .ok()
        .and_then(|metadata| metadata.get("isDeafened")?.as_bool())
        .unwrap_or(false);
    ParticipantView {
        user: user_view(&identity, &participant.name()),
        identity,
        is_self: false,
        speaking,
        muted: !mic_live,
        deafened,
        camera,
        screen_share,
        screen_share_audio,
        quality: quality_view(participant.connection_quality()),
        server_muted: false,
        volume_percent: 100,
        screen_share_volume_percent: 100,
        // Only voice presence says.
        can_moderate: None,
        voice_in_replays: false,
        replay_label: None,
    }
}

async fn pump_track_audio(track: RemoteAudioTrack, mut input: MixerInput, replay: PersonTap) {
    let mut stream = NativeAudioStream::new(track.rtc_track(), SAMPLE_RATE as i32, 1);
    while let Some(frame) = stream.next().await {
        input.push(&frame.data);
        replay.frame(&frame.data);
    }
}

impl Inner {
    pub(super) fn start_audio_track(
        &self,
        track: RemoteAudioTrack,
        sid: String,
        participant: RemoteParticipant,
        source: AudioSource,
    ) {
        let identity = participant.identity().to_string();
        let input = self.mixer.add_input(&sid, &identity, source);
        let replay = PersonTap {
            taps: self.replay_taps.clone(),
            mixer: self.mixer.clone(),
            identity,
            sid: Arc::from(sid.as_str()),
            source,
        };
        let task = tokio::spawn(pump_track_audio(track, input, replay));
        if let Some(old) = lock(&self.audio_tasks).insert(sid, task) {
            old.abort();
        }
    }

    pub(super) fn stop_track(&self, sid: &str) {
        self.mixer.remove_input(sid);
        if let Some(task) = lock(&self.audio_tasks).remove(sid) {
            task.abort();
        }
        if let Some(pump) = lock(&self.video_pumps).remove(sid) {
            pump.task.abort();
            self.notify_track_ended(sid);
        }
        lock(&self.applied_quality).remove(sid);
    }

    pub(super) fn notify_track_ended(&self, sid: &str) {
        if let Some(sink) = self
            .video_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            sink.on_track_ended(sid);
        }
    }

    /// Everything tied to the room's tracks, but not the devices or what the user wants.
    pub(super) fn clear_media(&self) {
        // A sound playing goes with the room it played into, and one starting doesn't start.
        self.cancel_soundboard();
        self.cancel_event_sounds();
        self.mixer.clear_inputs();
        for (_, task) in lock(&self.audio_tasks).drain() {
            task.abort();
        }
        let pumps: Vec<_> = lock(&self.video_pumps).drain().collect();
        for (sid, pump) in pumps {
            pump.task.abort();
            self.notify_track_ended(&sid);
        }
    }

    /// `{ isDeafened }` in the participant metadata is what the web client's tiles read.
    pub(super) fn send_deafen_metadata(&self) {
        let Some(room) = self.current_room() else {
            return;
        };
        let deafened = lock(&self.wanted).deafened;
        let local = room.local_participant();
        let mut metadata: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&local.metadata()).unwrap_or_default();
        metadata.insert("isDeafened".into(), deafened.into());
        let text = serde_json::Value::Object(metadata).to_string();
        self.runtime.handle().spawn(async move {
            if let Err(error) = local.set_metadata(text).await {
                // Tokens without `canUpdateOwnMetadata` land here. Only other people's badges suffer.
                log::warn!("couldn't publish deafen state: {error}");
            }
        });
    }

    /// Subscribes, pauses and unsubscribes by `semaphore_core::reception`: every mic and the
    /// soundboard; a camera, a screen and the screen's audio only while watched, video flowing only
    /// while a tile shows it. `resubscribe`: a new room or a full reconnect, after which the server
    /// knows nothing of what we subscribed to by hand, so everything wanted is asked for again.
    pub(super) fn apply_reception(&self, resubscribe: bool) {
        let _one_at_a_time = lock(&self.reception);
        let Some(room) = self.current_room() else {
            return;
        };
        let (demands, watched) = {
            let wanted = lock(&self.wanted);
            (wanted.demands.clone(), wanted.watched.clone())
        };
        let publications: Vec<(String, RemoteTrackPublication)> = room
            .remote_participants()
            .values()
            .flat_map(|participant| {
                let identity = participant.identity().to_string();
                participant
                    .track_publications()
                    .into_values()
                    .map(move |publication| (identity.clone(), publication))
            })
            .collect();
        let tracks: Vec<RemoteTrackInfo> = publications
            .iter()
            .map(|(identity, publication)| RemoteTrackInfo {
                identity: identity.clone(),
                track_sid: publication.sid().to_string(),
                name: publication.name(),
                source: remote_source(publication.source()),
                video: publication.kind() == TrackKind::Video,
            })
            .collect();
        let shown: Vec<VideoDemand> = demands.values().cloned().collect();
        let answers = reception(&tracks, &watched, &shown);
        let mut stop = Vec::new();
        let mut applied = lock(&self.applied_quality);
        for ((_, publication), answer) in publications.iter().zip(answers) {
            let sid = publication.sid().to_string();
            let video = publication.kind() == TrackKind::Video;
            match answer {
                Reception::Receive => {
                    if resubscribe || !publication.is_desired() {
                        publication.set_subscribed(true);
                    }
                    let Some(demand) = demands.get(&sid).filter(|_| video) else {
                        continue;
                    };
                    if publication.is_subscribed() && !publication.is_enabled() {
                        publication.set_enabled(true);
                        // SDK: re-enabling sends the track's full dimensions, which resets the
                        // SFU to the top layer, so the choice below must go out again after it.
                        applied.remove(&sid);
                    }
                    if !publication.simulcasted() {
                        continue;
                    }
                    let TrackDimension(width, height) = publication.dimension();
                    let quality = layer_for(
                        width,
                        height,
                        demand.width_px,
                        demand.height_px,
                        demand.focused,
                    );
                    if applied.get(&sid) != Some(&quality) {
                        publication.set_video_quality(quality);
                        applied.insert(sid, quality);
                    }
                }
                Reception::Pause => {
                    // Pause rather than unsubscribe: a watched tile flaps as a strip scrolls, and
                    // resuming is one signal message, against a renegotiation.
                    if publication.is_subscribed() && publication.is_enabled() {
                        publication.set_enabled(false);
                    } else if resubscribe && publication.is_desired() {
                        publication.set_subscribed(true);
                    }
                    applied.remove(&sid);
                }
                Reception::Drop => {
                    if publication.is_desired() || publication.is_subscribed() {
                        publication.set_subscribed(false);
                    }
                    applied.remove(&sid);
                    stop.push(sid);
                }
            }
        }
        drop(applied);
        for sid in stop {
            let receiving = lock(&self.audio_tasks).contains_key(&sid)
                || lock(&self.video_pumps).contains_key(&sid);
            if receiving {
                self.stop_track(&sid);
            }
        }
    }
}
