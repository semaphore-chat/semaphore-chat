//! The register rules, the browser sign-in mapping and the invite words, then the screens in a
//! window.

use super::InviteServer;
use super::invite::{InviteJoinState, invite_date, invite_reason};
use super::*;
use crate::dms::rig::rig;
use crate::panel::PanelClock;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use semaphore_core::model::{
    ErrorView, InviteJoin, InvitePreview, InvitePreviewView, InviteSkipReason, JoinedCommunity,
    LoadState, RegisterForm, RegisterRequirements, RegistrationMode, SkippedInviteCommunity,
};
use std::rc::Rc;

fn form(username: &str, email: Option<&str>, password: &str, code: &str) -> RegisterForm {
    RegisterForm {
        username: username.into(),
        password: password.into(),
        email: email.map(str::to_owned),
        invite_code: code.into(),
    }
}

fn fields(form: &RegisterForm) -> Vec<RegisterField> {
    validate_register(form, true)
        .into_iter()
        .map(|(field, _)| field)
        .collect()
}

fn error(code: &str) -> ErrorView {
    ErrorView {
        code: code.into(),
        message: "nope".into(),
        retryable: true,
        retry_after_ms: None,
    }
}

#[test]
fn register_takes_the_servers_rules() {
    assert!(fields(&form("ava_chen-2", None, "hunter2hunter2", "CODE")).is_empty());
    assert!(fields(&form("av", Some("ava@example.com"), &"p".repeat(128), "C")).is_empty());
    assert_eq!(
        fields(&form("a", Some("ava@"), "short", " ")),
        [
            RegisterField::Username,
            RegisterField::Email,
            RegisterField::Password,
            RegisterField::InviteCode
        ]
    );
    assert_eq!(
        validate_register(&form("ava chen", None, "hunter2hunter2", "C"), true)[0].1,
        "Username can only contain letters, numbers, underscores, and hyphens"
    );
    assert_eq!(
        fields(&form(&"a".repeat(33), None, &"p".repeat(129), "C")),
        [RegisterField::Username, RegisterField::Password]
    );
    for bad in [
        "@example.com",
        "ava@example",
        "ava@@example.com",
        "a va@example.com",
    ] {
        assert_eq!(
            fields(&form("ava", Some(bad), "hunter2hunter2", "C")),
            [RegisterField::Email],
            "{bad}"
        );
    }
}

#[test]
fn the_browser_sign_in_view_maps_to_the_panel() {
    use semaphore_core::model::{BrowserSignInFailure as F, BrowserSignInView as V};
    assert_eq!(
        BrowserLogin::from_view(&V::Idle, false),
        BrowserLogin::Unavailable
    );
    assert_eq!(BrowserLogin::from_view(&V::Idle, true), BrowserLogin::Idle);
    assert_eq!(
        BrowserLogin::from_view(&V::Waiting { expires_at_ms: 1 }, true),
        BrowserLogin::Waiting
    );
    assert_eq!(
        BrowserLogin::from_view(&V::Redeeming, true),
        BrowserLogin::Finishing
    );
    let failed = |reason| BrowserLogin::from_view(&V::Failed { reason }, true);
    assert_eq!(failed(F::Denied), BrowserLogin::Denied);
    assert_eq!(failed(F::TimedOut), BrowserLogin::TimedOut);
    assert_eq!(failed(F::NotOffered), BrowserLogin::Unavailable);
    assert_eq!(
        failed(F::Refused {
            error: error("BAD_CODE")
        }),
        BrowserLogin::Failed
    );
    assert_eq!(
        failed(F::ListenFailed {
            message: "in use".into()
        }),
        BrowserLogin::Failed
    );
}

#[test]
fn invite_expiry_reads_as_the_web_shows_it() {
    assert_eq!(
        invite_date(
            &crate::messages::TimeFormat::fixed(1_798_675_200_000),
            1_798_675_200_000
        ),
        "Dec 31, 2026"
    );
}

#[test]
fn invite_dates_are_written_in_the_users_zone() {
    use crate::messages::TimeFormat;

    // Zone minutes east of UTC, the instant, the local date, and the UTC date.
    let cases = [
        (9 * 60, 1_793_804_340_000, "Nov 4, 2026", "Nov 4, 2026"),
        (9 * 60, 1_793_804_460_000, "Nov 5, 2026", "Nov 4, 2026"),
        (-8 * 60, 1_793_865_540_000, "Nov 4, 2026", "Nov 5, 2026"),
        (-8 * 60, 1_793_865_660_000, "Nov 5, 2026", "Nov 5, 2026"),
        // 2026-12-31 15:30 UTC: New Year's Day in +09:00.
        (9 * 60, 1_798_731_000_000, "Jan 1, 2027", "Dec 31, 2026"),
        // 2026-11-05 18:31 UTC: 00:01 the 6th in +05:30.
        (5 * 60 + 30, 1_793_903_460_000, "Nov 6, 2026", "Nov 5, 2026"),
        // 2026-11-05 18:16 UTC: 00:01 the 6th in +05:45.
        (5 * 60 + 45, 1_793_902_560_000, "Nov 6, 2026", "Nov 5, 2026"),
    ];
    for (minutes, ms, local, utc) in cases {
        let zone = jiff::tz::Offset::from_seconds(minutes * 60).expect("a zone");
        let time = TimeFormat {
            zone: Some(zone),
            now: PanelClock::fixed(ms),
        };
        assert_eq!(invite_date(&time, ms), local, "{minutes} minutes east");
        assert_eq!(
            TimeFormat::fixed(ms).format_at(ms, "%b %-d, %Y"),
            utc,
            "{minutes} minutes east: the UTC date"
        );
    }
}

fn sign_in_step() -> AuthStep {
    AuthStep::SignIn {
        server_url: "https://chat.example.com".into(),
        server_name: "Ladle".into(),
        browser: BrowserLogin::Idle,
        notice: None,
        password_reset: true,
    }
}

#[gpui_kit::test]
fn closed_registration_hides_register(cx: &mut TestAppContext) {
    let closed_rig = rig(cx, 1280., |window, cx| {
        AuthScreen::new(sign_in_step(), window, cx)
    });
    assert!(closed_rig.has(cx, "auth-register"));
    closed_rig.click(cx, "auth-register");
    assert_eq!(closed_rig.events(), [AuthEvent::Register]);

    let closed = RegisterRequirements {
        mode: RegistrationMode::Closed,
        can_register: false,
        invite_required: false,
    };
    closed_rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_register_requirements(closed, cx)
        })
    });
    assert!(!closed_rig.has(cx, "auth-register"), "no way to register");
    assert!(
        closed_rig.has(cx, "auth-register-closed"),
        "the link is replaced by the sentence"
    );

    // The older setter says the same thing.
    let older = rig(cx, 1280., |window, cx| {
        AuthScreen::new(sign_in_step(), window, cx)
    });
    older.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_registration(RegistrationMode::Closed, cx)
        })
    });
    assert!(!older.has(cx, "auth-register"));
    assert!(older.has(cx, "auth-register-closed"));
}

