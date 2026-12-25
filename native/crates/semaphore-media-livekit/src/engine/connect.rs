//! Joining and leaving: one call at a time, a newer join or leave superseding an older one.

use super::*;

/// Connects we gave up on that the SDK may still finish. Each joins as us, and LiveKit then throws
/// out whichever session of ours is newer (`DuplicateIdentity`), in that room only.
#[derive(Default)]
pub(super) struct Abandoned {
    /// The rooms of the ones still running.
    pub(super) running: Vec<String>,
    /// The rooms of the finished ones, and when each did.
    ended: Vec<(String, std::time::Instant)>,
}

impl Abandoned {
    fn finish(&mut self, room: &str, now: std::time::Instant) {
        if let Some(index) = self.running.iter().position(|running| running == room) {
            let room = self.running.swap_remove(index);
            self.ended.push((room, now));
        }
    }

    /// Whether a `DuplicateIdentity` in `room` at `now` can be our own doing: one of ours for it is
    /// still running, or finished within `FORGIVE_FOR`. A finished one answers once.
    pub(super) fn forgive(&mut self, room: &str, now: std::time::Instant) -> bool {
        if self.running.iter().any(|running| running == room) {
            return true;
        }
        self.ended
            .retain(|(_, ended)| now.saturating_duration_since(*ended) <= FORGIVE_FOR);
        let ours = self.ended.iter().position(|(ended, _)| ended == room);
        if let Some(index) = ours {
            self.ended.swap_remove(index);
        }
        ours.is_some()
    }
}

/// How long after an abandoned connect ended its eviction can still be found out: a publish into
/// the room it threw us out of takes 10 s to say so.
const FORGIVE_FOR: Duration = Duration::from_secs(20);

/// The room a LiveKit token is for (its `video.room` claim). A token that can't be read stands for
/// itself, and so matches no room.
fn token_room(token: &str) -> String {
    use base64::Engine as _;
    token
        .split('.')
        .nth(1)
        .and_then(|claims| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(claims)
                .ok()
        })
        .and_then(|claims| serde_json::from_slice::<serde_json::Value>(&claims).ok())
        .and_then(|claims| claims["video"]["room"].as_str().map(str::to_owned))
        .unwrap_or_else(|| token.to_owned())
}

/// One `Room::connect`, and whether its caller stopped waiting before it finished.
#[derive(Default)]
struct Connecting {
    room: String,
    done: bool,
    given_up: bool,
}

/// Held by whoever waits for a connect; dropped early, the connect counts as abandoned.
struct Waiting<'a> {
    inner: &'a Inner,
    connecting: Arc<Mutex<Connecting>>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut connecting = lock(&self.connecting);
        if !connecting.done {
            connecting.given_up = true;
            lock(&self.inner.abandoned)
                .running
                .push(connecting.room.clone());
        }
    }
}

/// Held by the connect's own task: however it ends, a panic in the SDK included, it is no longer
/// running.
struct Running {
    inner: Arc<Inner>,
    connecting: Arc<Mutex<Connecting>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut connecting = lock(&self.connecting);
        connecting.done = true;
        if connecting.given_up {
            lock(&self.inner.abandoned).finish(&connecting.room, std::time::Instant::now());
        }
    }
}

/// How long `disconnect` waits for the room to close. Everything local has stopped by then.
const CLOSE_WAIT: Duration = Duration::from_secs(3);

const JOIN_ABANDONED: &str = "the call was left while joining";

/// How often a failed connect is tried again, as the SDK would by itself.
const JOIN_RETRIES: u32 = 3;

/// The server said this token won't do (401 or 403), so another try won't either. The SDK's own
/// rule, read from the error's text: it doesn't export the type to match on.
fn token_refused(error: &livekit::RoomError) -> bool {
    let error = format!("{error:?}");
    error.contains("Client(401") || error.contains("Client(403")
}

