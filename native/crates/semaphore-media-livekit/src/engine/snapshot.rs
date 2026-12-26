//! Building the [`MediaSnapshot`] and telling the host it changed.

use super::*;

impl Inner {
    /// Says what `call` is doing, with its number written in the same report: a reader can never
    /// see this call's number on a status the call it replaced left behind.
    pub(super) fn set_status(&self, call: u64, status: VoiceStatus, error: Option<String>) {
        self.update_snapshot(|snapshot| {
            snapshot.call = call;
            snapshot.voice.status = status;
            if status == VoiceStatus::Connected {
                snapshot.last_error = None;
            } else if error.is_some() {
                snapshot.last_error = error;
            }
        });
        self.publish_snapshot();
    }

    pub(super) fn update_snapshot(&self, change: impl FnOnce(&mut MediaSnapshot)) {
        let changed = self.snapshot.send_if_modified(|snapshot| {
            let before = snapshot.clone();
            change(snapshot);
            snapshot.voice.reconnect_attempt = snapshot.rejoin_attempt;
            snapshot.voice.error = snapshot.last_error.clone();
            before != *snapshot
        });
        if changed {
            self.notify_view_changed();
        }
    }

    fn notify_view_changed(&self) {
        if let Some(sink) = self
            .event_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            sink.on_event(CoreEvent::ViewChanged {
                view: ViewKey::Voice,
            });
        }
    }

    /// Rebuilds the view from the room. Cheap enough to do per event, and it can't drift.
    pub(super) fn publish_snapshot(&self) {
        let room = self.current_room();
        let wanted_muted;
        let wanted_deafened;
        let ring_from_server;
        let forced_mute;
        {
            let wanted = lock(&self.wanted);
            wanted_muted = !wanted.mic_open();
            wanted_deafened = wanted.deafened;
            ring_from_server = ring_follows_server(wanted.ptt_mode, wanted.vad_threshold);
            forced_mute = wanted.forced_mute;
        }
        let server_muted = self.server_muted.load(Ordering::SeqCst);
        // With no threshold there is nothing on our side to tell speech from a mic's noise floor,
        // which is always above silence: the ring is the server's word, as everyone else's ring
        // of us is. Otherwise the mic's thread decides, and catches up within 10 ms. Either way a
        // mute shows at once.
        let mic_says_speaking = |room: &Room| {
            if ring_from_server {
                room.local_participant().is_speaking()
            } else {
                self.local_speaking.load(Ordering::Relaxed)
            }
        };
        let local_media = self.local_media(room.as_deref());
        let (own_camera, own_screen) = room
            .as_deref()
            .map(|room| self.local_tracks(room))
            .unwrap_or_default();
        self.update_snapshot(|snapshot| {
            snapshot.voice.muted = wanted_muted;
            snapshot.voice.deafened = wanted_deafened;
            snapshot.voice.local = local_media;
            // A mute the room applied and the user hasn't undone, which push to talk's `muted`
            // doesn't tell apart: core keeps it over a lost call.
            snapshot.voice.server_muted = server_muted || forced_mute;
            let Some(room) = &room else {
                snapshot.voice.participants.clear();
                // A rejoin is still this call, in this channel.
                if snapshot.voice.status != VoiceStatus::Reconnecting {
                    snapshot.voice.channel_id = None;
                }
                snapshot.quality.clear();
                snapshot.local_quality = ConnectionQualityView::Unknown;
                return;
            };
            snapshot.voice.channel_id = Some(room.name());
            let local = room.local_participant();
            let local_identity = local.identity().to_string();
            let local_speaking = mic_says_speaking(room) && !wanted_muted && !server_muted;
            let mut people = vec![ParticipantView {
                identity: local_identity.clone(),
                user: user_view(&local_identity, &local.name()),
                is_self: true,
                speaking: local_speaking,
                muted: wanted_muted,
                deafened: wanted_deafened,
                camera: own_camera,
                screen_share: own_screen,
                screen_share_audio: false,
                quality: quality_view(local.connection_quality()),
                // Presence knows a server mute and core merges it; the engine also sees its own.
                server_muted,
                volume_percent: 100,
                screen_share_volume_percent: 100,
                // Only voice presence says.
                can_moderate: None,
                voice_in_replays: false,
                replay_label: None,
            }];
            snapshot.local_quality = quality_view(local.connection_quality());
            snapshot.quality.clear();
            let mut remote: Vec<ParticipantView> = room
                .remote_participants()
                .values()
                .map(|participant| {
                    let identity = participant.identity().to_string();
                    snapshot.quality.insert(
                        identity.clone(),
                        quality_view(participant.connection_quality()),
                    );
                    remote_view(participant, participant.is_speaking(), identity)
                })
                .collect();
            remote.sort_by(|a, b| a.identity.cmp(&b.identity));
            people.extend(remote);
            snapshot.voice.participants = people;
        });
    }
}
