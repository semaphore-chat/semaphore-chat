//! The screen share's system audio.

use super::*;

pub(super) struct SystemAudioShare {
    /// Which share this is, so a publish that fails late stops no later share.
    id: u64,
    source: NativeAudioSource,
    /// Its publication's sid in the current room, for the replay buffer.
    pub(super) sid: Arc<Mutex<Option<String>>>,
    _capture: AudioStream,
    pub(super) pump: JoinHandle<()>,
}

/// 50 ms: enough to ride out one late capture quantum, and libwebrtc sends silence when it runs dry.
const SYSTEM_AUDIO_QUEUE_MS: u32 = 50;

async fn pump_system_audio(source: NativeAudioSource, mut frames: mpsc::Receiver<Vec<i16>>) {
    while let Some(data) = frames.recv().await {
        let frame = AudioFrame {
            data: Cow::Owned(data),
            sample_rate: SAMPLE_RATE,
            num_channels: SYSTEM_AUDIO_CHANNELS as u32,
            samples_per_channel: (STEREO_FRAME_SAMPLES / SYSTEM_AUDIO_CHANNELS) as u32,
        };
        if let Err(error) = source.capture_frame(&frame).await {
            log::warn!("system audio frame refused: {error}");
        }
    }
}

/// The web client's `SCREEN_SHARE_AUDIO_PUBLISH_OPTIONS`: 128 kbps, no DTX (it would gate quiet
/// passages), RED on.
async fn publish_system_audio(
    room: &Room,
    source: NativeAudioSource,
) -> Result<TrackSid, PublishError> {
    let track =
        LocalAudioTrack::create_audio_track("screen_share_audio", RtcAudioSource::Native(source));
    let publication = room
        .local_participant()
        .publish_track(
            LocalTrack::Audio(track),
            TrackPublishOptions {
                source: TrackSource::ScreenshareAudio,
                audio_encoding: Some(AudioEncoding {
                    max_bitrate: 128_000,
                }),
                dtx: false,
                red: true,
                ..Default::default()
            },
        )
        .await?;
    Ok(publication.sid())
}

impl Inner {
    pub(super) fn start_system_audio(
        &self,
        capture: &dyn SystemAudioCapture,
    ) -> Result<(), String> {
        self.stop_system_audio();
        let source = NativeAudioSource::new(
            // Music and game sound, not speech: no echo cancelling, suppression or gain.
            AudioSourceOptions::default(),
            SAMPLE_RATE,
            SYSTEM_AUDIO_CHANNELS as u32,
            SYSTEM_AUDIO_QUEUE_MS,
        );
        let (frames_tx, frames_rx) = mpsc::channel::<Vec<i16>>(16);
        let mut chunker = StereoChunker::new();
        let dropped = self.system_audio_dropped.clone();
        let replay = self.replay_taps.clone();
        let on_audio = Box::new(move |samples: &[f32]| {
            replay.share_sound(samples);
            chunker.push(samples, |frame| {
                // Full means the pump is behind by 160 ms: dropping 10 ms beats growing latency.
                if frames_tx.try_send(frame.to_vec()).is_err() {
                    dropped.fetch_add(1, Ordering::Relaxed);
                }
            });
        });
        let on_error: ErrorCallback =
            Arc::new(|message| log::warn!("system audio capture: {message}"));
        let capture = capture.start(CaptureScope::EverythingExceptOurs, on_audio, on_error)?;
        let pump = self
            .runtime
            .handle()
            .spawn(pump_system_audio(source.clone(), frames_rx));
        let sid = Arc::new(Mutex::new(None));
        let id = self.next_capture.fetch_add(1, Ordering::Relaxed);
        *lock(&self.system_audio) = Some(SystemAudioShare {
            id,
            source: source.clone(),
            sid: sid.clone(),
            _capture: capture,
            pump,
        });
        *lock(&self.screen_audio_failed) = None;
        self.settle_share_audio_in_background();
        Ok(())
    }

    /// Makes the room's share audio that of the share running now: takes down what an earlier one
    /// left, and publishes this one's unless it is out. `anew`: the server dropped it, so what is
    /// there is dead. `rejoin`: this is a new room being set up.
    ///
    /// A refusal ends the capture, and the report says why. A room that is gone refuses nothing:
    /// the next one, or the SDK's own reconnect, brings this here again.
    pub(super) async fn settle_share_audio(&self, room: &Arc<Room>, anew: bool, rejoin: bool) {
        let _one_at_a_time = self.share_audio_publish.lock().await;
        if !self.is_current(room) {
            return;
        }
        let share = lock(&self.system_audio)
            .as_ref()
            .map(|share| (share.id, share.source.clone(), share.sid.clone()));
        let mut stale = publication_sids(room, TrackSource::ScreenshareAudio);
        if let Some((_, _, sid)) = &share {
            let mut sid = lock(sid);
            // Out already, maybe under a new sid: the SDK's full reconnect gives it one.
            let out = sid.take().filter(|_| !anew).and_then(|ours| {
                let same = stale.iter().position(|sid| sid.to_string() == ours);
                same.or((!stale.is_empty()).then_some(0))
            });
            *sid = out.map(|index| stale.remove(index).to_string());
        }
        for sid in stale {
            if let Err(error) = room.local_participant().unpublish_track(&sid).await {
                log::warn!("system audio unpublish failed: {error}");
            }
        }
        let Some((id, source, sid)) = share else {
            return;
        };
        if lock(&sid).is_some() {
            return;
        }
        let publish = async {
            self.held(TestPoint::ShareAudioPublish).await;
            let unanswered = lock(&self.unanswered_republish)
                .take_if(|unanswered| *unanswered == TrackSource::ScreenshareAudio)
                .is_some();
            if unanswered {
                return Err(PublishError {
                    message: UNANSWERED_FOR_TEST.into(),
                    room_closed: false,
                });
            }
            let published = publish_system_audio(room, source).await;
            self.held(TestPoint::ShareAudioPublished).await;
            published
        };
        match self.while_in(room, publish).await {
            // Should the share have stopped meanwhile, its stop is waiting to take this down.
            Some(Ok(published)) => *lock(&sid) = Some(published.to_string()),
            Some(Err(error)) if self.refused_by(room, &error, rejoin) => {
                log::warn!("system audio publish failed: {}", error.message);
                let mut running = lock(&self.system_audio);
                let refused = running.take_if(|share| share.id == id);
                if let Some(share) = &refused {
                    share.pump.abort();
                    *lock(&self.screen_audio_failed) = Some(format!(
                        "the call refused the screen's audio: {}",
                        error.message
                    ));
                }
                drop(running);
                // Closes the capture, which can block: not under the lock.
                drop(refused);
            }
            Some(Err(error)) => {
                log::info!(
                    "the screen's audio waits for the next room: {}",
                    error.message
                );
            }
            None => {}
        }
        self.publish_snapshot();
    }

    fn settle_share_audio_in_background(&self) {
        if let (Some(room), Some(this)) = (self.current_room(), self.me.upgrade()) {
            self.runtime
                .handle()
                .spawn(async move { this.settle_share_audio(&room, false, false).await });
        }
    }

    /// Stops the capture and unpublishes the track. Nothing is left in the OS audio graph.
    pub(super) fn stop_system_audio(&self) {
        let Some(share) = lock(&self.system_audio).take() else {
            return;
        };
        share.pump.abort();
        self.settle_share_audio_in_background();
    }
}
