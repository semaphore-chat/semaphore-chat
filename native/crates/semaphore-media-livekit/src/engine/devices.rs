//! The sound devices of a call: opening, reopening and following hot-plugs.

use super::*;

/// How many polls in a row a chosen device must be listed before the call goes back to it.
const DEVICE_BACK_POLLS: u8 = 2;

/// What `watch_devices` remembers between polls.
#[derive(Default)]
struct DeviceWatch {
    last: Option<AudioDevices>,
    /// Polls in a row the chosen mic has been listed again since it went.
    input_back: u8,
    output_back: u8,
}

/// What a poll did to the chosen device's standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChoiceChange {
    None,
    /// It was listed and isn't now.
    Gone,
    /// It has been listed again, steadily.
    Back,
}

/// Updates `gone` from this poll's list for the device the user chose (`None`: the default,
/// nothing to track).
fn track_choice(
    chosen: Option<&str>,
    gone: &mut bool,
    back_polls: &mut u8,
    listed: &[crate::audio::AudioDevice],
) -> ChoiceChange {
    let Some(id) = chosen else {
        *gone = false;
        *back_polls = 0;
        return ChoiceChange::None;
    };
    let present = listed.iter().any(|device| device.id == id);
    match (present, *gone) {
        (false, false) => {
            *gone = true;
            *back_polls = 0;
            ChoiceChange::Gone
        }
        (true, true) => {
            *back_polls += 1;
            if *back_polls >= DEVICE_BACK_POLLS {
                *gone = false;
                *back_polls = 0;
                ChoiceChange::Back
            } else {
                ChoiceChange::None
            }
        }
        // Still away: a glitch's return doesn't count.
        (false, true) => {
            *back_polls = 0;
            ChoiceChange::None
        }
        (true, false) => ChoiceChange::None,
    }
}

fn default_of(devices: &[crate::audio::AudioDevice]) -> Option<&str> {
    devices
        .iter()
        .find(|device| device.is_default)
        .map(|device| device.id.as_str())
}

impl Inner {
    pub(super) fn input_stream_open(&self) -> bool {
        lock(&self.input_stream).is_some()
    }

    pub(super) fn start_audio(&self, mic_tx: mpsc::Sender<Vec<i16>>) {
        let processing = *lock(&self.processing);
        let apm = Arc::new(Apm::new(processing));
        *lock(&self.apm) = Some(apm.clone());
        self.mixer.set_apm(Some(apm));
        {
            // A new call starts on the chosen devices, whatever the last call saw go away.
            let mut wanted = lock(&self.wanted);
            wanted.input_gone = false;
            wanted.output_gone = false;
        }
        *lock(&self.mic_tx) = Some(mic_tx.clone());
        self.open_output(&mic_tx);
        self.open_input(mic_tx);
    }

    pub(super) fn stop_audio(&self) {
        let mut call = lock(&self.mic_tx);
        *call = None;
        *lock(&self.input_stream) = None;
        self.local_speaking.store(false, Ordering::Relaxed);
        *lock(&self.output_stream) = None;
        *lock(&self.mic_source) = None;
        // Nothing of this call's is left to try again, or to say.
        self.input_lost.store(false, Ordering::Relaxed);
        self.output_lost.store(false, Ordering::Relaxed);
        *lock(&self.input_error) = None;
        *lock(&self.output_error) = None;
        drop(call);
        self.mixer.set_apm(None);
        *lock(&self.apm) = None;
    }

