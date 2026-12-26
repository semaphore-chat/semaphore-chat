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
fn a_running_download_says_how_much_has_arrived() {
    const MB: u64 = 1024 * 1024;
    assert_eq!(amount(120 * MB, Some(2048 * MB)), "120 MB of 2 GB");
    assert_eq!(amount(3 * MB, Some(2 * MB)), "2 MB of 2 MB");
    assert_eq!(amount(12 * MB, None), "12 MB");
    assert_eq!(and_more(2), "and 2 more");
    assert_eq!(started("a.pdf"), "Downloading a.pdf");
    assert_eq!(paused("a.pdf", WAITING), "a.pdf: Waiting for the server");
}
