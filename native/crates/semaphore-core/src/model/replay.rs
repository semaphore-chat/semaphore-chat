//! W4: the replay buffer (the server's recording of my screen share), capturing clips from it, and
//! the clip library.

use super::{ErrorView, LoadState, ShareVideoFormat};
use std::future::poll_fn;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

/// The replay buffer of my screen share. It starts by itself when a share is published in a
/// channel call (as on the web) and stops with the share or the call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ReplayState {
    #[default]
    Off,
    Starting,
    Recording {
        session_id: String,
    },
    /// It didn't start, or the server stopped it (`replayBufferFailed`), and why.
    Failed {
        message: String,
    },
    /// The share asked for H.264, but its encoder couldn't encode it and the sender fell back to
    /// VP8: there is nothing for the buffer to copy. `format` is the share's top layer, when the
    /// engine knew it; the capture dialog says what to lower and disables Capture.
    Unsupported {
        format: Option<ShareVideoFormat>,
    },
}

/// What this computer's own replay recording is doing, as the app reads it off the media engine
/// (`Core::set_local_replay`). Core takes it in place of the server's buffer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LocalReplayStatus {
    /// Nothing is being recorded.
    #[default]
    Off,
    /// `recording` is the recording's own id, here and below: another share's is another.
    Recording { recording: u64 },
    /// Too little free space to start or to go on. `buffered`: what was recorded before can
    /// still be captured until the share ends.
    DiskFull { recording: u64, buffered: bool },
    /// The recorder didn't start, or a write failed.
    Failed { recording: u64 },
}

/// Said when this computer is too short of space to record a replay.
pub const LOCAL_REPLAY_LOW_DISK: &str = "Not enough disk space to record a replay.";
/// Said when recording a share on this computer failed for another reason.
pub const LOCAL_REPLAY_FAILED: &str = "This share couldn't be recorded for replays.";
/// Why a clip made here can't go to the library or be posted: the server can't take one yet.
pub const CLIP_SERVER_TOO_OLD: &str = "Update the server to save clips there.";

/// The smallest `apiLevel` of a server that takes a clip the app made.
pub const CLIP_UPLOAD_API_LEVEL: i64 = 2;

/// A clip saved whose message didn't go, in the server's own words for why.
pub fn clip_not_posted_line(reason: &str) -> String {
    format!("Your clip was saved to your library but not posted: {reason}")
}

/// How long a replay recorded on this computer can keep, in minutes, as Settings offers it. The
/// server's own recorder has its own presets ([`ReplayMinutes`]), which this doesn't change.
pub const LOCAL_REPLAY_LENGTHS: [u32; 4] = [5, 10, 15, 20];
pub const LOCAL_REPLAY_DEFAULT_MINUTES: u32 = 10;

/// A saved length as it is used: one of [`LOCAL_REPLAY_LENGTHS`], else the default.
pub fn local_replay_minutes(saved: u64) -> u32 {
    LOCAL_REPLAY_LENGTHS
        .into_iter()
        .find(|&minutes| u64::from(minutes) == saved)
        .unwrap_or(LOCAL_REPLAY_DEFAULT_MINUTES)
}

/// The capture presets, in minutes, for a recording on this computer that keeps `length`: the
/// server's that fit, and the whole length when it is longer than all of them.
pub fn local_replay_presets(length: u32) -> Vec<u32> {
    let mut presets: Vec<u32> = [1, 2, 5, 10]
        .into_iter()
        .filter(|&minutes| minutes <= length)
        .collect();
    if length > 10 {
        presets.push(length);
    }
    presets
}

/// The most a recording of `minutes` may take on disk: 250 MB a minute, never under 2.5 GB.
/// That is room for 4K at 60 fps (about 190 MB a minute) with its sound.
pub fn local_replay_disk_cap(minutes: u32) -> u64 {
    (u64::from(minutes) * 250_000_000).max(2_500_000_000)
}

/// The free space a recording of `minutes` needs to start: its cap and the 2 GB that stay free,
/// never under 5 GB.
pub fn local_replay_free_to_start(minutes: u32) -> u64 {
    (local_replay_disk_cap(minutes) + 2_000_000_000).max(5_000_000_000)
}