#[gpui_kit::test]
fn register_checks_then_submits_and_waits_while_busy(cx: &mut TestAppContext) {
    let rig = rig(cx, 390., RegisterScreen::new);
    rig.click(cx, "register-submit");
    assert!(rig.events().is_empty(), "an empty form sends nothing");
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset(" ava ", "", "hunter2hunter2", "", window, cx);
            screen.set_invite_code("WELCOME".into(), window, cx);
        })
    });
    rig.click(cx, "register-submit");
    assert_eq!(
        rig.events(),
        [RegisterEvent::Submit(form(
            "ava",
            None,
            "hunter2hunter2",
            "WELCOME"
        ))]
    );
    rig.clear();
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_busy(true, cx))
    });
    rig.click(cx, "register-submit");
    assert!(rig.events().is_empty());
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_error(Some("taken".into()), cx))
    });
    assert!(rig.has(cx, "register-error"));
    rig.click(cx, "register-sign-in");
    rig.click(cx, "register-change-server");
    assert_eq!(
        rig.events(),
        [RegisterEvent::SignIn, RegisterEvent::ChangeServer]
    );
}

#[gpui_kit::test]
fn closed_registration_only_goes_back(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |window, cx| {
        let mut screen = RegisterScreen::new(window, cx);
        screen.set_mode(semaphore_core::model::RegistrationMode::Closed, cx);
        screen
    });
    assert!(rig.has(cx, "register-closed"));
    assert!(!rig.has(cx, "register-submit"));
    rig.click(cx, "register-back");
    assert_eq!(rig.events(), [RegisterEvent::SignIn]);
}

#[gpui_kit::test]
fn forgot_password_sends_the_email_then_says_so(cx: &mut TestAppContext) {
    let rig = rig(cx, 390., ForgotPasswordScreen::new);
    rig.click(cx, "forgot-submit");
    assert!(rig.events().is_empty());
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset(" ava@example.com ", window, cx)
        })
    });
    rig.click(cx, "forgot-submit");
    assert_eq!(
        rig.events(),
        [ForgotEvent::Submit {
            email: "ava@example.com".into()
        }]
    );
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_sent(true, cx))
    });
    assert!(rig.has(cx, "forgot-sent"));
    assert!(!rig.has(cx, "forgot-submit"));
    rig.click(cx, "forgot-back");
    assert_eq!(rig.events().last(), Some(&ForgotEvent::Back));
}

fn preview() -> InvitePreviewView {
    InvitePreviewView {
        state: LoadState::Ready,
        invite: Some(InvitePreview {
            code: "WELCOME".into(),
            created_by: None,
            uses: 0,
            max_uses: None,
            valid_until_ms: None,
            allows_sign_up: true,
        }),
        reason: None,
    }
}

#[gpui_kit::test]
fn an_invite_is_joined_or_refused_retried_or_explained(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |_, cx| {
        let mut screen = InviteScreen::new(cx);
        screen.set_view(preview(), cx);
        screen
    });
    rig.click(cx, "invite-accept");
    rig.click(cx, "invite-login");
    assert_eq!(
        rig.events(),
        [
            InviteEvent::Accept {
                code: "WELCOME".into()
            },
            InviteEvent::SignIn
        ]
    );
    let set = |view: InvitePreviewView, cx: &mut TestAppContext| {
        rig.with(cx, move |screen, _, cx| {
            screen.update(cx, |screen, cx| screen.set_view(view, cx))
        })
    };
    set(
        InvitePreviewView {
            state: LoadState::Ready,
            invite: None,
            reason: None,
        },
        cx,
    );
    assert!(
        rig.has(cx, "invite-invalid"),
        "read and empty: can't be used"
    );
    assert!(!rig.has(cx, "invite-accept"));
    rig.click(cx, "invite-sign-in");
    set(
        InvitePreviewView {
            state: LoadState::Failed {
                error: error("NETWORK"),
            },
            invite: None,
            reason: None,
        },
        cx,
    );
    rig.clear();
    rig.click(cx, "invite-retry");
    assert_eq!(rig.events(), [InviteEvent::Retry]);

    set(preview(), cx);
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_signed_in(true, cx))
    });
    assert!(rig.has(cx, "invite-join"));
    assert!(!rig.has(cx, "invite-accept"));
    rig.click(cx, "invite-close");
    assert_eq!(rig.events().last(), Some(&InviteEvent::Close));
}

#[gpui_kit::test]
fn typing_a_full_url_strips_the_scheme_and_picks_it(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |window, cx| {
        AuthScreen::new(
            AuthStep::ServerUrl {
                testing: false,
                error: None,
            },
            window,
            cx,
        )
    });
    rig.with(cx, |_, window, cx| {
        window.input("http://chat.example.com:8443", cx)
    });
    let (host, scheme) = rig.with(cx, |screen, _, cx| {
        (
            screen.read(cx).server_url.read(cx).value().to_string(),
            screen.read(cx).selected_scheme(cx),
        )
    });
    assert_eq!(host, "chat.example.com:8443");
    assert_eq!(scheme, ServerScheme::Http);
}

#[gpui_kit::test]
fn the_http_notice_shows_under_the_field(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |window, cx| {
        AuthScreen::new(
            AuthStep::ServerUrl {
                testing: false,
                error: None,
            },
            window,
            cx,
        )
    });
    rig.with(cx, |_, window, cx| {
        window.input("http://chat.example.com", cx)
    });
    assert!(
        rig.with(cx, |_, window, _| {
            window.try_find_by_label(INSECURE_NOTICE).is_some()
        }),
        "the notice is under the field"
    );
}

#[gpui_kit::test]
fn a_path_is_refused_in_the_fields_error_slot(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |window, cx| {
        AuthScreen::new(
            AuthStep::ServerUrl {
                testing: false,
                error: None,
            },
            window,
            cx,
        )
    });
    rig.with(cx, |_, window, cx| window.input("example.com/chat", cx));
    rig.click(cx, "auth-connect");
    assert!(rig.events().is_empty(), "nothing to connect to");
    assert!(
        rig.with(cx, |_, window, _| {
            window
                .try_find_by_label("Enter only the server address, like chat.example.com")
                .is_some()
        }),
        "the error is in the field's message slot"
    );
}

#[gpui_kit::test]
fn setup_notice_emits_open_in_browser(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |window, cx| {
        let mut screen = AuthScreen::new(
            AuthStep::ServerUrl {
                testing: false,
                error: None,
            },
            window,
            cx,
        );
        screen.set_setup_needed(Some("https://chat.example.com".into()), cx);
        screen
    });
    assert!(
        !rig.has(cx, "auth-connect"),
        "a server with no users can't be connected to"
    );
    rig.click(cx, "auth-setup-open");
    assert_eq!(
        rig.events(),
        [AuthEvent::OpenInBrowser {
            url: "https://chat.example.com".into()
        }]
    );
    rig.clear();
    rig.click(cx, "auth-setup-change-server");
    assert_eq!(rig.events(), [AuthEvent::ChangeServer]);
}

