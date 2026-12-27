//! "Sign in on your phone": the row, and the dialog at every step, as the web's
//! `ShowCodeDialog.stories.tsx` lists them.

use crate::settings::SessionsSettings;
use crate::settings::stories::{sample_sessions, sessions_story};
use crate::stories::{Story, light_theme};
use gpui_kit::*;
use semaphore_core::model::{CodeToShow, Private, ShowCodeStep, ShowCodeView};
use semaphore_core::wording::{self, DeviceKind};

const LONG_SERVER: &str = "semaphorechatforthewholeextendedfamily.example-homelab.net:8443";
const LONG_NAME: &str = "AdaLovelacesExtraordinarilyLongAndUnbrokenPhoneNameThatGoesOnAndOn";

fn view(title: &str, body: impl Into<String>, step: ShowCodeStep) -> ShowCodeView {
    ShowCodeView {
        title: title.to_owned(),
        body: body.into(),
        alert: None,
        step,
    }
}

fn alert(mut view: ShowCodeView, words: &str) -> ShowCodeView {
    view.alert = Some(words.to_owned());
    view
}

fn checking() -> ShowCodeView {
    view(wording::SHOW_CODE_TITLE, "", ShowCodeStep::Checking)
}

fn prove(password: bool, browser: bool, busy: bool) -> ShowCodeView {
    view(
        wording::SHOW_CODE_TITLE,
        if password {
            wording::SHOW_CODE_PROVE
        } else {
            wording::SHOW_CODE_PROVE_IN_BROWSER
        },
        ShowCodeStep::Prove {
            password,
            browser_url: browser.then(|| "https://chat.example.com/#/settings/sessions".to_owned()),
            busy,
        },
    )
}

fn waiting(server: &str) -> ShowCodeView {
    let secret = format!("{}xyz", "Ab3_".repeat(10));
    view(
        wording::SHOW_CODE_SCAN,
        wording::SHOW_CODE_SCAN_BODY,
        ShowCodeStep::Waiting {
            code: CodeToShow {
                qr_text: Private::new(format!("https://chat.example.com/#/link?v=1&s={secret}")),
                letters: Private::new("KXRT-WMPB".into()),
                server: server.to_owned(),
                qr_label: Private::new(wording::code_label("KXRT-WMPB")),
            },
        },
    )
}

