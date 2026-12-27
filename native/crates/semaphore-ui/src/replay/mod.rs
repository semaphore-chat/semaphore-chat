//! W4-ui-replay: the capture dialog with its trimmer, the clip library and the share dialog.
//!
//! - [`CaptureReplayDialog`]: the trimmer, the clip's name and where it goes (my library, a
//!   channel, a DM, or a download only), with the buffer's state (not recording, starting,
//!   warming up, recording, failed). It holds a [`TrimTimeline`].
//! - [`TrimTimeline`]: the trimmer, over a snapshot of the buffer, with the [`TrimPreview`] as
//!   its picture when the window has a player. Its rules are `semaphore_core::trimmer`.
//! - [`ClipLibrary`]: my clips or another user's public ones, each in the W3 video player.
//! - [`ShareClipDialog`]: a library clip to a channel or a DM.
//!
//! The views take plain data and emit what the user asked for; the owner calls core. Channel, DM
//! and community lists come in as [`PickOption`]s, which the owner builds from its own views.

mod capture;
mod library;
pub mod model;
mod picker;
mod preview;
mod share;
#[cfg(feature = "stories")]
pub(crate) mod stories;
#[cfg(test)]
mod tests;
mod trim;
#[cfg(test)]
mod trim_tests;

pub use capture::{CLIP_UPLOADING, CaptureReplayDialog, PROCESSING, SNAPSHOT_RENEWED};
pub use library::ClipLibrary;
pub use model::{Choices, PickOption};
pub use preview::{PREVIEW_ERROR, PreviewEvent, TrimPreview, VIDEO_ONLY};
pub use share::ShareClipDialog;
pub use trim::sound::{SOUND_HEADING, SoundChoices, SoundNotes};
pub use trim::{BUSY_RETRIES, FilmStill, ReplayOverview, STALE_AFTER, TrimEvent, TrimTimeline};

use semaphore_core::model::{CaptureRequest, ClipDestination, ReplayMinutes, ReplayTrim};

/// A channel or a DM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationKind {
    Channel,
    Dm,
}

/// The capture dialog's destination radios.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    Library,
    Channel,
    Dm,
    Download,
}

/// What the capture dialog asks of its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureEvent {
    /// The user picked "Share to channel" or "Share to DM" and the list isn't loaded: answer with
    /// `set_channels` (the current community's text channels) or `set_dms`.
    NeedDestinations(DestinationKind),
    /// Capture: `Core::capture_replay(request)`. With a trim, its seconds are from the buffer's
    /// start (a snapshot's start when `snapshot_id` is set) and `minutes` is ignored by the
    /// server. The owner calls `set_busy(true)`, then on success drops the dialog (the web says
    /// "Recording saved"), or on failure `set_busy(false)` and `set_failed` with the server's
    /// message. The owner queues it (`Core::queue_replay_capture`): `set_processing(true)` once
    /// queued, then its `CoreEvent::ReplayClipFinished` drops the dialog or fails it; a snapshot
    /// found gone is `snapshot_gone`.
    Capture(CaptureRequest),
    /// The trim needs a snapshot of the buffer: `Core::replay_snapshot()`, answered with
    /// `set_snapshot` and this generation (the server's words on failure).
    NeedSnapshot(u64),
    /// "Download only": `Core::download_replay(minutes, trim)`, saved to the user's downloads.
    /// With a trim, its seconds go to the stream endpoint and the preset is ignored, as for a
    /// capture; `snapshot_id` is the preview they count in.
    DownloadOnly {
        minutes: ReplayMinutes,
        trim: Option<ReplayTrim>,
        snapshot_id: Option<String>,
    },
    /// The trim's session view failed and the user asked again: `Core::retry_failed`.
    Retry,
    /// "Visible on profile" on the saved clip: `Core::set_clip_public`, answered with
    /// `set_public_result`.
    SetPublic { clip_id: String, public: bool },
    /// Local: Retry on the clip that stopped: `Core::retry_clip_upload`.
    RetryUpload(u64),
    /// Local: give up on the clip on its way, or discard the one that stopped:
    /// `Core::cancel_clip_upload`.
    CancelUpload(u64),
    /// Local: save the stopped clip's file to this computer instead.
    DownloadUpload(u64),
    /// Local: the stopped clip to the library only: `Core::save_clip_to_library`.
    UploadToLibrary(u64),
    /// Cancel, Done, Escape or the backdrop: the owner drops the dialog. A clip on its way goes
    /// on.
    Close,
    /// The trimmer's range moved.
    RangeChanged,
    /// A sound switch changed (a replay recorded on this computer).
    SoundChanged(SoundChoices),
}

/// What the clip library asks of its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipEvent {
    /// The public switch: `Core::set_clip_public`.
    SetPublic { clip_id: String, public: bool },
    /// Rename, from its dialog: `Core::rename_clip`. The dialog says "Saving..." until the clip
    /// stops being busy (a failure shows in `ClipsView::error`).
    Rename { clip_id: String, name: String },
    /// Download (the card's button, or the player's own): save `/file/{file_id}` as `filename`,
    /// with `set_downloading` while it runs.
    Download {
        clip_id: String,
        file_id: String,
        filename: String,
    },
    /// Share: the owner opens a [`ShareClipDialog`] for the clip.
    Share { clip_id: String },
    /// Delete, after the confirm: `Core::delete_clip`. The confirm says "Deleting..." until the
    /// clip leaves the view or stops being busy (a failure shows in `ClipsView::error`).
    Delete { clip_id: String },
    /// The list failed and the user asked again: `Core::retry_failed`.
    Retry,
}

/// What the share dialog asks of its owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareEvent {
    /// A community was picked: answer with `set_channels(community_id, ..)`, its text channels.
    PickCommunity { community_id: String },
    /// "Share to DM" was picked and the list isn't loaded: answer with `set_dms`.
    NeedDms,
    /// Share: `Core::share_clip(clip_id, destination)`, with `set_busy` and `set_failed` as the
    /// capture dialog does. On success the owner drops the dialog ("Clip shared successfully").
    Share {
        clip_id: String,
        destination: ClipDestination,
    },
    /// Cancel, Escape or the backdrop.
    Close,
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}
