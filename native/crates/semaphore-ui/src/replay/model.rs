//! What the replay views decide, with no GPUI in it: the presets, the buffer's status line, the
//! trim range and its ruler, and how a clip card reads.

use crate::messages::TimeFormat;
use semaphore_core::model::{
    AttachmentKind, AttachmentView, Clip, LoadState, ReplayMinutes, ReplaySessionView, ReplayState,
    ReplayTrim, ShareVideoFormat, default_clip_name, local_replay_bytes, local_replay_size,
    replay_unsupported_line,
};
use std::time::Duration;

/// The four presets, in the web's order (`CaptureReplayModal.tsx`, `DURATION_PRESETS`).
pub const PRESETS: [ReplayMinutes; 4] = [
    ReplayMinutes::One,
    ReplayMinutes::Two,
    ReplayMinutes::Five,
    ReplayMinutes::Ten,
];

/// The web opens on 5 minutes.
pub const DEFAULT_PRESET: ReplayMinutes = ReplayMinutes::Five;

/// "5 min".
pub fn preset_label(minutes: ReplayMinutes) -> String {
    minutes_label(minutes.minutes())
}

/// As [`preset_label`], for any length.
pub fn minutes_label(minutes: u32) -> String {
    format!("{minutes} min")
}

/// "~1.4GB": what `minutes` of a recording on this computer take at `bits_per_second`.
pub fn local_preset_size(minutes: u32, bits_per_second: u64) -> String {
    let bytes = local_replay_bytes(minutes, bits_per_second);
    format!("~{}", local_replay_size(bytes).replace(' ', ""))
}

/// "~225MB": the web's estimate, 45 MB a minute.
pub fn preset_size(minutes: ReplayMinutes) -> String {
    format!("~{}MB", minutes.minutes() * 45)
}

/// What the dialog says about the buffer, from core's `VoiceView::replay` and the session view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BufferStatus {
    /// No buffer: not sharing, a DM call, or not in a call.
    NotRecording,
    /// The share is up and the server is starting the buffer.
    Starting,
    /// Recording, with nothing to capture yet.
    WarmingUp,
    /// Recording, with this much buffered (`None` while the session view loads).
    Recording {
        seconds: Option<u32>,
    },
    Failed {
        message: String,
    },
    /// Recorded on this computer and the share has ended: what it recorded is held while the
    /// dialog is open.
    Stopped {
        seconds: u32,
    },
    /// The share's H.264 encoder couldn't encode it and the sender fell back to VP8, so replay
    /// can't record it. Capture stays disabled; the line says what to lower.
    CantRecord {
        format: Option<ShareVideoFormat>,
    },
}

/// How far the line counts past the last session view: the server sends one about every 30 s.
pub const BUFFER_LEAD: u32 = 40;

/// The longest buffer: 10 minutes, the last preset (the server's `SNAPSHOT_MAX_SECONDS`).
pub const BUFFER_CAP: u32 = 600;

/// `elapsed` is the time since the session view's `total_seconds` arrived: the line counts up
/// from it between server updates.
pub fn buffer_status(
    state: &ReplayState,
    session: &ReplaySessionView,
    elapsed: Duration,
) -> BufferStatus {
    buffer_status_up_to(state, session, elapsed, BUFFER_CAP)
}

/// As [`buffer_status`], of a buffer that holds at most `cap` seconds: a recording on this
/// computer keeps the length set for it.
pub fn buffer_status_up_to(
    state: &ReplayState,
    session: &ReplaySessionView,
    elapsed: Duration,
    cap: u32,
) -> BufferStatus {
    match state {
        ReplayState::Off => BufferStatus::NotRecording,
        ReplayState::Starting => BufferStatus::Starting,
        ReplayState::Failed { message } => BufferStatus::Failed {
            message: message.clone(),
        },
        ReplayState::Unsupported { format } => BufferStatus::CantRecord { format: *format },
        ReplayState::Recording { .. } => match session.state {
            LoadState::Ready if session.total_seconds == 0 => BufferStatus::WarmingUp,
            LoadState::Ready => {
                let ahead = elapsed.as_secs().min(u64::from(BUFFER_LEAD)) as u32;
                let counted = session.total_seconds.saturating_add(ahead);
                BufferStatus::Recording {
                    seconds: Some(counted.min(cap)),
                }
            }
            _ => BufferStatus::Recording { seconds: None },
        },
    }
}