#[gpui_kit::test]
fn setup_notice_hides_sign_in(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |window, cx| {
        let mut screen = AuthScreen::new(sign_in_step(), window, cx);
        screen.set_setup_needed(Some("https://chat.example.com".into()), cx);
        screen
    });
    assert!(!rig.has(cx, "auth-login"), "no accounts to sign in with");
    assert!(!rig.has(cx, "auth-username"));
    assert!(rig.has(cx, "auth-setup-open"));
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_setup_needed(None, cx))
    });
    assert!(rig.has(cx, "auth-login"), "a set-up server signs in here");
    assert!(!rig.has(cx, "auth-setup-open"));
}

#[gpui_kit::test]
fn invite_code_required_only_when_required(cx: &mut TestAppContext) {
    assert!(
        validate_register(&form("ava", None, "hunter2hunter2", ""), false).is_empty(),
        "an open server takes an empty code"
    );
    assert_eq!(
        validate_register(&form("ava", None, "hunter2hunter2", ""), true),
        [(
            RegisterField::InviteCode,
            "An invite code is required".to_owned()
        )]
    );

    let open = rig(cx, 390., |window, cx| {
        let mut screen = RegisterScreen::new(window, cx);
        screen.set_mode(RegistrationMode::Open, cx);
        screen
    });
    open.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset("ava", "ava@example.com", "hunter2hunter2", "", window, cx)
        })
    });
    open.with(cx, |_, window, _| {
        assert!(
            window.try_find_by_label("Invite code (optional)").is_some(),
            "an open server's code says it's optional"
        );
    });
    open.click(cx, "register-submit");
    assert_eq!(
        open.events(),
        [RegisterEvent::Submit(form(
            "ava",
            Some("ava@example.com"),
            "hunter2hunter2",
            ""
        ))]
    );

    let invite_only = rig(cx, 390., |window, cx| {
        let mut screen = RegisterScreen::new(window, cx);
        screen.set_mode(RegistrationMode::InviteOnly, cx);
        screen
    });
    invite_only.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset("ava", "ava@example.com", "hunter2hunter2", "", window, cx)
        })
    });
    invite_only.with(cx, |_, window, _| {
        assert!(window.try_find_by_label("Invite code").is_some());
        assert!(
            window.try_find_by_label("Invite code (optional)").is_none(),
            "an invite-only server's code isn't optional"
        );
    });
    invite_only.click(cx, "register-submit");
    assert!(
        invite_only.events().is_empty(),
        "an invite-only server sends no form without the code"
    );
}

#[gpui_kit::test]
fn join_button_only_signed_in(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |_, cx| {
        let mut screen = InviteScreen::new(cx);
        screen.set_view(preview(), cx);
        screen
    });
    assert!(!rig.has(cx, "invite-join"), "signed out: register instead");
    assert!(rig.has(cx, "invite-accept"));
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_signed_in(true, cx))
    });
    assert!(rig.has(cx, "invite-join"));
    assert!(!rig.has(cx, "invite-accept"));
}

#[gpui_kit::test]
fn join_emits_accept(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |_, cx| {
        let mut screen = InviteScreen::new(cx);
        screen.set_view(preview(), cx);
        screen.set_signed_in(true, cx);
        screen
    });
    rig.click(cx, "invite-join");
    assert_eq!(
        rig.events(),
        [InviteEvent::Accept {
            code: "WELCOME".into()
        }]
    );
    rig.clear();
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_join(InviteJoinState::Joining, cx)
        })
    });
    rig.click(cx, "invite-join");
    assert!(rig.events().is_empty(), "a join on its way doesn't repeat");
}

#[gpui_kit::test]
fn joined_lists_joined_and_skipped_with_reasons(cx: &mut TestAppContext) {
    let join = InviteJoin {
        joined: vec![JoinedCommunity {
            id: "c1".into(),
            name: "Maple City".into(),
        }],
        skipped: vec![
            SkippedInviteCommunity {
                id: "c2".into(),
                name: "Pine Ridge".into(),
                reason: InviteSkipReason::AlreadyMember,
            },
            SkippedInviteCommunity {
                id: "c3".into(),
                name: "Bayview".into(),
                reason: InviteSkipReason::Banned,
            },
            SkippedInviteCommunity {
                id: "c4".into(),
                name: "Old Mill".into(),
                reason: InviteSkipReason::Other,
            },
        ],
    };
    let rig = rig(cx, 1280., move |_, cx| {
        let mut screen = InviteScreen::new(cx);
        screen.set_view(preview(), cx);
        screen.set_signed_in(true, cx);
        screen.set_join(InviteJoinState::Joined(join), cx);
        screen
    });
    assert!(rig.has(cx, "invite-joined"));
    assert!(!rig.has(cx, "invite-join"), "nothing more to join");
    rig.with(cx, |_, window, _| {
        assert!(window.try_find_by_label("Maple City").is_some());
        assert!(
            window
                .try_find_by_label("Pine Ridge, You're already a member")
                .is_some()
        );
        assert!(
            window
                .try_find_by_label("Bayview, You're banned from it")
                .is_some()
        );
        assert!(
            window
                .try_find_by_label("Old Mill, Couldn't join")
                .is_some()
        );
    });

    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_join(InviteJoinState::Joined(InviteJoin::default()), cx)
        })
    });
    rig.with(cx, |_, window, _| {
        assert!(
            window
                .try_find_by_label("You're already in every community this invite adds")
                .is_some(),
            "an empty result says so"
        );
    });
}

#[test]
fn invite_reason_sentences() {
    assert_eq!(
        invite_reason("INVITE_NOT_FOUND"),
        "This invite doesn't exist"
    );
    assert_eq!(invite_reason("INVITE_EXPIRED"), "This invite has expired");
    assert_eq!(
        invite_reason("INVITE_EXHAUSTED"),
        "This invite has been used up"
    );
    assert_eq!(
        invite_reason("INVITE_DISABLED"),
        "This invite has been disabled"
    );
    assert_eq!(
        invite_reason("This invite has expired."),
        "This invite has expired.",
        "a message from an older server is shown as it came"
    );
    assert_eq!(invite_reason("SOMETHING_ELSE"), "SOMETHING_ELSE");
}

#[test]
fn a_pasted_reset_link_yields_its_token() {
    let server = Some("https://chat.example.com");
    let token = |t: &str| PastedReset::Token(t.into());
    for (input, want) in [
        // The mail's link, as PUBLIC_APP_URL builds it, with the app at the root, under a path,
        // or behind a hash route, and the same origin spelled differently.
        (
            "https://chat.example.com/reset-password?token=aB3x9Q2w",
            token("aB3x9Q2w"),
        ),
        (
            "https://chat.example.com/#/reset-password?token=aB3x9Q2w",
            token("aB3x9Q2w"),
        ),
        (
            "https://chat.example.com/chat/reset-password?token=aB3x9Q2w",
            token("aB3x9Q2w"),
        ),
        (
            "https://chat.example.com/chat/#/reset-password?x=1&token=aB3x9Q2w",
            token("aB3x9Q2w"),
        ),
        (
            "HTTPS://Chat.Example.COM:443/reset-password?token=aB3x9Q2w#top",
            token("aB3x9Q2w"),
        ),
        (
            "https://chat.example.com./reset-password?token=a%2Db",
            token("a-b"),
        ),
        // No server in it: the reset card names where it posts.
        (
            "semaphore://reset-password?token=aB3x9Q2w",
            token("aB3x9Q2w"),
        ),
        ("  aB3_-x  ", token("aB3_-x")),
        ("a%2Db", token("a-b")),
        // Not a reset link.
        ("", PastedReset::NotALink),
        ("https://chat.example.com/login", PastedReset::NotALink),
        (
            "https://chat.example.com/login?token=aB3x9Q2w",
            PastedReset::NotALink,
        ),
        (
            "https://chat.example.com/reset-password",
            PastedReset::NotALink,
        ),
        (
            "chat.example.com/reset-password?token=aB3x9Q2w",
            PastedReset::NotALink,
        ),
        (
            "ftp://chat.example.com/reset-password?token=x",
            PastedReset::NotALink,
        ),
        ("semaphore://join/abc", PastedReset::NotALink),
        ("has space", PastedReset::NotALink),
        ("a/b", PastedReset::NotALink),
        ("a?b", PastedReset::NotALink),
    ] {
        assert_eq!(reset_from_input(input, server), want, "{input:?}");
    }
    assert_eq!(
        reset_from_input(&"a".repeat(129), server),
        PastedReset::NotALink
    );
    assert_eq!(
        reset_from_input(&"a".repeat(128), server),
        token(&"a".repeat(128))
    );
}

