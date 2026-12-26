//! What the camera and the screen share have in common: capture, publish, preview and stop.

use super::*;

/// Whether libwebrtc's encoder list has H.264 now. Cheap; it never opens a device or loads a
/// library, and after `openh264::probe_hardware` has run it is exact.
pub(super) fn h264_encodable_now() -> bool {
    LkRuntime::instance()
        .pc_factory()
        .video_encoder_codecs(VideoEncoderBackend::Auto)
        .contains(&livekit::webrtc::video_codec::VideoCodec::H264)
}

/// Our own camera or screen, on its way to our preview tile. It is made and sent only while a tile
/// asks for it, as the stage does with a `VideoDemand` under our publication's sid, the same as for
/// anyone else's picture. A window that isn't drawing it (the call view closed, the window hidden)
/// costs no preview frames.
struct DemandedPreview {
    sink: Arc<dyn VideoSink>,
    engine: Weak<Inner>,
}

impl VideoSink for DemandedPreview {
    fn on_frame(&self, track_sid: &str, frame: &crate::VideoFrameRef<'_>) {
        self.sink.on_frame(track_sid, frame);
    }

    fn on_track_ended(&self, track_sid: &str) {
        self.sink.on_track_ended(track_sid);
    }

    fn wants(&self, track_sid: &str) -> bool {
        self.engine
            .upgrade()
            .is_some_and(|engine| lock(&engine.wanted).shows(track_sid))
    }

    fn shown_at(&self, track_sid: &str) -> Option<ShownAt> {
        self.engine
            .upgrade()
            .and_then(|engine| lock(&engine.wanted).shown_at(track_sid))
    }
}

/// Our camera or screen while it runs. Outlives a `Room`, so a rejoin republishes it.
pub(super) struct LocalVideo {
    /// Which capture this is, so a late "ended" from an earlier one stops nothing.
    pub(super) id: u64,
    kind: TrackSource,
    pub(super) source: NativeVideoSource,
    pub(super) options: TrackPublishOptions,
    /// The publication's sid in the current room, for the preview and the participant view.
    pub(super) sid: Arc<Mutex<Option<String>>>,
    /// The size frames are sent at (the capture's, capped for H.264 where needed) and the frame
    /// rate: what the share's top layer is, for the replay dialog.
    pub(super) size: (u32, u32),
    pub(super) fps: u32,
    /// A rejoin's publish of it got no answer: the SDK's own reconnect publishes it.
    pub(super) unanswered: bool,
    _capture: Capturing,
}

impl LocalVideo {
    pub(super) fn track_name(&self) -> &'static str {
        if self.kind == TrackSource::Screenshare {
            "screen_share"
        } else {
            "camera"
        }
    }
}

pub(super) const CALL_OVER: &str = "the call ended while it was starting";

const FIRST_FRAME: Duration = Duration::from_secs(10);

const FIRST_FRAME_AFTER_PICKER: Duration = Duration::from_secs(300);

/// Whether the call a start or stop was asked in has ended since.
pub(super) fn ended(call_over: &watch::Receiver<u64>) -> bool {
    call_over.has_changed().unwrap_or(true)
}

/// Our camera and screen share.
impl Inner {
    /// The room is still ours and connected: what it refuses, it refuses for good.
    pub(super) fn room_there(&self, room: &Arc<Room>) -> bool {
        room.connection_state() == ConnectionState::Connected && self.is_current(room)
    }

    pub(super) fn slot(&self, kind: TrackSource) -> &Mutex<Option<LocalVideo>> {
        if kind == TrackSource::Camera {
            &self.camera
        } else {
            &self.screen
        }
    }

