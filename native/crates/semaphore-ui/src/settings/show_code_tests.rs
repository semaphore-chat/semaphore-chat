use super::{APPROVE_GUARD, ShowCodeEvent};
use crate::dms::rig::{Rig, rig};
use crate::settings::{SessionsEvent, SessionsSettings};
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, WindowVisibility};
use semaphore_core::model::{
    CodeToShow, LoadState, Private, SessionsView, ShowCodeStep, ShowCodeView,
};
use semaphore_core::wording::{self, DeviceKind};
use std::time::Duration;

type Sessions = Rig<SessionsSettings, SessionsEvent>;

fn view(title: &str, body: &str, step: ShowCodeStep) -> ShowCodeView {
    ShowCodeView {
        title: title.into(),
        body: body.into(),
        alert: None,
        step,
    }
}

fn open(cx: &mut TestAppContext, offered: bool, state: LoadState, code: ShowCodeView) -> Sessions {
    rig(cx, 900., move |_, cx| {
        let mut settings = SessionsSettings::new(cx);
        settings.set_view(
            SessionsView {
                state,
                ..SessionsView::default()
            },
            cx,
        );
        settings.set_show_code(offered, code, cx);
        settings
    })
}

fn dialog(cx: &mut TestAppContext, code: ShowCodeView) -> Sessions {
    open(cx, true, LoadState::Ready, code)
}

fn set(rig: &Sessions, cx: &mut TestAppContext, code: ShowCodeView) {
    rig.with(cx, |settings, _, cx| {
        settings.update(cx, |settings, cx| settings.set_show_code(true, code, cx))
    });
    // What the frame deferred, then a frame with it done.
    rig.with(cx, |_, _, _| ());
}

fn events(rig: &Sessions) -> Vec<ShowCodeEvent> {
    rig.events()
        .into_iter()
        .filter_map(|event| match event {
            SessionsEvent::Code(event) => Some(event),
            _ => None,
        })
        .collect()
}

fn keys(rig: &Sessions, cx: &mut TestAppContext, keys: &str) {
    rig.with(cx, |_, window, _| window.activate_window());
    for key in keys.split(' ') {
        let key = key.to_owned();
        rig.with(cx, move |_, window, cx| window.press(&key, cx));
    }
}

fn wait(cx: &mut TestAppContext, time: Duration) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

fn visibility(rig: &Sessions, cx: &mut TestAppContext, visibility: WindowVisibility) {
    cx.simulate_window_visibility_change(rig.window, visibility);
    cx.run_until_parked();
    rig.with(cx, |_, _, _| ());
}

/// What the dialog says to a screen reader beside its title.
fn says(rig: &Sessions, cx: &mut TestAppContext) -> String {
    rig.with(cx, |_, window, _| {
        window
            .find("dialog-panel")
            .description()
            .unwrap_or_default()
            .to_owned()
    })
}

fn prove(password: bool, browser: bool, busy: bool) -> ShowCodeView {
    view(
        wording::SHOW_CODE_TITLE,
        wording::SHOW_CODE_PROVE,
        ShowCodeStep::Prove {
            password,
            browser_url: browser.then(|| "https://chat.example.com/#/settings/sessions".to_owned()),
            busy,
        },
    )
}

fn waiting() -> ShowCodeView {
    view(
        wording::SHOW_CODE_SCAN,
        wording::SHOW_CODE_SCAN_BODY,
        ShowCodeStep::Waiting {
            code: CodeToShow {
                qr_text: Private::new("https://chat.example.com/#/link?v=1&s=abc".into()),
                letters: Private::new("KXRT-WMPB".into()),
                server: "chat.example.com".into(),
                qr_label: Private::new(wording::code_label("KXRT-WMPB")),
            },
        },
    )
}