#[test]
fn a_reset_link_from_another_server_is_refused_naming_both() {
    let wrong = |link: &str, server: &str| PastedReset::WrongServer {
        link: link.into(),
        server: server.into(),
    };
    for (input, server, want) in [
        (
            "https://chat.a.org/reset-password?token=tok",
            "https://chat.b.org",
            wrong("chat.a.org", "chat.b.org"),
        ),
        // Scheme and port are the origin too.
        (
            "http://chat.example.com/reset-password?token=tok",
            "https://chat.example.com",
            wrong("http://chat.example.com", "https://chat.example.com"),
        ),
        (
            "https://chat.example.com:8443/reset-password?token=tok",
            "https://chat.example.com",
            wrong("chat.example.com:8443", "chat.example.com"),
        ),
        (
            "https://chat.example.com/reset-password?token=tok",
            "http://chat.example.com:8080/",
            wrong("chat.example.com", "chat.example.com:8080"),
        ),
        // A look-alike: another host that ends in the server's name.
        (
            "https://chat.example.com.evil.net/reset-password?token=tok",
            "https://chat.example.com",
            wrong("chat.example.com.evil.net", "chat.example.com"),
        ),
        (
            "https://[::1]:3000/reset-password?token=tok",
            "http://[::1]:3000",
            wrong("https://[::1]:3000", "http://[::1]:3000"),
        ),
    ] {
        assert_eq!(reset_from_input(input, Some(server)), want, "{input:?}");
    }
    // Credentials or a backslash in the authority: not a link this server sends.
    for input in [
        "https://chat.example.com@evil.net/reset-password?token=tok",
        "https://evil.net\\@chat.example.com/reset-password?token=tok",
    ] {
        assert_eq!(
            reset_from_input(input, Some("https://chat.example.com")),
            PastedReset::NotALink,
            "{input:?}"
        );
    }
    // Same origin, a default port written out, a path on the server's URL.
    assert_eq!(
        reset_from_input(
            "http://chat.example.com:80/reset-password?token=tok",
            Some("http://chat.example.com/app/")
        ),
        PastedReset::Token("tok".into())
    );
    // No server to compare with: a web link is refused; a bare token isn't.
    assert_eq!(
        reset_from_input("https://chat.example.com/reset-password?token=tok", None),
        PastedReset::NoServer
    );
    assert_eq!(
        reset_from_input("tok", None),
        PastedReset::Token("tok".into())
    );
    assert_eq!(
        server_host("https://chat.example.com:443/x"),
        "chat.example.com"
    );
    assert_eq!(server_host("http://10.0.0.5:3000"), "10.0.0.5:3000");
}

#[test]
fn the_reset_fields_take_the_dtos_rules() {
    assert_eq!(validate_reset("", ""), ResetErrors::default());
    assert_eq!(
        validate_reset("short", "short"),
        ResetErrors {
            too_short: true,
            ..ResetErrors::default()
        }
    );
    assert_eq!(
        validate_reset(&"p".repeat(129), ""),
        ResetErrors {
            too_long: true,
            ..ResetErrors::default()
        }
    );
    assert_eq!(
        validate_reset("a long password", "another password"),
        ResetErrors {
            mismatch: true,
            ..ResetErrors::default()
        }
    );
    assert!(!can_submit_reset(
        None,
        "a long password",
        "a long password",
        false,
        false
    ));
    assert!(!can_submit_reset(
        Some("tok"),
        "short",
        "short",
        false,
        false
    ));
    assert!(!can_submit_reset(
        Some("tok"),
        "a long password",
        "another password",
        false,
        false
    ));
    assert!(!can_submit_reset(
        Some("tok"),
        "a long password",
        "a long password",
        true,
        false
    ));
    assert!(can_submit_reset(
        Some("tok"),
        "a long password",
        "a long password",
        false,
        false
    ));
}

#[gpui_kit::test]
fn the_reset_screen_sends_only_a_password_the_server_takes(cx: &mut TestAppContext) {
    let rig = rig(cx, 390., |window, cx| {
        ResetPasswordScreen::new(
            Some("tok3n".into()),
            Some("chat.example.com".into()),
            window,
            cx,
        )
    });
    assert!(
        rig.has(cx, "reset-password-target"),
        "the card names the server"
    );
    rig.with(cx, |screen, _, cx| {
        assert_eq!(screen.read(cx).server_host(), Some("chat.example.com"));
    });
    assert_eq!(
        reset_target_line("chat.example.com"),
        "This will reset your password on chat.example.com."
    );
    rig.click(cx, "reset-password-submit");
    assert!(rig.events().is_empty(), "empty fields");
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| screen.preset("short", "short", window, cx))
    });
    rig.click(cx, "reset-password-submit");
    assert!(rig.events().is_empty(), "too short");
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset("a long password", "another password", window, cx)
        })
    });
    rig.click(cx, "reset-password-submit");
    assert!(rig.events().is_empty(), "they differ");
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset("a long password", "a long password", window, cx)
        })
    });
    rig.click(cx, "reset-password-submit");
    assert_eq!(
        rig.events(),
        [ResetEvent::Submit {
            token: "tok3n".into(),
            password: "a long password".into()
        }]
    );

    // Busy: a second click waits.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_busy(true, cx))
    });
    rig.click(cx, "reset-password-submit");
    assert_eq!(rig.events().len(), 1);

    // The server refused: the message and a way to ask for another link.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_error(Some("Invalid or expired reset token".into()), cx)
        })
    });
    assert!(rig.has(cx, "reset-password-error"));
    rig.click(cx, "reset-password-request-new");
    assert_eq!(rig.events().last(), Some(&ResetEvent::RequestNewLink));

    // Done: sign in with the new password.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_success(true, cx))
    });
    assert!(rig.has(cx, "reset-password-done"));
    rig.click(cx, "reset-password-sign-in");
    assert_eq!(rig.events().last(), Some(&ResetEvent::SignIn));
}

