//! The engine's own public calls: settings, devices and what a call starts with.

use super::*;

impl LiveKitEngine {
    pub fn new(options: EngineOptions) -> Self {
        // Before any peer connection exists, so their encoder lists include it. A no-op unless
        // SEMAPHORE_OPENH264_PATH is set, and only the first engine of a process tries.
        if options.openh264_from_env {
            crate::openh264::load_from_env();
        }
        let (snapshot, _) = watch::channel(MediaSnapshot::default());
        let wanted = Wanted {
            preset: options.mic_preset,
            openh264: true,
            ..Wanted::default()
        };
        Self {
            inner: Arc::new_cyclic(|me| Inner {
                runtime: MediaRuntime::new(),
                io: options.audio_io,
                processing: Mutex::new(options.processing),
                apm: Mutex::new(None),
                rejoin_policy: options.rejoin,
                device_poll: options.device_poll,
                mixer: Arc::new(Mixer::default()),
                wanted: Mutex::new(wanted),
                room: RwLock::new(None),
                room_changes: watch::channel(0).0,
                abandoned: Mutex::default(),
                next_call: Mutex::default(),
                #[cfg(test)]
                panic_next_connect: AtomicBool::new(false),
                mic_source: Mutex::new(None),
                mic_tx: Mutex::new(None),
                mic_apply: Mutex::default(),
                mic_gate: Arc::new(AtomicBool::new(true)),
                render_latency: Arc::new(AtomicU32::new(0)),
                input_stream: Mutex::new(None),
                output_stream: Mutex::new(None),
                input_lost: Arc::new(AtomicBool::new(false)),
                output_lost: Arc::new(AtomicBool::new(false)),
                reopening: Mutex::new(()),
                reopen_asked: AtomicBool::new(false),
                input_error: Mutex::default(),
                output_error: Mutex::default(),
                audio_tasks: Mutex::default(),
                video_pumps: Mutex::default(),
                video_sink: RwLock::new(None),
                applied_quality: Mutex::default(),
                reception: Mutex::default(),
                local_speaking: Arc::new(AtomicBool::new(false)),
                local_speaking_changed: Arc::new(tokio::sync::Notify::new()),
                ring_config: Arc::new(AtomicU32::new(0)),
                snapshot,
                event_sink: RwLock::new(None),
                token_source: RwLock::new(None),
                session: Mutex::new(None),
                lifecycle: tokio::sync::Mutex::new(()),
                joins: watch::channel(0).0,
                captures_dropped: watch::channel(0).0,
                video_publish: tokio::sync::Mutex::new(()),
                system_audio: Mutex::new(None),
                share_audio_publish: tokio::sync::Mutex::new(()),
                system_audio_dropped: Arc::new(AtomicU64::new(0)),
                video_sources: options.video_sources,
                system_audio_capture: options.system_audio,
                camera: Mutex::new(None),
                camera_lost: Mutex::new(None),
                screen_lost: Mutex::new(None),
                sdk_reconnects: AtomicU64::new(0),
                screen: Mutex::new(None),
                local_ops: tokio::sync::Mutex::new(()),
                lose_room: tokio::sync::Notify::new(),
                network_up: watch::channel(true).0,
                retry_now: tokio::sync::Notify::new(),
                next_capture: AtomicU64::new(1),
                me: me.clone(),
                vad_threshold: Arc::new(AtomicU32::new(0)),
                screen_audio_failed: Mutex::new(None),
                sound_decoder: options.sound_decoder,
                sounds: Mutex::default(),
                soundboard_source: Mutex::new(None),
                soundboard: Mutex::new(None),
                soundboard_ops: tokio::sync::Mutex::new(()),
                soundboard_publish: tokio::sync::Mutex::new(()),
                soundboard_generation: AtomicU64::new(0),
                next_sound: AtomicU64::new(1),
                event_sounds: Mutex::default(),
                last_totals: Mutex::new(None),
                server_muted: AtomicBool::new(false),
                mic_reconcile: Mutex::new(Arc::new(tokio::sync::Mutex::new(()))),
                refused: Mutex::new(Vec::new()),
                fail_republish: Mutex::new(None),
                unanswered_republish: Mutex::new(None),
                mic_losses: AtomicU64::new(0),
                mic_publishes_started: AtomicU64::new(0),
                bitrate_order: Mutex::new(()),
                mic_publishes_in_flight: AtomicU64::new(0),
                fail_mic_publishes: AtomicU64::new(0),
                delay_mic_publish_ms: AtomicU64::new(0),
                test_holds: Mutex::default(),
                #[cfg(test)]
                mic_apply_pause: Mutex::default(),
                input_test: Mutex::new(None),
                camera_test: Mutex::new(None),
                camera_starting: AtomicUsize::new(0),
                mic_asked_muted: AtomicBool::new(false),
                webrtc: Mutex::new(Weak::new()),
                allocator_trims: AtomicU64::new(0),
                pc_had_h264: AtomicBool::new(false),
                screen_codec_mismatch: Mutex::new(None),
                share_bitrate_log: Mutex::default(),
                screen_codec: Mutex::new(None),
                replay: Mutex::default(),
                replay_layer: Mutex::default(),
                replay_taps: Arc::default(),
            }),
        }
    }

