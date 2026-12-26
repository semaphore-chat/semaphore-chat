//! What a download says when it ends: the words of the toasts the app shows for a saved
//! attachment, picture or clip. The words live here, not in the app, so the stories draw exactly
//! what the app says (`toast-download-*`).
//!
//! Every message names the file the user chose to save. The reason a save failed comes from the
//! kind of the I/O error, never its text: that has paths in it.

#[cfg(feature = "stories")]
pub mod stories;
#[cfg(test)]
mod tests;

use crate::kit::TransferWords;

/// Why a file couldn't be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
    Permission,
    Full,
    Other,
}

/// The action on a saved file's toast.
pub const OPEN_FOLDER: &str = "Open folder";
/// The action on a download in progress: stops it and leaves nothing behind.
pub const CANCEL: &str = "Cancel";
/// The action on the toast that says there was no save window.
pub const SAVE_TO_DOWNLOADS: &str = "Save to Downloads";
/// The system's save window couldn't open.
pub const NO_DIALOG: &str = "Couldn't open the save window.";

pub fn saved(name: &str) -> String {
    format!("Saved {name}")
}

/// The heading of the stack of running downloads.
pub const STACK_TITLE: &str = "Downloads";
/// Puts the stack away until another download starts.
pub const HIDE: &str = "Hide";
/// A running download the server asked to ask again later.
pub const WAITING: &str = "Waiting for the server";
/// A running download whose connection broke.
pub const RECONNECTING: &str = "Reconnecting";

/// The buttons of a clip whose upload stopped, in the dialog, the stack and the notice.
pub const RETRY: &str = "Retry";
pub const DOWNLOAD_INSTEAD: &str = "Download instead";
pub const SAVE_TO_LIBRARY: &str = "Save to my library";
pub const DISCARD_CLIP: &str = "Discard clip";

/// The words of the stack of running downloads.
pub const STACK_WORDS: TransferWords = TransferWords {
    title: STACK_TITLE,
    cancel: CANCEL,
    hide: HIDE,
    retry: RETRY,
    download: DOWNLOAD_INSTEAD,
    library: SAVE_TO_LIBRARY,
    discard: DISCARD_CLIP,
    more: and_more,
};

/// The same stack while it holds replay clips on their way up, alone or with downloads.
pub const UPLOAD_STACK_WORDS: TransferWords = TransferWords {
    title: "Uploading",
    cancel: CANCEL,
    hide: HIDE,
    retry: RETRY,
    download: DOWNLOAD_INSTEAD,
    library: SAVE_TO_LIBRARY,
    discard: DISCARD_CLIP,
    more: and_more,
};
pub const TRANSFER_STACK_WORDS: TransferWords = TransferWords {
    title: "Transfers",
    cancel: CANCEL,
    hide: HIDE,
    retry: RETRY,
    download: DOWNLOAD_INSTEAD,
    library: SAVE_TO_LIBRARY,
    discard: DISCARD_CLIP,
    more: and_more,
};

/// The same stack while all it holds is clips whose upload stopped.
pub const STOPPED_STACK_WORDS: TransferWords = TransferWords {
    title: "Not uploaded",
    ..STACK_WORDS
};

pub fn and_more(count: usize) -> String {
    format!("and {count} more")
}

/// How much has arrived: "120 MB of 2 GB", or the amount alone when the length is unknown.
pub fn amount(written: u64, length: Option<u64>) -> String {
    use crate::format::file_size;
    match length {
        Some(total) if total > 0 => {
            format!("{} of {}", file_size(written.min(total)), file_size(total))
        }
        _ => file_size(written),
    }
}

/// Said to a screen reader as a download starts to show.
pub fn started(name: &str) -> String {
    format!("Downloading {name}")
}

/// Said to a screen reader when a download stops to wait.
pub fn paused(name: &str, why: &str) -> String {
    format!("{name}: {why}")
}

/// The server asked for a longer wait than a download sits through.
pub fn asked_to_wait(name: &str) -> String {
    format!("Couldn't download {name}. The server is busy. Try again later.")
}

pub fn download_failed(name: &str) -> String {
    format!("Couldn't download {name}. Check your connection and try again.")
}

pub fn save_failed(name: &str, reason: SaveReason) -> String {
    let why = match reason {
        SaveReason::Permission => "You don't have permission to save there.",
        SaveReason::Full => "The disk is full.",
        SaveReason::Other => "Try another folder.",
    };
    format!("Couldn't save {name}. {why}")
}

pub fn open_failed(name: &str) -> String {
    format!("Couldn't open {name}.")
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}