    fn lost(&self, kind: TrackSource) -> &Mutex<Option<&'static str>> {
        if kind == TrackSource::Camera {
            &self.camera_lost
        } else {
            &self.screen_lost
        }
    }

    /// The call takes the camera or the screen away: the capture is released at once, and the
    /// report says why.
    pub(super) fn lose_video(&self, kind: TrackSource, why: &'static str) {
        let video = {
            let mut slot = lock(self.slot(kind));
            let video = slot.take();
            if video.is_some() {
                *lock(self.lost(kind)) = Some(why);
            }
            video
        };
        let Some(video) = video else {
            return;
        };
        log::info!("{kind:?} off: {why}");
        let sid = lock(&video.sid).take();
        drop(video);
        if kind == TrackSource::Screenshare {
            self.end_share();
        }
        if let Some(sid) = sid {
            self.notify_track_ended(&sid);
        }
        self.publish_snapshot();
    }

    /// After the SDK's own reconnect. It republishes our tracks itself, under new sids after a
    /// full one, and only logs one that fails; it also brings back one we stopped while it had it
    /// down. The right to send video can have gone while we were away.
    pub(super) fn check_video_in_background(self: &Arc<Self>, room: &Arc<Room>) {
        let (this, room) = (self.clone(), room.clone());
        tokio::spawn(async move {
            {
                // A publish under way finishes first.
                let publishing = this.video_publish.lock().await;
                if !this.room_there(&room) {
                    return;
                }
                for kind in [TrackSource::Camera, TrackSource::Screenshare] {
                    let running = lock(this.slot(kind))
                        .as_ref()
                        .map(|video| (video.sid.clone(), video.unanswered));
                    let Some((sid, unanswered)) = running else {
                        unpublish_source(&room, kind).await;
                        continue;
                    };
                    if !may_send(&room, kind) {
                        this.lose_video(kind, not_allowed(kind));
                        continue;
                    }
                    // One of the source stays: ours, or under the new sid the SDK gave it. The
                    // others are of captures stopped while it had them down.
                    let mut published = publication_sids(&room, kind);
                    let before = lock(&sid).clone();
                    let ours = published
                        .iter()
                        .position(|sid| before.as_deref() == Some(sid.to_string().as_str()))
                        .or((!published.is_empty()).then_some(0));
                    if let Some(index) = ours {
                        let now = published.remove(index).to_string();
                        *lock(&sid) = Some(now.clone());
                        if let Some(before) = before.filter(|before| *before != now) {
                            this.notify_track_ended(&before);
                        }
                        for stray in published {
                            if let Err(error) =
                                room.local_participant().unpublish_track(&stray).await
                            {
                                log::warn!("unpublishing {kind:?} failed: {error}");
                            }
                        }
                    } else if unanswered {
                        this.republish_video(&room, kind, false, &publishing).await;
                    } else {
                        this.lose_video(kind, not_republished(kind));
                    }
                }
            }
            this.settle_share_audio(&room, false, false).await;
            this.publish_snapshot();
        });
    }

    /// Starts `source` and waits for its first frame, whose size sets what is sent.
    pub(super) async fn start_video(
        self: Arc<Self>,
        source: Box<dyn VideoCaptureSource>,
        kind: TrackSource,
        screen: Option<&ScreenShareRequest>,
        screen_codec: Option<ShareVideoCodec>,
        screen_encoder: livekit::webrtc::rtp_sender::VideoEncoderBackend,
        call_over: &mut watch::Receiver<u64>,
    ) -> Result<LocalVideo, StartError> {
        if ended(call_over) {
            return Err(CALL_OVER.into());
        }
        let id = self.next_capture.fetch_add(1, Ordering::Relaxed);
        let resolution = screen.map_or(ShareResolution::P720, |request| request.resolution);
        let fps = screen.map(|request| publish::normalize_fps(request.fps));
        let sid = Arc::new(Mutex::new(None::<String>));
        let preview = self
            .video_sink
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .map(|sink| {
                Arc::new(DemandedPreview {
                    sink,
                    engine: Arc::downgrade(&self),
                }) as Arc<dyn VideoSink>
            });
        type First = Result<(NativeVideoSource, (u32, u32)), crate::video::local::Ended>;
        let (first_tx, first_rx) = tokio::sync::oneshot::channel::<First>();
        let first = Arc::new(Mutex::new(Some(first_tx)));
        let mut pipeline: Option<FramePipeline> = None;
        let frame_first = first.clone();
        let frame_sid = sid.clone();
        let frame_runtime = self.runtime.handle().clone();
        // libwebrtc configures each simulcast layer with the frame it is sent, and the top layer
        // with the source's own size: a size the H.264 encoder refuses makes its InitEncode fail
        // and libwebrtc moves the share to the VP8 backup, which replay can't copy. Cap the source
        // here, where its size is chosen, to what the encoder and H.264 level 5.2 allow. The
        // probes have run by now (a share's start waits for them), so the caps are exact.
        let h264_max = (kind == TrackSource::Screenshare
            && screen_codec == Some(ShareVideoCodec::H264))
        .then(|| h264_encoder_max(screen_encoder));
        let on_frame = Box::new(move |frame: crate::video::local::SourceFrame<'_>| {
            let pipeline = pipeline.get_or_insert_with(|| {
                // The source spawns its keepalive on the ambient runtime; this is a capture thread.
                let _runtime = frame_runtime.enter();
                let (width, height) = frame.size();
                let target = if kind == TrackSource::Camera {
                    fit_capture(width, height, ShareResolution::P720)
                } else {
                    fit_capture(width, height, resolution)
                };
                let target = match (h264_max, fps) {
                    (Some((max_width, max_height)), Some(fps)) => {
                        let (sent_width, sent_height) = target;
                        match publish::cap_h264_top_layer(
                            sent_width,
                            sent_height,
                            fps,
                            max_width,
                            max_height,
                        ) {
                            Some(capped) => {
                                log::info!(
                                    target: "voice",
                                    "screen share: H.264 top layer capped from {sent_width}x{sent_height} \
                                     to {}x{} ({})",
                                    capped.width,
                                    capped.height,
                                    capped.cap.reason()
                                );
                                (capped.width, capped.height)
                            }
                            None => target,
                        }
                    }
                    _ => target,
                };
                let pipeline = FramePipeline::new(
                    target,
                    kind == TrackSource::Screenshare,
                    preview.clone(),
                    frame_sid.clone(),
                );
                if let Some(first) = lock(&frame_first).take() {
                    let _ = first.send(Ok((pipeline.source(), target)));
                }
                pipeline
            });
            pipeline.push(frame);
        });
        let weak = Arc::downgrade(&self);
        let runtime = self.runtime.handle().clone();
        let on_ended = Box::new(move |why: crate::video::local::Ended| {
            // Before the first frame, the start fails with why (a cancelled picker).
            if let Some(first) = lock(&first).take() {
                let _ = first.send(Err(why));
                return;
            }
            if let Some(inner) = weak.upgrade() {
                let why = why.to_string();
                runtime.spawn(async move { inner.local_ended(kind, id, why).await });
            }
        });
        let capture = source.start(on_frame, on_ended)?;
        let wait = if screen.is_some() && uses_portal() {
            FIRST_FRAME_AFTER_PICKER
        } else {
            FIRST_FRAME
        };
        // Returning drops `capture`: nothing is captured for a call that's over.
        let first = tokio::select! {
            biased;
            _ = call_over.changed() => return Err(CALL_OVER.into()),
            first = tokio::time::timeout(wait, first_rx) => first,
        };
        let (source, (width, height)) = match first {
            Ok(Ok(first)) => first?,
            Ok(Err(_)) => return Err("the capture stopped before its first frame".into()),
            Err(_) => return Err("no picture came in time".into()),
        };
        let options = match (fps, screen_codec) {
            (Some(fps), Some(codec)) => ScreenSharePublish::new(width, height, fps)
                .track_publish_options_for(codec, screen_encoder),
            _ => camera_publish_options(),
        };
        log::info!(
            "{kind:?}: sending {width}x{height}, top layer {:?}",
            options.video_encoding
        );
        Ok(LocalVideo {
            id,
            kind,
            source,
            options,
            sid,
            size: (width, height),
            fps: fps.unwrap_or(30),
            unanswered: false,
            _capture: capture,
        })
    }

    /// Keeps `video` in its slot and publishes it. In the slot first, so a rejoin meanwhile
    /// republishes it; a call that ends meanwhile takes it, and the start fails. Returns the codec
    /// the sender actually negotiated for an H.264 screen share (none otherwise, or when the stats
    /// never say), for the caller to check against what it requested.
    pub(super) async fn go_live(
        &self,
        video: LocalVideo,
        call_over: &mut watch::Receiver<u64>,
    ) -> Result<Option<String>, String> {
        let kind = video.kind;
        let slot = self.slot(kind);
        let (id, name, source, options, sid) = (
            video.id,
            video.track_name(),
            video.source.clone(),
            video.options.clone(),
            video.sid.clone(),
        );
        let published = {
            let _publishing = self.video_publish.lock().await;
            {
                // Checked under the slot's lock, which dropping the captures takes after it
                // says the call is over.
                let mut slot = lock(slot);
                if ended(call_over) {
                    return Err(CALL_OVER.into());
                }
                *slot = Some(video);
            }
            // The room as it is now, which a rejoin may have changed while the capture started.
            // With none, the rejoin under way publishes it.
            match self.current_room() {
                Some(room) => {
                    let publish = async {
                        self.held(TestPoint::VideoPublish).await;
                        let published =
                            publish_video(&room, name, source, options.clone(), &sid).await;
                        // At once: with nobody watching, a share not kept on sends nothing.
                        if published.is_ok() && options.encoder_tap.is_some() {
                            self.replay_apply_top_layer();
                        }
                        published
                    };
                    tokio::select! {
                        biased;
                        _ = call_over.changed() => return Err(CALL_OVER.into()),
                        published = self.while_in(&room, publish) => {
                            published.map(|published| (room.clone(), published))
                        }
                    }
                }
                None => None,
            }
        };
        let negotiated = match published {
            Some((_, Ok(publication))) if requested_h264_screenshare(&options) => {
                match publication.track() {
                    Some(track) => negotiated_video_codec(&track).await,
                    None => None,
                }
            }
            Some((room, Err(error))) if self.refused_by(&room, &error, false) => {
                let mut slot = lock(slot);
                if slot.as_ref().is_some_and(|video| video.id == id) {
                    slot.take();
                }
                drop(slot);
                self.publish_snapshot();
                return Err(error.message);
            }
            // Published, or the room it failed in is going and the next one publishes it.
            _ => None,
        };
        self.held(TestPoint::VideoPublished).await;
        if ended(call_over) {
            return Err(CALL_OVER.into());
        }
        let lost = *lock(self.lost(kind));
        if let Some(why) = lost {
            let _publishing = self.video_publish.lock().await;
            if let Some(room) = self.current_room() {
                unpublish_source(&room, kind).await;
            }
            self.publish_snapshot();
            return Err(why.into());
        }
        self.publish_snapshot();
        Ok(negotiated)
    }

    /// Unpublishes and stops one of them. Nothing happens if it isn't running.
    pub(super) async fn stop_video(&self, kind: TrackSource) {
        let slot = self.slot(kind);
        let Some(video) = lock(slot).take() else {
            return;
        };
        let sid = video.sid.clone();
        // The capture ends at once, whatever the room is busy with.
        drop(video);
        {
            let _publishing = self.video_publish.lock().await;
            if let Some(room) = self.current_room() {
                unpublish_source(&room, kind).await;
            }
        }
        let sid = lock(&sid).take();
        if let Some(sid) = sid {
            self.notify_track_ended(&sid);
        }
        self.publish_snapshot();
    }

    /// The call is over: every capture stops, and a start still on its way gives up. The room's
    /// tracks go with the room.
    pub(super) fn drop_local_captures(&self) {
        // First, so a start either sees this or has put its capture where it is taken below.
        self.captures_dropped.send_modify(|drops| *drops += 1);
        self.replay_stop();
        // Who may be recorded is for one call.
        self.replay_taps.clear_allowed();
        lock(&self.replay).end_call();
        if let Some(share) = lock(&self.system_audio).take() {
            share.pump.abort();
        }
        *lock(&self.screen_codec) = None;
        *lock(&self.camera_lost) = None;
        *lock(&self.screen_lost) = None;
        for slot in [&self.camera, &self.screen] {
            let video = lock(slot).take();
            if let Some(sid) = video.as_ref().and_then(|video| lock(&video.sid).take()) {
                self.notify_track_ended(&sid);
            }
        }
    }

    /// A capture stopped on its own. The screen's audio goes with it.
    async fn local_ended(self: Arc<Self>, kind: TrackSource, id: u64, why: String) {
        let _one_at_a_time = self.local_ops.lock().await;
        let slot = self.slot(kind);
        if lock(slot).as_ref().is_none_or(|video| video.id != id) {
            return;
        }
        log::info!("{kind:?} ended: {why}");
        if kind == TrackSource::Screenshare {
            self.end_share();
        }
        self.stop_video(kind).await;
    }

    /// What we send, for the report: what runs, and what the room allows.
    pub(super) fn local_media(&self, room: Option<&Room>) -> LocalMediaView {
        let permission = room.and_then(|room| room.local_participant().permission());
        let audio_sid = lock(&self.system_audio)
            .as_ref()
            .map(|share| lock(&share.sid).clone());
        let screen_audio = match (&audio_sid, lock(&self.screen_audio_failed).clone()) {
            (Some(_), _) => LocalShare::On,
            (None, Some(message)) => LocalShare::Failed { message },
            (None, None) => LocalShare::Off,
        };
        // The replay buffer's: the published share's video, and its audio once that's out too.
        let screen_tracks = lock(&self.screen)
            .as_ref()
            .and_then(|video| lock(&video.sid).clone())
            .map(|video_sid| ShareTracks {
                video_sid,
                audio_sid: audio_sid.flatten(),
            });
        // What the share actually sends: the codec it settled on (which libwebrtc can change
        // behind the publication's back), why not H.264, and the top layer it encodes. Core
        // turns the encoders' failures into the replay state and the capture dialog's line.
        let codec = lock(&self.screen_codec);
        let may = |kind| room.is_some() && may_publish_source(permission.as_ref(), kind);
        let video = |kind| {
            let running = lock(self.slot(kind)).is_some();
            match *lock(self.lost(kind)) {
                _ if running => LocalShare::On,
                // A withdrawn right that is back is no longer why it is off.
                Some(why) if !(why == not_allowed(kind) && may(kind)) => LocalShare::Failed {
                    message: why.into(),
                },
                _ => LocalShare::Off,
            }
        };
        LocalMediaView {
            camera: video(TrackSource::Camera),
            screen: video(TrackSource::Screenshare),
            screen_codec: codec.map_or(ShareVideoCodec::H264, |codec| codec.codec),
            screen_vp8_reason: codec.and_then(|codec| codec.reason),
            screen_video: codec.and_then(|codec| codec.format),
            screen_audio,
            may_camera: may(TrackSource::Camera),
            may_share: may(TrackSource::Screenshare),
            may_speak: room.is_some() && may_publish(permission.as_ref(), ProtoSource::Microphone),
            screen_tracks,
            soundboard: lock(&self.soundboard)
                .as_ref()
                .map(|playing| playing.sound_id.clone()),
        }
    }

    /// Our own camera and screen as tiles: the publications in the room, under their sids.
    pub(super) fn local_tracks(
        &self,
        room: &Room,
    ) -> (Option<VideoTrackView>, Option<VideoTrackView>) {
        let (mut camera, mut screen) = (None, None);
        for (sid, publication) in room.local_participant().track_publications() {
            let TrackDimension(width, height) = publication.dimension();
            let view = || VideoTrackView {
                track_sid: sid.to_string(),
                width,
                height,
            };
            match publication.source() {
                TrackSource::Camera => camera = Some(view()),
                TrackSource::Screenshare => screen = Some(view()),
                _ => {}
            }
        }
        (camera, screen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Our preview asks the engine where its tile is: the largest demand for its sid, focused if
    /// any is.
    #[test]
    fn our_preview_is_shown_at_the_largest_demand_for_its_sid() {
        struct NoSink;
        impl VideoSink for NoSink {
            fn on_frame(&self, _: &str, _: &crate::VideoFrameRef<'_>) {}
            fn on_track_ended(&self, _: &str) {}
        }
        let mut wanted = Wanted::default();
        wanted.demands.insert(
            "one".into(),
            VideoDemand {
                track_sid: "own".into(),
                width_px: 320,
                height_px: 180,
                focused: false,
            },
        );
        wanted.demands.insert(
            "two".into(),
            VideoDemand {
                track_sid: "own".into(),
                width_px: 1280,
                height_px: 720,
                focused: true,
            },
        );
        assert_eq!(
            wanted.shown_at("own"),
            Some(ShownAt {
                width_px: 1280,
                height_px: 720,
                focused: true,
            })
        );
        assert_eq!(wanted.shown_at("other"), None);

        let (engine, _reports) = engine();
        let shown = DemandedPreview {
            sink: Arc::new(NoSink),
            engine: Arc::downgrade(&engine.inner),
        };
        assert_eq!(shown.shown_at("own"), None);
        engine.set_video_demands(vec![VideoDemand {
            track_sid: "own".into(),
            width_px: 640,
            height_px: 360,
            focused: false,
        }]);
        assert_eq!(
            shown.shown_at("own"),
            Some(ShownAt {
                width_px: 640,
                height_px: 360,
                focused: false,
            })
        );
        engine.set_video_demands(Vec::new());
        assert_eq!(shown.shown_at("own"), None);
        drop(engine);
        assert_eq!(shown.shown_at("own"), None);
    }
}