    /// Whether LiveKit's WebRTC runtime from our last call is still alive. Never makes one.
    pub fn webrtc_alive(&self) -> bool {
        self.inner.webrtc_alive()
    }

    /// How many times the engine has trimmed the allocator after a call's WebRTC runtime went.
    /// For tests.
    #[doc(hidden)]
    pub fn allocator_trims(&self) -> u64 {
        self.inner.allocator_trims.load(Ordering::Relaxed)
    }

    /// Set this before `connect`. Frames only flow to a track that is also demanded.
    pub fn set_video_sink(&self, sink: Arc<dyn VideoSink>) {
        *self
            .inner
            .video_sink
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(sink);
    }

    /// Told `ViewChanged { Voice }` whenever `snapshot()` would read differently.
    pub fn set_event_sink(&self, sink: Arc<dyn EventSink>) {
        *self
            .inner
            .event_sink
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(sink);
    }

    pub fn set_token_source(&self, source: Arc<dyn TokenSource>) {
        *self
            .inner
            .token_source
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(source);
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        self.inner.snapshot.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<MediaSnapshot> {
        self.inner.snapshot.subscribe()
    }

    /// What call `call`'s mic starts as, given just before its `connect`. It takes effect once the
    /// call it replaces has ended: until then a mute or deafen shuts that call's mic at once, and
    /// nothing opens it.
    pub fn start_with(&self, call: u64, start: MicStart) {
        *lock(&self.inner.next_call) = Some((call, start));
    }

    /// The user's mute. Unmuting is also how a lifted server mute ends here (`set_server_muted`):
    /// as on the web, the user unmutes themselves once the server lets them.
    pub fn set_muted(&self, muted: bool) {
        let _enter = self.inner.runtime.enter_started();
        if let Some((_, next)) = lock(&self.inner.next_call).as_mut() {
            next.muted = muted;
            if !muted {
                next.room_muted = false;
                return;
            }
        }
        let room = self.inner.current_room();
        // Without the right to speak an unmute changes nothing: the mic stays muted, and the lift
        // doesn't open it, as only an unmute after the lift does.
        if !muted && room.as_ref().is_some_and(|room| !mic_permitted(room)) {
            return;
        }
        let unmuting = {
            let mut wanted = lock(&self.inner.wanted);
            let unmuting = wanted.muted && !muted;
            // Deafened, the mic stays shut: this is what undeafening restores.
            if wanted.deafened {
                wanted.muted_before_deafen = muted;
                wanted.muted = true;
            } else {
                wanted.muted = muted;
            }
            wanted.forced_mute = false;
            unmuting
        };
        if unmuting {
            self.inner.server_muted.store(false, Ordering::SeqCst);
        }
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
        // A publish that failed in the background leaves nothing to unmute: try again.
        if !muted
            && let Some(room) = room
            && !has_mic_publication(&room)
        {
            self.inner.reconcile_in_background(&room);
        }
    }

    /// What core knows of a server mute (presence's `isServerMuted`), for when LiveKit's own mute
    /// event isn't seen. On, the mic is muted and stays so whatever else is set; off, it stays
    /// muted until the user unmutes, as on the web.
    pub fn set_server_muted(&self, server_muted: bool) {
        let _enter = self.inner.runtime.enter_started();
        self.inner.apply_server_mute(server_muted);
    }

    /// A call that starts with the room's mute carried over from the one before: as a moderator's
    /// mute, but one the publish lifts in push-to-talk, and presence reapplies if it still stands.
    pub fn set_room_muted(&self) {
        let _enter = self.inner.runtime.enter_started();
        if let Some((_, next)) = lock(&self.inner.next_call).as_mut() {
            next.room_muted = true;
        }
        self.inner.force_mute();
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
    }

    /// Deafening mutes the mic too, and undeafening restores what it was, like the web client.
    pub fn set_deafened(&self, deafened: bool) {
        let _enter = self.inner.runtime.enter_started();
        if let Some((_, next)) = lock(&self.inner.next_call).as_mut() {
            next.deafened = deafened;
            if !deafened {
                return;
            }
        }
        {
            let mut wanted = lock(&self.inner.wanted);
            if wanted.deafened == deafened {
                return;
            }
            wanted.deafened = deafened;
            if deafened {
                wanted.muted_before_deafen = wanted.muted;
                wanted.muted = true;
            } else {
                wanted.muted = wanted.muted_before_deafen;
            }
        }
        self.inner.mixer.set_deafened(deafened);
        self.inner.apply_mic_state();
        self.inner.send_deafen_metadata();
        self.inner.publish_snapshot();
    }

    /// With push-to-talk on, the mic only opens while `set_ptt_pressed(true)` holds. Catching the
    /// key press while the app is in the background is the platform layer's job.
    pub fn set_ptt_mode(&self, enabled: bool) {
        let _enter = self.inner.runtime.enter_started();
        let entered =
            !std::mem::replace(&mut lock(&self.inner.wanted).ptt_mode, enabled) && enabled;
        // A mute the room left on after its lift goes now: the bar's button can't unmute here.
        if entered
            && !self.inner.server_muted.load(Ordering::SeqCst)
            && self
                .inner
                .current_room()
                .is_none_or(|room| mic_permitted(&room))
        {
            self.inner.release_forced_mute();
        }
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
    }

    pub fn set_ptt_pressed(&self, pressed: bool) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).ptt_pressed = pressed;
        self.inner.apply_mic_state();
        self.inner.publish_snapshot();
    }

    /// Whether the push-to-talk key is held, as the mic gate reads it.
    pub fn ptt_pressed(&self) -> bool {
        lock(&self.inner.wanted).ptt_pressed
    }

    /// Voice activity's threshold, 0 to 100 on the web's scale (`audio::vad`): below it the mic
    /// sends nothing. 0, the default, is no gate. Push-to-talk mode ignores it. Remembered across
    /// calls, and a live call follows at once.
    pub fn set_vad_threshold(&self, threshold: u8) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).vad_threshold = threshold.min(100);
        self.inner.apply_mic_state();
    }

    /// 0 to 200, by identity. Survives the person's track ending, and a rejoin.
    pub fn set_participant_volume(&self, identity: &str, percent: u32) {
        self.inner
            .mixer
            .set_volume(identity, percent.min(MAX_VOLUME_PERCENT));
    }

    pub fn participant_volume(&self, identity: &str) -> u32 {
        self.inner.mixer.volume(identity)
    }

    /// 0 to 200, by identity, for the audio of their screen share only: the mic has its own.
    /// Survives the share's track ending, and a rejoin.
    pub fn set_screen_share_volume(&self, identity: &str, percent: u32) {
        self.inner
            .mixer
            .set_screen_share_volume(identity, percent.min(MAX_VOLUME_PERCENT));
    }

    pub fn screen_share_volume(&self, identity: &str) -> u32 {
        self.inner.mixer.screen_share_volume(identity)
    }

    /// The call's channel changed its bitrate. The running mic takes it in place, with no
    /// republish; a call about to connect starts with it.
    pub fn set_channel_bitrate(&self, kbps: Option<u32>) {
        if let Some((_, next)) = lock(&self.inner.next_call).as_mut() {
            next.channel_kbps = kbps;
            return;
        }
        lock(&self.inner.wanted).channel_kbps = kbps;
        let _enter = self.inner.runtime.enter_started();
        if let Some(room) = self.inner.current_room() {
            self.inner.apply_mic_bitrate(&room);
        }
    }

    /// Applies at the next join, like the web setting.
    pub fn set_mic_preset(&self, preset: MicPreset) {
        lock(&self.inner.wanted).preset = preset;
    }

    /// The app's OpenH264 setting: whether Cisco's library may be used to encode H.264 screen
    /// shares. Off means VP8 for a computer with no H.264 encoder of its own, even while the
    /// library stays loaded (it is unloaded only at restart).
    pub fn set_openh264(&self, on: bool) {
        lock(&self.inner.wanted).openh264 = on;
    }

    /// The Video encoder setting: which H.264 encoder a screen share tries first. `None` is
    /// Automatic. Applies to the next share; a rejoin republishes with the same choice.
    pub fn set_video_encoder(&self, choice: Option<String>) {
        lock(&self.inner.wanted).video_encoder = choice;
    }

    /// Takes effect for the mic and playout at once, without dropping the call.
    pub fn set_processing(&self, processing: AudioProcessing) {
        *lock(&self.inner.processing) = processing;
        if self.inner.input_stream_open() {
            let apm = Arc::new(Apm::new(processing));
            *lock(&self.inner.apm) = Some(apm.clone());
            self.inner.mixer.set_apm(Some(apm));
            // The mic's callback holds the module it was opened with.
            self.inner.input_lost.store(true, Ordering::Relaxed);
            self.inner.reopen_now();
        }
    }

    /// Whether this build can capture the system's audio: what decides if the share dialog offers
    /// its "Share audio" switch.
    pub fn can_share_system_audio(&self) -> bool {
        self.inner.system_audio_capture.is_some()
    }

    /// Starts capturing system audio (everything but our own call) and publishes it as the screen
    /// share's audio track, in stereo with no voice processing, as the web client does. During a
    /// call: a rejoin republishes it, and leaving or joining ends it.
    pub fn start_system_audio(&self, capture: &dyn SystemAudioCapture) -> Result<(), String> {
        self.inner.start_system_audio(capture)
    }

    pub fn system_audio_dropped_frames(&self) -> u64 {
        self.inner.system_audio_dropped.load(Ordering::Relaxed)
    }

    /// Stops the capture and unpublishes the track. Nothing is left in the OS audio graph.
    pub fn stop_system_audio(&self) {
        self.inner.stop_system_audio();
    }

    /// The network came or went, or the machine woke (`available`: the network as the host knows
    /// it). While it's down a rejoin waits and spends no attempts; when it's up, one waiting out its
    /// backoff tries at once, as the web's rejoin does on `online` and on wake.
    pub fn connectivity_changed(&self, available: bool) {
        self.inner.network_up.send_replace(available);
        if available {
            // Only a wait in progress: nothing is stored for a later one.
            self.inner.retry_now.notify_waiters();
        }
    }

    /// Cameras for a settings list: unique id and name.
    pub fn cameras(&self) -> Vec<(String, String)> {
        self.inner.video_sources.cameras()
    }

    /// The camera to use from the next `set_camera(true)`; `None` for the first one.
    pub fn select_camera(&self, device: Option<String>) {
        log::debug!(
            "video device changed kind=camera default={}",
            device.is_none()
        );
        lock(&self.inner.wanted).camera_device = device;
    }

    /// What the settings set: devices, processing, push-to-talk mode and the mic preset, as the
    /// engine holds them now. For a settings screen to show, and for rigs to check.
    pub fn choices(&self) -> EngineChoices {
        let wanted = lock(&self.inner.wanted);
        EngineChoices {
            input_device: wanted.input_device.clone(),
            output_device: wanted.output_device.clone(),
            camera_device: wanted.camera_device.clone(),
            ptt_mode: wanted.ptt_mode,
            preset: wanted.preset,
            processing: *lock(&self.inner.processing),
        }
    }

    /// For `start_input_test`: the audio IO, the chosen devices and processing, and whether a
    /// call holds the mic.
    pub(crate) fn input_test_setup(
        &self,
    ) -> (
        Arc<dyn AudioIo>,
        Option<String>,
        Option<String>,
        AudioProcessing,
        bool,
    ) {
        let wanted = lock(&self.inner.wanted);
        (
            self.inner.io.clone(),
            wanted.input_device.clone(),
            wanted.output_device.clone(),
            *lock(&self.inner.processing),
            self.inner.input_stream_open() || self.inner.current_room().is_some(),
        )
    }

    /// Remembers the mic test now running, stopping any older one.
    pub(crate) fn track_input_test(&self, test: &Arc<TestShared>) {
        let older = lock(&self.inner.input_test).replace(Arc::downgrade(test));
        if let Some(older) = older.and_then(|older| older.upgrade()) {
            older.stop();
        }
    }

    /// For `start_camera_test`: this window's video surface, the chosen camera and a capture
    /// source for it. Stops a test already running first, so its camera is free before the next
    /// opens. Fails while the call sends the camera, or when there is no surface to draw on.
    pub(crate) fn camera_test_setup(&self) -> Result<CameraTestSetup, String> {
        if self.inner.call_wants_camera() {
            return Err(CAMERA_IN_USE.into());
        }
        let older = lock(&self.inner.camera_test).take();
        if let Some(older) = older.and_then(|older| older.upgrade()) {
            older.stop();
        }
        let sink = self
            .inner
            .video_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or("this window has no video surface")?;
        let device = lock(&self.inner.wanted).camera_device.clone();
        let source = self.inner.video_sources.camera(device.as_deref())?;
        Ok(CameraTestSetup {
            sink,
            device,
            source,
        })
    }

    /// Remembers the camera test about to open its camera, for a call sending the camera to stop,
    /// unless the call has the camera or is asking for it. Checked and registered under one lock,
    /// which `set_camera` takes after announcing itself, so one of the two always sees the other.
    pub(crate) fn track_camera_test(&self, test: &Arc<CameraTestShared>) -> Result<(), String> {
        let mut current = lock(&self.inner.camera_test);
        if self.inner.call_wants_camera() {
            return Err(CAMERA_IN_USE.into());
        }
        *current = Some(Arc::downgrade(test));
        Ok(())
    }

    /// A `set_camera(true)` is waiting or opening the camera.
    #[cfg(test)]
    pub(crate) fn camera_start_pending(&self) -> bool {
        self.inner.camera_starting.load(Ordering::SeqCst) > 0
    }

    /// Holds the camera and screen operations' turn, so a `set_camera` waits for it.
    #[cfg(test)]
    pub(crate) fn hold_local_ops(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.inner.local_ops.try_lock().expect("local ops free")
    }

    pub fn output_latency_ms(&self) -> u32 {
        self.inner.render_latency.load(Ordering::Relaxed)
    }

    pub fn devices(&self) -> AudioDevices {
        self.inner.io.devices().unwrap_or_default()
    }

    /// `None` follows the system default. Switches a live call over.
    pub fn select_input(&self, device: Option<String>) {
        log::debug!(
            "audio device changed kind=input default={}",
            device.is_none()
        );
        {
            let mut wanted = lock(&self.inner.wanted);
            wanted.input_device = device;
            // A new choice starts afresh: the next poll finds out whether it is plugged in.
            wanted.input_gone = false;
        }
        self.inner.input_lost.store(true, Ordering::Relaxed);
        self.inner.reopen_now();
    }

    pub fn select_output(&self, device: Option<String>) {
        log::debug!(
            "audio device changed kind=output default={}",
            device.is_none()
        );
        {
            let mut wanted = lock(&self.inner.wanted);
            wanted.output_device = device;
            wanted.output_gone = false;
        }
        self.inner.output_lost.store(true, Ordering::Relaxed);
        self.inner.reopen_now();
    }

    /// The video tiles on screen right now. Everything else is paused at the SFU.
    pub fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).demands = demands
            .into_iter()
            .map(|demand| (demand.track_sid.clone(), demand))
            .collect();
        self.inner.apply_reception(false);
    }

    /// The streams the user watches. Stopping a watch stops receiving the stream (and a screen's
    /// audio with it).
    pub fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        let _enter = self.inner.runtime.enter_started();
        lock(&self.inner.wanted).watched = watched;
        self.inner.apply_reception(false);
    }

    /// The remote tracks this engine receives now, by sid: audio playing into the mix and video
    /// being decoded. For tests.
    pub fn receiving(&self) -> Vec<String> {
        let mut sids: Vec<String> = lock(&self.inner.audio_tasks).keys().cloned().collect();
        sids.extend(lock(&self.inner.video_pumps).keys().cloned());
        sids.sort();
        sids
    }
}