/// What `minutes` of a recording take at `bits_per_second` (picture and sound together).
pub fn local_replay_bytes(minutes: u32, bits_per_second: u64) -> u64 {
    u64::from(minutes) * 60 * (bits_per_second / 8)
}

/// `bytes` as an estimate is read: `"675 MB"`, `"1.4 GB"` (decimal, as disks are sold).
pub fn local_replay_size(bytes: u64) -> String {
    written_size((bytes + MB / 2) / MB, 50)
}

const MB: u64 = 1_000_000;

/// `megabytes` as `"675 MB"` or `"1.4 GB"`. `up` is added before cutting to a tenth of a GB:
/// 50 rounds to the nearest, 99 up, 0 down.
fn written_size(megabytes: u64, up: u64) -> String {
    if megabytes < 1000 {
        format!("{megabytes} MB")
    } else {
        let tenths = (megabytes + up) / 100;
        format!("{}.{} GB", tenths / 10, tenths % 10)
    }
}

/// A clip's size and the server's limit, in the unit of [`local_replay_size`]. The size is
/// rounded up and the limit down, so that one over the other never reads as equal or under.
fn over_limit(size_bytes: u64, limit_bytes: u64) -> (String, String) {
    (
        written_size(size_bytes.div_ceil(MB), 99),
        written_size(limit_bytes / MB, 0),
    )
}

/// How much of a clip from a recording the server takes, at the share's bitrate ceiling.
enum ClipFit {
    /// The whole length.
    Whole,
    /// Only about this long, as words.
    About(String),
    /// Not even ten seconds.
    Nothing,
}

fn clip_fit(minutes: u32, bits_per_second: u64, limit_bytes: u64) -> ClipFit {
    if local_replay_bytes(minutes, bits_per_second) <= limit_bytes {
        return ClipFit::Whole;
    }
    // Over the limit, so the rate isn't zero.
    let seconds = limit_bytes / (bits_per_second / 8);
    match seconds {
        0..10 => ClipFit::Nothing,
        10..120 => ClipFit::About(format!("{} seconds", seconds / 10 * 10)),
        _ => ClipFit::About(format!("{} minutes", seconds / 60)),
    }
}

/// The first line under the Replay length setting: the disk a recording of `minutes` takes.
/// `bits_per_second` is the share's ceiling and `quality` what it is for (`"1080p60"`); `None`
/// when the size of what is shared isn't known.
pub fn local_replay_disk_line(minutes: u32, cost: Option<(u64, &str)>) -> String {
    let what = match cost {
        Some((bits, quality)) => format!(
            "Uses up to about {} of this computer's disk while you share at {quality}.",
            local_replay_size(local_replay_bytes(minutes, bits))
        ),
        None => format!("Keeps the last {minutes} minutes on this computer."),
    };
    format!("{what} It's deleted after you stop.")
}

/// The second line: how long a clip can be and still fit this server. `None` while its limit
/// isn't known.
pub fn local_replay_limit_line(
    minutes: u32,
    bits_per_second: Option<u64>,
    limit_bytes: Option<u64>,
) -> Option<String> {
    let limit = limit_bytes?;
    let size = written_size(limit / MB, 0);
    let takes = format!("This server takes files up to {size}");
    let Some(bits) = bits_per_second else {
        return Some(format!("{takes}."));
    };
    Some(match clip_fit(minutes, bits, limit) {
        ClipFit::Whole => format!("A full {minutes}-minute clip fits this server's {size} limit."),
        ClipFit::About(long) => {
            format!("{takes}: about {long} at this quality. Longer clips can be downloaded.")
        }
        ClipFit::Nothing => {
            format!("{takes}, too little for a clip at this quality. Clips can be downloaded.")
        }
    })
}

