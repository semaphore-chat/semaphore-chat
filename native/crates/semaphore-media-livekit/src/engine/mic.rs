//! The mic's publication: publishing it, muting it, and what the server's permissions do to it.

use super::*;

/// How long a source may take to give its first frame. A system picker waits for the user.
/// `ring_config`'s push-to-talk bit, above the threshold's byte.
pub(super) const RING_PTT: u32 = 1 << 8;

/// Whether our own ring is the server's speaker detection rather than our mic's level: voice
/// activity with no threshold, where any mic's noise floor is "above silence" and the level alone
/// would keep the ring lit for the whole call. The web does the same (`useSpeakingDetection`).
pub(super) fn ring_follows_server(ptt_mode: bool, vad_threshold: u8) -> bool {
    !ptt_mode && vad_threshold == 0
}

pub(super) async fn pump_mic(source: NativeAudioSource, mut frames: mpsc::Receiver<Vec<i16>>) {
    while let Some(data) = frames.recv().await {
        let frame = AudioFrame {
            data: Cow::Owned(data),
            sample_rate: SAMPLE_RATE,
            num_channels: 1,
            samples_per_channel: FRAME_SAMPLES as u32,
        };
        if let Err(error) = source.capture_frame(&frame).await {
            log::warn!("mic frame refused: {error}");
        }
    }
}

pub(super) fn has_mic_publication(room: &Room) -> bool {
    room.local_participant()
        .track_publications()
        .values()
        .any(|publication| publication.source() == TrackSource::Microphone)
}

pub(super) fn mic_permitted(room: &Room) -> bool {
    may_publish(
        room.local_participant().permission().as_ref(),
        ProtoSource::Microphone,
    )
}

impl Inner {
    /// Makes the room's mic match what it lets us do: no publication where we may not speak
    /// (the SDK keeps a publication the server dropped, and the mic would show open to no one),
    /// one, muted if the mic should be closed, where we may. Dead camera, share and soundboard
    /// publications go too (the soundboard's grant, source `unknown`, goes with the mic's), but
    /// nothing of those restarts by itself.
    ///
    /// A publish the server refuses for lack of permission is no failure: the call goes on
    /// listening. Any other publish failure is.
    pub(super) async fn reconcile_mic(&self, room: &Arc<Room>) -> Result<(), String> {
        let gate = lock(&self.mic_reconcile).clone();
        let _one_at_a_time = gate.lock().await;
        let is_current = || {
            self.current_room()
                .is_some_and(|current| Arc::ptr_eq(&current, room))
        };
        if !is_current() {
            return Ok(());
        }
        let local = room.local_participant();
        let refused = std::mem::take(&mut *lock(&self.refused));
        drop_refused_publications(&local, &refused).await;
        if !mic_permitted(room) {
            self.lose_mic();
            return Ok(());
        }
        let has_mic = has_mic_publication(room);
        let Some(source) = lock(&self.mic_source).clone() else {
            return Ok(());
        };
        if has_mic {
            return Ok(());
        }
        if self
            .fail_mic_publishes
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
        {
            return Err("the mic publish failed (test)".into());
        }
        let losses = self.mic_losses.load(Ordering::SeqCst);
        self.mic_publishes_started.fetch_add(1, Ordering::SeqCst);
        self.mic_publishes_in_flight.fetch_add(1, Ordering::SeqCst);
        let delay = self.delay_mic_publish_ms.swap(0, Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        let track =
            LocalAudioTrack::create_audio_track("microphone", RtcAudioSource::Native(source));
        let (max_bitrate, dtx) = {
            let wanted = lock(&self.wanted);
            (wanted.mic_bitrate(), wanted.preset.encoding().1)
        };
        let published = local
            .publish_track(
                LocalTrack::Audio(track),
                TrackPublishOptions {
                    source: TrackSource::Microphone,
                    audio_encoding: Some(AudioEncoding { max_bitrate }),
                    dtx,
                    red: true,
                    ..Default::default()
                },
            )
            .await;
        self.mic_publishes_in_flight.fetch_sub(1, Ordering::SeqCst);
        // The permission can go while the publish is in flight (it then times out, or lands on
        // a server that has just dropped it): look again.
        let still_ours = is_current();
        // Lost and back during the publish: this track may be dead, and the reconcile of that
        // change, which waits for this one, publishes the next.
        let permitted = mic_permitted(room) && self.mic_losses.load(Ordering::SeqCst) == losses;
        match published {
            Ok(_) if still_ours && permitted => {
                // Muted or not as the mic should be; push-to-talk gets its key back.
                self.release_forced_mute();
                self.apply_mic_state();
                // The channel may have changed it while this published.
                self.apply_mic_bitrate(room);
                Ok(())
            }
            Ok(publication) => {
                if let Err(error) = local.unpublish_track(&publication.sid()).await {
                    log::warn!("taking down the mic published without permission failed: {error}");
                }
                if still_ours {
                    self.lose_mic();
                }
                Ok(())
            }
            Err(error) if still_ours && permitted => Err(error.to_string()),
            Err(error) => {
                log::debug!("the mic wasn't published, we may not speak: {error}");
                if still_ours {
                    self.lose_mic();
                }
                Ok(())
            }
        }
    }

    /// Puts the published mic on the rate it should be at. Its sound is not interrupted.
    pub(super) fn apply_mic_bitrate(&self, room: &Room) {
        let bitrate = lock(&self.wanted).mic_bitrate();
        for publication in room.local_participant().track_publications().values() {
            let asked = publication
                .publish_options()
                .audio_encoding
                .map(|encoding| encoding.max_bitrate);
            if publication.source() == TrackSource::Microphone
                && asked != Some(bitrate)
                && let Err(error) = publication.set_audio_max_bitrate(bitrate)
            {
                // The next join picks it up.
                log::warn!("changing the mic's bitrate failed: {error:?}");
            }
        }
    }

    /// Reconciles from the event loop, which a publish (up to 10 s) must not block.
    pub(super) fn reconcile_in_background(self: &Arc<Self>, room: &Arc<Room>) {
        let (this, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            if let Err(error) = this.reconcile_mic(&room).await {
                log::warn!("publishing the mic failed: {error}");
            }
            this.publish_snapshot();
        });
    }