fn scanned_view(digits: &str, approving: bool) -> ShowCodeView {
    let kind = DeviceKind::Phone;
    // As `Core` words it.
    let mut body = wording::device_wants_in("Pixel 8");
    if !digits.is_empty() {
        body = format!("{body} {}", kind.same_digits());
    }
    let body = format!("{body}\n{}", kind.warning());
    let (device_name, digits, approve) = (
        "Pixel 8".to_owned(),
        Private::new(digits.into()),
        kind.approve(),
    );
    let step = if approving {
        ShowCodeStep::Approving {
            device_name,
            digits,
            approve,
        }
    } else {
        ShowCodeStep::Scanned {
            device_name,
            digits,
            approve,
        }
    };
    view(&kind.confirm_title(), &body, step)
}

fn scanned() -> ShowCodeView {
    scanned_view("482 913", false)
}

#[gpui_kit::test]
fn the_row_is_there_only_when_the_server_offers_it(cx: &mut TestAppContext) {
    for (offered, state, there) in [
        (true, LoadState::Ready, true),
        (false, LoadState::Ready, false),
        (true, LoadState::Loading, false),
    ] {
        let rig = open(cx, offered, state, ShowCodeView::default());
        assert_eq!(rig.has(cx, "show-code-open"), there, "{offered}");
        assert!(!rig.has(cx, "dialog-panel"));
        if there {
            rig.click(cx, "show-code-open");
            assert_eq!(events(&rig), [ShowCodeEvent::Open]);
        }
    }
}

#[gpui_kit::test]
fn the_password_goes_with_enter_or_the_button_and_never_into_a_log(cx: &mut TestAppContext) {
    let rig = dialog(cx, prove(true, false, false));
    rig.click(cx, "show-code-prove");
    assert!(events(&rig).is_empty(), "nothing typed yet");
    // The field has focus without a click.
    keys(&rig, cx, "h u n t e r 2");
    rig.click(cx, "show-code-prove");
    let sent = events(&rig);
    assert_eq!(sent, [ShowCodeEvent::Prove(Private::new("hunter2".into()))]);
    assert!(!format!("{:?}", rig.events()).contains("hunter2"));
    rig.clear();
    rig.click(cx, "show-code-password");
    keys(&rig, cx, "enter");
    assert_eq!(events(&rig), sent);
}

#[gpui_kit::test]
fn a_password_being_checked_cannot_be_sent_again(cx: &mut TestAppContext) {
    let rig = dialog(cx, prove(true, false, false));
    keys(&rig, cx, "a b");
    set(&rig, cx, prove(true, false, true));
    rig.click(cx, "show-code-prove");
    assert!(events(&rig).is_empty());
    // Refused: the field is there to try again, with what was typed.
    let mut refused = prove(true, false, false);
    refused.alert = Some(wording::WRONG_PASSWORD.into());
    set(&rig, cx, refused);
    assert!(rig.has(cx, "show-code-alert"));
    rig.click(cx, "show-code-prove");
    assert_eq!(
        events(&rig),
        [ShowCodeEvent::Prove(Private::new("ab".into()))]
    );
}

#[gpui_kit::test]
fn a_provider_account_continues_in_the_browser(cx: &mut TestAppContext) {
    let url = "https://chat.example.com/#/settings/sessions".to_owned();
    for password in [false, true] {
        let rig = dialog(cx, prove(password, true, false));
        assert_eq!(rig.has(cx, "show-code-password"), password);
        assert_eq!(rig.has(cx, "show-code-prove"), password);
        rig.click(cx, "show-code-browser");
        assert_eq!(
            rig.events(),
            [SessionsEvent::ChangeSignIn { url: url.clone() }]
        );
    }
}

#[gpui_kit::test]
fn the_steps_with_one_way_out_say_why(cx: &mut TestAppContext) {
    for (step, body) in [
        (
            ShowCodeStep::NoWayToProve,
            wording::SHOW_CODE_NO_PROOF_PASSWORDS_OFF.to_owned(),
        ),
        (ShowCodeStep::Off, wording::SHOW_CODE_JUST_OFF.to_owned()),
        (
            ShowCodeStep::LocalAddress,
            wording::address_is_local("localhost"),
        ),
    ] {
        let rig = dialog(cx, view(wording::SHOW_CODE_TITLE, &body, step));
        assert_eq!(says(&rig, cx), body);
        rig.click(cx, "show-code-close");
        assert_eq!(events(&rig), [ShowCodeEvent::Close]);
    }
}