/// The line in the share dialog, where the quality is picked.
pub fn local_replay_share_line(
    minutes: u32,
    bits_per_second: Option<u64>,
    limit_bytes: Option<u64>,
) -> String {
    let Some(bits) = bits_per_second else {
        return "Replay: the space it takes depends on the size of what you share.".to_owned();
    };
    let disk = format!(
        "Replay: up to about {} on this computer.",
        local_replay_size(local_replay_bytes(minutes, bits))
    );
    match limit_bytes.map(|limit| clip_fit(minutes, bits, limit)) {
        None => disk,
        Some(ClipFit::Whole) => format!("{disk} A full {minutes}-minute clip fits this server."),
        Some(ClipFit::About(long)) => format!("{disk} Clips up to about {long} fit this server."),
        Some(ClipFit::Nothing) => {
            format!("{disk} A clip at this quality is too big for this server.")
        }
    }
}

/// As [`clip_too_large_line`], when the server refused the size and its limit isn't known.
pub fn clip_size_refused_line(size_bytes: u64) -> String {
    format!(
        "This clip is {}, and this server doesn't take a file that large. Download it, or trim it.",
        written_size(size_bytes.div_ceil(MB), 99)
    )
}

/// Said before an upload the server would refuse for its size. Sizes are rounded up to a whole
/// megabyte, so a clip just over the limit doesn't read as the limit itself.
pub fn clip_too_large_line(size_bytes: u64, limit_bytes: u64) -> String {
    let (size, limit) = over_limit(size_bytes, limit_bytes);
    format!(
        "This clip is {size}, and this server takes files up to {limit}. Download it, or trim it."
    )
}

/// Said before a clip is made, when its estimated size is clearly over the server's limit: more
/// than a tenth over, since the estimate is from the share's bitrate ceiling.
pub fn clip_may_be_too_large_line(estimate_bytes: u64, limit_bytes: u64) -> Option<String> {
    (estimate_bytes > limit_bytes.saturating_add(limit_bytes / 10)).then(|| {
        let (size, limit) = over_limit(estimate_bytes, limit_bytes);
        format!(
            "This clip could be about {size}, and this server takes files up to {limit}. \
             Download it, or trim it."
        )
    })
}

/// A clip made on this computer, to go to the library and, if chosen, a channel or DM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipUpload {
    /// The finished file. Core deletes it when the upload is over, however it ends.
    pub path: std::path::PathBuf,
    pub size_bytes: u64,
    /// What the rows call it: the typed name, else the default one.
    pub title: String,
    /// The typed name, the only one the server is sent.
    pub name: Option<String>,
    /// The voice channel of the call it was recorded in; none for a DM call.
    pub channel_id: Option<String>,
    /// Anyone's voice is in the file, this person's own microphone included.
    pub has_voices: bool,
    pub destination: ClipDestination,
}

/// A clip on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipUploadView {
    pub id: u64,
    pub title: String,
    pub size_bytes: u64,
    pub sent_bytes: u64,
    /// Why it stopped, until it's retried or discarded. Not `retryable`: trying again can't
    /// help, so only downloading or discarding is left.
    pub failed: Option<super::ErrorView>,
    /// The bytes are up and the server is being asked to save and post it: too late to cancel.
    pub saving: bool,
    /// Stopped, but an earlier request to save it got no clear answer.
    pub maybe_saved: bool,
    /// Stopped because of where it was to be posted: the library still takes it.
    pub destination_refused: bool,
}

/// A clip's row while [`ClipUploadView::saving`].
pub const CLIP_SAVING: &str = "Saving your clip...";
/// Under a stopped clip that is [`ClipUploadView::maybe_saved`].
pub const CLIP_MAYBE_SAVED: &str = "It may already be saved or posted. Check your library.";
/// The upload is gone after a request to save it went unanswered: sending it again could post
/// it twice.
pub const CLIP_UPLOAD_GONE: &str = "The server no longer has this upload.";

/// How a clip's upload ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipUploadEnd {
    /// In the library. `not_posted`: why its message didn't go.
    Saved {
        clip_id: String,
        message_id: Option<String>,
        not_posted: Option<String>,
    },
    /// Called off, or the session it was made in ended.
    Cancelled,
}

