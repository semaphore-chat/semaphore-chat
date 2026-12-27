//! A call in progress: the room's events, and whether its end ends the call.

use super::*;

/// Returns once the call is being left.
pub(super) async fn asked_to_leave(leave: &mut watch::Receiver<bool>) {
    let _ = leave.wait_for(|left| *left).await;
}

/// Closes a room we're abandoning, then says how `run_room` ends: `Lost` (rejoin), or `Left` if
/// the user hung up meanwhile.
///
/// The close must finish: only its end (`RtcEngine::close`) cancels the SDK's own reconnect, and an
/// SDK reconnect that succeeded later would join a second session as us and throw the rejoined one
/// out (`DuplicateIdentity`, which ends the call). So it runs as its own task, never dropped: a
/// close stuck on a dead connection goes on in the background while the rejoin starts after 10 s,
/// and hanging up isn't held up by it at all.
pub(super) async fn close_lost(room: &Arc<Room>, leave: &mut watch::Receiver<bool>) -> RoomEnd {
    let room = room.clone();
    let closing = tokio::spawn(async move {
        let _ = room.close().await;
    });
    tokio::select! {
        closed = tokio::time::timeout(Duration::from_secs(10), closing) => {
            if closed.is_err() {
                log::warn!("closing the lost room takes over 10 s; it goes on in the background");
            }
            RoomEnd::Lost
        }
        () = asked_to_leave(leave) => RoomEnd::Left,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RoomEnd {
    /// We asked to leave.
    Left,
    /// The network or the server failed: worth rejoining.
    Lost,
    /// Someone decided this: rejoining would fight them.
    Ended(String),
}

/// A kick has to stick, a deleted room is gone, and with a second session for the same user, the
/// two clients would otherwise take turns throwing each other out forever. The web's list exactly
/// (`useVoiceForegroundResync`'s `FINAL_DISCONNECT_REASONS`). Everything else rejoins:
/// `ClientInitiated` here was never ours (our own leave ends the room as `RoomEnd::Left` before
/// any event), and `RoomClosed` is a room that emptied, e.g. when everyone in it lost the
/// server at once: rejoining opens it again. A DM call is the exception
/// ([`EngineInner::ends_the_call`]): joining its empty room starts a new call, which rings.
fn server_meant_it(reason: DisconnectReason) -> bool {
    matches!(
        reason,
        DisconnectReason::DuplicateIdentity
            | DisconnectReason::ParticipantRemoved
            | DisconnectReason::RoomDeleted
    )
}

impl Inner {
    /// Runs until `disconnect`, rejoining across any disconnect we didn't ask for. Every report it
    /// makes is stamped with `call`, the number of the `connect` it serves.
    pub(super) async fn supervise(
        self: Arc<Self>,
        room: Arc<Room>,
        events: mpsc::UnboundedReceiver<RoomEvent>,
        url: String,
        token: String,
        call: u64,
        mut leave: watch::Receiver<bool>,
    ) {
        let mut room = room;
        let mut events = events;
        let mut token = token;
        loop {
            match self
                .run_room(&room, &mut events, &mut token, &mut leave, call)
                .await
            {
                // Whoever asked us to leave closes the room.
                RoomEnd::Left => return,
                RoomEnd::Ended(reason) => {
                    self.end_call(call, reason);
                    return;
                }
                RoomEnd::Lost => {}
            }
            // The room is dead, so everything hanging off it is. Its tasks would only ever wait.
            self.clear_media();
            self.set_room(None);
            self.set_status(call, VoiceStatus::Reconnecting, None);
            let (next_room, next_events) =
                match self.rejoin(&url, &mut token, &mut leave, call).await {
                    Ok(joined) => joined,
                    Err(RejoinEnd::Left) => return,
                    Err(RejoinEnd::GaveUp(reason)) => {
                        if !*leave.borrow() {
                            self.end_call(call, reason);
                        }
                        return;
                    }
                };
            room = next_room;
            events = next_events;
            self.update_snapshot(|snapshot| {
                snapshot.rejoins += 1;
                snapshot.rejoin_attempt = None;
            });
            log::debug!("voice rejoined call={call}");
            self.set_status(call, VoiceStatus::Connected, None);
        }
    }

    /// The call is over and no one here asked for that.
    pub(super) fn end_call(&self, call: u64, reason: String) {
        log::debug!("voice room disconnect call={call} reason=ended");
        self.set_room(None);
        self.end_media();
        self.set_status(call, VoiceStatus::Disconnected, Some(reason));
        self.release_after(call);
        // Last: a leave that got here first waits for this task, so nothing above can land on
        // the call after this one.
        drop(self.take_session());
    }

    async fn run_room(
        self: &Arc<Self>,
        room: &Arc<Room>,
        events: &mut mpsc::UnboundedReceiver<RoomEvent>,
        token: &mut String,
        leave: &mut watch::Receiver<bool>,
        call: u64,
    ) -> RoomEnd {
        self.publish_snapshot();
        // Since when the SDK has been reconnecting, for `RejoinPolicy::stuck_after`.
        let mut reconnecting_since: Option<tokio::time::Instant> = None;
        // The last quality logged per participant: the server resends every participant's
        // quality whenever one changes, and only a change is worth a line.
        let mut last_quality: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let stuck_after = self.rejoin_policy.stuck_after;
        loop {
            let stuck = async {
                match reconnecting_since {
                    Some(since) => tokio::time::sleep_until(since + stuck_after).await,
                    None => std::future::pending().await,
                }
            };
            let event = tokio::select! {
                event = events.recv() => event,
                _ = leave.changed() => return RoomEnd::Left,
                _ = self.lose_room.notified() => {
                    let end = close_lost(room, leave).await;
                    self.held(TestPoint::LostClosed).await;
                    return end;
                }
                _ = stuck => {
                    log::warn!("the SDK has been reconnecting for {stuck_after:?}: rejoining instead");
                    return close_lost(room, leave).await;
                }
            };
            let Some(event) = event else {
                return RoomEnd::Lost;
            };
            match event {
                RoomEvent::LocalTrackPublished {
                    publication,
                    participant,
                    ..
                } => {
                    log::debug!(
                        "track published local=true kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    // A republish after a reconnect, or one under way during a change.
                    if publication.source() == TrackSource::Microphone {
                        self.apply_mic_bitrate(room);
                    }
                }
                RoomEvent::LocalTrackUnpublished {
                    publication,
                    participant,
                } => {
                    log::debug!(
                        "track unpublished local=true kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                }
                RoomEvent::LocalTrackRepublished {
                    publication,
                    participant,
                    ..
                } => {
                    log::debug!(
                        "track republished local=true kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                }
                RoomEvent::TrackPublished {
                    publication,
                    participant,
                } => {
                    log::debug!(
                        "track published kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    self.apply_reception(false);
                }
                RoomEvent::TrackSubscribed {
                    track,
                    publication,
                    participant,
                } => match track {
                    RemoteTrack::Audio(track) => {
                        log::debug!(
                            "track subscribed kind={:?} source={:?} sid={} participant={}",
                            publication.kind(),
                            publication.source(),
                            publication.sid(),
                            participant.identity()
                        );
                        self.start_audio_track(
                            track,
                            publication.sid().to_string(),
                            participant,
                            audio_source_of(&publication.name(), publication.source()),
                        );
                        // One we stopped wanting while it was on its way goes again.
                        self.apply_reception(false);
                    }
                    RemoteTrack::Video(track) => {
                        log::debug!(
                            "track subscribed kind={:?} source={:?} sid={} participant={}",
                            publication.kind(),
                            publication.source(),
                            publication.sid(),
                            participant.identity()
                        );
                        let sid = publication.sid().to_string();
                        let counters = Arc::new(TrackCounters::default());
                        let sink = self
                            .video_sink
                            .read()
                            .unwrap_or_else(|p| p.into_inner())
                            .clone();
                        let task =
                            tokio::spawn(pump_frames(track, sid.clone(), sink, counters.clone()));
                        if let Some(old) = lock(&self.video_pumps).insert(
                            sid.clone(),
                            VideoPump {
                                identity: participant.identity().to_string(),
                                is_screen_share: publication.source() == TrackSource::Screenshare,
                                counters,
                                task,
                            },
                        ) {
                            old.task.abort();
                        }
                        // A layer asked for before the track existed may have been forgotten.
                        lock(&self.applied_quality).remove(&sid);
                        self.apply_reception(false);
                    }
                },
                RoomEvent::TrackUnsubscribed {
                    publication,
                    participant,
                    ..
                } => {
                    log::debug!(
                        "track unsubscribed kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    self.stop_track(&publication.sid().to_string());
                }
                RoomEvent::TrackUnpublished {
                    publication,
                    participant,
                } => {
                    log::debug!(
                        "track unpublished kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    self.stop_track(&publication.sid().to_string());
                }
                // The snapshot below reads each participant's `is_speaking()`. Not the event's
                // list: the server sends only who changed, and the SDK (0.10.1) lists only the
                // active ones among those, so a speaker whose level held steady drops out of it
                // whenever someone else starts or stops.
                RoomEvent::ActiveSpeakersChanged { .. } => {}
                RoomEvent::TrackMuted {
                    participant,
                    publication,
                } => {
                    log::debug!(
                        "track muted kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    if publication.source() == TrackSource::Microphone
                        && matches!(&participant, Participant::Local(_))
                    {
                        self.on_local_mic_mute(publication.is_muted());
                    }
                }
                RoomEvent::TrackUnmuted {
                    participant,
                    publication,
                } => {
                    log::debug!(
                        "track unmuted kind={:?} source={:?} sid={} participant={}",
                        publication.kind(),
                        publication.source(),
                        publication.sid(),
                        participant.identity()
                    );
                    if publication.source() == TrackSource::Microphone
                        && matches!(&participant, Participant::Local(_))
                    {
                        self.on_local_mic_mute(publication.is_muted());
                    }
                }
                RoomEvent::ConnectionStateChanged(state) => {
                    log::debug!("livekit connection state={state:?}");
                }
                RoomEvent::ConnectionQualityChanged {
                    quality,
                    participant,
                } => {
                    let identity = participant.identity().to_string();
                    let quality = format!("{quality:?}");
                    if last_quality.get(&identity) != Some(&quality) {
                        log::debug!("livekit quality participant={identity} quality={quality}");
                        last_quality.insert(identity, quality);
                    }
                }
                RoomEvent::TokenRefreshed { token: fresh } => {
                    log::debug!("livekit token refreshed");
                    *token = fresh;
                }
                RoomEvent::Reconnecting => {
                    log::debug!("livekit reconnecting");
                    reconnecting_since.get_or_insert_with(tokio::time::Instant::now);
                    self.set_status(call, VoiceStatus::Reconnecting, None);
                }
                RoomEvent::Reconnected => {
                    log::debug!("livekit reconnected");
                    self.sdk_reconnects.fetch_add(1, Ordering::SeqCst);
                    reconnecting_since = None;
                    self.set_status(call, VoiceStatus::Connected, None);
                    // The SDK's full reconnect doesn't tell the new server session about tracks we
                    // subscribed to by hand, and every layer choice went with the old one.
                    lock(&self.applied_quality).clear();
                    self.apply_reception(true);
                    // The new server session may have another idea of what we may publish.
                    self.reconcile_in_background(room);
                    self.check_video_in_background(room);
                }
                RoomEvent::ParticipantPermissionChanged {
                    participant,
                    permission,
                } => {
                    if participant.identity() == room.local_participant().identity() {
                        self.own_permission_changed(room, permission.as_ref());
                    }
                }
                RoomEvent::Disconnected { reason } => {
                    log::debug!("livekit room disconnected reason={reason:?}");
                    log::info!("room disconnected: {reason:?}");
                    let our_own = reason == DisconnectReason::DuplicateIdentity
                        && lock(&self.abandoned).forgive(&room.name(), std::time::Instant::now());
                    if our_own {
                        log::info!("thrown out by a connect of ours that we gave up on: rejoining");
                    }
                    return if self.ends_the_call(reason, call) && !our_own {
                        RoomEnd::Ended(format!("{reason:?}"))
                    } else {
                        RoomEnd::Lost
                    };
                }
                _ => {}
            }
            self.publish_snapshot();
        }
    }

    /// Whether `reason` ends the call in progress for good, rather than losing it.
    fn ends_the_call(&self, reason: DisconnectReason, call: u64) -> bool {
        server_meant_it(reason)
            || (reason == DisconnectReason::RoomClosed
                && self
                    .token_source
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_ref()
                    .is_some_and(|source| source.room_close_ends_call(call)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a decision someone made ends the call; a failure rejoins. The web's list exactly.
    #[test]
    fn only_a_kick_a_deleted_room_or_a_second_session_ends_the_call() {
        for reason in [
            DisconnectReason::DuplicateIdentity,
            DisconnectReason::ParticipantRemoved,
            DisconnectReason::RoomDeleted,
        ] {
            assert!(server_meant_it(reason), "{reason:?} ends the call");
        }
        for reason in [
            // Never our own: our leave ends the room before any event.
            DisconnectReason::ClientInitiated,
            // A room everyone dropped out of at once (a server restart): rejoining reopens it.
            DisconnectReason::RoomClosed,
            DisconnectReason::UnknownReason,
            DisconnectReason::ServerShutdown,
            DisconnectReason::SignalClose,
            DisconnectReason::StateMismatch,
            DisconnectReason::JoinFailure,
            DisconnectReason::Migration,
            DisconnectReason::ConnectionTimeout,
            DisconnectReason::MediaFailure,
        ] {
            assert!(!server_meant_it(reason), "{reason:?} rejoins");
        }
    }

    /// A call whose room closing ends it (a DM's), or doesn't (a voice channel's).
    struct RoomClose(bool);

    impl TokenSource for RoomClose {
        fn token(
            &self,
            _call: u64,
        ) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>> {
            Box::pin(async { Ok("token".into()) })
        }

        fn room_close_ends_call(&self, _call: u64) -> bool {
            self.0
        }
    }

    #[test]
    fn a_closed_room_ends_a_dm_call_and_a_channels_is_rejoined() {
        let (engine, _) = engine();
        let closed = DisconnectReason::RoomClosed;
        assert!(
            !engine.inner.ends_the_call(closed, 1),
            "no call to ask about"
        );
        engine.set_token_source(Arc::new(RoomClose(true)));
        assert!(engine.inner.ends_the_call(closed, 1), "a DM call ends");
        assert!(
            !engine
                .inner
                .ends_the_call(DisconnectReason::ServerShutdown, 1),
            "a lost DM call is still rejoined"
        );
        assert!(engine.inner.ends_the_call(DisconnectReason::RoomDeleted, 1));
        engine.set_token_source(Arc::new(RoomClose(false)));
        assert!(
            !engine.inner.ends_the_call(closed, 1),
            "a voice channel rejoins"
        );
    }

    /// The reason strings the engine writes for the endings the server meant are the ones core
    /// sorts (`VoiceEndReason::from_engine_error`).
    #[test]
    fn the_endings_the_server_meant_are_the_ones_core_names() {
        use semaphore_core::model::VoiceEndReason;
        for (reason, sorted) in [
            (
                DisconnectReason::DuplicateIdentity,
                VoiceEndReason::DuplicateIdentity,
            ),
            (
                DisconnectReason::ParticipantRemoved,
                VoiceEndReason::ParticipantRemoved,
            ),
            (DisconnectReason::RoomDeleted, VoiceEndReason::RoomDeleted),
        ] {
            assert!(server_meant_it(reason));
            assert_eq!(
                VoiceEndReason::from_engine_error(&format!("{reason:?}")),
                Some(sorted),
                "{reason:?}"
            );
        }
    }
}
