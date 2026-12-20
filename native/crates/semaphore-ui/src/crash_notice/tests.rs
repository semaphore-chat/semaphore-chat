//! The crash notice's model: its words, its two buttons and the path shown when the folder
//! couldn't be opened.

use super::{CrashNoticeDialog, CrashNoticeEvent, TITLE, body};
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::*;

const REPORT: &str = "crash-20261220-091500-123-4242.txt";

fn notice(cx: &mut TestAppContext) -> Rig<CrashNoticeDialog, CrashNoticeEvent> {
    rig(cx, 900., |window, cx| {
        CrashNoticeDialog::new(REPORT, window, cx)
    })
}

#[test]
fn the_words_say_nothing_was_sent_and_name_the_file() {
    assert_eq!(TITLE, "Semaphore Chat closed unexpectedly");
    assert_eq!(
        body(REPORT),
        format!(
            "The last time it ran, the app crashed. A report was saved on this computer. Nothing \
             was sent to anyone. If you report the problem, you can attach it: {REPORT}."
        )
    );
}

#[gpui_kit::test]
fn it_shows_the_text_and_the_two_buttons(cx: &mut TestAppContext) {
    let rig = notice(cx);
    let text = body(REPORT);
    rig.with(cx, |_, window, _| {
        assert!(window.try_find_by_label(&text).is_some(), "the text");
    });
    assert!(rig.has(cx, "crash-notice-close"));
    assert!(rig.has(cx, "crash-notice-open-folder"));
    assert!(
        !rig.has(cx, "crash-notice-folder"),
        "no path until opening fails"
    );
}

#[gpui_kit::test]
fn the_buttons_ask_the_owner(cx: &mut TestAppContext) {
    let rig = notice(cx);
    rig.click(cx, "crash-notice-open-folder");
    rig.click(cx, "crash-notice-close");
    assert_eq!(
        rig.events(),
        [CrashNoticeEvent::OpenFolder, CrashNoticeEvent::Close]
    );
}

#[gpui_kit::test]
fn a_folder_that_cannot_be_opened_is_shown_as_a_path(cx: &mut TestAppContext) {
    let rig = notice(cx);
    rig.with(cx, |view, window, cx| {
        view.update(cx, |dialog, cx| {
            dialog.set_folder_path("/home/aiko/logs", window, cx)
        })
    });
    assert!(rig.has(cx, "crash-notice-folder"));
    assert!(
        rig.view
            .read_with(cx, |dialog, _| dialog.shows_folder_path())
    );
}
