//! What the replay views decide, with no GPUI in it: the buffer's status line and how a clip card reads.

use crate::messages::TimeFormat;
use semaphore_core::model::{
    AttachmentKind, AttachmentView, Clip, LoadState, ReplayMinutes, ReplaySessionView, ReplayState,
    ShareVideoFormat, default_clip_name, replay_unsupported_line,
};
use std::time::Duration;

/// The dialog's length with no preview to choose from, in minutes.
pub const DEFAULT_PRESET: ReplayMinutes = ReplayMinutes::Five;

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
