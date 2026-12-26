// Copyright 2025 LiveKit, Inc.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use std::{
    fmt::{Debug, Display},
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    task::{Context, Poll},
};

use libwebrtc::{
    native::packet_trailer::{
        self, PacketTrailerHandler, PublishTimingObserver as RtcPublishTimingObserver,
    },
    prelude::*,
    stats::RtcStats,
};
use livekit_protocol as proto;
use parking_lot::Mutex;
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, Stream};

use super::TrackInner;
use crate::{options::VideoCodec, prelude::*, rtc_engine::lk_runtime::LkRuntime};

pub use libwebrtc::native::packet_trailer::{PublishTimingEvent, PublishTimingStage};

const PUBLISH_TIMING_BUFFER: usize = 256;

/// A simulcast layer currently configured on a local video publisher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishingLayer {
    /// RTP stream identifier for this simulcast layer.
    pub rid: String,
    /// Video quality represented by this simulcast layer.
    pub quality: PublishingLayerQuality,
    /// Whether this simulcast layer is currently being published.
    pub active: bool,
}

/// Video quality for a publishing layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishingLayerQuality {
    /// Low video quality.
    Low,
    /// Medium video quality.
    Medium,
    /// High video quality.
    High,
    /// The layer is disabled and not being encoded/sent.
    ///
    /// Mirrors `VideoQuality::OFF` from the LiveKit protocol. In practice this
    /// is not emitted by [`LocalVideoTrack::publishing_layers`] (a disabled
    /// layer is instead reflected by [`PublishingLayer::active`] being
    /// `false`); it exists to fully model the protocol enum and for conversions
    /// to/from it.
    Off,
}

impl From<proto::VideoQuality> for PublishingLayerQuality {
    fn from(quality: proto::VideoQuality) -> Self {
        match quality {
            proto::VideoQuality::Low => Self::Low,
            proto::VideoQuality::Medium => Self::Medium,
            proto::VideoQuality::High => Self::High,
            proto::VideoQuality::Off => Self::Off,
        }
    }
}

impl From<PublishingLayerQuality> for proto::VideoQuality {
    fn from(quality: PublishingLayerQuality) -> Self {
        match quality {
            PublishingLayerQuality::Low => Self::Low,
            PublishingLayerQuality::Medium => Self::Medium,
            PublishingLayerQuality::High => Self::High,
            PublishingLayerQuality::Off => Self::Off,
        }
    }
}

impl Display for PublishingLayerQuality {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Low => write!(f, "low"),
            Self::Medium => write!(f, "medium"),
            Self::High => write!(f, "high"),
            Self::Off => write!(f, "off"),
        }
    }
}

#[derive(Clone)]
pub struct LocalVideoTrack {
    inner: Arc<TrackInner>,
    source: RtcVideoSource,
    packet_trailer_handler: Arc<Mutex<Option<PacketTrailerHandler>>>,
    publish_timing_tx: Arc<Mutex<Option<broadcast::Sender<PublishTimingEvent>>>>,
    /// Last qualities requested by dynacast, re-applied after renegotiation.
    subscribed_qualities: Arc<Mutex<Option<Vec<proto::SubscribedQuality>>>>,
    /// Semaphore patch: the backup codec's sender, once the SFU asked for it.
    backup: Arc<Mutex<BackupState>>,
    /// Semaphore patch: see [`LocalVideoTrack::set_keep_top_layer`].
    keep_top_layer: Arc<AtomicBool>,
}

/// Semaphore patch: the backup codec's own track and sender. The track is a
/// second libwebrtc track on the same source, so the backup encodes the same
/// frames without a second capture.
#[derive(Clone)]
pub(crate) struct BackupSender {
    pub codec: VideoCodec,
    pub rtc_track: RtcVideoTrack,
    pub transceiver: RtpTransceiver,
}