/// What the replay capture dialog says about a share the encoder couldn't handle, and what to do
/// about it. `format` is the share's top layer, when the engine knew it.
pub fn replay_unsupported_line(format: Option<ShareVideoFormat>) -> String {
    match format {
        Some(format) => format!(
            "Replay can't record this share: your video encoder couldn't handle {}x{} at {} fps. \
             Lower the screen share resolution or frame rate in Settings \u{2192} Voice & video, \
             then share again.",
            format.width, format.height, format.fps
        ),
        None => "Replay can't record this share: your video encoder couldn't handle it. Lower the \
                 screen share resolution or frame rate in Settings \u{2192} Voice & video, then \
                 share again."
            .into(),
    }
}

/// How far back a capture reaches. The server takes these four only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReplayMinutes {
    #[default]
    One,
    Two,
    Five,
    Ten,
}

impl ReplayMinutes {
    pub fn minutes(self) -> u32 {
        match self {
            Self::One => 1,
            Self::Two => 2,
            Self::Five => 5,
            Self::Ten => 10,
        }
    }
}

/// Where a captured or shared clip goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipDestination {
    /// My clip library only. Not for `Core::share_clip`.
    Library,
    Channel {
        channel_id: String,
    },
    Dm {
        dm_group_id: String,
    },
}

/// The shortest trim, in milliseconds.
pub const REPLAY_TRIM_MIN_MS: u32 = 1_000;

/// A part of the replay buffer, in milliseconds from the BUFFER's start (as the trim timeline
/// shows it, from `ReplaySessionView`), not from the end of a `ReplayMinutes` window: the server
/// keeps about 20 minutes. At least [`REPLAY_TRIM_MIN_MS`] long, and within
/// `ReplaySessionView::total_seconds` when that's known. A recording on this computer is cut
/// exactly there; the server takes whole seconds, so its range is rounded outwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayTrim {
    pub start_ms: u32,
    pub end_ms: u32,
}

impl ReplayTrim {
    /// A trim at whole seconds.
    pub fn seconds(start: u32, end: u32) -> Self {
        Self {
            start_ms: start.saturating_mul(1_000),
            end_ms: end.saturating_mul(1_000),
        }
    }

    /// The whole seconds around it: the start rounded down, the end up.
    pub fn outer_seconds(self) -> (u32, u32) {
        (self.start_ms / 1_000, self.end_ms.div_ceil(1_000))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureRequest {
    /// The last this many minutes. Not used with a `trim`, which names its own part.
    pub minutes: ReplayMinutes,
    pub trim: Option<ReplayTrim>,
    pub destination: ClipDestination,
    /// The preview snapshot the trim was set on (`ReplaySnapshot::snapshot_id`). The trim's
    /// seconds are then seconds into that snapshot. Without one the server snapshots the buffer
    /// itself.
    pub snapshot_id: Option<String>,
    /// What to call the clip; blank or `None` leaves it unnamed.
    pub name: Option<String>,
}

/// A preview snapshot of the buffer (`POST replay/preview/snapshot`): its MP4 (H.264 and AAC) is
/// at `replay/preview/snapshot/{snapshot_id}`, with `Range`, for its owner only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaySnapshot {
    pub snapshot_id: String,
    /// Whole seconds (the server's length, rounded down): the trim's timeline.
    pub duration_seconds: u32,
    /// Wall-clock time of its first frame.
    pub start_ms: i64,
}

/// `Core::replay_snapshot`'s answer: the snapshot, or the server is still making one for this
/// user (429, one at a time: an earlier dialog's, say), so ask again shortly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplaySnapshotResult {
    Ready { snapshot: ReplaySnapshot },
    Busy { message: String },
}

/// `Core::queue_replay_capture`'s answer: queued, or the trim's snapshot is no use any more
/// (expired, 404, or of an earlier share, 400): take a fresh one and capture again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueuedCapture {
    Queued { job_id: String },
    SnapshotGone { message: String },
}

