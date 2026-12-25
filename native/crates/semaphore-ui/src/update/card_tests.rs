//! The package card: its command, the Copy button (pointer and keyboard), and a package whose
//! path has no command.

use super::{ReadyHow, UpdateBanner, UpdateBannerEvent, UpdateStatus};
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;

const COMMAND: &str = "sudo apt install '/tmp/a.deb'";

fn ready(command: Option<&str>) -> UpdateStatus {
    UpdateStatus::Ready {
        version: "1.4.0".into(),
        how: ReadyHow::Package {
            command: command.map(str::to_owned),
        },
    }
}

fn card(cx: &mut TestAppContext, status: UpdateStatus) -> Rig<UpdateBanner, UpdateBannerEvent> {
    rig(cx, 360., move |_, cx| {
        let mut banner = UpdateBanner::new(cx);
        banner.set_status(Some(status), cx);
        banner
    })
}

fn press(rig: &Rig<UpdateBanner, UpdateBannerEvent>, cx: &mut TestAppContext, key: &str) {
    let key = key.to_owned();
    rig.with(cx, move |_, window, cx| window.press(&key, cx));
}

fn clipboard(cx: &mut TestAppContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui_kit::test]
fn copy_puts_the_command_on_the_clipboard_and_says_so(cx: &mut TestAppContext) {
    let rig = card(cx, ready(Some(COMMAND)));
    assert!(rig.has(cx, "update-command"));
    rig.click(cx, "update-copy-command");
    assert_eq!(clipboard(cx).as_deref(), Some(COMMAND));
    assert_eq!(
        rig.with(cx, |view, _, cx| view.read(cx).copied.clone())
            .as_deref(),
        Some(COMMAND)
    );
    assert!(rig.events().is_empty(), "copying asks the app for nothing");
}

#[gpui_kit::test]
fn copy_works_from_the_keyboard(cx: &mut TestAppContext) {
    let rig = card(cx, ready(Some(COMMAND)));
    // Tab along the card's buttons, pressing each, until the command is on the clipboard.
    for _ in 0..4 {
        rig.with(cx, |_, window, cx| window.focus_next(cx));
        press(&rig, cx, "enter");
        if clipboard(cx).is_some() {
            break;
        }
    }
    assert_eq!(clipboard(cx).as_deref(), Some(COMMAND));
    assert_eq!(
        rig.events(),
        [UpdateBannerEvent::Dismiss, UpdateBannerEvent::ShowPackage],
        "Copy command is the card's last button"
    );
}

#[gpui_kit::test]
fn a_package_with_no_command_offers_no_copy(cx: &mut TestAppContext) {
    let rig = card(cx, ready(None));
    assert!(!rig.has(cx, "update-command"));
    assert!(!rig.has(cx, "update-copy-command"));
    rig.click(cx, "update-show-package");
    assert_eq!(rig.events(), [UpdateBannerEvent::ShowPackage]);
}

#[gpui_kit::test]
fn an_available_update_offers_download_where_the_install_downloads(cx: &mut TestAppContext) {
    let available = UpdateStatus::Available {
        version: "1.4.0".into(),
        notes_url: None,
    };
    let rig = card(cx, available.clone());
    rig.click(cx, "update-download");
    assert_eq!(rig.events(), [UpdateBannerEvent::Download]);
    rig.with(cx, |view, _, cx| {
        view.update(cx, |banner, cx| banner.set_manual(true, cx))
    });
    assert!(!rig.has(cx, "update-download"), "the zip only announces");
}