fn scanned(kind: DeviceKind, name: &str, digits: &str, approving: bool) -> ShowCodeView {
    // As `Core` words it: with no digits, no number to compare.
    let mut body = wording::device_wants_in(name);
    if !digits.is_empty() {
        body = format!("{body} {}", kind.same_digits());
    }
    let body = format!("{body}\n{}", kind.warning());
    let (device_name, digits, approve) = (
        name.to_owned(),
        Private::new(digits.to_owned()),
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
    view(&kind.confirm_title(), body, step)
}

fn phone() -> ShowCodeView {
    scanned(DeviceKind::Phone, "Pixel 8", "482 913", false)
}

fn done() -> ShowCodeView {
    view(
        &DeviceKind::Phone.signed_in(),
        wording::device_signed_in("Pixel 8"),
        ShowCodeStep::Done,
    )
}

fn off(body: &str) -> ShowCodeView {
    view(wording::SHOW_CODE_TITLE, body, ShowCodeStep::Off)
}

fn no_way(body: &str) -> ShowCodeView {
    view(wording::SHOW_CODE_TITLE, body, ShowCodeStep::NoWayToProve)
}

/// The sessions tab with `code`'s dialog over it; `ready`: the approve button takes presses.
fn story(code: ShowCodeView, ready: bool, cx: &mut App) -> AnyView {
    let tab = sessions_story(sample_sessions(), None, cx);
    let settings = tab
        .clone()
        .downcast::<SessionsSettings>()
        .expect("sessions");
    settings.update(cx, |settings, cx| {
        settings.hold_approve(ready);
        settings.set_show_code(true, code, cx);
    });
    tab
}

fn light(code: ShowCodeView, cx: &mut App) -> AnyView {
    light_theme(cx);
    story(code, true, cx)
}

pub(in crate::settings) fn stories() -> Vec<Story> {
    macro_rules! shown {
        ($name:literal, $code:expr) => {
            Story::new(concat!("settings-code-", $name), |_, _, cx| {
                story($code, true, cx)
            })
        };
    }
    vec![
        shown!("row", ShowCodeView::default()),
        Story::new("settings-code-row-light", |_, _, cx| {
            light(ShowCodeView::default(), cx)
        }),
        shown!("checking", checking()),
        shown!(
            "check-failed",
            alert(
                view(wording::SHOW_CODE_TITLE, "", ShowCodeStep::CheckFailed),
                wording::SHOW_CODE_UNREACHABLE
            )
        ),
        shown!("prove", prove(true, false, false)),
        Story::new("settings-code-prove-light", |_, _, cx| {
            light(prove(true, false, false), cx)
        }),
        shown!("prove-with-provider", prove(true, true, false)),
        shown!("prove-provider-only", prove(false, true, false)),
        shown!("prove-busy", prove(true, false, true)),
        shown!(
            "prove-wrong-password",
            alert(prove(true, false, false), wording::WRONG_PASSWORD)
        ),
        shown!(
            "prove-rate-limited",
            alert(prove(true, false, false), wording::TOO_MANY_TRIES)
        ),
        shown!(
            "prove-passwords-just-off",
            alert(
                prove(true, true, false),
                "Password sign-in is turned off on this server. Use the other sign-in button."
            )
        ),
        shown!("waiting", waiting("chat.example.com")),
        Story::new("settings-code-waiting-light", |_, _, cx| {
            light(waiting("chat.example.com"), cx)
        }),
        shown!(
            "waiting-offline",
            alert(waiting("chat.example.com"), wording::SHOW_CODE_OFFLINE)
        ),
        shown!("waiting-long-address", waiting(LONG_SERVER)),
        shown!("scanned", phone()),
        Story::new("settings-code-scanned-light", |_, _, cx| light(phone(), cx)),
        shown!(
            "scanned-computer",
            scanned(
                DeviceKind::Computer,
                "Semaphore Chat on Windows",
                "482 913",
                false
            )
        ),
        shown!(
            "scanned-long-name",
            scanned(DeviceKind::Phone, LONG_NAME, "482 913", false)
        ),
        Story::new("settings-code-scanned-just-now", |_, _, cx| {
            story(phone(), false, cx)
        }),
        shown!(
            "scanned-no-number",
            scanned(DeviceKind::Phone, "Pixel 8", "", false)
        ),
        shown!(
            "approving",
            scanned(DeviceKind::Phone, "Pixel 8", "482 913", true)
        ),
        shown!(
            "approving-unreachable",
            alert(phone(), wording::SHOW_CODE_UNREACHABLE)
        ),
        shown!("done", done()),
        Story::new("settings-code-done-light", |_, _, cx| light(done(), cx)),
        shown!(
            "expired",
            view(
                wording::SHOW_CODE_EXPIRED,
                wording::SHOW_CODE_EXPIRED_BODY,
                ShowCodeStep::Expired
            )
        ),
        shown!(
            "could-not-tell",
            view(
                &DeviceKind::Phone.unknown(),
                wording::SHOW_CODE_UNKNOWN_BODY,
                ShowCodeStep::CouldNotTell
            )
        ),
        shown!("no-way-to-prove", no_way(wording::SHOW_CODE_NO_PROOF)),
        shown!(
            "no-way-passwords-off",
            no_way(wording::SHOW_CODE_NO_PROOF_PASSWORDS_OFF)
        ),
        shown!(
            "local-address",
            view(
                wording::SHOW_CODE_LOCAL,
                wording::address_is_local("localhost"),
                ShowCodeStep::LocalAddress
            )
        ),
        shown!("off", off(wording::CODE_OFF)),
        shown!("just-turned-off", off(wording::SHOW_CODE_JUST_OFF)),
    ]
}