#[gpui_kit::test]
fn a_reset_link_without_its_token_says_so(cx: &mut TestAppContext) {
    let rig = rig(cx, 390., |window, cx| {
        ResetPasswordScreen::new(None, Some("chat.example.com".into()), window, cx)
    });
    assert!(rig.has(cx, "reset-password-invalid"));
    assert!(!rig.has(cx, "reset-password-submit"));
    rig.click(cx, "reset-password-request-new");
    assert_eq!(rig.events(), [ResetEvent::RequestNewLink]);
}

#[gpui_kit::test]
fn the_forgot_card_takes_a_pasted_reset_link(cx: &mut TestAppContext) {
    let rig = rig(cx, 390., ForgotPasswordScreen::new);
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_sent(true, cx);
            screen.set_server_url(Some("https://chat.example.com".into()), cx);
        })
    });
    rig.click(cx, "forgot-reset-open");
    assert!(rig.events().is_empty(), "nothing pasted");
    // Another server's link: refused, its token never handed on.
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset_reset_link(
                "https://chat.example.org/reset-password?token=aB3x9Q2w",
                window,
                cx,
            )
        })
    });
    rig.click(cx, "forgot-reset-open");
    assert!(rig.events().is_empty(), "another server's link is refused");
    rig.with(cx, |screen, _, cx| {
        assert_eq!(
            screen.read(cx).link_error(),
            Some(wrong_server_message("chat.example.org", "chat.example.com").as_str())
        );
    });
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset_reset_link(
                "https://chat.example.com/reset-password?token=aB3x9Q2w",
                window,
                cx,
            )
        })
    });
    rig.click(cx, "forgot-reset-open");
    assert_eq!(
        rig.events(),
        [ForgotEvent::OpenReset {
            token: "aB3x9Q2w".into()
        }]
    );
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| {
            screen.preset_reset_link("not a link", window, cx)
        })
    });
    rig.click(cx, "forgot-reset-open");
    assert_eq!(rig.events().len(), 1, "a bad link is refused");
}

// ---------------------------------------------------------------------------------------------
// Enter submits, and an empty sign-in names what is missing.

use crate::dms::rig::Rig;
use gpui_kit::component::input::InputState;
use gpui_kit::test::TestInput;
use gpui_kit::{Bounds, ElementInputHandler};

/// Puts `text` in a field, as a paste would.
fn fill<V: 'static, E: Clone + 'static>(
    rig: &Rig<V, E>,
    cx: &mut TestAppContext,
    field: impl FnOnce(&V) -> Entity<InputState>,
    text: &str,
) {
    let text = text.to_owned();
    rig.with(cx, |view, window, cx| {
        let field = field(view.read(cx));
        field.update(cx, |field, cx| field.set_value(text, window, cx));
    });
}

/// Focuses a field, then presses `key` in it.
fn press_in<V: 'static, E: Clone + 'static>(
    rig: &Rig<V, E>,
    cx: &mut TestAppContext,
    field: impl FnOnce(&V) -> Entity<InputState>,
    key: &str,
) {
    rig.with(cx, |view, window, cx| {
        let field = field(view.read(cx));
        field.update(cx, |field, cx| field.focus(window, cx));
    });
    rig.with(cx, |_, window, cx| window.press(key, cx));
}

fn sign_in_rig(cx: &mut TestAppContext) -> Rig<AuthScreen, AuthEvent> {
    rig(cx, 1280., |window, cx| {
        AuthScreen::new(sign_in_step(), window, cx)
    })
}

fn signed_in_as_ava(server_url: &str, number: u64) -> AuthEvent {
    AuthEvent::SignIn {
        server_url: server_url.into(),
        username: "ava".into(),
        password: "hunter2hunter2".into(),
        number,
    }
}

fn sign_in_number(event: &AuthEvent) -> u64 {
    match event {
        AuthEvent::SignIn { number, .. } => *number,
        other => panic!("expected a sign-in, got {other:?}"),
    }
}

/// One window per case: a press goes to every open window.
mod enter_submits_each_form {
    use super::*;

    #[gpui_kit::test]
    fn sign_in(cx: &mut TestAppContext) {
        let rig = sign_in_rig(cx);
        fill(&rig, cx, |s| s.username.clone(), "ava");
        fill(&rig, cx, |s| s.password.clone(), "hunter2hunter2");
        press_in(&rig, cx, |s| s.password.clone(), "enter");
        assert_eq!(
            rig.events(),
            [signed_in_as_ava("https://chat.example.com", 1)]
        );
        rig.with(cx, |screen, _, cx| {
            screen.update(cx, |screen, cx| screen.clear_busy(1, cx))
        });
        rig.clear();
        press_in(&rig, cx, |s| s.username.clone(), "enter");
        assert_eq!(
            rig.events(),
            [signed_in_as_ava("https://chat.example.com", 2)]
        );
    }

    #[gpui_kit::test]
    fn register(cx: &mut TestAppContext) {
        let rig = rig(cx, 390., RegisterScreen::new);
        rig.with(cx, |screen, window, cx| {
            screen.update(cx, |screen, cx| {
                screen.preset("ava", "", "hunter2hunter2", "", window, cx);
                screen.set_invite_code("WELCOME".into(), window, cx);
            })
        });
        press_in(&rig, cx, |s| s.password.clone(), "enter");
        assert_eq!(
            rig.events(),
            [RegisterEvent::Submit(form(
                "ava",
                None,
                "hunter2hunter2",
                "WELCOME"
            ))]
        );
    }

    #[gpui_kit::test]
    fn forgot(cx: &mut TestAppContext) {
        let rig = rig(cx, 390., ForgotPasswordScreen::new);
        rig.with(cx, |screen, window, cx| {
            screen.update(cx, |screen, cx| {
                screen.preset("ava@example.com", window, cx);
                screen.set_server_url(Some("https://chat.example.com".into()), cx);
            })
        });
        press_in(&rig, cx, |s| s.email.clone(), "enter");
        assert_eq!(
            rig.events(),
            [ForgotEvent::Submit {
                email: "ava@example.com".into()
            }]
        );
    }

    #[gpui_kit::test]
    fn the_pasted_reset_link(cx: &mut TestAppContext) {
        let rig = rig(cx, 390., ForgotPasswordScreen::new);
        rig.with(cx, |screen, window, cx| {
            screen.update(cx, |screen, cx| {
                screen.set_sent(true, cx);
                screen.set_server_url(Some("https://chat.example.com".into()), cx);
                screen.preset_reset_link(
                    "https://chat.example.com/reset-password?token=aB3x9Q2w",
                    window,
                    cx,
                );
            })
        });
        press_in(&rig, cx, |s| s.reset_link.clone(), "enter");
        assert_eq!(
            rig.events(),
            [ForgotEvent::OpenReset {
                token: "aB3x9Q2w".into()
            }]
        );
    }

    #[gpui_kit::test]
    fn reset(cx: &mut TestAppContext) {
        let rig = rig(cx, 390., |window, cx| {
            ResetPasswordScreen::new(
                Some("tok".into()),
                Some("chat.example.com".into()),
                window,
                cx,
            )
        });
        rig.with(cx, |screen, window, cx| {
            screen.update(cx, |screen, cx| {
                screen.preset("hunter2hunter2", "hunter2hunter2", window, cx)
            })
        });
        press_in(&rig, cx, |s| s.confirm.clone(), "enter");
        assert_eq!(
            rig.events(),
            [ResetEvent::Submit {
                token: "tok".into(),
                password: "hunter2hunter2".into()
            }]
        );
    }