    /// What the room lets us publish changed. Losing the mic shows at once: the mic is muted
    /// before the (possibly slow) reconcile gets its turn.
    ///
    /// Goes by the event's permission, not the room's latest: the right can be back by now, but
    /// the server has dropped the tracks all the same. The camera and the screen are the exception:
    /// events queue while a rejoin sets the room up, so they are judged by the rights that hold
    /// now, and published anew if the server may have dropped them.
    pub(super) fn own_permission_changed(
        self: &Arc<Self>,
        room: &Arc<Room>,
        permission: Option<&livekit_protocol::ParticipantPermission>,
    ) {
        // First: a publish finishing meanwhile must see the loss.
        let lost = !may_publish(permission, ProtoSource::Microphone);
        if lost {
            self.mic_losses.fetch_add(1, Ordering::SeqCst);
        }
        let local = room.local_participant();
        let mut refused = refused_publications(&local, permission);
        let withdrawn = [TrackSource::Camera, TrackSource::Screenshare]
            .into_iter()
            .filter(|kind| !may_publish_source(permission, *kind));
        let (back, gone): (Vec<_>, Vec<_>) = withdrawn.partition(|kind| may_send(room, *kind));
        // Not the reconcile's to take down: it could take the one published anew.
        let publications = local.track_publications();
        refused.retain(|sid| {
            publications
                .get(sid)
                .is_none_or(|publication| match publication.source() {
                    TrackSource::ScreenshareAudio => !back.contains(&TrackSource::Screenshare),
                    source => !back.contains(&source),
                })
        });
        lock(&self.refused).extend(refused);
        if lost {
            self.lose_mic();
        }
        for kind in back {
            self.publish_anew_in_background(room, kind);
        }
        for kind in gone {
            // The reconcile below takes down its publication.
            self.lose_video(kind, not_allowed(kind));
        }
        self.reconcile_in_background(room);
    }

    /// We may not speak: the mic shows muted and stays so when the right comes back (the user
    /// unmutes), as after a moderator's mute.
    fn lose_mic(&self) {
        self.force_mute();
        self.apply_mic_state();
        self.publish_snapshot();
    }

    /// We may speak again. In push-to-talk the bar's button doesn't unmute, so a `muted` the room
    /// set must not outlive the lift, or the key stays dead; the mic still opens only while the
    /// key is held. Otherwise the user unmutes.
    pub(super) fn release_forced_mute(&self) {
        let mut wanted = lock(&self.wanted);
        // Outside push to talk the mic stays muted, and marked as the room's doing, until the
        // user unmutes.
        if !wanted.forced_mute || !wanted.ptt_mode {
            return;
        }
        wanted.forced_mute = false;
        // Undeafening restores this: it must not leave the key dead.
        wanted.muted_before_deafen = false;
        if !wanted.deafened {
            wanted.muted = false;
        }
    }

