//! W4: what the debug panel shows about the call (`MediaEngine::diagnostics`), from WebRTC's stats
//! of the two peer connections (publisher and subscriber).
//!
//! - Candidate types: the selected pair's local and remote ICE candidates, on each connection.
//! - RTT: the publisher's selected pair (the subscriber's when not publishing); `None` until ICE
//!   has measured one.
//! - Loss: what we receive, lost / (received + lost) over the call, else what the SFU says it lost
//!   of ours (remote-inbound `fractionLost`).
//! - Codec: what our audio goes out as, else what audio comes in as, `opus` rather than
//!   `audio/opus`.
//! - Jitter: the audio we receive, the worst stream's interarrival jitter.
//! - Sending: the largest video layer we send (camera or screen), while one is going out.
//! - Bitrates: transport bytes since the previous call of this, so the first is `None`.

use livekit::webrtc::stats::{
    CandidatePairStats, IceCandidatePairState, IceCandidateType, QualityLimitationReason, RtcStats,
};
use semaphore_core::model::{MediaDiagnostics, SendingVideo};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

/// Byte totals at a moment, for the next call's bitrates.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Totals {
    pub at: Instant,
    pub received: u64,
    pub sent: u64,
}

fn candidate_name(kind: IceCandidateType) -> &'static str {
    match kind {
        IceCandidateType::Host => "host",
        IceCandidateType::Srflx => "srflx",
        IceCandidateType::Prflx => "prflx",
        IceCandidateType::Relay => "relay",
    }
}

/// The transport's selected candidate pair, else a nominated pair that succeeded.
fn selected_pair(stats: &[RtcStats]) -> Option<&CandidatePairStats> {
    let chosen: Vec<&str> = stats
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::Transport(transport)
                if !transport.transport.selected_candidate_pair_id.is_empty() =>
            {
                Some(transport.transport.selected_candidate_pair_id.as_str())
            }
            _ => None,
        })
        .collect();
    stats.iter().find_map(|stat| match stat {
        RtcStats::CandidatePair(pair)
            if chosen.contains(&pair.rtc.id.as_str())
                || (chosen.is_empty()
                    && pair.candidate_pair.nominated
                    && pair.candidate_pair.state == Some(IceCandidatePairState::Succeeded)) =>
        {
            Some(pair)
        }
        _ => None,
    })
}

/// The selected pair's (local, remote) candidate types and RTT in ms.
fn selected(stats: &[RtcStats]) -> (Vec<&'static str>, Option<u32>) {
    let pair = selected_pair(stats);
    let Some(pair) = pair else {
        return (Vec::new(), None);
    };
    let mut kinds = Vec::new();
    for stat in stats {
        let candidate = match stat {
            RtcStats::LocalCandidate(local)
                if local.rtc.id == pair.candidate_pair.local_candidate_id =>
            {
                &local.local_candidate
            }
            RtcStats::RemoteCandidate(remote)
                if remote.rtc.id == pair.candidate_pair.remote_candidate_id =>
            {
                &remote.remote_candidate
            }
            _ => continue,
        };
        if let Some(kind) = candidate.candidate_type {
            kinds.push(candidate_name(kind));
        }
    }
    // The latest measurement; early in a call only the average over the responses so far.
    let pair = &pair.candidate_pair;
    let rtt = if pair.current_round_trip_time > 0.0 {
        pair.current_round_trip_time
    } else if pair.responses_received > 0 {
        pair.total_round_trip_time / pair.responses_received as f64
    } else {
        0.0
    };
    let rtt = (rtt > 0.0).then(|| (rtt * 1000.0).round() as u32);
    (kinds, rtt)
}

fn codec_of(stats: &[RtcStats], codec_id: &str) -> Option<String> {
    stats.iter().find_map(|stat| match stat {
        RtcStats::Codec(codec) if codec.rtc.id == codec_id => {
            let mime = &codec.codec.mime_type;
            Some(
                mime.split_once('/')
                    .map_or(mime.as_str(), |(_, name)| name)
                    .to_lowercase(),
            )
        }
        _ => None,
    })
}

fn transport_bytes(stats: &[RtcStats]) -> (u64, u64) {
    stats
        .iter()
        .fold((0, 0), |(received, sent), stat| match stat {
            RtcStats::Transport(transport) => (
                received + transport.transport.bytes_received,
                sent + transport.transport.bytes_sent,
            ),
            _ => (received, sent),
        })
}