#[gpui_kit::test]
fn a_check_that_failed_can_be_tried_again(cx: &mut TestAppContext) {
    let mut failed = view(wording::SHOW_CODE_TITLE, "", ShowCodeStep::CheckFailed);
    failed.alert = Some(wording::SHOW_CODE_UNREACHABLE.into());
    let rig = dialog(cx, failed);
    assert!(rig.has(cx, "show-code-alert"));
    rig.click(cx, "show-code-again");
    rig.click(cx, "show-code-cancel");
    assert_eq!(events(&rig), [ShowCodeEvent::Open, ShowCodeEvent::Close]);
}

#[gpui_kit::test]
fn the_code_is_shown_with_its_letters_and_copied(cx: &mut TestAppContext) {
    let rig = dialog(cx, waiting());
    assert!(rig.has(cx, "show-code-qr"));
    let named = rig.with(cx, |_, window, _| {
        !window
            .find_all_by_label(&wording::code_label("KXRT-WMPB"))
            .is_empty()
    });
    assert!(named);
    rig.click(cx, "show-code-copy");
    assert_eq!(events(&rig), [ShowCodeEvent::Copied]);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("KXRT-WMPB"));
}

#[gpui_kit::test]
fn a_press_beside_the_box_keeps_a_code_but_escape_refuses_it(cx: &mut TestAppContext) {
    for code in [waiting(), scanned(), scanned_view("482 913", true)] {
        let rig = dialog(cx, code);
        rig.with(cx, |_, window, cx| {
            window.click_at(
                "dialog-scrim",
                gpui_kit::point(gpui_kit::px(4.), gpui_kit::px(4.)),
                cx,
            )
        });
        assert!(events(&rig).is_empty());
        keys(&rig, cx, "escape");
        assert_eq!(events(&rig), [ShowCodeEvent::Close]);
    }
}

#[gpui_kit::test]
fn approve_ignores_presses_for_its_first_second(cx: &mut TestAppContext) {
    let rig = dialog(cx, waiting());
    set(&rig, cx, scanned());
    rig.click(cx, "show-code-approve");
    wait(cx, APPROVE_GUARD - Duration::from_millis(1));
    rig.click(cx, "show-code-approve");
    assert!(events(&rig).is_empty(), "{:?}", events(&rig));
    wait(cx, Duration::from_millis(1));
    rig.click(cx, "show-code-approve");
    assert_eq!(events(&rig), [ShowCodeEvent::Approve]);
    // The approval didn't arrive: a second again.
    set(&rig, cx, scanned_view("482 913", true));
    rig.clear();
    set(&rig, cx, scanned());
    rig.click(cx, "show-code-approve");
    assert!(events(&rig).is_empty());
    wait(cx, APPROVE_GUARD);
    rig.click(cx, "show-code-approve");
    assert_eq!(events(&rig), [ShowCodeEvent::Approve]);
}

/// A press can land on a button drawn before the window was hidden, so the handler checks too.
#[gpui_kit::test]
fn a_press_that_reaches_approve_during_its_first_second_does_nothing(cx: &mut TestAppContext) {
    let rig = dialog(cx, waiting());
    set(&rig, cx, scanned());
    let press = |cx: &mut TestAppContext| {
        rig.with(cx, |settings, _, cx| {
            settings.update(cx, |settings, cx| settings.press_approve(cx))
        })
    };
    press(cx);
    assert!(events(&rig).is_empty(), "{:?}", events(&rig));
    wait(cx, APPROVE_GUARD);
    press(cx);
    assert_eq!(events(&rig), [ShowCodeEvent::Approve]);
}

#[gpui_kit::test]
fn closing_the_dialog_drops_the_typed_password_without_a_frame(cx: &mut TestAppContext) {
    let rig = dialog(cx, prove(true, false, false));
    keys(&rig, cx, "a b");
    rig.with(cx, |settings, _, cx| {
        settings.update(cx, |settings, cx| {
            assert!(settings.code.password.is_some());
            settings.set_show_code(true, ShowCodeView::default(), cx);
            assert!(settings.code.password.is_none());
        })
    });
    // And the next dialog has an empty field of its own.
    set(&rig, cx, prove(true, false, false));
    rig.click(cx, "show-code-prove");
    assert!(events(&rig).is_empty());
}

