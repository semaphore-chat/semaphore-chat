//! The screen share: starting and stopping it, its codec and its outbound stats.

use super::*;

/// What our screen share sends: the codec the sender settled on, why it isn't H.264 when it
/// isn't, and the top layer it encodes. Reported in `VoiceView::local`, which core turns into
/// the replay state when the H.264 encoder failed.
#[derive(Debug, Clone, Copy)]
pub(super) struct ScreenShareCodec {
    pub(super) codec: ShareVideoCodec,
    pub(super) reason: Option<ShareVp8Reason>,
    /// The top layer after any H.264 cap, and its frame rate.
    pub(super) format: Option<ShareVideoFormat>,
}

/// The largest H.264 frame the encoder a share will use takes, from the probe's caps: NVENC's
/// `NV_ENC_CAPS_WIDTH_MAX`/`HEIGHT_MAX` and VA-API's `VAConfigAttribMaxPictureWidth`/`Height`.
/// Media Foundation, Cisco's OpenH264 and macOS's VideoToolbox are 4096x2304. Automatic follows
/// the factory's own order. Nothing here probes: a share's start has run the probe already.
pub(super) fn h264_encoder_max(backend: VideoEncoderBackend) -> (u32, u32) {
    /// The H.264 frame limit of the encoders that don't report one.
    const OTHER: (u32, u32) = (4096, 2304);
    #[cfg(target_os = "linux")]
    {
        use livekit::webrtc::native::{nvenc, vaapi};
        let nvenc_max = || {
            let probe = nvenc::state();
            (probe.available && probe.max_width > 0 && probe.max_height > 0)
                .then_some((probe.max_width, probe.max_height))
        };
        let vaapi_max = || {
            let probe = vaapi::state();
            (probe.available && probe.max_width > 0 && probe.max_height > 0)
                .then_some((probe.max_width, probe.max_height))
        };
        match backend {
            // NVENC's documented maximum until its probe has said otherwise.
            VideoEncoderBackend::Nvenc => return nvenc_max().unwrap_or((4096, 4096)),
            VideoEncoderBackend::Vaapi => return vaapi_max().unwrap_or(OTHER),
            VideoEncoderBackend::Auto => {
                if let Some(caps) = nvenc_max() {
                    return caps;
                }
                if let Some(caps) = vaapi_max() {
                    return caps;
                }
            }
            _ => {}
        }
    }
    let _ = backend;
    OTHER
}

/// Whether these publish options ask for an H.264 screen share, the only case where the
/// negotiated codec decides whether replay can copy the share.
pub(super) fn requested_h264_screenshare(options: &TrackPublishOptions) -> bool {
    options.source == TrackSource::Screenshare
        && options.video_codec == livekit::options::VideoCodec::H264
}

/// The codec a published video track's sender negotiated and encodes with, from its outbound
/// RTP stats (`outbound-rtp.codecId` -> `codec.mimeType`, e.g. "video/H264"). Polls because the
/// stats appear only after the answer and the first frame; `None` if they never do.
pub(super) async fn negotiated_video_codec(track: &LocalTrack) -> Option<String> {
    const ATTEMPTS: u32 = 30;
    for attempt in 0..ATTEMPTS {
        if let Ok(stats) = track.get_stats().await
            && let Some(mime) = outbound_video_mime(&stats)
        {
            return Some(mime);
        }
        if attempt + 1 < ATTEMPTS {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    None
}

/// The MIME type of the first video outbound-rtp stat's codec.
fn outbound_video_mime(stats: &[livekit::webrtc::stats::RtcStats]) -> Option<String> {
    use livekit::webrtc::stats::RtcStats;
    let codecs: HashMap<&str, &str> = stats
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::Codec(codec) => Some((codec.rtc.id.as_str(), codec.codec.mime_type.as_str())),
            _ => None,
        })
        .collect();
    stats.iter().find_map(|stat| match stat {
        RtcStats::OutboundRtp(outbound) if outbound.stream.kind == "video" => codecs
            .get(outbound.stream.codec_id.as_str())
            .map(|mime| (*mime).to_owned()),
        _ => None,
    })
}