    #[gpui_kit::test]
    fn the_server_address(cx: &mut TestAppContext) {
        let rig = rig(cx, 1280., |window, cx| {
            AuthScreen::new(
                AuthStep::ServerUrl {
                    testing: false,
                    error: None,
                },
                window,
                cx,
            )
        });
        fill(&rig, cx, |s| s.server_url.clone(), "chat.example.com");
        press_in(&rig, cx, |s| s.server_url.clone(), "enter");
        assert_eq!(
            rig.events(),
            [AuthEvent::ConnectServer {
                url: "https://chat.example.com".into(),
                name: None
            }]
        );
    }
}

#[gpui_kit::test]
fn enter_with_shift_or_the_secondary_key_does_not_submit(cx: &mut TestAppContext) {
    let rig = sign_in_rig(cx);
    fill(&rig, cx, |s| s.username.clone(), "ava");
    fill(&rig, cx, |s| s.password.clone(), "hunter2hunter2");
    for key in ["shift-enter", "ctrl-enter"] {
        press_in(&rig, cx, |s| s.password.clone(), key);
        assert!(rig.events().is_empty(), "{key} sends nothing");
    }
    press_in(&rig, cx, |s| s.password.clone(), "enter");
    assert_eq!(rig.events().len(), 1);
}

#[gpui_kit::test]
fn enter_while_composing_does_not_submit(cx: &mut TestAppContext) {
    let rig = sign_in_rig(cx);
    fill(&rig, cx, |s| s.username.clone(), "ava");
    fill(&rig, cx, |s| s.password.clone(), "hunter2hunter2");
    let field = rig.with(cx, |screen, _, cx| screen.read(cx).username.clone());
    let marked = rig.with(cx, |_, window, cx| {
        let mut input = TestInput::new(
            ElementInputHandler::new(Bounds::default(), field.clone()),
            window,
        );
        input.compose_text(None, "にほん", Some(3..3), cx);
        input.marked_text_range(cx)
    });
    assert!(marked.is_some(), "the field holds marked text");
    press_in(&rig, cx, |s| s.username.clone(), "enter");
    assert!(rig.events().is_empty(), "that Enter belongs to the IME");
    // Committed, the next Enter submits.
    rig.with(cx, |_, window, cx| {
        let mut input = TestInput::new(
            ElementInputHandler::new(Bounds::default(), field.clone()),
            window,
        );
        input.commit_text("日本", cx);
        assert_eq!(input.marked_text_range(cx), None);
    });
    press_in(&rig, cx, |s| s.username.clone(), "enter");
    assert_eq!(rig.events().len(), 1);
}

#[gpui_kit::test]
fn enter_twice_sends_one_request(cx: &mut TestAppContext) {
    let rig = sign_in_rig(cx);
    fill(&rig, cx, |s| s.username.clone(), "ava");
    fill(&rig, cx, |s| s.password.clone(), "hunter2hunter2");
    press_in(&rig, cx, |s| s.password.clone(), "enter");
    press_in(&rig, cx, |s| s.password.clone(), "enter");
    rig.click(cx, "auth-login");
    assert_eq!(rig.events().len(), 1, "Enter and the button share one busy");
    // The app ends the sign-in, however it ended: the next try goes out.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.clear_busy(1, cx))
    });
    rig.click(cx, "auth-login");
    assert_eq!(rig.events().len(), 2);
}

#[gpui_kit::test]
fn an_old_sign_ins_end_leaves_a_newer_ones_spinner(cx: &mut TestAppContext) {
    let rig = sign_in_rig(cx);
    fill(&rig, cx, |s| s.username.clone(), "ava");
    fill(&rig, cx, |s| s.password.clone(), "hunter2hunter2");
    press_in(&rig, cx, |s| s.password.clone(), "enter");
    let first = sign_in_number(&rig.events()[0]);
    assert!(rig.with(cx, |screen, _, cx| screen.read(cx).is_busy()));

    // The screen stops waiting (Change server) and the form sends a newer sign-in at once.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.stop_waiting(cx))
    });
    assert!(!rig.with(cx, |screen, _, cx| screen.read(cx).is_busy()));
    rig.clear();
    press_in(&rig, cx, |s| s.password.clone(), "enter");
    assert_eq!(rig.events().len(), 1);
    let second = sign_in_number(&rig.events()[0]);
    assert_ne!(first, second);
    assert!(rig.with(cx, |screen, _, cx| screen.read(cx).is_busy()));

    // The old attempt ending is stale; the newer spinner stays.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.clear_busy(first, cx))
    });
    assert!(rig.with(cx, |screen, _, cx| screen.read(cx).is_busy()));
    // Its own end clears it.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.clear_busy(second, cx))
    });
    assert!(!rig.with(cx, |screen, _, cx| screen.read(cx).is_busy()));
}