impl BufferStatus {
    /// Capture asks the server for a clip only while it records.
    pub fn can_capture(&self) -> bool {
        matches!(self, Self::Recording { .. } | Self::Stopped { .. })
    }

    /// The line under the title.
    pub fn line(&self) -> String {
        match self {
            Self::NotRecording => {
                "Not recording. Share your screen in a channel call to record a replay.".into()
            }
            Self::Starting => "Starting the replay buffer...".into(),
            Self::WarmingUp => {
                "Getting your replay ready — keep sharing your screen for a few seconds.".into()
            }
            Self::Recording { seconds: Some(s) } => {
                format!("Recording. {} buffered.", clock(*s))
            }
            Self::Recording { seconds: None } => "Recording.".into(),
            Self::Failed { message } => format!("The replay buffer stopped: {message}"),
            Self::Stopped { seconds } => {
                format!("Sharing stopped. {} buffered.", clock(*seconds))
            }
            Self::CantRecord { format } => replay_unsupported_line(*format),
        }
    }
}

/// `m:ss`, or `h:mm:ss` from an hour, as `formatPlaybackTime` writes it.
pub fn clock(seconds: u32) -> String {
    let (h, m, s) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The shortest clip a trim makes, in seconds (the web keeps the handles a second apart).
pub const MIN_TRIM: u32 = 1;
/// A fresh trim covers the last minute, or the whole buffer when it's shorter.
pub const DEFAULT_TRIM: u32 = 60;

/// Which handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    Start,
    End,
}

/// Pixels either side of a handle's centre that still grab it when a press elsewhere seeks.
pub const HANDLE_REACH: f32 = 10.;

/// A trim over the buffer, in whole seconds from the buffer's start, which is what the server
/// reads (`startSeconds`/`endSeconds`). `max` is the buffer's length when the timeline last
/// loaded: like the web, it doesn't move as the buffer grows until Refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrimRange {
    pub max: u32,
    pub start: u32,
    pub end: u32,
}

impl TrimRange {
    /// The last [`DEFAULT_TRIM`] seconds of a buffer `max` long. `None` for an empty buffer.
    pub fn new(max: u32) -> Option<Self> {
        Self::last(max, DEFAULT_TRIM)
    }

    /// The last `seconds` of a buffer `max` long (a previewed preset), or all of it when
    /// shorter. `None` for an empty buffer.
    pub fn last(max: u32, seconds: u32) -> Option<Self> {
        (max > 0).then(|| Self {
            max,
            start: max.saturating_sub(seconds),
            end: max,
        })
    }

    pub fn duration(&self) -> u32 {
        self.end - self.start
    }

    pub fn trim(&self) -> ReplayTrim {
        ReplayTrim {
            start_seconds: self.start,
            end_seconds: self.end,
        }
    }

    /// Moves one handle to `seconds`, kept inside the buffer and [`MIN_TRIM`] from the other.
    pub fn set(&mut self, handle: Handle, seconds: u32) {
        match handle {
            Handle::Start => {
                self.start = seconds.min(self.end.saturating_sub(MIN_TRIM));
            }
            Handle::End => {
                self.end = seconds.clamp(self.start + MIN_TRIM, self.max);
            }
        }
    }

    /// Moves one handle by `delta` seconds (the arrow keys).
    pub fn nudge(&mut self, handle: Handle, delta: i64) {
        let at = match handle {
            Handle::Start => self.start,
            Handle::End => self.end,
        };
        let to = (i64::from(at) + delta).clamp(0, i64::from(self.max)) as u32;
        self.set(handle, to);
    }

    /// The second under a fraction of the track, to the nearest second.
    pub fn seconds_at(&self, fraction: f32) -> u32 {
        (fraction.clamp(0., 1.) * self.max as f32).round() as u32
    }

    /// Where a handle sits, as a fraction of the track.
    pub fn fraction(&self, handle: Handle) -> f32 {
        let at = match handle {
            Handle::Start => self.start,
            Handle::End => self.end,
        };
        at as f32 / self.max as f32
    }

