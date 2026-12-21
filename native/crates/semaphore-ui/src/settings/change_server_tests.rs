//! The Change server dialog: what it sends, and what it won't do while a change is under way.

use super::{ChangeServerDialog, ChangeServerEvent, ChangeServerPhase};
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;

fn dialog(cx: &mut TestAppContext) -> Rig<ChangeServerDialog, ChangeServerEvent> {
    rig(cx, 900., |window, cx| {
        ChangeServerDialog::new(
            "Example Community".into(),
            "https://chat.example.com",
            Some("Old name"),
            window,
            cx,
        )
    })
}

fn set_phase(
    rig: &Rig<ChangeServerDialog, ChangeServerEvent>,
    cx: &mut TestAppContext,
    phase: ChangeServerPhase,
) {
    rig.with(cx, |view, _, cx| {
        view.update(cx, |dialog, cx| dialog.set_phase(phase, cx))
    });
}

#[gpui_kit::test]
fn the_fields_start_as_the_server_in_use(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    rig.click(cx, "change-server-submit");
    assert_eq!(
        rig.events(),
        [ChangeServerEvent::Submit {
            url: "https://chat.example.com".into(),
            name: Some("Old name".into()),
        }]
    );
}

#[gpui_kit::test]
fn a_typed_address_and_a_long_padded_name_are_cleaned(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    rig.with(cx, |_, window, cx| {
        window.click("change-server-url", cx);
        window.press("ctrl-a", cx);
        window.input("other.example.org:8443", cx);
        window.click("change-server-name", cx);
        window.press("ctrl-a", cx);
        window.input(&format!("  {}  ", "n".repeat(150)), cx);
        window.press("enter", cx);
    });
    let events = rig.events();
    assert_eq!(
        events,
        [ChangeServerEvent::Submit {
            url: "https://other.example.org:8443".into(),
            name: Some("n".repeat(100)),
        }],
        "Enter sends it, trimmed and cut at the limit"
    );
}

#[gpui_kit::test]
fn an_empty_name_is_no_name_and_a_bad_address_is_not_sent(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    rig.with(cx, |_, window, cx| {
        window.click("change-server-name", cx);
        window.press("ctrl-a", cx);
        window.input("   ", cx);
    });
    rig.click(cx, "change-server-submit");
    assert_eq!(
        rig.events(),
        [ChangeServerEvent::Submit {
            url: "https://chat.example.com".into(),
            name: None,
        }]
    );
    rig.clear();
    rig.with(cx, |_, window, cx| {
        window.click("change-server-url", cx);
        window.press("ctrl-a", cx);
        window.input("not an address", cx);
    });
    rig.click(cx, "change-server-submit");
    assert!(rig.events().is_empty(), "nothing is sent");
    assert!(
        rig.has(cx, "change-server-url-message"),
        "the field says why"
    );
}

#[gpui_kit::test]
fn nothing_is_sent_twice_while_a_change_is_under_way(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    set_phase(&rig, cx, ChangeServerPhase::Testing);
    rig.click(cx, "change-server-submit");
    rig.with(cx, |_, window, cx| window.press("enter", cx));
    // Whatever reaches the dialog's own submit, it sends nothing.
    rig.with(cx, |view, _, cx| {
        view.update(cx, |dialog, cx| dialog.submit(cx))
    });
    assert!(rig.events().is_empty());
    set_phase(&rig, cx, ChangeServerPhase::SigningOut);
    rig.with(cx, |view, _, cx| {
        view.update(cx, |dialog, cx| dialog.submit(cx))
    });
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn cancel_works_while_testing_but_not_while_signing_out(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    set_phase(&rig, cx, ChangeServerPhase::Testing);
    rig.click(cx, "change-server-cancel");
    assert_eq!(rig.events(), [ChangeServerEvent::Cancel]);
    rig.clear();
    set_phase(&rig, cx, ChangeServerPhase::SigningOut);
    rig.click(cx, "change-server-cancel");
    rig.with(cx, |_, window, cx| window.press("escape", cx));
    assert!(rig.events().is_empty(), "no way back once it signs out");
}

#[gpui_kit::test]
fn escape_cancels_and_a_failure_is_shown_until_the_next_try(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    rig.with(cx, |_, window, cx| window.press("escape", cx));
    assert_eq!(rig.events(), [ChangeServerEvent::Cancel]);
    rig.with(cx, |view, _, cx| {
        view.update(cx, |dialog, cx| {
            dialog.show_error("It didn't work.".into(), cx)
        })
    });
    assert!(rig.has(cx, "change-server-error"));
    set_phase(&rig, cx, ChangeServerPhase::Testing);
    assert!(
        !rig.has(cx, "change-server-error"),
        "a new try clears the old failure"
    );
}

#[gpui_kit::test]
fn a_name_left_as_it_was_stays_with_the_old_server(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    rig.with(cx, |_, window, cx| {
        window.click("change-server-url", cx);
        window.press("ctrl-a", cx);
        window.input("other.example.org", cx);
    });
    rig.click(cx, "change-server-submit");
    assert_eq!(
        rig.events(),
        [ChangeServerEvent::Submit {
            url: "https://other.example.org".into(),
            name: None,
        }]
    );
}

#[gpui_kit::test]
fn an_address_without_encryption_says_so(cx: &mut TestAppContext) {
    let rig = dialog(cx);
    assert!(
        !rig.has(cx, "change-server-url-message"),
        "https says nothing"
    );
    rig.with(cx, |_, window, cx| {
        window.click("change-server-url", cx);
        window.press("ctrl-a", cx);
        window.input("http://other.example.org", cx);
    });
    assert!(rig.has(cx, "change-server-url-message"));
}