/// How a queued clip (`Core::queue_replay_capture`) ended (`replayClipReady` or
/// `replayClipFailed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayClipResult {
    Saved {
        clip: CapturedClip,
    },
    /// The server's words. The clip may still be in the library (saved, then not posted).
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedClip {
    pub clip_id: String,
    pub file_id: String,
    pub duration_seconds: u32,
    pub size_bytes: u64,
    pub download_url: String,
    /// The message it was posted as, for a channel or DM destination.
    pub message_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pub id: String,
    pub file_id: String,
    pub channel_id: Option<String>,
    pub duration_seconds: u32,
    pub is_public: bool,
    pub captured_at_ms: i64,
    pub download_url: String,
    pub size_bytes: u64,
    pub filename: String,
    /// The clip's file type. The server's `ClipResponseDto` doesn't carry it; clips are MP4.
    pub mime_type: String,
    /// False on a server too old to say.
    pub has_thumbnail: bool,
    /// The name its owner gave it; `None` for one that was never named ([`clip_title`]).
    pub name: Option<String>,
}

/// The longest clip name, in characters (the server's limit).
pub const CLIP_NAME_MAX_LENGTH: usize = 100;

/// What a clip is called when its owner gives it no name: "Replay, Dec 25, 8:06 PM". `when` is
/// the capture time written as "%b %-d, %-I:%M %p" in the person's own time zone.
pub fn default_clip_name(when: &str) -> String {
    format!("Replay, {when}")
}

/// Clips: mine (`ViewKey::Clips`, all of them) or another user's public ones
/// (`ViewKey::UserClips`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipsView {
    pub state: LoadState,
    pub clips: Vec<Clip>,
    /// Clips with an update, delete or share on its way.
    pub busy: Vec<String>,
    pub error: Option<ErrorView>,
}

/// What the replay buffer holds now, for the trim timeline (`replay/session-info`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaySessionView {
    pub state: LoadState,
    pub active: bool,
    pub total_segments: u32,
    pub total_seconds: u32,
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
}

/// A replay download's bytes and the response's `Content-Type`: `video/mp4`. The name is chosen
/// before the request from the share's codec; the type is only checked against it (a mismatch
/// keeps the user's name and warns), since the same bytes are written under the name the user
/// confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayDownload {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
}

/// The server had no free slot to copy the replay in time (503). One more try is made after its
/// `Retry-After`, then this is what the user sees.
pub const REPLAY_BUSY_MESSAGE: &str = "Replay is busy, try again in a moment.";

/// The capture route answers only once the clip is made, so a proxy that gives up first (502, 504)
/// says nothing about the clip: it may still be made, and a retry would make it
/// twice.
pub const REPLAY_SLOW_CLIP_MESSAGE: &str =
    "This clip is taking a while. Check your clip library before you try again.";

/// Too many preview requests (429 from the server's rate limit).
pub const REPLAY_THROTTLED_MESSAGE: &str =
    "Too many preview requests. Wait a minute, then try again.";

/// Over the trim's preview while it loads.
pub const REPLAY_LOADING_MESSAGE: &str = "Loading preview";

/// The same once the wait has gone on for [`REPLAY_SLOW_AFTER_MS`].
pub const REPLAY_SLOW_MESSAGE: &str = "Still loading, this is taking longer than usual";
pub const REPLAY_SLOW_AFTER_MS: u64 = 10_000;

/// The server refused a replay because the share isn't H.264 (422, `REPLAY_UNSUPPORTED_CODEC`):
/// an old client published it, or one that can't encode H.264.
pub const REPLAY_UNSUPPORTED_CODEC_MESSAGE: &str =
    "Replay needs an H.264 screen share. Update the app, or use a browser that can send H.264.";

/// The server's error code for [`REPLAY_UNSUPPORTED_CODEC_MESSAGE`].
pub const REPLAY_UNSUPPORTED_CODEC: &str = "REPLAY_UNSUPPORTED_CODEC";

/// The wait before the one retry of a busy replay, when the server doesn't say: the web's 10 s.
pub const REPLAY_BUSY_DEFAULT_WAIT_MS: u64 = 10_000;
/// The shortest wait worth making, and the longest a `Retry-After` may hold a replay request.
pub const REPLAY_BUSY_MIN_WAIT_MS: u64 = 1_000;
pub const REPLAY_BUSY_MAX_WAIT_MS: u64 = 60_000;