impl Inner {
    /// What goes with a screen share, once its picture has.
    pub(super) fn end_share(&self) {
        self.replay_stop();
        self.stop_system_audio();
        *lock(&self.screen_audio_failed) = None;
        *lock(&self.screen_codec_mismatch) = None;
        *lock(&self.share_bitrate_log) = diagnostics::ShareBitrateLog::default();
        *lock(&self.screen_codec) = None;
    }

    /// This call's screen share codec, with the reasons the decision needs: our own encoder, the
    /// app's OpenH264 setting, whether Cisco's library is loaded, and libwebrtc's H.264 support at
    /// connect time and now. The VA-API probe has already run when a share starts, so `h264_now`
    /// is exact.
    fn share_codec_choice(&self) -> (ShareCodecChoice, ShareCodecInputs) {
        let inputs = ShareCodecInputs {
            own_encoder: crate::openh264::own_encoder().is_some(),
            setting_on: lock(&self.wanted).openh264,
            openh264_loaded: crate::openh264::loaded_version().is_some(),
            pc_had_h264: self.pc_had_h264.load(Ordering::Relaxed),
            h264_now: h264_encodable_now(),
        };
        (publish::screen_share_codec(inputs), inputs)
    }

    /// Writes the encoder diagnostics ring to the voice log every 10 s while a
    /// screen share runs. The ring's lines are what a Windows machine's
    /// `voice.log` needs when a share goes out VP8 instead of H.264.
    fn start_encoder_diagnostics_pump(&self) {
        let me = self.me.clone();
        self.runtime.handle().spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                let Some(inner) = me.upgrade() else {
                    return;
                };
                if lock(&inner.screen).is_none() {
                    return;
                }
                crate::encoder_log::drain();
                inner.log_share_outbound_stats().await;
            }
        });
    }

    /// The running screen share's track and the room it is published in.
    pub(super) fn share_track(&self) -> Option<(Arc<Room>, LocalTrack)> {
        let room = self.current_room()?;
        let sid = {
            let screen = lock(&self.screen);
            lock(&screen.as_ref()?.sid).clone()?
        };
        let track_sid = TrackSid::try_from(sid).ok()?;
        let track = room
            .local_participant()
            .get_track_publication(&track_sid)
            .and_then(|publication| publication.track())?;
        Some((room, track))
    }

    /// One line per simulcast layer from the share's outbound RTP stats: the
    /// codec and payload type the SFU sees, frames and bytes sent, why
    /// libwebrtc limits quality, and NACK/PLI/FIR counts. A share whose sender
    /// fell back to VP8 shows it here as `video/VP8` under the H.264
    /// publication.
    async fn log_share_outbound_stats(&self) {
        let Some(requested_h264) = lock(&self.screen)
            .as_ref()
            .map(|video| requested_h264_screenshare(&video.options))
        else {
            return;
        };
        let Some((room, track)) = self.share_track() else {
            return;
        };
        let Ok(stats) = track.get_stats().await else {
            return;
        };
        use livekit::webrtc::stats::RtcStats;
        let codecs: HashMap<&str, (&str, u32)> = stats
            .iter()
            .filter_map(|stat| match stat {
                RtcStats::Codec(codec) => Some((
                    codec.rtc.id.as_str(),
                    (codec.codec.mime_type.as_str(), codec.codec.payload_type),
                )),
                _ => None,
            })
            .collect();
        let mut layers = Vec::new();
        let mut sent_mime: Option<&str> = None;
        for stat in &stats {
            let RtcStats::OutboundRtp(outbound) = stat else {
                continue;
            };
            if outbound.stream.kind != "video" {
                continue;
            }
            let (mime, payload_type) = codecs
                .get(outbound.stream.codec_id.as_str())
                .copied()
                .unwrap_or(("?", 0));
            sent_mime.get_or_insert(mime);
            layers.push(format!(
                "{mime} pt={payload_type} rid={} ssrc={} frames={} bytes={} \
                 quality={:?} nack={} pli={} fir={}",
                outbound.outbound.rid,
                outbound.stream.ssrc,
                outbound.outbound.frames_sent,
                outbound.sent.bytes_sent,
                outbound.outbound.quality_limitation_reason,
                outbound.outbound.nack_count,
                outbound.outbound.pli_count,
                outbound.outbound.fir_count,
            ));
        }
        if !layers.is_empty() {
            log::info!(
                target: "voice",
                "screen share: outbound {} layer(s): {}",
                layers.len(),
                layers.join("; ")
            );
        }
        // The estimate, each layer's target and actual rate and the path, compactly (#1156):
        // every 10 s for the share's first minute, then once a minute or on a change.
        if let Ok(room_stats) = room.get_stats().await {
            let line = lock(&self.share_bitrate_log).sample(
                &stats,
                &room_stats.publisher_stats,
                Instant::now(),
            );
            if let Some(line) = line {
                log::info!(target: "voice", "{line}");
            }
        }
        // The check at the share's start can be too early: libwebrtc switches to
        // the next codec in the list (our VP8 backup) when the H.264 encoder
        // fails, without renegotiating, and the publication keeps saying H.264.
        // Look at every 10 s line and report a change once, not every time.
        let mismatch = sent_mime
            .filter(|mime| requested_h264 && !mime.eq_ignore_ascii_case("video/h264"))
            .map(str::to_owned);
        let now_mismatched = mismatch.is_some();
        let changed = {
            let mut reported = lock(&self.screen_codec_mismatch);
            let changed = *reported != mismatch;
            if changed {
                if let Some(mime) = &mismatch {
                    log::error!(
                        target: "voice",
                        "screen share: requested H.264 but the sender is sending {mime}; replay will not work for this share"
                    );
                }
                *reported = mismatch;
            }
            changed
        };
        if changed && now_mismatched {
            // The publication still says H.264 but the RTP is VP8: the encoder failed and
            // libwebrtc moved the sender to the backup, without renegotiating. Report the codec
            // the share really sends, so core can say replay can't record it and disable Capture.
            if let Some(codec) = lock(&self.screen_codec).as_mut() {
                codec.codec = ShareVideoCodec::Vp8;
                codec.reason = Some(ShareVp8Reason::EncoderFailed);
            }
            self.replay_not_h264(Some(ShareVp8Reason::EncoderFailed));
            self.publish_snapshot();
        }
    }

    pub(super) async fn start_screen_share(
        self: Arc<Self>,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, StartError> {
        let mut call_over = self.captures_dropped.subscribe();
        let _one_at_a_time = self.local_ops.lock().await;
        if ended(&call_over) {
            return Err(CALL_OVER.into());
        }
        log::debug!("screen share start");
        self.stop_system_audio();
        *lock(&self.screen_audio_failed) = None;
        *lock(&self.screen_lost) = None;
        self.replay_stop();
        self.stop_video(TrackSource::Screenshare).await;
        let room = self.current_room().ok_or("not in a call")?;
        let permission = room.local_participant().permission();
        if !may_publish(permission.as_ref(), ProtoSource::ScreenShare) {
            return Err("this call doesn't let you share your screen".into());
        }
        let source = self.video_sources.screen(&request)?;
        // The Video encoder setting, before anything opens a GPU: a chosen MFT or VA-API render
        // node goes first, NVENC or VA-API as the sender's backend. Enumeration is file and
        // registry checks only.
        let chosen_encoder = lock(&self.wanted).video_encoder.clone();
        let encoder_options = crate::video::encoder_choice::options();
        let encoder =
            crate::video::encoder_choice::select(chosen_encoder.as_deref(), &encoder_options);
        crate::video::encoder_choice::apply(&encoder);
        match &encoder {
            crate::video::encoder_choice::Selection::Chosen { label, .. } => {
                log::info!(target: "voice", "video encoder: trying {label}");
            }
            crate::video::encoder_choice::Selection::Automatic => {
                if let Some(id) = chosen_encoder
                    .as_deref()
                    .filter(|id| *id != crate::video::encoder_choice::AUTOMATIC_ID)
                {
                    log::warn!(
                        target: "voice",
                        "video encoder: chosen {id} failed (not found); using automatic"
                    );
                }
            }
        }
        // The hardware encoders probed only when needed (VA-API, NVENC) are probed now, the
        // first time a share starts, never when a call starts: probing opens GPU devices and
        // loads drivers. Blocking, so off the async threads.
        if crate::openh264::hardware_probe_pending() {
            let _ = tokio::task::spawn_blocking(crate::openh264::probe_hardware).await;
        }
        // The probe records what each backend did; get it into the log before
        // the choice it leads to.
        crate::encoder_log::drain();
        // A pick that the probe found unusable falls back to Automatic before the share starts,
        // so a stale setting never breaks it. The exact line a voice log is searched for.
        let (screen_encoder, failure) = crate::video::encoder_choice::effective(&encoder);
        if let Some(reason) = failure {
            if let crate::video::encoder_choice::Selection::Chosen { label, .. } = &encoder {
                log::warn!(
                    target: "voice",
                    "video encoder: chosen {label} failed ({reason}); using automatic"
                );
            }
            crate::video::encoder_choice::apply(
                &crate::video::encoder_choice::Selection::Automatic,
            );
        }
        let (choice, inputs) = self.share_codec_choice();
        log::info!(
            target: "voice",
            "screen share: own_encoder={} needed={} openh264_setting={} openh264_loaded={} \
             pc_had_h264={} h264_now={} -> {codec:?}{reason}",
            inputs.own_encoder,
            crate::openh264::needed(),
            inputs.setting_on,
            inputs.openh264_loaded,
            inputs.pc_had_h264,
            inputs.h264_now,
            codec = choice.codec,
            reason = match choice.vp8_reason {
                Some(reason) => format!(" ({reason:?})"),
                None => String::new(),
            }
        );
        match choice.codec {
            ShareVideoCodec::H264 => log::info!(
                target: "voice",
                "screen share: publishing H.264 with a VP8 backup (replay can copy it)"
            ),
            ShareVideoCodec::Vp8 => log::info!(
                target: "voice",
                "screen share: publishing VP8 only, so replay can't use it: {:?}",
                choice.vp8_reason
            ),
        }
        let mut video = self
            .clone()
            .start_video(
                source,
                TrackSource::Screenshare,
                Some(&request),
                Some(choice.codec),
                screen_encoder,
                &mut call_over,
            )
            .await?;
        let layers = video
            .options
            .simulcast_layers
            .as_deref()
            .unwrap_or_default();
        log::info!(
            target: "voice",
            "screen share: source={:?} {:?} at {} fps audio={} simulcast={} \
             layers={}",
            request.source_id,
            request.resolution,
            request.fps,
            request.audio,
            video.options.simulcast,
            layers
                .iter()
                .map(|layer| format!(
                    "{}x{}@{:.0}",
                    layer.width,
                    layer.height,
                    layer.encoding.max_framerate
                ))
                .collect::<Vec<_>>()
                .join(",")
        );
        // Before the publish: the tap goes on the track's sender as it is made.
        video.options.encoder_tap = self.replay_begin(choice.codec, choice.vp8_reason);
        let negotiated = match self.go_live(video, &mut call_over).await {
            Ok(negotiated) => negotiated,
            Err(error) => {
                self.replay_stop();
                return Err(error.into());
            }
        };
        // Whatever InitEncode recorded (settings, the MFT made, a failure) is
        // known now; the 10 s pump takes over from here.
        crate::encoder_log::drain();
        self.log_share_outbound_stats().await;
        // The sender's negotiated codec may not be the one this share asked for:
        // libwebrtc switches to the next codec in the list (our VP8 backup) when the
        // H.264 encoder fails to initialize, without renegotiating. Then the RTP is
        // VP8 while the publication still says H.264, which replay cannot use, so
        // report it as the VP8 share it actually is and say why in the log.
        let requested_h264 = choice.codec == ShareVideoCodec::H264;
        let (codec, vp8_reason) = match (choice.codec, negotiated.as_deref()) {
            (ShareVideoCodec::H264, Some(mime)) if !mime.eq_ignore_ascii_case("video/h264") => {
                log::error!(
                    target: "voice",
                    "screen share: requested H.264 but the sender negotiated {mime}; replay cannot copy this share"
                );
                (ShareVideoCodec::Vp8, Some(ShareVp8Reason::EncoderFailed))
            }
            (ShareVideoCodec::H264, None) => {
                log::warn!(
                    target: "voice",
                    "screen share: could not read the sender's negotiated codec; reporting H.264"
                );
                (ShareVideoCodec::H264, None)
            }
            (codec, _) => (codec, choice.vp8_reason),
        };
        // The 10 s line reports the same mismatch: remember it, so the first
        // one doesn't repeat the error above.
        *lock(&self.screen_codec_mismatch) = negotiated
            .as_deref()
            .filter(|mime| requested_h264 && !mime.eq_ignore_ascii_case("video/h264"))
            .map(str::to_owned);
        // What the share sends, and the top layer it encodes (after any H.264 cap), for the
        // report core reads: the replay state and the capture dialog's line come from it.
        let format = lock(&self.screen).as_ref().map(|video| ShareVideoFormat {
            width: video.size.0,
            height: video.size.1,
            fps: video.fps,
        });
        if codec != ShareVideoCodec::H264 {
            self.replay_not_h264(vp8_reason);
        }
        *lock(&self.screen_codec) = Some(ScreenShareCodec {
            codec,
            reason: vp8_reason,
            format,
        });
        // The screen is shared either way; its audio only if it starts.
        let audio = request.audio.then(|| match &self.system_audio_capture {
            Some(capture) => self.start_system_audio(capture.as_ref()),
            None => Err("sharing system audio isn't available here".into()),
        });
        if let Some(Err(error)) = &audio {
            log::warn!("screen share audio: {error}");
            *lock(&self.screen_audio_failed) = Some(error.clone());
        }
        // Since `go_live` the call may have ended, after its captures were dropped: then what was
        // set up here since goes too.
        if ended(&call_over) {
            self.replay_stop();
            self.stop_system_audio();
            *lock(&self.screen_audio_failed) = None;
            *lock(&self.screen_codec) = None;
            return Err(CALL_OVER.into());
        }
        // The same for a share the call took away meanwhile.
        let lost = *lock(&self.screen_lost);
        if let Some(why) = lost {
            self.end_share();
            self.publish_snapshot();
            return Err(why.into());
        }
        self.start_encoder_diagnostics_pump();
        self.publish_snapshot();
        log::debug!(
            "screen share started audio={} codec={codec:?}",
            audio.is_some()
        );
        Ok(ScreenShareStarted {
            audio,
            codec,
            vp8_reason,
        })
    }

    pub(super) async fn stop_screen_share(self: Arc<Self>) {
        let call_over = self.captures_dropped.subscribe();
        let _one_at_a_time = self.local_ops.lock().await;
        // That call's share went with it, and a later one's isn't this stop's to end.
        if ended(&call_over) {
            return;
        }
        log::debug!("screen share stop");
        self.end_share();
        *lock(&self.screen_lost) = None;
        self.stop_video(TrackSource::Screenshare).await;
    }
}
