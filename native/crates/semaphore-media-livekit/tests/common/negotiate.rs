//! A real PeerConnection negotiation, set up the way the app publishes a screen
//! share: the same `VideoEncoderFactory` (through `PeerConnectionFactory`), a
//! video transceiver whose codec preferences are the list livekit's
//! `create_sender_for` builds (H.264, then the VP8 backup), and two peer
//! connections in this process exchanging SDP and ICE.
//!
//! The offer shows what the connection would publish; the sender's outbound
//! stats show what its encoder actually produced, which is what the SFU sees.
//! A codec that is advertised but fails to initialize shows up here as VP8:
//! libwebrtc switches to the next codec in the preference list.

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use livekit::webrtc::MediaType;
use livekit::webrtc::media_stream_track::MediaStreamTrack;
use livekit::webrtc::native::encoder_tap::{EncodedFrame, EncoderTap};
use livekit::webrtc::peer_connection::{AnswerOptions, OfferOptions, PeerConnection};
use livekit::webrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
use livekit::webrtc::peer_connection_factory::{PeerConnectionFactory, RtcConfiguration};
use livekit::webrtc::rtp_parameters::{RtpCodecCapability, RtpEncodingParameters};
use livekit::webrtc::rtp_sender::VideoEncoderBackend;
use livekit::webrtc::rtp_transceiver::{RtpTransceiverDirection, RtpTransceiverInit};
use livekit::webrtc::stats::RtcStats;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::VideoResolution;
use livekit::webrtc::video_source::native::NativeVideoSource;

/// What one negotiation produced.
pub struct Negotiation {
    /// The offer's SDP.
    pub offer: String,
    /// The sender's outbound RTP codec, as its stats report it ("video/H264"),
    /// once the encoder produced a frame. The first video codec of the offer is
    /// not enough: libwebrtc can switch to the next one when an encoder fails.
    pub codec: Option<String>,
    /// The encoder that produced the frames, from the same stats
    /// ("Media Foundation (NVIDIA H.264 Encoder MFT)").
    pub encoder: Option<String>,
    /// Frames the sender encoded (0 when none did).
    pub frames_encoded: u32,
}

/// The codec preferences livekit's `create_sender_for` builds: the requested
/// codec (H.264, Constrained Baseline first), then the backup. A requested
/// codec with no sender capability falls back to everything this sender can
/// produce, exactly like the SDK.
pub fn codec_preferences(
    factory: &PeerConnectionFactory,
    requested: &str,
    backup: Option<&str>,
) -> Vec<RtpCodecCapability> {
    let requested_mime = format!("video/{}", requested.to_lowercase());
    let capabilities = factory.get_rtp_sender_capabilities(MediaType::Video);
    let producible = factory.video_encoder_codecs(VideoEncoderBackend::Auto);
    let is_producible = |mime: &str| {
        producible
            .iter()
            .any(|codec| mime == format!("video/{}", codec.as_str()))
    };

    let mut matched = Vec::new();
    let mut partial = Vec::new();
    let mut producible_codecs = Vec::new();
    for codec in &capabilities.codecs {
        let mime = codec.mime_type.to_lowercase();
        if mime == requested_mime {
            // As the SDK: Constrained Baseline (42e01f) first, the rest after it.
            if codec
                .sdp_fmtp_line
                .as_ref()
                .is_some_and(|line| line.contains("profile-level-id=42e01f"))
            {
                matched.push(codec.clone());
            } else {
                partial.push(codec.clone());
            }
        } else if is_producible(&mime) {
            producible_codecs.push(codec.clone());
        }
    }
    matched.append(&mut partial);
    if matched.is_empty() {
        matched = producible_codecs;
    } else if let Some(backup) = backup {
        let backup_mime = format!("video/{}", backup.to_lowercase());
        let mut backups: Vec<_> = capabilities
            .codecs
            .iter()
            .filter(|codec| codec.mime_type.to_lowercase() == backup_mime)
            .cloned()
            .collect();
        backups.sort_by_key(|codec| {
            !codec
                .sdp_fmtp_line
                .as_ref()
                .is_some_and(|line| line.contains("profile-level-id=42e01f"))
        });
        matched.extend(backups);
    }
    matched
}