/// One per track, outliving its publications: a full reconnect republishes
/// the same track under a new sid. `generation` tells the publications apart.
#[derive(Default)]
struct BackupState {
    sender: Option<BackupSender>,
    /// Bumped when the track is unpublished. A backup publish started before
    /// that finds it changed when it completes, and its sender is discarded.
    generation: u64,
    /// The generation of the backup publish in flight, if one is.
    publishing: Option<u64>,
    /// The SFU's last qualities for the backup codec.
    qualities: Option<Vec<proto::SubscribedQuality>>,
}

impl Debug for LocalVideoTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalVideoTrack")
            .field("sid", &self.sid())
            .field("name", &self.name())
            .field("source", &self.source())
            .finish()
    }
}

/// A stream of native local video publish-pipeline timing events.
pub struct PublishTimingEventStream {
    inner: BroadcastStream<PublishTimingEvent>,
}

impl Stream for PublishTimingEventStream {
    type Item = PublishTimingEvent;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(event))) => return Poll::Ready(Some(event)),
                Poll::Ready(Some(Err(_))) => continue,
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

impl LocalVideoTrack {
    pub fn new(name: String, rtc_track: RtcVideoTrack, source: RtcVideoSource) -> Self {
        Self {
            inner: Arc::new(super::new_inner(
                "TR_unknown".to_owned().try_into().unwrap(),
                name,
                TrackKind::Video,
                MediaStreamTrack::Video(rtc_track),
            )),
            source,
            packet_trailer_handler: Arc::new(Mutex::new(None)),
            publish_timing_tx: Arc::new(Mutex::new(None)),
            subscribed_qualities: Arc::new(Mutex::new(None)),
            backup: Arc::new(Mutex::new(BackupState::default())),
            keep_top_layer: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn create_video_track(name: &str, source: RtcVideoSource) -> LocalVideoTrack {
        let rtc_track = match source.clone() {
            #[cfg(not(target_arch = "wasm32"))]
            RtcVideoSource::Native(native_source) => {
                use libwebrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
                LkRuntime::instance()
                    .pc_factory()
                    .create_video_track(&libwebrtc::native::create_random_uuid(), native_source)
            }
            _ => panic!("unsupported video source"),
        };

        Self::new(name.to_string(), rtc_track, source)
    }

    pub fn sid(&self) -> TrackSid {
        self.inner.info.read().sid.clone()
    }

    pub fn name(&self) -> String {
        self.inner.info.read().name.clone()
    }

    pub fn kind(&self) -> TrackKind {
        self.inner.info.read().kind
    }

    pub fn source(&self) -> TrackSource {
        self.inner.info.read().source
    }

    pub fn stream_state(&self) -> StreamState {
        self.inner.info.read().stream_state
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.rtc_track.enabled()
    }

    pub fn enable(&self) {
        self.inner.rtc_track.set_enabled(true);
        self.sync_backup_enabled();
    }

    pub fn disable(&self) {
        self.inner.rtc_track.set_enabled(false);
        self.sync_backup_enabled();
    }

    pub fn is_muted(&self) -> bool {
        self.inner.info.read().muted
    }

    pub fn mute(&self) {
        super::set_muted(&self.inner, &Track::LocalVideo(self.clone()), true);
        self.sync_backup_enabled();
    }

    pub fn unmute(&self) {
        super::set_muted(&self.inner, &Track::LocalVideo(self.clone()), false);
        self.sync_backup_enabled();
    }

    /// Semaphore patch: the backup codec being sent, if the SFU asked for one.
    pub fn backup_codec(&self) -> Option<VideoCodec> {
        self.backup.lock().sender.as_ref().map(|backup| backup.codec)
    }

    /// Semaphore patch: the backup's sender, for stats and diagnostics.
    pub fn backup_sender_stats_target(&self) -> Option<RtpSender> {
        self.backup.lock().sender.as_ref().map(|backup| backup.transceiver.sender())
    }

    /// Semaphore patch: the backup's track follows the primary's enabled state.
    fn sync_backup_enabled(&self) {
        if let Some(backup) = self.backup.lock().sender.as_ref() {
            backup.rtc_track.set_enabled(self.inner.rtc_track.enabled());
        }
    }

    /// Semaphore patch: claims the backup publish for the current
    /// publication. None if a backup sender exists or this publication's
    /// publish is already in flight; a stale one from before an unpublish
    /// doesn't block it.
    pub(crate) fn begin_backup_publish(&self) -> Option<u64> {
        let mut backup = self.backup.lock();
        if backup.sender.is_some() || backup.publishing == Some(backup.generation) {
            return None;
        }
        backup.publishing = Some(backup.generation);
        Some(backup.generation)
    }

    /// Semaphore patch: ends the backup publish of `generation`, with its
    /// sender if it worked, and applies the SFU's latest qualities for it.
    /// Returns the sender back if the track was unpublished meanwhile: the
    /// caller removes it.
    pub(crate) fn finish_backup_publish(
        &self,
        generation: u64,
        sender: Option<BackupSender>,
    ) -> Option<BackupSender> {
        let qualities = {
            let mut backup = self.backup.lock();
            if backup.publishing == Some(generation) {
                backup.publishing = None;
            }
            if backup.generation != generation {
                return sender;
            }
            if let Some(sender) = &sender {
                sender.rtc_track.set_enabled(self.inner.rtc_track.enabled());
            }
            backup.sender = sender;
            backup.qualities.clone()
        };
        if let Some(qualities) = qualities {
            if let Err(e) = self.apply_backup_layers(&qualities) {
                log::warn!("dynacast: backup codec layers: {}", e);
            }
        }
        None
    }

    /// Semaphore patch: whether a backup publish of `generation` that failed
    /// should be tried again: the publication is current, no sender exists,
    /// and the SFU still wants one of the backup's layers.
    pub(crate) fn backup_still_wanted(&self, generation: u64) -> bool {
        let backup = self.backup.lock();
        backup.generation == generation
            && backup.sender.is_none()
            && backup.qualities.as_ref().is_some_and(|qs| qs.iter().any(|q| q.enabled))
    }

    /// Semaphore patch: the track is being unpublished. Starts a new
    /// generation (so an in-flight backup publish is discarded when it
    /// completes) and hands back the backup's sender for removal.
    pub(crate) fn reset_backup(&self) -> Option<BackupSender> {
        let mut backup = self.backup.lock();
        backup.generation += 1;
        backup.publishing = None;
        backup.qualities = None;
        backup.sender.take()
    }

    /// Semaphore patch: the SFU's qualities for the backup codec. Remembered
    /// while its publish is in flight, and re-applied after renegotiation.
    pub(crate) fn set_backup_publishing_layers(
        &self,
        qualities: &[proto::SubscribedQuality],
    ) -> RoomResult<()> {
        merge_qualities(self.backup.lock().qualities.get_or_insert_with(Vec::new), qualities);
        self.apply_backup_layers(qualities)
    }

    fn apply_backup_layers(&self, qualities: &[proto::SubscribedQuality]) -> RoomResult<()> {
        let Some(transceiver) = self.backup.lock().sender.as_ref().map(|b| b.transceiver.clone())
        else {
            return Ok(());
        };
        apply_layers_to_sender(&transceiver.sender(), qualities, "backup", false)
    }

    /// Semaphore patch: keeps the primary codec's top simulcast layer publishing even when
    /// dynacast asks for it to be off (nobody watching), so a recorder gets it at full quality.
    /// Off by default. Holds across reconnects. Costs the upload of that layer. Only a screen
    /// share's layer is kept: for any other published track this does nothing.
    pub fn set_keep_top_layer(&self, keep: bool) -> RoomResult<()> {
        // Held while applying, so a dynacast update can't interleave with this.
        let subscribed = self.subscribed_qualities.lock();
        // Not yet published, the source is unknown: `keeps_top_layer` checks it again.
        if keep && !matches!(self.source(), TrackSource::Screenshare | TrackSource::Unknown) {
            log::warn!("set_keep_top_layer ignored: the track is not a screen share");
            return Ok(());
        }
        self.keep_top_layer.store(keep, Ordering::Release);
        if self.transceiver().is_none() {
            return Ok(());
        }
        self.apply_publishing_layers(subscribed.as_deref().unwrap_or_default())
    }

    /// Semaphore patch: whether [`Self::set_keep_top_layer`] is on and in effect (the track is a
    /// published screen share).
    pub fn keeps_top_layer(&self) -> bool {
        self.keep_top_layer.load(Ordering::Acquire) && self.source() == TrackSource::Screenshare
    }

    pub fn rtc_track(&self) -> RtcVideoTrack {
        if let MediaStreamTrack::Video(video) = self.inner.rtc_track.clone() {
            return video;
        }
        unreachable!();
    }

    pub fn is_remote(&self) -> bool {
        false
    }

    pub fn rtc_source(&self) -> RtcVideoSource {
        self.source.clone()
    }

    /// Returns a stream of native local video publish-pipeline timing events.
    ///
    /// Multiple concurrent subscriptions are supported; each call returns an
    /// independent stream that begins with the next event observed after this
    /// call. Slow consumers will silently drop intermediate events when the
    /// internal buffer fills.
    ///
    /// The underlying transformer is allocated lazily on first call. If invoked
    /// before the track is published, instrumentation is enabled at publish time.
    pub fn publish_timing_events(&self) -> PublishTimingEventStream {
        let tx = {
            let mut publish_timing_tx = self.publish_timing_tx.lock();
            if let Some(tx) = publish_timing_tx.as_ref() {
                tx.clone()
            } else {
                let (tx, _) = broadcast::channel(PUBLISH_TIMING_BUFFER);
                *publish_timing_tx = Some(tx.clone());
                tx
            }
        };

        let handler = self.ensure_publish_timing_handler();
        if let Some(handler) = handler {
            self.apply_publish_timing_observer(&handler);
        }

        PublishTimingEventStream { inner: BroadcastStream::new(tx.subscribe()) }
    }

    /// Returns the packet trailer handler associated with this track, if any.
    /// When present on the sender side, callers can store per-frame user
    /// timestamps which will be embedded into encoded frames.
    pub(crate) fn packet_trailer_handler(&self) -> Option<PacketTrailerHandler> {
        self.packet_trailer_handler.lock().clone()
    }

    pub(crate) fn has_publish_timing_subscribers(&self) -> bool {
        self.publish_timing_tx.lock().is_some()
    }

    /// Internal: set the packet trailer handler used for this track.
    pub(crate) fn set_packet_trailer_handler(&self, handler: PacketTrailerHandler) {
        self.apply_publish_timing_observer(&handler);
        *self.packet_trailer_handler.lock() = Some(handler);
    }

    fn ensure_publish_timing_handler(&self) -> Option<PacketTrailerHandler> {
        if let Some(handler) = self.packet_trailer_handler.lock().clone() {
            return Some(handler);
        }

        let transceiver = self.transceiver()?;
        let handler = packet_trailer::create_sender_handler(
            LkRuntime::instance().pc_factory(),
            &transceiver.sender(),
        );
        handler.set_enabled(false);
        self.set_packet_trailer_handler(handler.clone());

        #[cfg(not(target_arch = "wasm32"))]
        if let RtcVideoSource::Native(ref native_source) = self.rtc_source() {
            native_source.set_packet_trailer_handler(handler.clone());
        }

        Some(handler)
    }

    fn apply_publish_timing_observer(&self, handler: &PacketTrailerHandler) {
        let tx = self.publish_timing_tx.lock().clone();
        let observer = tx.map(|tx| {
            Arc::new(move |event: PublishTimingEvent| {
                let _ = tx.send(event);
            }) as RtcPublishTimingObserver
        });
        handler.set_publish_timing_observer(observer);
    }

    pub async fn get_stats(&self) -> RoomResult<Vec<RtcStats>> {
        super::local_track::get_stats(&self.inner).await
    }

    pub(crate) fn on_muted(&self, f: impl Fn(Track) + Send + 'static) {
        self.inner.events.lock().muted.replace(Box::new(f));
    }

    pub(crate) fn on_unmuted(&self, f: impl Fn(Track) + Send + 'static) {
        self.inner.events.lock().unmuted.replace(Box::new(f));
    }

    pub(crate) fn transceiver(&self) -> Option<RtpTransceiver> {
        self.inner.info.read().transceiver.clone()
    }

    pub(crate) fn set_transceiver(&self, transceiver: Option<RtpTransceiver>) {
        // clear subscribed qualities on unpublish
        if transceiver.is_none() {
            *self.subscribed_qualities.lock() = None;
        }
        self.inner.info.write().transceiver = transceiver;
    }

    pub(crate) fn update_info(&self, info: proto::TrackInfo) {
        super::update_info(&self.inner, &Track::LocalVideo(self.clone()), info);
    }

    /// Returns a snapshot of each simulcast layer's RID, quality, and active state.
    /// Useful for diagnostics / HUD display.
    /// Returns an empty vec if no transceiver is set, or if the sender has no encodings yet.
    pub fn publishing_layers(&self) -> Vec<PublishingLayer> {
        let Some(transceiver) = self.transceiver() else {
            log::debug!("dynacast: no transceiver, returning empty layers");
            return Vec::new();
        };
        let params = transceiver.sender().parameters();
        params
            .encodings
            .iter()
            .map(|e| {
                let quality = crate::options::video_quality_for_rid_or_default(&e.rid);
                PublishingLayer { rid: e.rid.clone(), quality: quality.into(), active: e.active }
            })
            .collect()
    }

    /// Toggle simulcast encoding layers on/off based on subscriber demand.
    /// Used by dynacast: the SFU tells us which quality levels are needed,
    /// and we set `encoding.active` accordingly on the RTP sender.
    pub(crate) fn set_publishing_layers(
        &self,
        qualities: &[proto::SubscribedQuality],
    ) -> RoomResult<()> {
        // Semaphore patch: the lock is held while applying, see `set_keep_top_layer`.
        let mut subscribed = self.subscribed_qualities.lock();
        merge_qualities(subscribed.get_or_insert_with(Vec::new), qualities);
        self.apply_publishing_layers(qualities)
    }

    /// Re-applies the last dynacast qualities, since renegotiation re-enables paused layers.
    pub(crate) fn refresh_publishing_layers(&self) -> RoomResult<()> {
        // Semaphore patch: also with no qualities yet when the top layer is kept.
        let primary = {
            let subscribed = self.subscribed_qualities.lock();
            match subscribed.as_deref() {
                Some(qualities) => self.apply_publishing_layers(qualities),
                None if self.keeps_top_layer() => self.apply_publishing_layers(&[]),
                None => Ok(()),
            }
        };
        // Semaphore patch: the backup's too, after the primary; its failure
        // is only logged.
        let backup_qualities = self.backup.lock().qualities.clone();
        if let Some(qualities) = backup_qualities {
            if let Err(e) = self.apply_backup_layers(&qualities) {
                log::warn!("dynacast: refreshing the backup codec's layers: {}", e);
            }
        }
        primary
    }

    fn apply_publishing_layers(&self, qualities: &[proto::SubscribedQuality]) -> RoomResult<()> {
        let transceiver = self.transceiver().ok_or_else(|| {
            RoomError::Internal("cannot set publishing layers: no transceiver".into())
        })?;
        apply_layers_to_sender(&transceiver.sender(), qualities, "primary", self.keeps_top_layer())
    }

    /// Applies publishing-layer quality state for end-to-end tests.
    #[doc(hidden)]
    #[cfg(feature = "__lk-e2e-test")]
    pub fn set_publishing_layers_for_test(
        &self,
        qualities: &[(PublishingLayerQuality, bool)],
    ) -> RoomResult<()> {
        let qualities: Vec<proto::SubscribedQuality> = qualities
            .iter()
            .map(|(quality, enabled)| proto::SubscribedQuality {
                quality: proto::VideoQuality::from(*quality) as i32,
                enabled: *enabled,
            })
            .collect();
        self.set_publishing_layers(&qualities)
    }
}

/// Merges `update` into `cached` by quality, leaving qualities missing from an update untouched.
/// Toggles a sender's simulcast encodings to the SFU's subscribed qualities.
/// (Semaphore patch: shared by the primary and the backup codec's sender.)
fn apply_layers_to_sender(
    sender: &RtpSender,
    qualities: &[proto::SubscribedQuality],
    which: &str,
    keep_top: bool,
) -> RoomResult<()> {
    let mut params = sender.parameters();
    if params.encodings.is_empty() {
        log::debug!("dynacast: no sender encodings available, ignoring quality update");
        return Ok(());
    }

    // Semaphore patch: the highest layer this sender has, kept on if asked.
    let top = params
        .encodings
        .iter()
        .map(|encoding| layer_quality(&encoding.rid) as i32)
        .max();

    let mut changed = false;
    for encoding in &mut params.encodings {
        // The SFU addresses layers by spatial index (0 = Low), so a
        // single rid-less encoding is addressed as Low, not High.
        let quality = layer_quality(&encoding.rid);

        // A quality missing from the update is left untouched.
        let enabled = if keep_top && Some(quality as i32) == top {
            true
        } else {
            match qualities.iter().find(|q| q.quality == quality as i32) {
                Some(subscribed) => subscribed.enabled,
                None => continue,
            }
        };

        if encoding.active != enabled {
            changed = true;
            encoding.active = enabled;
        }
    }

    let layers: Vec<String> = params
        .encodings
        .iter()
        .map(|e| {
            let quality = crate::options::video_quality_for_rid_or_default(&e.rid);
            let state = if e.active { "ON" } else { "off" };
            format!("{}({:?})={}", e.rid, quality, state)
        })
        .collect();

    if changed {
        sender.set_parameters(params).map_err(|e| {
            RoomError::Internal(format!("failed to set sender parameters: {}", e))
        })?;
        log::debug!("dynacast: {} layers changed -> [{}]", which, layers.join(", "));
    } else {
        log::debug!("dynacast: {} layers unchanged [{}]", which, layers.join(", "));
    }

    Ok(())
}

/// Semaphore patch: the SFU addresses a single rid-less encoding as Low.
fn layer_quality(rid: &str) -> proto::VideoQuality {
    crate::options::video_quality_for_rid_or_default(if rid.is_empty() { "q" } else { rid })
}

fn merge_qualities(
    cached: &mut Vec<proto::SubscribedQuality>,
    update: &[proto::SubscribedQuality],
) {
    for quality in update {
        match cached.iter_mut().find(|q| q.quality == quality.quality) {
            Some(existing) => existing.enabled = quality.enabled,
            None => cached.push(*quality),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(quality: proto::VideoQuality, enabled: bool) -> proto::SubscribedQuality {
        proto::SubscribedQuality { quality: quality as i32, enabled }
    }

    #[test]
    fn merge_qualities_keeps_earlier_layers() {
        let mut cached = Vec::new();
        merge_qualities(&mut cached, &[quality(proto::VideoQuality::Medium, false)]);
        merge_qualities(&mut cached, &[quality(proto::VideoQuality::High, false)]);
        merge_qualities(&mut cached, &[quality(proto::VideoQuality::Medium, true)]);
        assert_eq!(
            cached,
            [quality(proto::VideoQuality::Medium, true), quality(proto::VideoQuality::High, false)]
        );
    }
}