    /// Mutes the publication, for the SFU and other people's UIs, and closes the gate in front of
    /// the encoder, so a muted mic's audio isn't even handed to WebRTC.
    ///
    /// While the server has muted us (`server_muted`), the publication is never unmuted here and
    /// the gate stays shut: only the server's own unmute lifts it.
    pub(super) fn apply_mic_state(&self) {
        // The SDK's mute and unmute spawn on the ambient runtime, and callers can be UI threads.
        let _enter = self.runtime.enter_started();
        let _one_at_a_time = lock(&self.mic_apply);
        let server_muted = self.server_muted.load(Ordering::SeqCst);
        let (open, threshold, ring) = {
            let wanted = lock(&self.wanted);
            let threshold = if wanted.ptt_mode {
                0
            } else {
                wanted.vad_threshold
            };
            let ring = u32::from(wanted.vad_threshold) | if wanted.ptt_mode { RING_PTT } else { 0 };
            (wanted.mic_open(), threshold, ring)
        };
        #[cfg(test)]
        {
            let pause = lock(&self.mic_apply_pause).take();
            if let Some(pause) = pause {
                pause();
            }
        }
        self.ring_config.store(ring, Ordering::Relaxed);
        self.mic_gate
            .store(open && !server_muted, Ordering::Relaxed);
        self.vad_threshold
            .store(u32::from(threshold), Ordering::Relaxed);
        let Some(room) = self.current_room() else {
            return;
        };
        let want_muted = !open || server_muted;
        // Recorded first, so `run_room` can tell our changes (and a state we hold, such as during
        // a server mute) from the server's.
        self.mic_asked_muted.store(want_muted, Ordering::SeqCst);
        for publication in room.local_participant().track_publications().values() {
            if publication.source() == TrackSource::Microphone
                && publication.is_muted() != want_muted
            {
                if want_muted {
                    publication.mute();
                } else {
                    publication.unmute();
                }
            }
        }
    }

    /// A mute or unmute of our mic's publication that we didn't ask for is the server's (the
    /// backend's `mutePublishedTrack`): the SDK applies it to the publication and reports it like
    /// ours. So: the publication is muted now but we last asked for it unmuted, or the other way
    /// round. (The SDK reports each of our changes more than once, and a late copy of ours finds
    /// the publication already changed back, so neither is mistaken for the server.) A server mute
    /// while we have it muted anyway isn't seen here; core's presence covers it
    /// (`set_server_muted`). LiveKit refuses a server *unmute* unless `room.enable_remote_unmute`
    /// is set, so usually only the mute is seen.
    pub(super) fn on_local_mic_mute(&self, now_muted: bool) {
        let asked_muted = self.mic_asked_muted.load(Ordering::SeqCst);
        if now_muted == asked_muted {
            return;
        }
        log::info!(
            "the server {} our mic",
            if now_muted { "muted" } else { "unmuted" }
        );
        self.apply_server_mute(now_muted);
    }

    pub(super) fn force_mute(&self) {
        lock(&self.wanted).force_mute();
    }

    /// A server mute mutes the mic as the user's mute does (the web's `setMicrophoneEnabled(false)`)
    /// and holds the publication muted and the gate shut until it's lifted. Lifting it leaves the
    /// mic muted: the user unmutes.
    pub(super) fn apply_server_mute(&self, server_muted: bool) {
        self.server_muted.store(server_muted, Ordering::SeqCst);
        if server_muted {
            self.force_mute();
        } else if self.current_room().is_none_or(|room| mic_permitted(&room)) {
            self.release_forced_mute();
        }
        self.apply_mic_state();
        self.publish_snapshot();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_ring_is_the_servers_word_only_with_no_threshold() {
        // Voice activity with no threshold: the mic's noise floor is always above it.
        assert!(ring_follows_server(false, 0));
        // A threshold, or push to talk (on while held and above it): the mic's own level.
        assert!(!ring_follows_server(false, 1));
        assert!(!ring_follows_server(false, 40));
        assert!(!ring_follows_server(true, 0));
        assert!(!ring_follows_server(true, 40));
    }

    /// A mute lands while another thread, having read the mic as open, is about to apply that:
    /// the mute is what stands.
    #[test]
    fn a_mute_is_not_undone_by_a_run_that_read_an_older_one() {
        use std::sync::mpsc;
        let (engine, _) = engine();
        let (paused_tx, paused) = mpsc::channel();
        let (resume, resume_rx) = mpsc::channel::<()>();
        *lock(&engine.inner.mic_apply_pause) = Some(Box::new(move || {
            let _ = paused_tx.send(());
            let _ = resume_rx.recv();
        }));
        std::thread::scope(|scope| {
            scope.spawn(|| engine.inner.apply_mic_state());
            paused.recv().unwrap();
            let (muted_tx, muted) = mpsc::channel();
            let engine = &engine;
            scope.spawn(move || {
                engine.set_muted(true);
                let _ = muted_tx.send(());
            });
            // The mute either finishes or is waiting its turn behind the paused run.
            let _ = muted.recv_timeout(Duration::from_millis(200));
            resume.send(()).unwrap();
        });
        assert!(!engine.inner.mic_gate.load(Ordering::SeqCst));
    }
}