#[gpui_kit::test]
fn a_stray_enter_refuses_even_when_approve_is_live(cx: &mut TestAppContext) {
    let rig = dialog(cx, waiting());
    set(&rig, cx, scanned());
    wait(cx, APPROVE_GUARD);
    keys(&rig, cx, "enter");
    assert_eq!(events(&rig), [ShowCodeEvent::Close]);
}

#[gpui_kit::test]
fn approving_is_busy_and_can_still_be_refused(cx: &mut TestAppContext) {
    let rig = dialog(cx, scanned_view("482 913", true));
    wait(cx, APPROVE_GUARD);
    rig.click(cx, "show-code-approve");
    assert!(events(&rig).is_empty());
    rig.click(cx, "show-code-refuse");
    assert_eq!(events(&rig), [ShowCodeEvent::Close]);
}

#[gpui_kit::test]
fn without_a_number_there_is_nothing_to_approve(cx: &mut TestAppContext) {
    let rig = dialog(cx, scanned_view("", false));
    assert!(!rig.has(cx, "show-code-approve"));
    assert!(rig.has(cx, "show-code-refuse"));
}

#[gpui_kit::test]
fn a_hidden_window_is_told_and_the_second_starts_again(cx: &mut TestAppContext) {
    let rig = dialog(cx, scanned());
    wait(cx, APPROVE_GUARD);
    visibility(&rig, cx, WindowVisibility::Hidden);
    visibility(&rig, cx, WindowVisibility::Visible);
    assert_eq!(
        events(&rig),
        [ShowCodeEvent::Shown(false), ShowCodeEvent::Shown(true)]
    );
    rig.clear();
    rig.click(cx, "show-code-approve");
    assert!(events(&rig).is_empty(), "it was out of sight");
    wait(cx, APPROVE_GUARD);
    rig.click(cx, "show-code-approve");
    assert_eq!(events(&rig), [ShowCodeEvent::Approve]);
}

#[gpui_kit::test]
fn a_step_that_arrives_while_hidden_says_so(cx: &mut TestAppContext) {
    let rig = dialog(cx, prove(true, false, true));
    visibility(&rig, cx, WindowVisibility::Hidden);
    rig.clear();
    set(&rig, cx, waiting());
    assert_eq!(events(&rig), [ShowCodeEvent::Shown(false)]);
}

#[gpui_kit::test]
fn the_ends_offer_what_comes_next(cx: &mut TestAppContext) {
    let done = view(
        &DeviceKind::Phone.signed_in(),
        &wording::device_signed_in("Pixel 8"),
        ShowCodeStep::Done,
    );
    let rig = dialog(cx, done);
    rig.click(cx, "show-code-close");
    assert_eq!(events(&rig), [ShowCodeEvent::Close]);

    let expired = view(
        wording::SHOW_CODE_EXPIRED,
        wording::SHOW_CODE_EXPIRED_BODY,
        ShowCodeStep::Expired,
    );
    let rig = dialog(cx, expired);
    assert_eq!(
        says(&rig, cx),
        "Codes only work for a few minutes, and a new code replaces the old one."
    );
    rig.click(cx, "show-code-again");
    rig.click(cx, "show-code-cancel");
    assert_eq!(events(&rig), [ShowCodeEvent::Open, ShowCodeEvent::Close]);

    let unknown = view(
        &DeviceKind::Phone.unknown(),
        wording::SHOW_CODE_UNKNOWN_BODY,
        ShowCodeStep::CouldNotTell,
    );
    let rig = dialog(cx, unknown);
    let named = rig.with(cx, |_, window, _| {
        !window.find_all_by_label(wording::SEE_DEVICES).is_empty()
    });
    assert!(named);
    rig.click(cx, "show-code-devices");
    assert_eq!(events(&rig), [ShowCodeEvent::SeeDevices]);
}