#[gpui_kit::test]
fn enter_on_the_server_address_waits_while_it_is_tested(cx: &mut TestAppContext) {
    let rig = rig(cx, 1280., |window, cx| {
        AuthScreen::new(
            AuthStep::ServerUrl {
                testing: true,
                error: None,
            },
            window,
            cx,
        )
    });
    fill(&rig, cx, |s| s.server_url.clone(), "chat.example.com");
    press_in(&rig, cx, |s| s.server_url.clone(), "enter");
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn empty_fields_are_named_and_nothing_is_sent(cx: &mut TestAppContext) {
    let rig = sign_in_rig(cx);
    let state = |rig: &Rig<AuthScreen, AuthEvent>, cx: &mut TestAppContext| {
        rig.with(cx, |screen, window, cx| {
            let screen = screen.read(cx);
            (
                screen.username_error,
                screen.password_error,
                screen.username.read(cx).focus_handle(cx).is_focused(window),
                screen.password.read(cx).focus_handle(cx).is_focused(window),
                screen.busy,
            )
        })
    };
    rig.click(cx, "auth-login");
    assert!(rig.events().is_empty());
    assert_eq!(
        state(&rig, cx),
        (
            Some("Enter your username."),
            Some("Enter your password."),
            true,
            false,
            false
        ),
        "both are named; the first takes focus; the screen is not busy"
    );

    // A username of spaces is empty. With the username in, only the password is named.
    fill(&rig, cx, |s| s.username.clone(), "   ");
    press_in(&rig, cx, |s| s.username.clone(), "enter");
    assert_eq!(state(&rig, cx).0, Some("Enter your username."));
    rig.with(cx, |_, window, cx| window.input("ava", cx));
    assert_eq!(
        state(&rig, cx).0,
        None,
        "typing clears that field's message"
    );
    assert_eq!(state(&rig, cx).1, Some("Enter your password."));
    press_in(&rig, cx, |s| s.username.clone(), "enter");
    assert!(rig.events().is_empty());
    assert_eq!(
        state(&rig, cx),
        (None, Some("Enter your password."), false, true, false)
    );

    // Typing a key into the focused password clears its message; then it sends.
    rig.with(cx, |_, window, cx| window.input("hunter2hunter2", cx));
    assert_eq!(state(&rig, cx).1, None);
    fill(&rig, cx, |s| s.username.clone(), "ava");
    rig.click(cx, "auth-login");
    assert_eq!(
        rig.events(),
        [signed_in_as_ava("https://chat.example.com", 1)]
    );
    assert!(state(&rig, cx).4, "busy once it is sent");
}

#[test]
fn an_auth_event_debug_leaves_the_password_out() {
    let text = format!("{:?}", signed_in_as_ava("https://chat.example.com", 1));
    assert!(!text.contains("hunter2hunter2"), "{text}");
    assert!(text.contains("https://chat.example.com"), "{text}");
    assert!(text.contains("SignIn"), "{text}");
}

fn shown(rig: &Rig<AuthScreen, AuthEvent>, cx: &mut TestAppContext, label: &str) -> bool {
    let label = label.to_owned();
    rig.with(cx, move |_, window, _| {
        window.try_find_by_label(&label).is_some()
    })
}

#[gpui_kit::test]
fn a_failed_sign_in_says_the_problem_by_its_code_and_never_the_servers_words(
    cx: &mut TestAppContext,
) {
    for (code, text) in [
        ("UNAUTHENTICATED", "Wrong username or password."),
        (
            "RATE_LIMITED",
            "Too many attempts. Wait a few minutes and try again.",
        ),
        (
            "CLIENT_UNREACHABLE",
            "Couldn't reach the server. Check your connection and try again.",
        ),
        (
            "CLIENT_TLS",
            "Couldn't make a secure connection to the server.",
        ),
        ("ACCOUNT_BANNED", "This account is banned from this server."),
        (
            "NOT_A_CODE",
            "The server had a problem. Try again in a moment.",
        ),
    ] {
        let rig = sign_in_rig(cx);
        rig.with(cx, |screen, _, cx| {
            screen.update(cx, |screen, cx| {
                screen.set_session(
                    SessionState::SignInFailed {
                        error: ErrorView {
                            code: code.into(),
                            message: "Unauthorized".into(),
                            retryable: false,
                            retry_after_ms: None,
                        },
                    },
                    cx,
                )
            })
        });
        assert!(shown(&rig, cx, text), "{code}: {text}");
        assert!(
            !shown(&rig, cx, "Unauthorized"),
            "{code}: the server's text"
        );
        assert!(
            !shown(
                &rig,
                cx,
                "Couldn't sign in. Check your username and password and try again."
            ),
            "{code}: the old text for every failure"
        );
    }
}

#[gpui_kit::test]
fn a_session_that_ended_shows_its_notice(cx: &mut TestAppContext) {
    use semaphore_core::auth_forms::sign_out_notice;
    use semaphore_core::model::SignOutReason;
    for reason in [
        SignOutReason::Expired,
        SignOutReason::PasswordChanged,
        SignOutReason::Banned,
        SignOutReason::Deleted,
        SignOutReason::SignedOutElsewhere,
    ] {
        let notice = sign_out_notice(reason).expect("a notice");
        let rig = rig(cx, 390., |window, cx| {
            let AuthStep::SignIn {
                server_url,
                server_name,
                browser,
                password_reset,
                ..
            } = sign_in_step()
            else {
                unreachable!()
            };
            AuthScreen::new(
                AuthStep::SignIn {
                    server_url,
                    server_name,
                    browser,
                    notice: Some(notice.to_owned()),
                    password_reset,
                },
                window,
                cx,
            )
        });
        assert!(shown(&rig, cx, notice), "{reason:?}");
    }
}

#[gpui_kit::test]
fn the_password_store_alert_shows_only_when_it_is_set(cx: &mut TestAppContext) {
    let rig = sign_in_rig(cx);
    assert!(!shown(&rig, cx, NO_PASSWORD_STORE));
    let set = |rig: &Rig<AuthScreen, AuthEvent>, cx: &mut TestAppContext, on: bool| {
        rig.with(cx, |screen, _, cx| {
            screen.update(cx, |screen, cx| {
                screen.set_password_store_unavailable(on, cx)
            })
        })
    };
    set(&rig, cx, true);
    assert!(shown(&rig, cx, NO_PASSWORD_STORE));
    set(&rig, cx, false);
    assert!(!shown(&rig, cx, NO_PASSWORD_STORE));
}

#[test]
fn the_restore_hint_follows_the_error_code_and_the_retry() {
    let hint = |code: &str, retrying| restore_hint(&error(code), retrying);
    assert_eq!(
        hint("CLIENT_UNREACHABLE", false),
        "You're still signed in. We'll keep trying."
    );
    assert_eq!(hint("CLIENT_UNREACHABLE", true), "Trying again\u{2026}");
    assert_eq!(hint("CLIENT_TLS", true), "Trying again\u{2026}");
    let tls = hint("CLIENT_TLS", false);
    assert!(
        tls.starts_with("Couldn't make a secure connection to the server."),
        "{tls}"
    );
    assert!(!tls.contains("nope"), "the error's own message never shows");
}

#[gpui_kit::test]
fn the_restore_screen_keeps_both_buttons_while_it_retries(cx: &mut TestAppContext) {
    use std::cell::Cell;
    struct Screen {
        retrying: bool,
        clicks: Rc<Cell<(u32, u32)>>,
    }
    impl Render for Screen {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (a, b) = (self.clicks.clone(), self.clicks.clone());
            restore_unreachable(
                "chat.example.com",
                &error("CLIENT_UNREACHABLE"),
                self.retrying,
                move |_, _| a.set((a.get().0 + 1, a.get().1)),
                move |_, _| b.set((b.get().0, b.get().1 + 1)),
                cx,
            )
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::kit::set_reduced_motion(true, cx);
    });
    let clicks = Rc::new(Cell::new((0, 0)));
    let window = cx.add_window(|_, _| Screen {
        retrying: false,
        clicks: clicks.clone(),
    });
    let view = window.root(cx).expect("view");
    let seen = |cx: &mut TestAppContext, id: &str| {
        let id = id.to_owned();
        cx.update_window(window.into(), move |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .expect("window")
    };
    assert!(seen(cx, "restore-sign-in") && seen(cx, "restore-retry"));
    cx.update_window(window.into(), |_, window, cx| {
        window.click("restore-retry", cx)
    })
    .expect("window");
    cx.update_window(window.into(), |_, window, cx| {
        window.click("restore-sign-in", cx)
    })
    .expect("window");
    assert_eq!(clicks.get(), (1, 1));
    view.update(cx, |screen, cx| {
        screen.retrying = true;
        cx.notify();
    });
    assert!(seen(cx, "restore-sign-in") && seen(cx, "restore-retry"));
}

#[gpui_kit::test]
fn the_connect_step_offers_cancel_only_when_there_is_a_server_to_go_back_to(
    cx: &mut TestAppContext,
) {
    let rig = rig(cx, 1280., |window, cx| {
        AuthScreen::new(
            AuthStep::ServerUrl {
                testing: false,
                error: None,
            },
            window,
            cx,
        )
    });
    assert!(
        !rig.has(cx, "auth-server-cancel"),
        "first run: nothing to cancel to"
    );
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| screen.set_server_cancel(true, cx))
    });
    assert!(rig.has(cx, "auth-server-cancel"));
    // Still there while the address is tested.
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_step(
                AuthStep::ServerUrl {
                    testing: true,
                    error: None,
                },
                cx,
            )
        })
    });
    rig.click(cx, "auth-server-cancel");
    assert_eq!(rig.events(), [AuthEvent::CancelChangeServer]);
}

