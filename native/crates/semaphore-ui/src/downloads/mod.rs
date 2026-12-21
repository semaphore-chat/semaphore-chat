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

/// Why a file couldn't be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
    Permission,
    Full,
    Other,
}

/// The action on a saved file's toast.
pub const OPEN_FOLDER: &str = "Open folder";
/// The action on the toast that says there was no save window.
pub const SAVE_TO_DOWNLOADS: &str = "Save to Downloads";
/// The system's save window couldn't open.
pub const NO_DIALOG: &str = "Couldn't open the save window.";

pub fn saved(name: &str) -> String {
    format!("Saved {name}")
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