/// Negotiates a video track with `requested` preferred and `backup` after it,
/// then pushes frames until the sender reports one encoded. Returns what the
/// offer listed and what the encoder used.
pub async fn offer_and_loopback(
    requested: &str,
    backup: Option<&str>,
) -> Result<Negotiation, String> {
    negotiate(requested, backup, None).await
}

/// [`offer_and_loopback`] with the sender marked for an encoder tap. Goes on
/// pushing frames until the tap delivers one, then appends a second offer, made
/// after the encoder was switched to the tagged format, to `offer`.
pub async fn offer_and_loopback_tapped(
    requested: &str,
    tap: &EncoderTap,
) -> Result<(Negotiation, Option<EncodedFrame>), String> {
    let frames = tap.attach(64);
    let mut tapped = None;
    let negotiation = negotiate(requested, None, Some((tap, &frames, &mut tapped))).await?;
    Ok((negotiation, tapped))
}

type Tapped<'a> = (
    &'a EncoderTap,
    &'a Receiver<EncodedFrame>,
    &'a mut Option<EncodedFrame>,
);

async fn negotiate(
    requested: &str,
    backup: Option<&str>,
    mut tapped: Option<Tapped<'_>>,
) -> Result<Negotiation, String> {
    let factory = PeerConnectionFactory::default();
    let local = factory
        .create_peer_connection(RtcConfiguration::default())
        .map_err(|error| format!("the publishing peer connection: {error:?}"))?;
    let remote = factory
        .create_peer_connection(RtcConfiguration::default())
        .map_err(|error| format!("the receiving peer connection: {error:?}"))?;
    forward_candidates(&local, &remote);
    forward_candidates(&remote, &local);

    let source = NativeVideoSource::new(
        VideoResolution {
            width: 1280,
            height: 720,
        },
        true,
    );
    let track = factory.create_video_track("screen share", source.clone());
    let transceiver = local
        .add_transceiver(
            MediaStreamTrack::from(track),
            RtpTransceiverInit {
                direction: RtpTransceiverDirection::SendOnly,
                stream_ids: Vec::new(),
                send_encodings: vec![RtpEncodingParameters {
                    rid: "f".to_owned(),
                    active: true,
                    max_bitrate: Some(2_000_000),
                    max_framerate: Some(30.0),
                    ..Default::default()
                }],
            },
        )
        .map_err(|error| format!("adding the video transceiver: {error:?}"))?;
    // Auto is what a screen share publishes with.
    match &tapped {
        Some((tap, ..)) => transceiver
            .sender()
            .set_video_encoder_tap(VideoEncoderBackend::Auto, tap),
        None => transceiver
            .sender()
            .set_video_encoder_backend(VideoEncoderBackend::Auto),
    }
    transceiver
        .set_codec_preferences(codec_preferences(&factory, requested, backup))
        .map_err(|error| format!("setting the codec preferences: {error:?}"))?;

    let offer = local
        .create_offer(OfferOptions {
            ice_restart: false,
            offer_to_receive_audio: None,
            offer_to_receive_video: None,
        })
        .await
        .map_err(|error| format!("creating the offer: {error:?}"))?;
    let offer_sdp = offer.to_string();
    local
        .set_local_description(offer.clone())
        .await
        .map_err(|error| format!("the publishing side's local offer: {error:?}"))?;

    remote
        .set_remote_description(offer)
        .await
        .map_err(|error| format!("the receiving side's remote offer: {error:?}"))?;
    let answer = remote
        .create_answer(AnswerOptions::default())
        .await
        .map_err(|error| format!("creating the answer: {error:?}"))?;
    remote
        .set_local_description(answer.clone())
        .await
        .map_err(|error| format!("the receiving side's local answer: {error:?}"))?;
    local
        .set_remote_description(answer)
        .await
        .map_err(|error| format!("the publishing side's remote answer: {error:?}"))?;

    // Push frames until the sender's encoder has produced one. Once the answer
    // is set the send stream encodes whether or not ICE has connected, and a
    // codec that failed to initialize shows here as the next one in the list.
    let mut frame = VideoFrame::new(
        VideoRotation::VideoRotation0,
        I420Buffer::new_black(1280, 720),
    );
    let epoch = Instant::now();
    let mut last = Negotiation {
        offer: offer_sdp,
        codec: None,
        encoder: None,
        frames_encoded: 0,
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        frame.timestamp_us = epoch.elapsed().as_micros() as i64;
        source.capture_frame(&frame);
        if let Ok(stats) = local.get_stats().await
            && let Some(outbound) = outbound_video(&stats)
        {
            last.codec = Some(outbound.mime_type);
            last.encoder = Some(outbound.encoder);
            last.frames_encoded = outbound.frames_encoded;
            if outbound.frames_encoded > 0 && tapped.is_none() {
                break;
            }
        }
        if let Some((_, frames, got)) = &mut tapped
            && let Ok(frame) = frames.try_recv()
        {
            **got = Some(frame);
            let again = local
                .create_offer(OfferOptions {
                    ice_restart: false,
                    offer_to_receive_audio: None,
                    offer_to_receive_video: None,
                })
                .await
                .map_err(|error| format!("creating the second offer: {error:?}"))?;
            last.offer.push_str(&again.to_string());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(last)
}

/// Gives `to` every ICE candidate `from` gathers. Host candidates are enough
/// for two peer connections in one process.
pub fn forward_candidates(from: &PeerConnection, to: &PeerConnection) {
    let handle = tokio::runtime::Handle::current();
    let to = to.clone();
    from.on_ice_candidate(Some(Box::new(move |candidate| {
        let handle = handle.clone();
        let to = to.clone();
        handle.spawn(async move {
            let _ = to.add_ice_candidate(candidate).await;
        });
    })));
}

struct Outbound {
    mime_type: String,
    encoder: String,
    frames_encoded: u32,
}

fn outbound_video(stats: &[RtcStats]) -> Option<Outbound> {
    let codecs: HashMap<&str, &str> = stats
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::Codec(codec) => Some((codec.rtc.id.as_str(), codec.codec.mime_type.as_str())),
            _ => None,
        })
        .collect();
    stats.iter().find_map(|stat| match stat {
        RtcStats::OutboundRtp(outbound)
            if outbound.stream.kind == "video" && !outbound.stream.codec_id.is_empty() =>
        {
            let mime_type = codecs.get(outbound.stream.codec_id.as_str())?;
            Some(Outbound {
                mime_type: (*mime_type).to_owned(),
                encoder: outbound.outbound.encoder_implementation.clone(),
                frames_encoded: outbound.outbound.frames_encoded,
            })
        }
        _ => None,
    })
}

