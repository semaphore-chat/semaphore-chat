//! What is measured: per-track video stats, share send stats and diagnostics.

use super::*;

/// What [`LiveKitEngine::share_send_stats`] reads.
#[derive(Debug, Clone, Default)]
pub struct ShareSendStats {
    /// The publisher's bandwidth estimate (its candidate pairs' highest `availableOutgoingBitrate`).
    pub available_outgoing_bps: f64,
    pub layers: Vec<ShareLayerStats>,
}

/// One simulcast layer of the share, as its outbound RTP stats report it.
#[derive(Debug, Clone, Default)]
pub struct ShareLayerStats {
    pub rid: String,
    pub width: u32,
    pub height: u32,
    pub bytes_sent: u64,
    pub target_bps: f64,
    pub encoder: String,
}

impl LiveKitEngine {
    pub fn video_stats(&self) -> Vec<TrackVideoStats> {
        lock(&self.inner.video_pumps)
            .iter()
            .map(|(sid, pump)| TrackVideoStats {
                track_sid: sid.clone(),
                identity: pump.identity.clone(),
                is_screen_share: pump.is_screen_share,
                frames: pump.counters.frames.load(Ordering::Relaxed),
                width: pump.counters.width.load(Ordering::Relaxed),
                height: pump.counters.height.load(Ordering::Relaxed),
            })
            .collect()
    }

    /// The codec each received video track decodes ("h264", "vp8"), from WebRTC's inbound stats.
    /// For rigs checking which sender a viewer ended up with.
    pub async fn inbound_video_codecs(&self) -> HashMap<String, String> {
        self.inbound_video()
            .await
            .into_iter()
            .map(|(sid, (codec, _))| (sid, codec))
            .collect()
    }

    /// The codec of each received video track and the frames its receive stream has decoded, from
    /// WebRTC's inbound stats. The count starts again at zero if WebRTC recreates the stream.
    pub async fn inbound_video(&self) -> HashMap<String, (String, u32)> {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let Some(room) = inner.current_room() else {
                return HashMap::new();
            };
            let mut codecs = HashMap::new();
            for participant in room.remote_participants().values() {
                for (sid, publication) in participant.track_publications() {
                    let Some(RemoteTrack::Video(track)) = publication.track() else {
                        continue;
                    };
                    let Ok(stats) = track.get_stats().await else {
                        continue;
                    };
                    let inbound = stats.iter().find_map(|stat| match stat {
                        livekit::webrtc::stats::RtcStats::InboundRtp(inbound)
                            if inbound.stream.kind == "video" =>
                        {
                            Some((
                                inbound.stream.codec_id.clone(),
                                inbound.inbound.frames_decoded,
                            ))
                        }
                        _ => None,
                    });
                    let Some((codec_id, frames_decoded)) = inbound else {
                        continue;
                    };
                    let codec = stats.iter().find_map(|stat| match stat {
                        livekit::webrtc::stats::RtcStats::Codec(codec)
                            if codec.rtc.id == codec_id =>
                        {
                            codec
                                .codec
                                .mime_type
                                .split_once('/')
                                .map_or(codec.codec.mime_type.clone(), |(_, name)| name.to_owned())
                                .to_lowercase()
                                .into()
                        }
                        _ => None,
                    });
                    if let Some(codec) = codec {
                        codecs.insert(sid.to_string(), (codec, frames_decoded));
                    }
                }
            }
            codecs
        });
        task.await.unwrap_or_default()
    }

    /// The screen share's sending side from WebRTC's stats, so a rig can check what really went
    /// out: each layer's bytes and target, and the publisher's `availableOutgoingBitrate`. `None`
    /// without a share.
    pub async fn share_send_stats(&self) -> Option<ShareSendStats> {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            use livekit::webrtc::stats::RtcStats;
            let (room, track) = inner.share_track()?;
            let stats = track.get_stats().await.ok()?;
            let publisher = room.get_stats().await.ok()?.publisher_stats;
            let available_outgoing_bps = publisher
                .iter()
                .filter_map(|stat| match stat {
                    RtcStats::CandidatePair(pair) => {
                        Some(pair.candidate_pair.available_outgoing_bitrate)
                    }
                    _ => None,
                })
                .fold(0.0, f64::max);
            let layers = stats
                .iter()
                .filter_map(|stat| match stat {
                    RtcStats::OutboundRtp(outbound) if outbound.stream.kind == "video" => {
                        Some(ShareLayerStats {
                            rid: outbound.outbound.rid.clone(),
                            width: outbound.outbound.frame_width,
                            height: outbound.outbound.frame_height,
                            bytes_sent: outbound.sent.bytes_sent,
                            target_bps: outbound.outbound.target_bitrate,
                            encoder: outbound.outbound.encoder_implementation.clone(),
                        })
                    }
                    _ => None,
                })
                .collect();
            Some(ShareSendStats {
                available_outgoing_bps,
                layers,
            })
        });
        task.await.ok().flatten()
    }

    /// Inbound bytes per video track from WebRTC's stats, so a rig can check what really arrived.
    pub async fn inbound_video_bytes(&self) -> HashMap<String, u64> {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let Some(room) = inner.current_room() else {
                return HashMap::new();
            };
            let mut totals = HashMap::new();
            for participant in room.remote_participants().values() {
                for (sid, publication) in participant.track_publications() {
                    let Some(RemoteTrack::Video(track)) = publication.track() else {
                        continue;
                    };
                    if let Ok(stats) = track.get_stats().await {
                        let bytes = stats
                            .iter()
                            .filter_map(|stat| match stat {
                                livekit::webrtc::stats::RtcStats::InboundRtp(inbound) => {
                                    Some(inbound.inbound.bytes_received)
                                }
                                _ => None,
                            })
                            .sum();
                        totals.insert(sid.to_string(), bytes);
                    }
                }
            }
            totals
        });
        task.await.unwrap_or_default()
    }
}

impl Inner {
    pub(super) async fn diagnostics(&self) -> Option<MediaDiagnostics> {
        let room = self.current_room()?;
        let stats = match room.get_stats().await {
            Ok(stats) => stats,
            Err(error) => {
                log::debug!("no call stats: {error}");
                return None;
            }
        };
        let previous = *lock(&self.last_totals);
        let (diagnostics, totals) = diagnostics::summarize(
            &stats.publisher_stats,
            &stats.subscriber_stats,
            previous,
            Instant::now(),
        );
        *lock(&self.last_totals) = Some(totals);
        Some(diagnostics)
    }
}