/// Bytes each outbound video stream had sent at a moment, by stats id, for the next share
/// bitrate line's actual rates.
#[derive(Debug, Clone)]
pub(crate) struct LayerBytes {
    pub at: Instant,
    pub bytes: HashMap<String, u64>,
}

fn mbps(bps: f64) -> String {
    format!("{:.1}M", bps / 1_000_000.0)
}

fn quality_name(reason: QualityLimitationReason) -> &'static str {
    match reason {
        QualityLimitationReason::None => "none",
        QualityLimitationReason::Cpu => "cpu",
        QualityLimitationReason::Bandwidth => "bandwidth",
        QualityLimitationReason::Other => "other",
    }
}

/// `type protocol` of a candidate (`srflx udp`), `?` when the stats lack it. Never its address or
/// port: voice.log is a log users attach to reports, and a srflx candidate's address is their
/// public IP.
fn candidate_text(stats: &[RtcStats], id: &str) -> String {
    stats
        .iter()
        .find_map(|stat| {
            let candidate = match stat {
                RtcStats::LocalCandidate(local) if local.rtc.id == id => &local.local_candidate,
                RtcStats::RemoteCandidate(remote) if remote.rtc.id == id => {
                    &remote.remote_candidate
                }
                _ => return None,
            };
            Some(format!(
                "{} {}",
                candidate.candidate_type.map_or("?", candidate_name),
                candidate.protocol
            ))
        })
        .unwrap_or_else(|| "?".into())
}

/// A share bitrate sample: the voice-log line, the bytes for the next sample's rates, and what a
/// change of should be logged at once (the selected pair and each layer's quality limitation).
#[derive(Debug, Clone)]
pub(crate) struct ShareBitrate {
    pub line: String,
    pub bytes: LayerBytes,
    pub signature: String,
}

/// How often the share bitrate line is written: every sample (10 s) for the first minute of a
/// share, then once a minute, and at once when the pair or a quality limitation changes. A share
/// that runs all afternoon must not push the join and reconnect events out of voice.log.
pub(crate) const SHARE_LINE_FULL_RATE_FOR: Duration = Duration::from_secs(60);
pub(crate) const SHARE_LINE_EVERY_AFTER: Duration = Duration::from_secs(60);

/// Whether this sample's line is written: `since_start` since the share's first sample,
/// `since_logged` since the last line written (`None`: none yet), `changed` when the signature
/// differs from the last line's.
pub(crate) fn share_line_due(
    since_start: Duration,
    since_logged: Option<Duration>,
    changed: bool,
) -> bool {
    let Some(since_logged) = since_logged else {
        return true;
    };
    // The pump ticks every 10 s and a tick can come a little early: 5 s of slack.
    changed
        || since_start < SHARE_LINE_FULL_RATE_FOR
        || since_logged + Duration::from_secs(5) >= SHARE_LINE_EVERY_AFTER
}

/// The share bitrate line's state between samples: when the share's first sample came, the last
/// line written and its signature, and the bytes for the next sample's rates.
#[derive(Debug, Default)]
pub(crate) struct ShareBitrateLog {
    started: Option<Instant>,
    logged: Option<(Instant, String)>,
    bytes: Option<LayerBytes>,
}

impl ShareBitrateLog {
    /// Takes one sample (every 10 s while a share runs) and returns the line when it is due
    /// ([`share_line_due`]). Rates are always over the last sample, whether it was logged or not.
    pub(crate) fn sample(
        &mut self,
        share: &[RtcStats],
        publisher: &[RtcStats],
        now: Instant,
    ) -> Option<String> {
        let sample = share_bitrate_line(share, publisher, self.bytes.as_ref(), now);
        self.bytes = Some(sample.bytes);
        let started = *self.started.get_or_insert(now);
        let due = share_line_due(
            now.saturating_duration_since(started),
            self.logged
                .as_ref()
                .map(|(at, _)| now.saturating_duration_since(*at)),
            self.logged
                .as_ref()
                .is_some_and(|(_, signature)| *signature != sample.signature),
        );
        if !due {
            return None;
        }
        self.logged = Some((now, sample.signature));
        Some(sample.line)
    }
}