    fn open_input(&self, mic_tx: mpsc::Sender<Vec<i16>>) {
        let device = {
            let wanted = lock(&self.wanted);
            wanted.input_device.clone().filter(|_| !wanted.input_gone)
        };
        // A retry of a stream that is already failing says nothing new.
        let retry = lock(&self.input_error).is_some();
        if !retry {
            log::debug!("audio device pick kind=input default={}", device.is_none());
        }
        let open = |device: Option<&str>| {
            let mic_tx = mic_tx.clone();
            let gate = self.mic_gate.clone();
            let apm = lock(&self.apm).clone();
            let render_latency = self.render_latency.clone();
            let lost = self.input_lost.clone();
            let on_error: ErrorCallback = Arc::new(move |error| {
                log::warn!("mic stream lost: {error}");
                lost.store(true, Ordering::Relaxed);
            });
            let mut chunker = Chunker::new();
            let threshold = self.vad_threshold.clone();
            let mut level = VoiceLevel::default();
            let mut vad = VadGate::default();
            let ring_config = self.ring_config.clone();
            let mut ring = SpeakingIndicator::default();
            let speaking = self.local_speaking.clone();
            let speaking_changed = self.local_speaking_changed.clone();
            let replay = self.replay_taps.clone();
            self.io.open_input(
                device,
                Box::new(move |samples, capture_latency| {
                    // Each frame's capture time, while the mic is recorded.
                    let mut recorded_at = replay.mic_start(samples.len(), capture_latency);
                    let delay = capture_latency + render_latency.load(Ordering::Relaxed);
                    chunker.push(samples, |frame| {
                        // Always through the APM, so the echo canceller stays converged during mute.
                        if let Some(apm) = &apm {
                            apm.process_capture(frame, delay);
                        }
                        // The web gates on what it would send, after processing; so does this.
                        let threshold = threshold.load(Ordering::Relaxed) as u8;
                        let level = level.push(frame);
                        let voiced = threshold == 0 || vad.step(level, threshold);
                        let open = gate.load(Ordering::Relaxed);
                        let config = ring_config.load(Ordering::Relaxed);
                        let shown =
                            ring.step(level, open, config & RING_PTT != 0, (config & 0xff) as u8);
                        if speaking.swap(shown, Ordering::Relaxed) != shown {
                            speaking_changed.notify_one();
                        }
                        let at = recorded_at;
                        recorded_at = at.map(|at| at + 10_000);
                        if open && voiced {
                            if let Some(at) = at {
                                replay.mic_sound(frame, at);
                            }
                            // Never block the device thread: a full queue drops 10 ms instead.
                            let _ = mic_tx.try_send(frame.to_vec());
                        }
                    });
                }),
                on_error,
            )
        };
        let mut result = open(device.as_deref());
        if device.is_some() && result.is_err() {
            // The chosen device is listed but won't open (busy, no config): the default.
            {
                // Unless another was picked while this one was opening: that one isn't gone.
                let mut wanted = lock(&self.wanted);
                if wanted.input_device == device {
                    wanted.input_gone = true;
                }
            }
            if !retry {
                log::warn!("chosen mic failed to open, using the default");
            }
            result = open(None);
        }
        self.record_stream(result, &self.input_stream, "microphone", &mic_tx);
    }

    fn open_output(&self, call: &mpsc::Sender<Vec<i16>>) {
        let device = {
            let wanted = lock(&self.wanted);
            wanted.output_device.clone().filter(|_| !wanted.output_gone)
        };
        // A retry of a stream that is already failing says nothing new.
        let retry = lock(&self.output_error).is_some();
        if !retry {
            log::debug!("audio device pick kind=output default={}", device.is_none());
        }
        let open = |device: Option<&str>| {
            let mixer = self.mixer.clone();
            let render_latency = self.render_latency.clone();
            let lost = self.output_lost.clone();
            let on_error: ErrorCallback = Arc::new(move |error| {
                log::warn!("speaker stream lost: {error}");
                lost.store(true, Ordering::Relaxed);
            });
            self.io.open_output(
                device,
                Box::new(move |out, latency| {
                    render_latency.store(latency, Ordering::Relaxed);
                    mixer.render(out);
                }),
                on_error,
            )
        };
        let mut result = open(device.as_deref());
        if device.is_some() && result.is_err() {
            // The chosen device is listed but won't open (busy, no config): the default.
            {
                // Unless another was picked while this one was opening: that one isn't gone.
                let mut wanted = lock(&self.wanted);
                if wanted.output_device == device {
                    wanted.output_gone = true;
                }
            }
            if !retry {
                log::warn!("chosen speakers failed to open, using the default");
            }
            result = open(None);
        }
        self.record_stream(result, &self.output_stream, "speakers", call);
    }