#[test]
fn a_server_name_is_trimmed_cut_and_empty_means_none() {
    assert_eq!(clean_server_name("  Ladle  "), Some("Ladle".into()));
    assert_eq!(clean_server_name(" \t "), None);
    assert_eq!(clean_server_name(""), None);
    let long = format!("{}{}", "a".repeat(SERVER_NAME_MAX - 1), "é   tail");
    let cut = clean_server_name(&long).expect("a name");
    assert_eq!(cut.chars().count(), SERVER_NAME_MAX);
    assert!(cut.ends_with('é'), "cut by characters, not bytes");
}

#[test]
fn every_failed_test_has_its_own_words_and_a_server_that_answered_has_none() {
    use semaphore_core::model::{ErrorView, ProbeOutcome, ServerInfo};
    let said = |outcome: ProbeOutcome| probe_problem_text(&outcome);
    assert_eq!(
        said(ProbeOutcome::Ok {
            info: ServerInfo::default()
        }),
        None
    );
    let all = [
        said(ProbeOutcome::Unreachable {
            message: "x".into(),
        }),
        said(ProbeOutcome::TlsRefused {
            message: "x".into(),
        }),
        said(ProbeOutcome::NotSemaphore),
        said(ProbeOutcome::Failed {
            error: ErrorView {
                code: "SERVER".into(),
                message: "Maintenance".into(),
                retryable: true,
                retry_after_ms: None,
            },
        }),
    ];
    // A proxy's page leaves no words: the line stands alone, with nothing dangling after it.
    assert_eq!(
        said(ProbeOutcome::Failed {
            error: ErrorView {
                code: "UNKNOWN".into(),
                message: String::new(),
                retryable: true,
                retry_after_ms: None,
            },
        }),
        Some(semaphore_core::wording::SERVER_ERROR.to_owned())
    );
    assert!(all.iter().all(Option::is_some));
    assert!(
        all[0]
            .as_deref()
            .unwrap()
            .starts_with("Can't reach that server")
    );
    assert!(
        all[1]
            .as_deref()
            .unwrap()
            .starts_with("The connection isn't secure")
    );
    assert!(
        all[2]
            .as_deref()
            .unwrap()
            .starts_with("That isn't a Semaphore Chat server")
    );
    assert!(all[3].as_deref().unwrap().contains("Maintenance"));
    assert!(
        !all[0].as_deref().unwrap().contains('x'),
        "the transport's own text is not shown"
    );
}

fn options_rig(
    cx: &mut TestAppContext,
    password: bool,
    browser: BrowserLogin,
) -> Rig<AuthScreen, AuthEvent> {
    rig(cx, 1280., move |window, cx| {
        let mut step = sign_in_step();
        if let AuthStep::SignIn { browser: b, .. } = &mut step {
            *b = browser;
        }
        let mut screen = AuthScreen::new(step, window, cx);
        screen.set_sign_in_options(
            SignInOptions {
                password,
                provider_button: Some("Sign in with Acme".into()),
            },
            cx,
        );
        screen
    })
}

#[gpui_kit::test]
fn a_provider_names_the_browser_button_beside_the_password_form(cx: &mut TestAppContext) {
    let rig = options_rig(cx, true, BrowserLogin::Idle);
    assert!(shown(&rig, cx, "Sign in with Acme"));
    assert!(rig.has(cx, "auth-username"));
    assert!(rig.has(cx, "auth-password"));
    rig.click(cx, "auth-browser");
    assert!(matches!(
        rig.events().as_slice(),
        [AuthEvent::BrowserSignIn { .. }]
    ));
}

#[gpui_kit::test]
fn with_passwords_off_only_the_provider_is_offered(cx: &mut TestAppContext) {
    let rig = options_rig(cx, false, BrowserLogin::Idle);
    assert!(rig.has(cx, "auth-browser"));
    for id in [
        "auth-username",
        "auth-password",
        "auth-login",
        "auth-forgot",
        "auth-register",
        "auth-register-closed",
        "auth-no-way",
    ] {
        assert!(!rig.has(cx, id), "{id}");
    }
    rig.with(cx, |screen, window, cx| {
        screen.update(cx, |screen, cx| screen.submit_sign_in(window, cx))
    });
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn with_passwords_off_and_no_browser_sign_in_the_screen_says_so(cx: &mut TestAppContext) {
    let rig = options_rig(cx, false, BrowserLogin::Unavailable);
    assert!(rig.has(cx, "auth-no-way"));
    assert!(!rig.has(cx, "auth-browser"));
    assert!(!rig.has(cx, "auth-username"));
}

#[gpui_kit::test]
fn the_password_form_returns_when_the_server_takes_passwords_again(cx: &mut TestAppContext) {
    let rig = options_rig(cx, false, BrowserLogin::Idle);
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.set_sign_in_options(SignInOptions::default(), cx)
        })
    });
    assert!(rig.has(cx, "auth-username"));
    assert!(shown(&rig, cx, "Sign in with browser"));
}

#[gpui_kit::test]
fn a_link_that_makes_no_account_only_signs_in(cx: &mut TestAppContext) {
    let server = |mode, passwords, provider: Option<&str>| {
        Some(InviteServer {
            mode,
            passwords,
            provider: provider.map(str::to_owned),
        })
    };
    let acme = Some("Sign in with Acme");
    // (server, provider button, password sign-in)
    for (facts, provider, password) in [
        (None, false, true),
        (
            server(RegistrationMode::InviteOnly, true, None),
            false,
            true,
        ),
        (server(RegistrationMode::Closed, true, None), false, true),
        (server(RegistrationMode::Open, true, None), false, true),
        (server(RegistrationMode::InviteOnly, true, acme), true, true),
        (server(RegistrationMode::Closed, false, acme), true, false),
    ] {
        let known = facts.is_some();
        let rig: Rig<InviteScreen, InviteEvent> = rig(cx, 1280., move |_, cx| {
            let mut view = preview();
            view.invite.as_mut().expect("one").allows_sign_up = false;
            let mut screen = InviteScreen::new(cx);
            screen.set_server(facts, cx);
            screen.set_view(view, cx);
            screen
        });
        assert!(!rig.has(cx, "invite-accept"), "no form");
        assert!(!rig.has(cx, "invite-login"));
        assert_eq!(rig.has(cx, "invite-provider"), provider);
        assert_eq!(rig.has(cx, "invite-sign-in"), password);
        assert_eq!(rig.has(cx, "invite-no-account"), known);
        let mut sent = Vec::new();
        if provider {
            rig.click(cx, "invite-provider");
            sent.push(InviteEvent::ProviderSignIn);
        }
        if password {
            rig.click(cx, "invite-sign-in");
            sent.push(InviteEvent::SignIn);
        }
        assert_eq!(rig.events(), sent);
    }
}