/// The first video codec of an SDP, as `(payload type, "H264/90000")`. The
/// offer lists codecs in preference order, so this is what a sender would
/// encode.
pub fn first_video_codec(sdp: &str) -> Option<(u32, String)> {
    video_codecs(sdp).into_iter().next()
}

/// Every video codec of an SDP in the m-line's order.
pub fn video_codecs(sdp: &str) -> Vec<(u32, String)> {
    let mut in_video = false;
    let mut codecs = Vec::new();
    for line in sdp.lines() {
        if line.starts_with("m=") {
            in_video = line.starts_with("m=video ");
            continue;
        }
        if !in_video {
            continue;
        }
        if let Some(rest) = line.strip_prefix("a=rtpmap:") {
            let mut fields = rest.split_whitespace();
            let (Some(pt), Some(codec)) = (fields.next(), fields.next()) else {
                continue;
            };
            if let Ok(pt) = pt.parse() {
                codecs.push((pt, codec.to_owned()));
            }
        }
    }
    codecs
}

/// The `a=fmtp:` line of one video codec, if the SDP has one.
pub fn video_fmtp(sdp: &str, payload_type: u32) -> Option<String> {
    let prefix = format!("a=fmtp:{payload_type} ");
    sdp.lines()
        .find_map(|line| line.strip_prefix(&prefix).map(str::to_owned))
}