    /// A call with no sound card still shows video and chat, so this reports rather than fails. A
    /// stream that didn't open is marked lost again: the next device poll tries it.
    fn record_stream(
        &self,
        result: Result<AudioStream, String>,
        slot: &Mutex<Option<AudioStream>>,
        what: &str,
        call: &mpsc::Sender<Vec<i16>>,
    ) {
        let (failure, lost) = if std::ptr::eq(slot, &self.input_stream) {
            (&self.input_error, &self.input_lost)
        } else {
            (&self.output_error, &self.output_lost)
        };
        {
            let current = lock(&self.mic_tx);
            // The call ended while the device was opening: neither its stream (dropping it closes
            // it) nor its failure is this call's.
            if !current.as_ref().is_some_and(|tx| tx.same_channel(call)) {
                return;
            }
            match result {
                Ok(stream) => {
                    *lock(slot) = Some(stream);
                    *lock(failure) = None;
                }
                Err(error) => {
                    let error = format!("{what}: {error}");
                    let mut failure = lock(failure);
                    if failure.as_ref() != Some(&error) {
                        log::warn!("couldn't open {error}");
                        *failure = Some(error);
                    }
                    *lock(slot) = None;
                    lost.store(true, Ordering::Relaxed);
                }
            }
        }
        // One field for both: the mic's first, and either's stays while the other opens.
        self.update_snapshot(|snapshot| {
            let input = lock(&self.input_error).clone();
            snapshot.audio_error = input.or_else(|| lock(&self.output_error).clone());
        });
    }

    /// Reopens what the user just changed. Doesn't wait for a run already opening devices: that
    /// run goes round again, so the newest pick is the one that stays.
    pub(super) fn reopen_now(&self) {
        self.reopen_asked.store(true, Ordering::SeqCst);
        self.reopen_lost_streams();
    }

    /// One run at a time. A retry that finds one at work leaves its streams marked lost for the
    /// next poll.
    fn reopen_lost_streams(&self) {
        loop {
            {
                let _one = match self.reopening.try_lock() {
                    Ok(guard) => guard,
                    Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                    Err(TryLockError::WouldBlock) => return,
                };
                self.reopen_asked.store(false, Ordering::SeqCst);
                self.open_lost_streams();
            }
            // Asked while this ran, or just as it let go.
            if !self.reopen_asked.load(Ordering::SeqCst) {
                return;
            }
        }
    }

    fn open_lost_streams(&self) {
        // The call is read for each half: it can have changed while the mic was opening. A flag
        // is used up with no call too: the next one opens both streams itself.
        if self.input_lost.swap(false, Ordering::Relaxed) {
            *lock(&self.input_stream) = None;
            let call = lock(&self.mic_tx).clone();
            if let Some(tx) = call {
                self.open_input(tx);
            }
        }
        if self.output_lost.swap(false, Ordering::Relaxed) {
            let call = lock(&self.mic_tx).clone();
            if let Some(tx) = call {
                *lock(&self.output_stream) = None;
                self.open_output(&tx);
            }
        }
    }

    /// Our own ring flipped on the mic's thread: the view says so. One wake-up may stand for
    /// several flips; the snapshot reads the latest.
    pub(super) async fn watch_ring(self: Arc<Self>) {
        loop {
            self.local_speaking_changed.notified().await;
            self.publish_snapshot();
        }
    }

    /// Hot-plug. Neither cpal nor the SDK has a device-changed event we can trust everywhere, so
    /// this polls: a plugged-in headset shows in the list within `device_poll`, and if the device
    /// in use goes away the call falls back to the system default, and goes back to the chosen
    /// one when it returns (`apply_devices`).
    pub(super) async fn watch_devices(self: Arc<Self>) {
        let mut interval = tokio::time::interval(self.device_poll);
        let mut watch = DeviceWatch::default();
        loop {
            interval.tick().await;
            let io = self.io.clone();
            let Ok(Ok(devices)) = tokio::task::spawn_blocking(move || io.devices()).await else {
                continue;
            };
            self.apply_devices(&mut watch, devices);
        }
    }

