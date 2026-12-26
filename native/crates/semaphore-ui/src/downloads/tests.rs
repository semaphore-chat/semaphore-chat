//! The words of a download's toasts, one per row of the design's table.

use super::*;
use core::prelude::v1::test;

#[test]
fn each_outcome_has_its_words() {
    assert_eq!(saved("a.pdf"), "Saved a.pdf");
    assert_eq!(
        download_failed("a.pdf"),
        "Couldn't download a.pdf. Check your connection and try again."
    );
    assert_eq!(
        save_failed("a.pdf", SaveReason::Permission),
        "Couldn't save a.pdf. You don't have permission to save there."
    );
    assert_eq!(
        save_failed("a.pdf", SaveReason::Full),
        "Couldn't save a.pdf. The disk is full."
    );
    assert_eq!(
        save_failed("a.pdf", SaveReason::Other),
        "Couldn't save a.pdf. Try another folder."
    );
    assert_eq!(open_failed("a.mp4"), "Couldn't open a.mp4.");
    assert_eq!(NO_DIALOG, "Couldn't open the save window.");
    assert_eq!(CANCEL, "Cancel");
}

#[test]
fn progress_says_percent_or_amount() {
    assert_eq!(downloading("a.pdf", 0), "Downloading a.pdf, 0%");
    assert_eq!(downloading("a.pdf", 42), "Downloading a.pdf, 42%");
    assert_eq!(downloading("a.pdf", 140), "Downloading a.pdf, 100%");
    assert_eq!(
        downloading_amount("a.pdf", 12 * 1024 * 1024),
        "Downloading a.pdf, 12 MB"
    );
}