    /// The handle a press at `fraction` takes: the start left of the range, the end right of
    /// it, and the nearer one inside it (the start on a tie).
    pub fn nearest(&self, fraction: f32) -> Handle {
        let at = fraction.clamp(0., 1.) * self.max as f32;
        let (start, end) = (self.start as f32, self.end as f32);
        if at <= start {
            Handle::Start
        } else if at >= end {
            Handle::End
        } else if at - start <= end - at {
            Handle::Start
        } else {
            Handle::End
        }
    }

    /// With the preview, a press grabs a handle only on it (within [`HANDLE_REACH`] px of its
    /// centre, the nearer one); elsewhere it seeks. `x` is from the track's left, `width` its own.
    pub fn handle_at(&self, x: f32, width: f32) -> Option<Handle> {
        if width <= 0. {
            return None;
        }
        let distance = |handle| (self.fraction(handle) * width - x).abs();
        let (start, end) = (distance(Handle::Start), distance(Handle::End));
        let (handle, near) =
            if start < end || (start == end && x <= self.fraction(Handle::Start) * width) {
                (Handle::Start, start)
            } else {
                (Handle::End, end)
            };
        (near <= HANDLE_REACH).then_some(handle)
    }

    /// The buffer is now `max` long (Refresh). An end at the old edge follows the new edge, as on
    /// the web; a shorter buffer pulls both handles inside it.
    pub fn refresh(&mut self, max: u32) {
        if max == 0 || max == self.max {
            return;
        }
        let at_edge = self.end >= self.max;
        self.max = max;
        self.end = if at_edge { max } else { self.end.min(max) };
        self.end = self.end.max(MIN_TRIM.min(max));
        self.start = self.start.min(self.end.saturating_sub(MIN_TRIM));
    }
}

/// The ruler's labelled seconds: every 30 s, or every 60 s past 5 minutes (`TrimTimeline.tsx`),
/// spaced further (2, 5, 10 min) when that would be more than `most` labels (a phone's track).
pub fn ruler_marks(max: u32, most: usize) -> Vec<u32> {
    let first = if max > 300 { 60 } else { 30 };
    let every = [first, 60, 120, 300, 600]
        .into_iter()
        .filter(|every| *every >= first)
        .find(|every| ((max / every) as usize) < most.max(2))
        .unwrap_or(600);
    (0..=max).step_by(every as usize).collect()
}

/// One choice in a channel, DM or community picker: the app fills these from its own views
/// (text channels as `#name`, DMs by their members' names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickOption {
    pub id: String,
    pub label: String,
}

impl PickOption {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// A picker's list: `None` while it loads.
pub type Choices = Option<Vec<PickOption>>;

/// The default name of a clip captured at `ms`, in `time`'s zone.
pub fn default_name(time: &TimeFormat, ms: i64) -> String {
    default_clip_name(&time.format_at(ms, "%b %-d, %-I:%M %p"))
}

/// A clip's name on screen; one captured before clips had names gets the default for its time.
pub fn clip_title(time: &TimeFormat, clip: &Clip) -> String {
    clip.name
        .clone()
        .unwrap_or_else(|| default_name(time, clip.captured_at_ms))
}

/// The clip as an attachment, for `Players::create`.
pub fn clip_attachment(clip: &Clip) -> AttachmentView {
    AttachmentView {
        file_id: clip.file_id.clone(),
        filename: clip.filename.clone(),
        mime_type: clip.mime_type.clone(),
        size_bytes: clip.size_bytes,
        kind: AttachmentKind::Video,
        has_thumbnail: clip.has_thumbnail,
        width: None,
        height: None,
    }
}

/// "Nov 8, 2026 3:04 PM", the web's `MMM d, yyyy h:mm a`, in `time`'s zone (the user's, unless a
/// story fixes one).
pub fn captured_at(time: &TimeFormat, ms: i64) -> String {
    time.format_at(ms, "%b %-d, %Y %-I:%M %p")
}

/// "3 public clips", under another user's library title.
pub fn public_count(count: usize) -> String {
    format!("{count} public clip{}", if count == 1 { "" } else { "s" })
}