/// How long to wait after a busy (503) replay response: its `Retry-After` in milliseconds,
/// clamped to 1 s .. 60 s, or 10 s when it didn't say. The web's `retryAfterMs`.
pub fn replay_busy_wait_ms(retry_after_ms: Option<u64>) -> u64 {
    retry_after_ms
        .unwrap_or(REPLAY_BUSY_DEFAULT_WAIT_MS)
        .clamp(REPLAY_BUSY_MIN_WAIT_MS, REPLAY_BUSY_MAX_WAIT_MS)
}

/// A replay request's busy wait, which the dialog that asked for it calls off when it closes: the
/// retry after a busy (503) answer is dropped, so nothing more is sent. It never interrupts a
/// request already on the wire, nor a download being written after it.
#[derive(Clone, Default)]
pub struct ReplayWait(Arc<ReplayWaitInner>);

#[derive(Default)]
struct ReplayWaitInner {
    cancelled: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl ReplayWait {
    /// Calls off this request's busy wait.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::SeqCst);
        let waker = self
            .0
            .waker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Whether [`Self::cancel`] was called.
    pub fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    /// Forgets the registered waiter once the wait ended on its own, so a stored waker doesn't
    /// keep the finished request's task alive until the dialog closes.
    pub(crate) fn settled(&self) {
        self.0
            .waker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
    }

    /// Resolves once [`Self::cancel`] is called, at once when it already was.
    pub(crate) async fn wait(&self) {
        poll_fn(|cx| {
            if self.cancelled() {
                return Poll::Ready(());
            }
            *self
                .0
                .waker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cx.waker().clone());
            if self.cancelled() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::default_clip_name;

    #[test]
    fn an_unnamed_clip_is_named_by_its_time() {
        assert_eq!(
            default_clip_name("Dec 25, 8:06 PM"),
            "Replay, Dec 25, 8:06 PM"
        );
    }
}

#[cfg(test)]
mod local_replay_length_tests {
    use super::*;

    #[test]
    fn a_saved_length_is_one_of_those_offered_else_ten() {
        for minutes in LOCAL_REPLAY_LENGTHS {
            assert_eq!(local_replay_minutes(u64::from(minutes)), minutes);
        }
        for damaged in [0, 1, 2, 11, 21, 600, u64::MAX] {
            assert_eq!(local_replay_minutes(damaged), 10, "{damaged}");
        }
    }

    #[test]
    fn the_presets_follow_the_length() {
        assert_eq!(local_replay_presets(5), [1, 2, 5]);
        assert_eq!(local_replay_presets(10), [1, 2, 5, 10]);
        assert_eq!(local_replay_presets(15), [1, 2, 5, 10, 15]);
        assert_eq!(local_replay_presets(20), [1, 2, 5, 10, 20]);
    }

    #[test]
    fn the_disk_holds_4k60_for_every_length() {
        // 25.5 Mbps of picture and 128 kbps of sound, the file more that is kept, and a margin.
        for minutes in LOCAL_REPLAY_LENGTHS {
            let needed = local_replay_bytes(minutes, 25_628_000) + 30 * 25_628_000 / 8;
            assert!(local_replay_disk_cap(minutes) > needed, "{minutes}");
        }
        assert_eq!(local_replay_disk_cap(10), 2_500_000_000);
        assert_eq!(local_replay_disk_cap(20), 5_000_000_000);
        assert_eq!(local_replay_free_to_start(10), 5_000_000_000);
        assert_eq!(local_replay_free_to_start(20), 7_000_000_000);
    }

    #[test]
    fn the_disk_line_is_said_for_the_length_and_quality() {
        assert_eq!(
            local_replay_disk_line(20, Some((9_128_000, "1080p60"))),
            "Uses up to about 1.4 GB of this computer's disk while you share at 1080p60. \
             It's deleted after you stop."
        );
        assert_eq!(
            local_replay_disk_line(5, None),
            "Keeps the last 5 minutes on this computer. It's deleted after you stop."
        );
        assert_eq!(local_replay_size(675_000_000), "675 MB");
        assert_eq!(local_replay_size(999_600_000), "1.0 GB");
    }

    /// 9 128 000 bits a second is 1 141 000 bytes a second.
    #[test]
    fn the_limit_line_says_how_long_a_clip_fits() {
        let line = |minutes, limit| local_replay_limit_line(minutes, Some(9_128_000), limit);
        let gib = Some(1024 * 1024 * 1024);
        assert_eq!(
            line(20, gib).as_deref(),
            Some(
                "This server takes files up to 1.0 GB: about 15 minutes at this quality. \
                 Longer clips can be downloaded."
            )
        );
        assert_eq!(
            line(10, gib).as_deref(),
            Some("A full 10-minute clip fits this server's 1.0 GB limit.")
        );
        assert_eq!(line(20, None), None);
        assert_eq!(
            local_replay_limit_line(20, None, gib).as_deref(),
            Some("This server takes files up to 1.0 GB.")
        );
        // Under two minutes: seconds, down to ten.
        assert_eq!(
            line(5, Some(1_141_000 * 119)).as_deref(),
            Some(
                "This server takes files up to 135 MB: about 110 seconds at this quality. \
                 Longer clips can be downloaded."
            )
        );
        assert!(
            line(5, Some(1_141_000 * 120)).is_some_and(|line| line.contains("about 2 minutes"))
        );
        // Minutes are rounded down.
        assert!(
            line(20, Some(1_141_000 * 899)).is_some_and(|line| line.contains("about 14 minutes"))
        );
        for limit in [0, 1, 1_141_000 * 9] {
            assert!(
                line(5, Some(limit)).is_some_and(|line| line.contains("too little for a clip")),
                "{limit}"
            );
        }
    }

    #[test]
    fn the_share_dialogs_line_agrees_with_the_settings() {
        let gib = Some(1024 * 1024 * 1024);
        assert_eq!(
            local_replay_share_line(20, Some(9_128_000), gib),
            "Replay: up to about 1.4 GB on this computer. \
             Clips up to about 15 minutes fit this server."
        );
        assert_eq!(
            local_replay_share_line(10, Some(2_000_000), gib),
            "Replay: up to about 150 MB on this computer. \
             A full 10-minute clip fits this server."
        );
        assert_eq!(
            local_replay_share_line(20, Some(25_628_000), None),
            "Replay: up to about 3.8 GB on this computer."
        );
        assert_eq!(
            local_replay_share_line(5, Some(9_128_000), Some(0)),
            "Replay: up to about 342 MB on this computer. \
             A clip at this quality is too big for this server."
        );
        assert_eq!(
            local_replay_share_line(5, None, gib),
            "Replay: the space it takes depends on the size of what you share."
        );
    }

    /// The warning before a clip is never given for a length said to fit.
    #[test]
    fn a_length_said_to_fit_is_never_warned_about() {
        for limit in [1, 100_000_000, 1024 * 1024 * 1024, 2047 * 1024 * 1024] {
            for bits in [1_128_000, 9_128_000, 25_628_000] {
                for minutes in LOCAL_REPLAY_LENGTHS {
                    if matches!(clip_fit(minutes, bits, limit), ClipFit::Whole) {
                        let estimate = local_replay_bytes(minutes, bits);
                        assert_eq!(clip_may_be_too_large_line(estimate, limit), None);
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_clip_over_the_servers_limit_says_both_sizes() {
        let clip = local_replay_bytes(20, 25_628_000);
        assert_eq!(
            clip_too_large_line(clip, 1024 * 1024 * 1024),
            "This clip is 3.9 GB, and this server takes files up to 1.0 GB. \
             Download it, or trim it."
        );
    }

    #[test]
    fn a_clip_that_will_clearly_be_too_large_is_said_beforehand() {
        let limit = 1_000_000_000;
        assert_eq!(
            clip_may_be_too_large_line(1_100_000_000, limit),
            None,
            "a tenth over is within the estimate"
        );
        assert_eq!(
            clip_may_be_too_large_line(1_374_000_000, limit).as_deref(),
            Some(
                "This clip could be about 1.4 GB, and this server takes files up to 1.0 GB. \
                 Download it, or trim it."
            )
        );
    }
}