fn room_options() -> RoomOptions {
    let mut options = RoomOptions::default();
    // We subscribe by hand (`apply_reception`): mics and the soundboard always; a camera, a screen
    // and the screen's audio only once watched, as the web's `autoSubscribe: false`. Streams are
    // opt-in: joining doesn't download every share in the room.
    options.auto_subscribe = false;
    // Layers nobody asks for aren't encoded, which matters to whoever is on the other end of this.
    options.dynacast = true;
    // Adaptive stream starts video paused and expects sizes from attached elements. We have no
    // elements: `VideoDemand` drives layers and pausing explicitly.
    options.adaptive_stream = false;
    // `connect_room` does the retrying, and stops once nobody waits.
    options.join_retries = 0;
    // Lets libwebrtc's bandwidth probes go above their 5 Mbps default (#1156).
    options.publisher_max_bitrate_bps = Some(publish::PUBLISHER_MAX_BITRATE_BPS);
    options
}

/// A connected room nobody has taken yet: closed if nobody does.
struct Unclaimed(Option<(Room, mpsc::UnboundedReceiver<RoomEvent>)>);

impl Drop for Unclaimed {
    fn drop(&mut self) {
        if let Some((room, _)) = self.0.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = room.close().await;
            });
        }
    }
}

impl Inner {
    /// How far ahead of the speakers the mixer is working right now.
    pub(super) fn current_room(&self) -> Option<Arc<Room>> {
        self.room.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub(super) fn is_current(&self, room: &Arc<Room>) -> bool {
        self.current_room()
            .is_some_and(|current| Arc::ptr_eq(&current, room))
    }

    pub(super) fn set_room(&self, room: Option<Arc<Room>>) {
        if room.is_some() {
            // A connected room holds the runtime, so this finds it rather than making one.
            *lock(&self.webrtc) = Arc::downgrade(&LkRuntime::instance());
            *lock(&self.mic_reconcile) = Arc::new(tokio::sync::Mutex::new(()));
        }
        *self.room.write().unwrap_or_else(|p| p.into_inner()) = room;
        self.room_changes.send_modify(|changes| *changes += 1);
    }

    pub(super) fn next_join(&self) -> u64 {
        let mut number = 0;
        self.joins.send_modify(|latest| {
            *latest += 1;
            number = *latest;
        });
        number
    }

    /// Whether a join or a leave was asked for after number `join`.
    fn superseded(&self, join: u64) -> bool {
        *self.joins.borrow() != join
    }

    async fn until_superseded(&self, join: u64) {
        let mut joins = self.joins.subscribe();
        // The sender is ours, so this only returns once a newer number is there.
        let _ = joins.wait_for(|latest| *latest != join).await;
    }

    /// Makes `wanted` what `call` was asked to start with, if that is still waiting.
    pub(super) fn begin_call(&self, call: u64) {
        // Held until it is applied: a press meanwhile lands on top, not underneath.
        let mut next = lock(&self.next_call);
        let Some((_, start)) = next.take_if(|(starting, _)| *starting == call) else {
            return;
        };
        lock(&self.wanted).begin(start);
        self.mixer.set_deafened(start.deafened);
        if !start.muted {
            self.server_muted.store(false, Ordering::SeqCst);
        }
        self.apply_mic_state();
    }

    /// `call` isn't going to start: nothing is left waiting for it.
    fn drop_start(&self, call: u64) {
        lock(&self.next_call).take_if(|(starting, _)| *starting == call);
    }

    pub(super) async fn join(
        self: Arc<Self>,
        url: String,
        token: String,
        call: u64,
        join: u64,
    ) -> Result<(), CoreError> {
        // The call takes the mic: a settings-page test still running stops first.
        let test = lock(&self.input_test).take();
        if let Some(test) = test.and_then(|test| test.upgrade()) {
            test.stop();
        }
        let _lifecycle = self.lifecycle.lock().await;
        if self.superseded(join) {
            self.drop_start(call);
            return Err(failed(JOIN_ABANDONED));
        }
        // The call this one replaces ends first, and everything it reports on its way out carries
        // its own number: its teardown is never stamped with the call that replaced it. Its room
        // closes in its own time.
        self.end_current(None).await;
        // With no room left, what this call starts with can't open the old one's mic, and the old
        // one's refusal can't drop it.
        self.begin_call(call);
        // Only now does a report say this call: `set_status` writes the number with the status, so
        // no report pairs `call` with what the replaced call left behind.
        log::debug!("voice room connecting call={call}");
        self.set_status(call, VoiceStatus::Connecting, None);
        // Given up on, whatever this got to is ended by the join or leave that superseded it,
        // which is next to hold `lifecycle`.
        let attempts = async {
            let joined = self.connect_call(url.clone(), token.clone(), call).await;
            // A room that connected and then failed to set up may have been thrown out by a
            // connect of ours that we gave up on: once more, then.
            if joined.is_err()
                && let Some(room) = self.current_room()
                && lock(&self.abandoned).forgive(&room.name(), std::time::Instant::now())
            {
                log::info!("join failed with an abandoned connect of ours about: trying once more");
                self.set_room(None);
                self.end_media();
                tokio::spawn(async move {
                    let _ = room.close().await;
                });
                return self.connect_call(url, token, call).await;
            }
            joined
        };
        let joined = tokio::select! {
            biased;
            () = self.until_superseded(join) => return Err(failed(JOIN_ABANDONED)),
            joined = attempts => joined,
        };
        if let Err(error) = joined {
            self.end_current(Some(error.clone())).await;
            return Err(failed(error));
        }
        Ok(())
    }

    /// Connects `call`'s room and sets it up. Under `lifecycle`, and dropped at any wait if the
    /// call is no longer wanted: what it has made by then is where `end_current` finds it.
    async fn connect_call(
        self: &Arc<Self>,
        url: String,
        token: String,
        call: u64,
    ) -> Result<(), String> {
        // libwebrtc reads its encoder list when a peer connection is made: this is what this
        // connection can offer H.264 with, whatever loads later.
        self.pc_had_h264
            .store(h264_encodable_now(), Ordering::Relaxed);
        let (room, events) = match self.connect_room(&url, &token).await {
            Ok(connected) => connected,
            Err(error) => {
                log::debug!("voice room connect failed call={call}");
                return Err(error);
            }
        };
        let room = Arc::new(room);
        log::debug!("voice room connected call={call}");
        // The peer connection factory was made inside Room::connect: whatever
        // its encoder factory recorded belongs in the voice log before it is
        // lost to another share's traffic.
        crate::encoder_log::drain();

        let (mic_tx, mic_rx) = mpsc::channel::<Vec<i16>>(32);
        let source = NativeAudioSource::new(
            // Processing is ours, ahead of this source.
            AudioSourceOptions::default(),
            SAMPLE_RATE,
            1,
            100,
        );
        *lock(&self.mic_source) = Some(source.clone());
        // Ends by itself once the call's audio, and with it every sender, is gone.
        let mic_pump = tokio::spawn(pump_mic(source, mic_rx));
        self.start_audio(mic_tx);
        self.set_room(Some(room.clone()));
        self.setup_room(&room).await?;
        self.set_status(call, VoiceStatus::Connected, None);

        let (leave, leave_rx) = watch::channel(false);
        // Held from before the supervisor starts: a call it ends at once finds the session here.
        let mut session = lock(&self.session);
        let task = tokio::spawn(
            self.clone()
                .supervise(room, events, url, token, call, leave_rx),
        );
        let device_task = tokio::spawn(self.clone().watch_devices());
        let ring_task = tokio::spawn(self.clone().watch_ring());
        *session = Some(Session {
            leave,
            task,
            device_task,
            ring_task,
            mic_pump,
        });
        Ok(())
    }

    /// `Room::connect` on a task of its own: a join or rejoin that gives up on it doesn't wait,
    /// and the room it then makes is closed.
    pub(super) async fn connect_room(
        self: &Arc<Self>,
        url: &str,
        token: &str,
    ) -> Result<(Room, mpsc::UnboundedReceiver<RoomEvent>), String> {
        let (url, token) = (url.to_owned(), token.to_owned());
        let (send, receive) = tokio::sync::oneshot::channel();
        let this = self.clone();
        let waiting = Waiting {
            inner: self,
            connecting: Arc::new(Mutex::new(Connecting {
                room: token_room(&token),
                ..Connecting::default()
            })),
        };
        let connecting = waiting.connecting.clone();
        tokio::spawn(async move {
            let running = Running {
                inner: this.clone(),
                connecting: connecting.clone(),
            };
            #[cfg(test)]
            if this.panic_next_connect.swap(false, Ordering::SeqCst) {
                panic!("the connect panicked (test)");
            }
            // The retries are ours, not the SDK's (`room_options`), to stop once the caller has
            // given up: every one that reaches the server joins as us again.
            let mut retries = 0;
            let connected = loop {
                match Room::connect(&url, &token, room_options()).await {
                    Err(error)
                        if retries < JOIN_RETRIES
                            && !token_refused(&error)
                            && !lock(&connecting).given_up =>
                    {
                        retries += 1;
                        log::warn!(
                            "connecting failed, trying again ({retries}/{JOIN_RETRIES}): {error}"
                        );
                    }
                    connected => break connected,
                }
            };
            let connected = connected
                .map(|connected| Unclaimed(Some(connected)))
                .map_err(|error| error.to_string());
            drop(running);
            this.held(TestPoint::Connected).await;
            // Nobody left to take it: `Unclaimed` closes it.
            let _ = send.send(connected);
        });
        let mut connected = receive.await.map_err(|error| error.to_string())??;
        connected
            .0
            .take()
            .ok_or_else(|| "the room was already closed".to_owned())
    }

    pub(super) async fn leave(self: Arc<Self>, join: u64) {
        let closing = {
            let _lifecycle = self.lifecycle.lock().await;
            // A newer join or leave ends this call itself.
            if self.superseded(join) {
                return;
            }
            self.end_current(None).await
        };
        // The call is over already; this only gives the server a moment to hear so.
        if let Some(closing) = closing
            && tokio::time::timeout(CLOSE_WAIT, closing).await.is_err()
        {
            log::warn!("closing the room takes over {CLOSE_WAIT:?}; it goes on in the background");
        }
    }

    /// Ends whatever is on or half made, under `lifecycle`: whatever it reports on its way out is
    /// stamped with its own call's number. Waits for nothing that can hang; returns the close of
    /// its room, already under way.
    async fn end_current(self: &Arc<Self>, error: Option<String>) -> Option<JoinHandle<()>> {
        // Watches are by person: one from this call must not receive their stream in the next
        // (a move from room to room joins without a leave in between).
        lock(&self.wanted).watched.clear();
        let (call, live) = {
            let snapshot = self.snapshot.borrow();
            (
                snapshot.call,
                snapshot.voice.status != VoiceStatus::Disconnected,
            )
        };
        let session = self.take_session();
        if let Some(session) = session {
            log::debug!("voice room disconnect call={call} reason=left");
            let _ = session.leave.send(true);
            let _ = session.task.await;
        }
        let room = self.current_room();
        self.set_room(None);
        self.end_media();
        let closing = room.map(|room| {
            let this = self.clone();
            tokio::spawn(async move {
                this.held(TestPoint::Close).await;
                let _ = room.close().await;
            })
        });
        if live {
            self.set_status(call, VoiceStatus::Disconnected, error);
            self.release_after(call);
        } else {
            self.publish_snapshot();
        }
        closing
    }

    /// Takes the session, with the tasks that would outlive the call stopped. Its supervisor is
    /// the caller's: to wait for (leaving), or it is the caller (the call ended by itself).
    pub(super) fn take_session(&self) -> Option<Session> {
        let session = lock(&self.session).take()?;
        session.device_task.abort();
        session.ring_task.abort();
        session.mic_pump.abort();
        Some(session)
    }

    /// Stops everything of a call's that captures or plays, however it ended.
    pub(super) fn end_media(&self) {
        self.drop_local_captures();
        *lock(&self.screen_audio_failed) = None;
        *lock(&self.soundboard_source) = None;
        *lock(&self.last_totals) = None;
        self.clear_media();
        self.stop_audio();
        lock(&self.applied_quality).clear();
    }

    /// Publishes our mic and subscribes to what's there. Run for each new `Room`.
    pub(super) async fn setup_room(self: &Arc<Self>, room: &Arc<Room>) -> Result<(), String> {
        self.held(TestPoint::SetUp).await;
        lock(&self.applied_quality).clear();
        // A new room: a new mic publication, which no server has muted yet.
        self.server_muted.store(false, Ordering::SeqCst);
        self.mic_asked_muted.store(false, Ordering::SeqCst);
        // Joining without the right to speak joins and listens; only other failures fail the join.
        self.reconcile_mic(room).await?;
        self.send_deafen_metadata();
        self.apply_mic_state();
        self.settle_share_audio(room, false, true).await;
        let soundboard = lock(&self.soundboard_source).clone();
        if let Some(source) = soundboard
            && let Err(error) = self.ensure_soundboard_track(room, source).await
        {
            log::warn!("republishing the soundboard failed: {error}");
        }
        // A rejoin puts the camera and the screen back.
        for kind in [TrackSource::Camera, TrackSource::Screenshare] {
            let publishing = self.video_publish.lock().await;
            self.republish_video(room, kind, true, &publishing).await;
        }
        self.apply_reception(true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duplicate_identity_is_forgiven_only_with_an_abandoned_connect_of_ours() {
        let now = std::time::Instant::now();
        let mut abandoned = Abandoned::default();
        assert!(!abandoned.forgive("a", now));
        abandoned.running.push("a".into());
        assert!(!abandoned.forgive("b", now), "another room");
        assert!(
            abandoned.forgive("a", now) && abandoned.forgive("a", now),
            "while it runs"
        );
        abandoned.finish("a", now);
        assert!(!abandoned.forgive("b", now), "another room");
        assert!(abandoned.forgive("a", now + FORGIVE_FOR), "soon after it");
        assert!(!abandoned.forgive("a", now + FORGIVE_FOR), "once only");
        abandoned.running.push("a".into());
        abandoned.finish("a", now);
        let later = now + FORGIVE_FOR + Duration::from_secs(1);
        assert!(!abandoned.forgive("a", later), "long after it");
    }

    #[test]
    fn a_tokens_room_is_read_from_its_claims() {
        use base64::Engine as _;
        let claims =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"video":{"room":"a"}}"#);
        assert_eq!(token_room(&format!("h.{claims}.s")), "a");
        assert_eq!(token_room("nonsense"), "nonsense");
    }

    #[test]
    fn a_connect_that_panics_is_not_left_running() {
        let (engine, _reports) = engine();
        engine
            .inner
            .panic_next_connect
            .store(true, Ordering::SeqCst);
        let test_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let joined = test_runtime.block_on(MediaEngine::connect(
            &engine,
            "ws://127.0.0.1:9".into(),
            "t".into(),
            1,
        ));
        assert!(joined.is_err());
        assert_eq!(engine.abandoned_connects_for_test(), 0);
    }

    /// Every call's room caps the publisher's estimator at 100 Mbps, which lifts libwebrtc's
    /// 5 Mbps probe ceiling (#1156); the rest is what the engine always asked for.
    #[test]
    fn room_options_cap_the_publisher_estimator_at_100_mbps() {
        let options = room_options();
        assert_eq!(options.publisher_max_bitrate_bps, Some(100_000_000));
        assert!(!options.auto_subscribe && options.dynacast && !options.adaptive_stream);
        assert_eq!(options.join_retries, 0, "`connect_room` does the retrying");
    }

    /// A session that never calls doesn't start the media runtime's four threads: the settings
    /// the app pushes at sign-in (mute, deafen, push-to-talk, voice activity, volumes, demands)
    /// and a leave with nothing joined all work without it. The first join starts it.
    #[test]
    fn the_media_runtime_starts_at_the_first_join_and_not_before() {
        let (engine, _reports) = engine();
        engine.set_muted(true);
        engine.set_deafened(true);
        engine.set_deafened(false);
        engine.set_server_muted(true);
        engine.set_ptt_mode(true);
        engine.set_ptt_pressed(true);
        engine.set_vad_threshold(40);
        engine.set_participant_volume("priya", 150);
        engine.set_video_demands(Vec::new());
        // The test's own runtime, as core's would be: not the engine's.
        let test_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        test_runtime.block_on(MediaEngine::disconnect(&engine));
        test_runtime.block_on(MediaEngine::stop_screen_share(&engine));
        assert!(
            test_runtime
                .block_on(MediaEngine::diagnostics(&engine))
                .is_none()
        );
        assert!(engine.inner.runtime.started().is_none());
        assert!(engine.snapshot().voice.channel_id.is_none());

        // Nothing answers there; the join fails, but on the runtime it started.
        let joined = test_runtime.block_on(MediaEngine::connect(
            &engine,
            "ws://127.0.0.1:1".into(),
            "token".into(),
            1,
        ));
        assert!(joined.is_err());
        assert!(engine.inner.runtime.started().is_some());
    }

    /// A live call has a session; the next `connect` ends it before it joins.
    async fn call_1_connected(engine: &LiveKitEngine) {
        engine.inner.update_snapshot(|snapshot| {
            snapshot.call = 1;
            snapshot.voice.status = VoiceStatus::Connected;
        });
        // No task listens here: `leave_call` only sends, and ignores whether anyone heard.
        let (leave, _) = watch::channel(false);
        *lock(&engine.inner.session) = Some(Session {
            leave,
            device_task: tokio::spawn(async {}),
            ring_task: tokio::spawn(async {}),
            task: tokio::spawn(async {}),
            mic_pump: tokio::spawn(async {}),
        });
    }

    /// A kick, a deleted room or a rejoin given up ends the call with no one calling
    /// `disconnect`: the session's own tasks stop with it.
    #[tokio::test]
    async fn a_call_that_ends_by_itself_stops_its_session_tasks() {
        let (engine, _reports) = engine();
        engine.inner.update_snapshot(|snapshot| {
            snapshot.call = 1;
            snapshot.voice.status = VoiceStatus::Connected;
        });
        let (leave, _) = watch::channel(false);
        let device_task = tokio::spawn(engine.inner.clone().watch_devices());
        let ring_task = tokio::spawn(engine.inner.clone().watch_ring());
        let mic_pump = tokio::spawn(std::future::pending::<()>());
        let tasks = [
            ("device watcher", device_task.abort_handle()),
            ("ring", ring_task.abort_handle()),
            ("mic pump", mic_pump.abort_handle()),
        ];
        *lock(&engine.inner.session) = Some(Session {
            leave,
            task: tokio::spawn(async {}),
            device_task,
            ring_task,
            mic_pump,
        });

        engine.inner.end_call(1, "removed from the call".into());

        assert!(lock(&engine.inner.session).is_none());
        for (what, task) in tasks {
            let stopped = tokio::time::timeout(Duration::from_secs(5), async {
                while !task.is_finished() {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            assert!(stopped.is_ok(), "the {what} task is still running");
        }
    }

    /// The teardown of the call a move replaces must carry that call's number. Stamped with the
    /// new call's instead, it reaches core as "the new call connected and dropped at once" while
    /// it is still connecting, and the join fails ("the call ended as it started").
    #[tokio::test]
    async fn a_move_tears_the_old_call_down_under_its_own_number() {
        let (engine, reports) = engine();
        call_1_connected(&engine).await;
        assert!(join_2(&engine).await.is_err(), "no server listens there");

        let seen = reports.seen();
        // Call 1's room went, and the report says it was call 1.
        assert!(
            seen.iter()
                .any(|(call, status, _)| *call == 1 && *status == VoiceStatus::Disconnected),
            "{seen:?}"
        );
        // The first report to bear call 2's number is call 2's own connecting.
        let first = seen
            .iter()
            .find(|(call, ..)| *call == 2)
            .unwrap_or_else(|| panic!("no report for call 2: {seen:?}"));
        assert_eq!(first.1, VoiceStatus::Connecting, "{seen:?}");
    }
}
