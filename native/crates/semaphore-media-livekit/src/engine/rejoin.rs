//! Rejoining after the SDK gives up, and publishing the camera and screen again.

use super::*;

/// Why the camera went off by itself, as the Android app words it.
pub(super) const CAMERA_NOT_REPUBLISHED: &str = "the camera was not published again";

pub(super) const SCREEN_NOT_REPUBLISHED: &str = "the screen was not published again";

/// Why a rejoin stopped without a room.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RejoinEnd {
    /// We asked to leave.
    Left,
    /// It's hopeless, and this says why: the call ends.
    GaveUp(String),
}

fn jitter_percent(low: u32, high: u32) -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    low + nanos % (high - low + 1)
}

impl Inner {
    /// Publishes a running camera or screen into `room`, unless it is there already. `rejoin`: as
    /// in `settle_share_audio`.
    pub(super) async fn republish_video(
        &self,
        room: &Arc<Room>,
        kind: TrackSource,
        rejoin: bool,
        _publishing: &tokio::sync::MutexGuard<'_, ()>,
    ) {
        let video = lock(self.slot(kind)).as_mut().map(|video| {
            video.unanswered = false;
            (
                video.id,
                video.track_name(),
                video.source.clone(),
                video.options.clone(),
                video.sid.clone(),
            )
        });
        if let Some((id, name, source, options, sid)) = video {
            // A start that finished after this room was made has published into it already.
            if has_publication(room, kind) {
                return;
            }
            // The old room's sid is gone with it: the preview moves to the new one.
            let old = lock(&sid).take();
            if let Some(old) = old {
                self.notify_track_ended(&old);
            }
            self.held(TestPoint::Republish).await;
            // The right may have gone while we were away: that is the reason to give, and the
            // server would only refuse the publish.
            if !may_send(room, kind) {
                self.lose_video(kind, not_allowed(kind));
                return;
            }
            let failing = lock(&self.fail_republish)
                .take_if(|failing| *failing == kind)
                .is_some();
            let unanswered = lock(&self.unanswered_republish)
                .take_if(|unanswered| *unanswered == kind)
                .is_some();
            let published = if unanswered {
                Err(PublishError {
                    message: UNANSWERED_FOR_TEST.into(),
                    room_closed: false,
                })
            } else if failing {
                Err(PublishError {
                    message: "the publish failed (test)".into(),
                    room_closed: false,
                })
            } else {
                let publish = publish_video(room, name, source, options.clone(), &sid);
                match self.while_in(room, publish).await {
                    Some(published) => published,
                    None => return,
                }
            };
            if published.is_ok() && options.encoder_tap.is_some() {
                self.replay_apply_top_layer();
            }
            // Taken away while it was published: what landed has nothing behind it.
            if lock(self.slot(kind))
                .as_ref()
                .is_none_or(|video| video.id != id)
            {
                if let Ok(publication) = published
                    && let Err(error) = room
                        .local_participant()
                        .unpublish_track(&publication.sid())
                        .await
                {
                    log::warn!("unpublishing {name} failed: {error}");
                }
                return;
            }
            match published {
                Ok(publication) if requested_h264_screenshare(&options) => {
                    // A republished share can land on VP8 too (the H.264 encoder failed to
                    // initialize in the new connection). Core's report still says H.264, so
                    // the log is where this shows.
                    if let Some(track) = publication.track()
                        && let Some(mime) = negotiated_video_codec(&track).await
                        && !mime.eq_ignore_ascii_case("video/h264")
                    {
                        log::error!(
                            "screen share: republished as H.264 but the sender negotiated {mime}; replay cannot copy this share"
                        );
                        if let Some(codec) = lock(&self.screen_codec).as_mut() {
                            codec.codec = ShareVideoCodec::Vp8;
                            codec.reason = Some(ShareVp8Reason::EncoderFailed);
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    log::warn!("republishing {name} failed: {}", error.message);
                    // A room that is gone too: the next one tries again.
                    if rejoin
                        && kind == TrackSource::Screenshare
                        && error.unanswered()
                        && let Some(video) = lock(self.slot(kind)).as_mut()
                    {
                        video.unanswered = true;
                    } else if self.refused_by(room, &error, false) {
                        self.lose_video(
                            kind,
                            if may_send(room, kind) {
                                not_republished(kind)
                            } else {
                                not_allowed(kind)
                            },
                        );
                    }
                }
            }
        }
    }

    /// The server dropped our camera or screen and lets us send one again: publish it anew.
    pub(super) fn publish_anew_in_background(
        self: &Arc<Self>,
        room: &Arc<Room>,
        kind: TrackSource,
    ) {
        let (this, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            {
                // Held throughout: a reconnect's check must not see the gap.
                let publishing = this.video_publish.lock().await;
                if !this.room_there(&room) {
                    return;
                }
                unpublish_source(&room, kind).await;
                this.republish_video(&room, kind, false, &publishing).await;
            }
            if kind == TrackSource::Screenshare {
                this.settle_share_audio(&room, true, false).await;
            }
            this.publish_snapshot();
        });
    }

    /// Joins the room again with backoff, until it works, the user leaves, or it's hopeless.
    pub(super) async fn rejoin(
        self: &Arc<Self>,
        url: &str,
        token: &mut String,
        leave: &mut watch::Receiver<bool>,
        call: u64,
    ) -> Result<(Arc<Room>, mpsc::UnboundedReceiver<RoomEvent>), RejoinEnd> {
        let policy = self.rejoin_policy;
        let mut delay = policy.first_delay;
        let mut failures = 0u32;
        let mut network = self.network_up.subscribe();
        loop {
            if *leave.borrow() {
                return Err(RejoinEnd::Left);
            }
            self.update_snapshot(|snapshot| snapshot.rejoin_attempt = Some(failures + 1));
            log::debug!("voice rejoin attempt={}", failures + 1);
            // Offline: an attempt could only fail, so wait for the network without spending one.
            if !*network.borrow_and_update() {
                log::info!("rejoin: waiting for the network");
                tokio::select! {
                    _ = network.wait_for(|up| *up) => {}
                    _ = leave.changed() => return Err(RejoinEnd::Left),
                }
            }
            let source = self
                .token_source
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            if let Some(source) = &source {
                // A token fetch against a frozen backend can take its whole 30 s read timeout.
                let fetched = tokio::select! {
                    fetched = source.token(call) => fetched,
                    _ = leave.changed() => return Err(RejoinEnd::Left),
                };
                match fetched {
                    Ok(fresh) => *token = fresh,
                    // Core has no call to give a token for: it ended it (access lost, the channel
                    // gone, the session over), so there's nothing to rejoin.
                    Err(CoreError::Unavailable { what }) => {
                        log::warn!("rejoin: no call to rejoin ({what})");
                        return Err(RejoinEnd::GaveUp(format!("not available: {what}")));
                    }
                    Err(error) => log::warn!("rejoin: no fresh token: {error}"),
                }
            }
            // A connect can take its whole timeout, and hanging up mustn't wait for that. The
            // encoder list is read again here: this attempt makes a new peer connection.
            self.pc_had_h264
                .store(h264_encodable_now(), Ordering::Relaxed);
            let attempt = tokio::select! {
                attempt = self.connect_room(url, token) => attempt,
                () = asked_to_leave(leave) => return Err(RejoinEnd::Left),
            };
            let error = match attempt {
                Ok((room, events)) => {
                    let room = Arc::new(room);
                    self.set_room(Some(room.clone()));
                    let set_up = tokio::select! {
                        set_up = self.setup_room(&room) => set_up,
                        () = asked_to_leave(leave) => return Err(RejoinEnd::Left),
                    };
                    match set_up {
                        Ok(()) => return Ok((room, events)),
                        Err(error) => {
                            if let RoomEnd::Left = close_lost(&room, leave).await {
                                return Err(RejoinEnd::Left);
                            }
                            self.set_room(None);
                            error
                        }
                    }
                }
                Err(error) => error,
            };
            failures += 1;
            log::warn!("rejoin attempt {failures} failed: {error}");
            self.update_snapshot(|snapshot| snapshot.last_error = Some(error.clone()));
            if failures >= policy.max_attempts {
                return Err(RejoinEnd::GaveUp(format!(
                    "could not reconnect after {failures} attempts: {error}"
                )));
            }
            // ±20% so a room that lost the same server doesn't come back in step.
            let jitter = f64::from(jitter_percent(80, 120)) / 100.0;
            tokio::select! {
                _ = tokio::time::sleep(delay.mul_f64(jitter)) => {}
                _ = self.retry_now.notified() => log::info!("rejoin: trying now"),
                _ = leave.changed() => return Err(RejoinEnd::Left),
            }
            delay = (delay * 2).min(policy.max_delay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing listens here, so every rejoin attempt fails at once.
    const DEAD: &str = "ws://127.0.0.1:1";

    fn engine_with(policy: RejoinPolicy) -> LiveKitEngine {
        LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(crate::audio::virtual_io::VirtualIo::new()),
            rejoin: policy,
            ..EngineOptions::default()
        })
    }

    fn quick(max_attempts: u32) -> RejoinPolicy {
        RejoinPolicy {
            first_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
            max_attempts,
            ..RejoinPolicy::default()
        }
    }

    /// Runs a rejoin against `DEAD` in the background, as `supervise` would after a lost room.
    fn rejoining(engine: &LiveKitEngine) -> (JoinHandle<RejoinEnd>, watch::Sender<bool>) {
        let inner = engine.inner.clone();
        let (leave, mut leave_rx) = watch::channel(false);
        let task = tokio::spawn(async move {
            let mut token = "token".to_owned();
            match inner.rejoin(DEAD, &mut token, &mut leave_rx, 1).await {
                Ok(_) => panic!("nothing listens there"),
                Err(end) => end,
            }
        });
        (task, leave)
    }

    /// The web gives up after about 4 minutes; so does this, with or without a token source, and
    /// the call ends saying why instead of "Reconnecting" forever.
    #[tokio::test]
    async fn a_rejoin_gives_up_after_its_attempts_and_says_why() {
        let engine = engine_with(quick(3));
        let (task, _leave) = rejoining(&engine);
        let end = tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("gives up in time")
            .unwrap();
        let RejoinEnd::GaveUp(why) = end else {
            panic!("gave up, not left: {end:?}");
        };
        assert!(why.contains("after 3 attempts"), "{why}");
    }

    /// Offline, an attempt could only fail: none is made or counted until the network is back.
    #[tokio::test]
    async fn a_rejoin_waits_for_the_network_without_spending_attempts() {
        let engine = engine_with(quick(2));
        engine.connectivity_changed(false);
        let (task, _leave) = rejoining(&engine);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!task.is_finished(), "still waiting for the network");
        assert_eq!(engine.snapshot().last_error, None, "no attempt was made");
        assert_eq!(engine.snapshot().rejoin_attempt, Some(1));

        engine.connectivity_changed(true);
        let end = tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("tries once the network is back")
            .unwrap();
        assert!(
            matches!(&end, RejoinEnd::GaveUp(why) if why.contains("after 2 attempts")),
            "{end:?}"
        );
    }

    /// The network coming back (or the machine waking) cuts the backoff short.
    #[tokio::test]
    async fn the_network_coming_back_skips_the_rest_of_the_backoff() {
        let engine = engine_with(RejoinPolicy {
            first_delay: Duration::from_secs(120),
            max_delay: Duration::from_secs(120),
            max_attempts: 2,
            ..RejoinPolicy::default()
        });
        let (task, _leave) = rejoining(&engine);
        let started = Instant::now();
        while engine.snapshot().last_error.is_none() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the first attempt never failed"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // Now in a two-minute wait.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!task.is_finished());
        engine.connectivity_changed(true);
        let end = tokio::time::timeout(Duration::from_secs(30), task)
            .await
            .expect("the second attempt ran without waiting out the backoff")
            .unwrap();
        assert!(matches!(end, RejoinEnd::GaveUp(_)), "{end:?}");
    }

    /// Hanging up ends a rejoin at once, even in the middle of a long wait.
    #[tokio::test]
    async fn leaving_ends_a_rejoin_in_its_backoff() {
        let engine = engine_with(RejoinPolicy {
            first_delay: Duration::from_secs(120),
            max_delay: Duration::from_secs(120),
            ..RejoinPolicy::default()
        });
        let (task, leave) = rejoining(&engine);
        let started = Instant::now();
        while engine.snapshot().last_error.is_none() {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "the first attempt never failed"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = leave.send(true);
        let end = tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("left at once")
            .unwrap();
        assert_eq!(end, RejoinEnd::Left);
    }

    struct NoCall;

    impl TokenSource for NoCall {
        fn room_close_ends_call(&self, _call: u64) -> bool {
            false
        }

        fn token(
            &self,
            _call: u64,
        ) -> Pin<Box<dyn Future<Output = Result<String, CoreError>> + Send>> {
            Box::pin(async {
                Err(CoreError::Unavailable {
                    what: "a voice token outside a call".into(),
                })
            })
        }
    }

    /// Core ended the call (access lost, channel gone): the token source says there's no call, and
    /// the rejoin stops without another attempt.
    #[tokio::test]
    async fn a_rejoin_stops_when_core_has_no_call_left() {
        let engine = engine_with(quick(20));
        engine.set_token_source(Arc::new(NoCall));
        let (task, _leave) = rejoining(&engine);
        let end = tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .expect("stops at once")
            .unwrap();
        assert!(
            matches!(&end, RejoinEnd::GaveUp(why) if why.contains("outside a call")),
            "{end:?}"
        );
        assert_eq!(engine.snapshot().last_error, None, "no connect was tried");
    }

    /// A first join has nothing to tear down, but the engine's last word is still a `Disconnected`
    /// from before it. That must not be reported as the new call's.
    #[tokio::test]
    async fn a_first_join_never_inherits_the_disconnected_it_starts_from() {
        let (engine, reports) = engine();
        assert!(join_2(&engine).await.is_err(), "no server listens there");

        let seen = reports.seen();
        let first = seen
            .iter()
            .find(|(call, ..)| *call == 2)
            .unwrap_or_else(|| panic!("no report for call 2: {seen:?}"));
        assert_eq!(first.1, VoiceStatus::Connecting, "{seen:?}");
        assert!(
            !seen.iter().any(|(call, status, error)| *call == 2
                && *status == VoiceStatus::Disconnected
                && error.is_none()),
            "{seen:?}"
        );
    }
}