/// One line for the voice log while a screen share runs (see [`share_line_due`]): what the bandwidth estimator
/// allows (`availableOutgoingBitrate` of the publisher's selected pair), each layer's target and
/// actual send rate and quality limitation, and the selected pair with how often it changed.
/// `share` is the share's sender stats, `publisher` the publisher connection's. Actual rates come
/// from the bytes since `previous` (`?` on the first line, or for a stream it didn't have).
pub(crate) fn share_bitrate_line(
    share: &[RtcStats],
    publisher: &[RtcStats],
    previous: Option<&LayerBytes>,
    now: Instant,
) -> ShareBitrate {
    let pair = selected_pair(publisher);
    let mut line = format!(
        "screen share: bwe avail={}",
        pair.map_or("?".into(), |pair| mbps(
            pair.candidate_pair.available_outgoing_bitrate
        ))
    );
    let mut layers: Vec<_> = share
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::OutboundRtp(outbound) if outbound.stream.kind == "video" => Some(outbound),
            _ => None,
        })
        .collect();
    // Top layer first: the one replay and most viewers use.
    layers.sort_by_key(|outbound| std::cmp::Reverse(outbound.outbound.frame_width));
    let mut bytes = HashMap::new();
    let mut signature = pair.map_or("?".into(), |pair| pair.rtc.id.clone());
    for outbound in layers {
        let sent = outbound.sent.bytes_sent;
        bytes.insert(outbound.rtc.id.clone(), sent);
        let actual = previous
            .and_then(|previous| {
                let before = *previous.bytes.get(&outbound.rtc.id)?;
                let seconds = now.checked_duration_since(previous.at)?.as_secs_f64();
                (seconds > 0.0).then(|| sent.saturating_sub(before) as f64 * 8.0 / seconds)
            })
            .map_or("?".into(), mbps);
        let o = &outbound.outbound;
        signature.push_str(&format!(
            " {}:{}",
            o.rid,
            quality_name(o.quality_limitation_reason)
        ));
        line.push_str(&format!(
            " | {} {}x{}@{:.0} tgt={} act={actual} ql={}",
            if o.rid.is_empty() { "-" } else { &o.rid },
            o.frame_width,
            o.frame_height,
            o.frames_per_second,
            mbps(o.target_bitrate),
            quality_name(o.quality_limitation_reason),
        ));
    }
    match pair {
        Some(pair) => {
            let changes: u32 = publisher
                .iter()
                .filter_map(|stat| match stat {
                    RtcStats::Transport(transport) => {
                        Some(transport.transport.selected_candidate_pair_changes)
                    }
                    _ => None,
                })
                .sum();
            line.push_str(&format!(
                " | pair {} -> {} changes={changes}",
                candidate_text(publisher, &pair.candidate_pair.local_candidate_id),
                candidate_text(publisher, &pair.candidate_pair.remote_candidate_id),
            ));
        }
        None => line.push_str(" | pair ?"),
    }
    ShareBitrate {
        line,
        bytes: LayerBytes { at: now, bytes },
        signature,
    }
}