    /// One poll's list of devices: what the call does about it.
    ///
    /// - The chosen device is gone: its stream moves to the default at once (the choice is kept).
    /// - The chosen device is back: the stream returns to it once it has been listed on
    ///   `DEVICE_BACK_POLLS` polls in a row, so a headset that drops in and out doesn't restart
    ///   the stream each time. Only the chosen device's return matters: another device coming
    ///   and going touches nothing.
    /// - The system default moved: a stream on "the default" (chosen, or fallen back to) moves
    ///   with it.
    fn apply_devices(&self, watch: &mut DeviceWatch, devices: AudioDevices) {
        let default_changed = watch.last.as_ref().is_some_and(|previous| {
            default_of(&previous.inputs) != default_of(&devices.inputs)
                || default_of(&previous.outputs) != default_of(&devices.outputs)
        });
        {
            let mut wanted = lock(&self.wanted);
            let wanted = &mut *wanted;
            let input = track_choice(
                wanted.input_device.as_deref(),
                &mut wanted.input_gone,
                &mut watch.input_back,
                &devices.inputs,
            );
            let output = track_choice(
                wanted.output_device.as_deref(),
                &mut wanted.output_gone,
                &mut watch.output_back,
                &devices.outputs,
            );
            if input != ChoiceChange::None {
                log::info!("the chosen mic is {input:?}");
                self.input_lost.store(true, Ordering::Relaxed);
            }
            if output != ChoiceChange::None {
                log::info!("the chosen speakers are {output:?}");
                self.output_lost.store(true, Ordering::Relaxed);
            }
            if default_changed {
                log::debug!("audio default device changed");
                // A stream on "the default" must move when the default does.
                if wanted.input_device.is_none() || wanted.input_gone {
                    self.input_lost.store(true, Ordering::Relaxed);
                }
                if wanted.output_device.is_none() || wanted.output_gone {
                    self.output_lost.store(true, Ordering::Relaxed);
                }
            }
        }
        if watch.last.as_ref() != Some(&devices) {
            self.update_snapshot(|snapshot| snapshot.devices = devices.clone());
            watch.last = Some(devices);
        }
        self.reopen_lost_streams();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_fails_to_open_for_an_earlier_call_leaves_this_calls_alone() {
        let io = crate::audio::virtual_io::VirtualIo::new();
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io.clone()),
            ..EngineOptions::default()
        });
        let inner = &engine.inner;
        let (earlier, _earlier_frames) = mpsc::channel(1);
        let (current, _current_frames) = mpsc::channel(1);
        *lock(&inner.mic_tx) = Some(current.clone());
        for (slot, what) in [
            (&inner.input_stream, "microphone"),
            (&inner.output_stream, "speakers"),
        ] {
            let stream = inner
                .io
                .open_output(None, Box::new(|_, _| {}), Arc::new(|_| {}));
            inner.record_stream(stream, slot, what, &current);
            inner.record_stream(Err("busy".into()), slot, what, &earlier);
            assert!(lock(slot).is_some(), "{what}");
            assert_eq!(engine.snapshot().audio_error, None, "{what}");
            inner.record_stream(Err("busy".into()), slot, what, &current);
            assert!(lock(slot).is_none(), "{what}");
            assert!(engine.snapshot().audio_error.is_some(), "{what}");
            *lock(&inner.input_error) = None;
        }
    }

    /// A sound server still coming back lists a device it can't open yet: each poll tries again,
    /// saying so meanwhile, and the other stream opening doesn't take the message away.
    #[test]
    fn a_stream_that_fails_to_reopen_is_tried_again_at_the_next_poll() {
        let io = crate::audio::virtual_io::VirtualIo::new();
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io.clone()),
            ..EngineOptions::default()
        });
        let mut watch = DeviceWatch::default();
        let mut poll = || {
            let devices = AudioIo::devices(&io).unwrap();
            engine.inner.apply_devices(&mut watch, devices);
        };
        let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
        // Busy as the call starts.
        io.set_open_fails("mic-0", true);
        engine.inner.start_audio(mic_tx);
        let error = || engine.snapshot().audio_error;
        assert!(!engine.inner.input_stream_open());
        assert!(error().is_some_and(|error| error.starts_with("microphone:")));
        poll();
        assert!(error().is_some(), "still busy, still said");
        io.set_open_fails("mic-0", false);
        poll();
        assert!(engine.inner.input_stream_open(), "tried again");
        assert_eq!(error(), None);

        // And the speakers, lost mid-call.
        io.set_open_fails("spk-0", true);
        engine.inner.output_lost.store(true, Ordering::Relaxed);
        poll();
        assert!(error().is_some_and(|error| error.starts_with("speakers:")));
        // A mic reopened meanwhile leaves the speakers' message.
        engine.inner.input_lost.store(true, Ordering::Relaxed);
        poll();
        assert!(error().is_some_and(|error| error.starts_with("speakers:")));
        io.set_open_fails("spk-0", false);
        poll();
        assert_eq!(error(), None);
        assert_eq!(io.opened_outputs().len(), 2);
    }

    // ---- Hot-plug: a chosen device that comes back. ----

    /// A call's audio on a virtual card with a USB headset, polled by hand.
    struct Plugged {
        io: crate::audio::virtual_io::VirtualIo,
        engine: LiveKitEngine,
        watch: DeviceWatch,
        _mic_rx: mpsc::Receiver<Vec<i16>>,
    }

    impl Plugged {
        /// The headset chosen for both mic and speakers, with audio open on it.
        fn chosen() -> Self {
            let io = crate::audio::virtual_io::VirtualIo::new();
            io.plug_in("usb", true);
            io.plug_in("usb", false);
            let engine = LiveKitEngine::new(EngineOptions {
                audio_io: Arc::new(io.clone()),
                ..EngineOptions::default()
            });
            engine.select_input(Some("usb".into()));
            engine.select_output(Some("usb".into()));
            let (tx, rx) = mpsc::channel(8);
            engine.inner.start_audio(tx);
            let mut plugged = Self {
                io,
                engine,
                watch: DeviceWatch::default(),
                _mic_rx: rx,
            };
            plugged.poll();
            plugged
        }

        /// One poll of the device list.
        fn poll(&mut self) {
            let devices = self.io.devices().expect("devices");
            self.engine.inner.apply_devices(&mut self.watch, devices);
        }

        fn mics(&self) -> Vec<Option<String>> {
            self.io.opened_inputs()
        }

        fn speakers(&self) -> Vec<Option<String>> {
            self.io.opened_outputs()
        }
    }

    fn usb() -> Option<String> {
        Some("usb".into())
    }

    /// The headset drops out and comes back mid-call: the call falls back to the default, then
    /// returns to the headset, both mic and speakers. The choice is never lost.
    #[test]
    fn the_chosen_headset_returns_to_the_call_when_it_is_plugged_back_in() {
        let mut call = Plugged::chosen();
        assert_eq!(call.mics(), [usb()]);
        assert_eq!(call.speakers(), [usb()]);

        call.io.unplug("usb");
        call.poll();
        assert_eq!(call.mics(), [usb(), None], "on the default meanwhile");
        assert_eq!(call.speakers(), [usb(), None]);

        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        // Listed once: not yet trusted.
        call.poll();
        assert_eq!(call.mics(), [usb(), None]);
        call.poll();
        assert_eq!(call.mics(), [usb(), None, usb()], "back on the headset");
        assert_eq!(call.speakers(), [usb(), None, usb()]);
        // And steady from here on: more polls open nothing.
        call.poll();
        call.poll();
        assert_eq!(call.mics().len(), 3);
        assert_eq!(call.speakers().len(), 3);
        let choices = call.engine.choices();
        assert_eq!(
            choices.input_device,
            usb(),
            "the choice outlives the unplug"
        );
        assert_eq!(choices.output_device, usb());
    }

    /// A headset that glitches (listed one poll, gone the next) restarts nothing on its way back,
    /// and each sustained absence costs one move to the default, not one per poll.
    #[test]
    fn a_headset_that_comes_and_goes_does_not_restart_the_audio_each_time() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.poll();
        call.poll();
        assert_eq!(call.mics(), [usb(), None], "away for three polls: one move");

        for _ in 0..4 {
            call.io.plug_in("usb", true);
            call.poll();
            call.io.unplug("usb");
            call.poll();
        }
        assert_eq!(
            call.mics(),
            [usb(), None],
            "each glitch was too short to trust"
        );
        assert_eq!(call.speakers().len(), 2);

        // The same list again and again opens nothing either.
        for _ in 0..5 {
            call.poll();
        }
        assert_eq!(call.mics().len(), 2);
    }

    /// The headset returns but won't open (busy): the call goes back to the default, not to
    /// silence.
    #[test]
    fn a_returned_headset_that_will_not_open_leaves_the_call_on_the_default() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        call.io.set_open_fails("usb", true);
        call.poll();
        call.poll();
        assert_eq!(call.mics(), [usb(), None, None], "reopened on the default");
        assert_eq!(call.speakers(), [usb(), None, None]);
        assert!(lock(&call.engine.inner.input_stream).is_some());
        assert!(lock(&call.engine.inner.output_stream).is_some());
    }

    /// A call that starts while the chosen device is present opens it, even if the last call
    /// saw it go away.
    #[test]
    fn a_new_call_starts_on_the_chosen_device_after_the_last_call_lost_it() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.engine.inner.stop_audio();
        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        let (tx, _rx) = mpsc::channel(8);
        call.engine.inner.start_audio(tx);
        assert_eq!(call.mics().last(), Some(&usb()));
        assert_eq!(call.speakers().last(), Some(&usb()));
    }

    /// Another device appearing, or leaving, does nothing for a call that isn't using it.
    #[test]
    fn a_stranger_device_coming_and_going_touches_nothing() {
        let mut call = Plugged::chosen();
        call.io.plug_in("other", true);
        call.poll();
        call.poll();
        call.io.unplug("other");
        call.poll();
        call.poll();
        assert_eq!(call.mics(), [usb()]);
        assert_eq!(call.speakers(), [usb()]);
    }

    /// Someone who picks another device while the first is away keeps it when the first returns.
    #[test]
    fn a_device_picked_meanwhile_is_kept_when_the_first_one_returns() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        call.io.plug_in("desk", true);
        call.poll();
        call.engine.select_input(Some("desk".into()));
        assert_eq!(call.mics(), [usb(), None, Some("desk".into())]);

        call.io.plug_in("usb", true);
        call.io.plug_in("usb", false);
        call.poll();
        call.poll();
        call.poll();
        assert_eq!(
            call.mics(),
            [usb(), None, Some("desk".into())],
            "the first headset's return changes nothing for the mic"
        );
        // The speakers still wanted the headset, and went back to it.
        assert_eq!(call.speakers(), [usb(), None, usb()]);
    }

    /// The default moving still moves a stream that is on the default, whether chosen or fallen
    /// back to.
    #[test]
    fn a_stream_on_the_fallback_follows_the_default() {
        let mut call = Plugged::chosen();
        call.io.unplug("usb");
        call.poll();
        assert_eq!(call.mics(), [usb(), None]);
        call.io.plug_in("dock", true);
        call.io.set_default_input("dock");
        call.poll();
        assert_eq!(
            call.mics(),
            [usb(), None, None],
            "reopened on the new default"
        );
    }

    /// A sound card whose next mic open waits to be let go.
    struct SlowIo {
        io: crate::audio::virtual_io::VirtualIo,
        hold: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    }

    impl AudioIo for SlowIo {
        fn devices(&self) -> Result<AudioDevices, String> {
            self.io.devices()
        }

        fn open_input(
            &self,
            device: Option<&str>,
            on_audio: crate::audio::InputCallback,
            on_error: ErrorCallback,
        ) -> Result<AudioStream, String> {
            let hold = lock(&self.hold).take();
            if let Some((entered, release)) = hold {
                let _ = entered.send(());
                let _ = release.recv();
            }
            self.io.open_input(device, on_audio, on_error)
        }

        fn open_output(
            &self,
            device: Option<&str>,
            on_audio: crate::audio::OutputCallback,
            on_error: ErrorCallback,
        ) -> Result<AudioStream, String> {
            self.io.open_output(device, on_audio, on_error)
        }
    }

    /// The device watcher, or a settings change, reopens the mic as the call ends.
    #[test]
    fn a_mic_that_opens_after_the_call_ended_is_closed_again() {
        use std::sync::mpsc;
        let slow = Arc::new(SlowIo {
            io: crate::audio::virtual_io::VirtualIo::new(),
            hold: Mutex::default(),
        });
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: slow.clone(),
            ..EngineOptions::default()
        });
        let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
        engine.inner.start_audio(mic_tx);
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        *lock(&slow.hold) = Some((entered_tx, release_rx));
        engine.inner.input_lost.store(true, Ordering::Relaxed);
        std::thread::scope(|scope| {
            scope.spawn(|| engine.inner.reopen_lost_streams());
            entered.recv().unwrap();
            // Doesn't wait for the open.
            engine.inner.stop_audio();
            release.send(()).unwrap();
        });
        assert!(!engine.inner.input_stream_open());
        let started = std::time::Instant::now();
        while slow.io.open_streams() > 0 {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "the mic stayed open"
            );
            std::thread::yield_now();
        }
    }

    /// A call on a slow sound card whose mic retry is stuck opening; `meanwhile` runs then.
    fn during_a_mic_retry(engine: &LiveKitEngine, slow: &SlowIo, meanwhile: impl FnOnce()) {
        use std::sync::mpsc;
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        *lock(&slow.hold) = Some((entered_tx, release_rx));
        engine.inner.input_lost.store(true, Ordering::Relaxed);
        std::thread::scope(|scope| {
            scope.spawn(|| engine.inner.reopen_lost_streams());
            entered.recv().unwrap();
            meanwhile();
            release.send(()).unwrap();
        });
    }

    fn slow_engine() -> (LiveKitEngine, Arc<SlowIo>) {
        let slow = Arc::new(SlowIo {
            io: crate::audio::virtual_io::VirtualIo::new(),
            hold: Mutex::default(),
        });
        slow.io.plug_in("mic-1", true);
        slow.io.plug_in("mic-2", true);
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: slow.clone(),
            ..EngineOptions::default()
        });
        (engine, slow)
    }

    /// The last stream opened is the one the call keeps.
    #[test]
    fn a_mic_picked_while_a_retry_is_opening_is_the_one_that_stays() {
        for old_fails in [false, true] {
            let (engine, slow) = slow_engine();
            let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
            engine.inner.start_audio(mic_tx);
            engine.select_input(Some("mic-2".into()));
            during_a_mic_retry(&engine, &slow, || {
                // Doesn't wait for the open in progress.
                engine.select_input(Some("mic-1".into()));
                slow.io.set_open_fails("mic-2", old_fails);
            });
            assert_eq!(
                slow.io.opened_inputs().last(),
                Some(&Some("mic-1".to_owned())),
                "old_fails={old_fails}"
            );
            assert!(!lock(&engine.inner.wanted).input_gone);
            assert!(engine.inner.input_stream_open());
        }
    }

    /// A retry of a call that ended must not use up the next call's lost speakers.
    #[test]
    fn a_retry_outliving_its_call_leaves_the_next_calls_speakers_to_be_opened() {
        let (engine, slow) = slow_engine();
        let (mic_tx, _mic_rx) = tokio::sync::mpsc::channel(1);
        engine.inner.start_audio(mic_tx);
        let (next_tx, _next_rx) = tokio::sync::mpsc::channel(1);
        during_a_mic_retry(&engine, &slow, || {
            engine.inner.stop_audio();
            slow.io.set_open_fails("spk-0", true);
            engine.inner.start_audio(next_tx);
            slow.io.set_open_fails("spk-0", false);
        });
        assert!(lock(&engine.inner.output_stream).is_some());
    }
}