pub(crate) fn summarize(
    publisher: &[RtcStats],
    subscriber: &[RtcStats],
    previous: Option<Totals>,
    now: Instant,
) -> (MediaDiagnostics, Totals) {
    let (publisher_kinds, publisher_rtt) = selected(publisher);
    let (subscriber_kinds, subscriber_rtt) = selected(subscriber);
    let candidate_types: BTreeSet<&str> = publisher_kinds
        .into_iter()
        .chain(subscriber_kinds)
        .collect();

    let (mut received, mut lost) = (0u64, 0i64);
    let mut jitter: Option<f64> = None;
    let mut inbound_codec = None;
    for stat in subscriber {
        if let RtcStats::InboundRtp(inbound) = stat
            && inbound.stream.kind == "audio"
        {
            received += inbound.received.packets_received;
            lost += inbound.received.packets_lost.max(0);
            if inbound.received.packets_received > 0 {
                jitter = Some(jitter.unwrap_or(0.0).max(inbound.received.jitter));
            }
            inbound_codec =
                inbound_codec.or_else(|| codec_of(subscriber, &inbound.stream.codec_id));
        }
    }
    let packet_loss_pct = if received + lost as u64 > 0 {
        Some(lost as f32 / (received + lost as u64) as f32 * 100.0)
    } else {
        publisher.iter().find_map(|stat| match stat {
            RtcStats::RemoteInboundRtp(remote) if remote.stream.kind == "audio" => {
                Some(remote.remote_inbound.fraction_lost as f32 * 100.0)
            }
            _ => None,
        })
    };
    let jitter_ms = jitter.map(|seconds| (seconds * 1000.0).round() as u32);
    let sending = publisher
        .iter()
        .filter_map(|stat| match stat {
            RtcStats::OutboundRtp(outbound)
                if outbound.stream.kind == "video"
                    && outbound.outbound.frame_width > 0
                    && outbound.outbound.frame_height > 0 =>
            {
                Some(SendingVideo {
                    width: outbound.outbound.frame_width,
                    height: outbound.outbound.frame_height,
                    fps: outbound.outbound.frames_per_second.round() as u32,
                })
            }
            _ => None,
        })
        .max_by_key(|video| (video.width * video.height, video.fps));
    let outbound_codec = publisher.iter().find_map(|stat| match stat {
        RtcStats::OutboundRtp(outbound) if outbound.stream.kind == "audio" => {
            codec_of(publisher, &outbound.stream.codec_id)
        }
        _ => None,
    });

    let (publisher_in, publisher_out) = transport_bytes(publisher);
    let (subscriber_in, subscriber_out) = transport_bytes(subscriber);
    let totals = Totals {
        at: now,
        received: publisher_in + subscriber_in,
        sent: publisher_out + subscriber_out,
    };
    let rate = |now_bytes: u64, then_bytes: u64, then: Instant| {
        let ms = now.duration_since(then).as_millis() as u64;
        // A new call starts the counters again: no rate across that.
        (ms > 0 && now_bytes >= then_bytes).then(|| ((now_bytes - then_bytes) * 8 / ms) as u32)
    };
    let (bitrate_in_kbps, bitrate_out_kbps) = match previous {
        Some(before) => (
            rate(totals.received, before.received, before.at),
            rate(totals.sent, before.sent, before.at),
        ),
        None => (None, None),
    };
    (
        MediaDiagnostics {
            candidate_types: candidate_types.into_iter().map(str::to_owned).collect(),
            rtt_ms: publisher_rtt.or(subscriber_rtt),
            packet_loss_pct,
            jitter_ms,
            sending,
            audio_codec: outbound_codec.or(inbound_codec),
            bitrate_in_kbps,
            bitrate_out_kbps,
        },
        totals,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use livekit::webrtc::stats::*;
    use std::time::Duration;

    fn rtc(id: &str) -> dictionaries::RtcStats {
        dictionaries::RtcStats {
            id: id.into(),
            timestamp: 0,
        }
    }

    /// One peer connection: a transport whose selected pair is CP1 (L1 to R1), a second pair
    /// that isn't selected, and audio of `kind` going one way.
    fn connection(
        local: IceCandidateType,
        remote: IceCandidateType,
        received_bytes: u64,
        rtt_s: f64,
    ) -> Vec<RtcStats> {
        let mut transport = TransportStats {
            rtc: rtc("T1"),
            ..Default::default()
        };
        transport.transport.selected_candidate_pair_id = "CP1".into();
        transport.transport.bytes_received = received_bytes;
        transport.transport.bytes_sent = received_bytes / 2;
        let mut chosen = CandidatePairStats {
            rtc: rtc("CP1"),
            ..Default::default()
        };
        chosen.candidate_pair.local_candidate_id = "L1".into();
        chosen.candidate_pair.remote_candidate_id = "R1".into();
        chosen.candidate_pair.current_round_trip_time = rtt_s;
        let mut other = chosen.clone();
        other.rtc = rtc("CP2");
        other.candidate_pair.local_candidate_id = "L2".into();
        let mut local_candidate = LocalCandidateStats {
            rtc: rtc("L1"),
            ..Default::default()
        };
        local_candidate.local_candidate.candidate_type = Some(local);
        let mut unused = LocalCandidateStats {
            rtc: rtc("L2"),
            ..Default::default()
        };
        unused.local_candidate.candidate_type = Some(IceCandidateType::Prflx);
        let mut remote_candidate = RemoteCandidateStats {
            rtc: rtc("R1"),
            ..Default::default()
        };
        remote_candidate.remote_candidate.candidate_type = Some(remote);
        vec![
            RtcStats::Transport(transport),
            RtcStats::CandidatePair(chosen),
            RtcStats::CandidatePair(other),
            RtcStats::LocalCandidate(local_candidate),
            RtcStats::LocalCandidate(unused),
            RtcStats::RemoteCandidate(remote_candidate),
        ]
    }

    fn opus(id: &str) -> RtcStats {
        let mut codec = CodecStats {
            rtc: rtc(id),
            ..Default::default()
        };
        codec.codec.mime_type = "audio/opus".into();
        RtcStats::Codec(codec)
    }

    #[test]
    fn reads_the_selected_path_loss_codec_and_rates() {
        let mut publisher = connection(IceCandidateType::Host, IceCandidateType::Host, 1000, 0.042);
        let mut outbound = OutboundRtpStats::default();
        outbound.stream.kind = "audio".into();
        outbound.stream.codec_id = "C1".into();
        publisher.push(RtcStats::OutboundRtp(outbound));
        publisher.push(opus("C1"));
        let mut subscriber =
            connection(IceCandidateType::Srflx, IceCandidateType::Relay, 2000, 0.0);
        let mut inbound = InboundRtpStats::default();
        inbound.stream.kind = "audio".into();
        inbound.received.packets_received = 95;
        inbound.received.packets_lost = 5;
        inbound.received.jitter = 0.0124;
        subscriber.push(RtcStats::InboundRtp(inbound));
        let mut video = InboundRtpStats::default();
        video.stream.kind = "video".into();
        video.received.packets_lost = 1000;
        subscriber.push(RtcStats::InboundRtp(video));

        let start = Instant::now();
        let (first, totals) = summarize(&publisher, &subscriber, None, start);
        assert_eq!(first.candidate_types, vec!["host", "relay", "srflx"]);
        assert_eq!(first.rtt_ms, Some(42));
        assert_eq!(first.packet_loss_pct, Some(5.0));
        assert_eq!(first.jitter_ms, Some(12));
        assert_eq!(first.sending, None);
        assert_eq!(first.audio_codec.as_deref(), Some("opus"));
        assert_eq!(
            (first.bitrate_in_kbps, first.bitrate_out_kbps),
            (None, None)
        );
        assert_eq!((totals.received, totals.sent), (3000, 1500));

        // One second later, 125 kB more in: 1000 kbps.
        let later = start + Duration::from_secs(1);
        let publisher = connection(IceCandidateType::Host, IceCandidateType::Host, 1000, 0.042);
        let subscriber = connection(
            IceCandidateType::Srflx,
            IceCandidateType::Relay,
            127_000,
            0.0,
        );
        let (second, _) = summarize(&publisher, &subscriber, Some(totals), later);
        assert_eq!(second.bitrate_in_kbps, Some(1000));
        assert_eq!(second.bitrate_out_kbps, Some(500));
        // Counters that went back (a new call) give no rate.
        let (reset, _) = summarize(&[], &[], Some(totals), later);
        assert_eq!(reset.bitrate_in_kbps, None);
    }

    #[test]
    fn early_in_a_call_the_average_round_trip_stands_in() {
        let mut stats = connection(IceCandidateType::Host, IceCandidateType::Host, 0, 0.0);
        let RtcStats::CandidatePair(pair) = &mut stats[1] else {
            unreachable!("connection() puts the selected pair second");
        };
        pair.candidate_pair.total_round_trip_time = 0.09;
        pair.candidate_pair.responses_received = 3;
        let (diagnostics, _) = summarize(&stats, &[], None, Instant::now());
        assert_eq!(diagnostics.rtt_ms, Some(30));
        let fresh = connection(IceCandidateType::Host, IceCandidateType::Host, 0, 0.0);
        assert_eq!(summarize(&fresh, &[], None, Instant::now()).0.rtt_ms, None);
    }

    fn video_out(width: u32, height: u32, fps: f64) -> RtcStats {
        let mut outbound = OutboundRtpStats::default();
        outbound.stream.kind = "video".into();
        outbound.outbound.frame_width = width;
        outbound.outbound.frame_height = height;
        outbound.outbound.frames_per_second = fps;
        RtcStats::OutboundRtp(outbound)
    }

    #[test]
    fn sending_is_the_largest_video_layer_going_out() {
        let publisher = vec![
            video_out(640, 360, 15.0),
            video_out(1920, 1080, 29.7),
            // A paused layer reports no size.
            video_out(0, 0, 0.0),
        ];
        let (diagnostics, _) = summarize(&publisher, &[], None, Instant::now());
        assert_eq!(
            diagnostics.sending,
            Some(SendingVideo {
                width: 1920,
                height: 1080,
                fps: 30
            })
        );
        let paused = vec![video_out(0, 0, 0.0)];
        assert_eq!(
            summarize(&paused, &[], None, Instant::now()).0.sending,
            None
        );
    }

    #[test]
    fn nothing_known_is_nothing_said() {
        let (empty, _) = summarize(&[], &[], None, Instant::now());
        assert_eq!(empty, MediaDiagnostics::default());
    }

    #[test]
    fn loss_falls_back_to_what_the_sfu_reports() {
        let mut remote = RemoteInboundRtpStats::default();
        remote.stream.kind = "audio".into();
        remote.remote_inbound.fraction_lost = 0.25;
        let (diagnostics, _) = summarize(
            &[RtcStats::RemoteInboundRtp(remote)],
            &[],
            None,
            Instant::now(),
        );
        assert_eq!(diagnostics.packet_loss_pct, Some(25.0));
    }

    fn layer(id: &str, rid: &str, width: u32, target_bps: f64, sent: u64) -> RtcStats {
        let mut outbound = OutboundRtpStats {
            rtc: rtc(id),
            ..Default::default()
        };
        outbound.stream.kind = "video".into();
        outbound.outbound.rid = rid.into();
        outbound.outbound.frame_width = width;
        outbound.outbound.frame_height = width * 9 / 16;
        outbound.outbound.frames_per_second = 60.0;
        outbound.outbound.target_bitrate = target_bps;
        outbound.sent.bytes_sent = sent;
        RtcStats::OutboundRtp(outbound)
    }

    /// The publisher connection of `connection`, with addresses, ports, protocols, an estimate
    /// and two pair changes.
    fn publisher_path() -> Vec<RtcStats> {
        let mut stats = connection(IceCandidateType::Host, IceCandidateType::Host, 0, 0.001);
        for stat in &mut stats {
            match stat {
                RtcStats::Transport(transport) => {
                    transport.transport.selected_candidate_pair_changes = 2;
                }
                RtcStats::CandidatePair(pair) if pair.rtc.id == "CP1" => {
                    pair.candidate_pair.available_outgoing_bitrate = 47_595_000.0;
                }
                RtcStats::LocalCandidate(local) if local.rtc.id == "L1" => {
                    local.local_candidate.address = "192.168.1.10".into();
                    local.local_candidate.port = 51000;
                    local.local_candidate.protocol = "udp".into();
                }
                RtcStats::RemoteCandidate(remote) => {
                    remote.remote_candidate.address = "192.168.1.2".into();
                    remote.remote_candidate.port = 7882;
                    remote.remote_candidate.protocol = "udp".into();
                }
                _ => {}
            }
        }
        stats
    }

    #[test]
    fn the_share_bitrate_line_has_the_estimate_each_layer_and_the_path() {
        let start = Instant::now();
        let first = vec![
            layer("O-q", "q", 860, 692_000.0, 1_000),
            layer("O-f", "f", 3440, 17_300_000.0, 1_000),
            layer("O-h", "h", 1720, 2_912_000.0, 1_000),
        ];
        let ShareBitrate { line, bytes, .. } =
            share_bitrate_line(&first, &publisher_path(), None, start);
        // Top layer first; no actual rate before a second sample.
        assert_eq!(
            line,
            "screen share: bwe avail=47.6M \
             | f 3440x1935@60 tgt=17.3M act=? ql=none \
             | h 1720x967@60 tgt=2.9M act=? ql=none \
             | q 860x483@60 tgt=0.7M act=? ql=none \
             | pair host udp -> host udp changes=2"
        );

        // Ten seconds on: 21.625 MB more on the top layer is 17.3 Mbps.
        let later = start + Duration::from_secs(10);
        let mut second = vec![
            layer("O-f", "f", 3440, 17_300_000.0, 1_000 + 21_625_000),
            layer("O-h", "h", 1720, 2_912_000.0, 1_000 + 3_625_000),
            layer("O-new", "q", 860, 692_000.0, 500),
        ];
        if let RtcStats::OutboundRtp(top) = &mut second[0] {
            top.outbound.quality_limitation_reason = QualityLimitationReason::Bandwidth;
        }
        let line = share_bitrate_line(&second, &publisher_path(), Some(&bytes), later).line;
        assert!(
            line.contains("| f 3440x1935@60 tgt=17.3M act=17.3M ql=bandwidth |"),
            "{line}"
        );
        assert!(
            line.contains("| h 1720x967@60 tgt=2.9M act=2.9M ql=none |"),
            "{line}"
        );
        // A stream the previous sample didn't have gets no rate.
        assert!(
            line.contains("| q 860x483@60 tgt=0.7M act=? ql=none |"),
            "{line}"
        );
    }

    #[test]
    fn the_share_bitrate_line_says_when_there_is_no_path_or_layer() {
        let sample = share_bitrate_line(&[], &[], None, Instant::now());
        assert_eq!(sample.line, "screen share: bwe avail=? | pair ?");
        assert!(sample.bytes.bytes.is_empty());
    }

    #[test]
    fn the_share_bitrate_line_never_has_an_address_or_a_port() {
        // voice.log gets attached to bug reports, and a srflx candidate's address is the user's
        // public IP: the pair is named by candidate type and protocol only.
        let share = vec![layer("O-f", "f", 1920, 8_000_000.0, 1_000)];
        let line = share_bitrate_line(&share, &publisher_path(), None, Instant::now()).line;
        for address in ["192.168.1.10", "192.168.1.2", "51000", "7882", "192.168."] {
            assert!(!line.contains(address), "{address} in {line}");
        }
        assert!(
            line.ends_with("| pair host udp -> host udp changes=2"),
            "{line}"
        );
    }

    #[test]
    fn the_share_line_is_due_every_sample_for_a_minute_then_every_minute_or_on_a_change() {
        let s = Duration::from_secs;
        // The first sample is always written.
        assert!(share_line_due(s(0), None, false));
        // Every 10 s sample in the first minute.
        assert!(share_line_due(s(10), Some(s(10)), false));
        assert!(share_line_due(s(50), Some(s(10)), false));
        // After that, once a minute (a tick a little early still counts).
        assert!(!share_line_due(s(70), Some(s(10)), false));
        assert!(!share_line_due(s(110), Some(s(50)), false));
        assert!(share_line_due(s(120), Some(s(60)), false));
        assert!(share_line_due(s(119), Some(s(59)), false));
        // A change of pair or quality limitation is written at once.
        assert!(share_line_due(s(80), Some(s(10)), true));
    }

    #[test]
    fn the_share_log_writes_a_changed_pair_or_limitation_at_once_and_otherwise_once_a_minute() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let share = |reason| {
            let mut stats = vec![layer("O-f", "f", 1920, 8_000_000.0, 1_000)];
            if let RtcStats::OutboundRtp(top) = &mut stats[0] {
                top.outbound.quality_limitation_reason = reason;
            }
            stats
        };
        let none = share(QualityLimitationReason::None);
        let mut log = ShareBitrateLog::default();
        let written: Vec<u64> = (0..=13)
            .map(|tick| tick * 10)
            .filter(|&secs| log.sample(&none, &publisher_path(), at(secs)).is_some())
            .collect();
        // Every sample in the first minute, then a minute after the last line.
        assert_eq!(written, vec![0, 10, 20, 30, 40, 50, 110]);

        // A quality limitation appears at 140 s: written at once, and again when it goes.
        let bandwidth = share(QualityLimitationReason::Bandwidth);
        let line = log.sample(&bandwidth, &publisher_path(), at(140));
        assert!(line.is_some_and(|line| line.contains("ql=bandwidth")));
        assert!(log.sample(&bandwidth, &publisher_path(), at(150)).is_none());
        assert!(log.sample(&none, &publisher_path(), at(160)).is_some());

        // The selected pair changes: written at once.
        let mut other_path = publisher_path();
        for stat in &mut other_path {
            if let RtcStats::Transport(transport) = stat {
                transport.transport.selected_candidate_pair_id = "CP-gone".into();
            }
        }
        assert!(log.sample(&none, &other_path, at(170)).is_some());
        assert!(log.sample(&none, &other_path, at(180)).is_none());
    }
}
