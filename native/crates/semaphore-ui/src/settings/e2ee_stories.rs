//! Settings > Sessions with encrypted chats on, and its dialogs.

use super::E2eeScreens;
use super::e2ee_fixtures::*;
use crate::stories::{Story, light_theme};
use gpui_kit::*;
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAnswer, E2eeBusy, E2eeOlder, E2eeQuestion, E2eeStep, E2eeStopped, E2eeUnavailable,
    E2eeView, E2eeWayOut,
};

fn page(view: E2eeView, cx: &mut App) -> AnyView {
    cx.new(|cx| Screen::new(view, sessions(), cx)).into()
}

/// The page, then what was pressed and answered on it.
fn pressed(
    view: E2eeView,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&mut E2eeScreens, &mut Window, &mut Context<E2eeScreens>),
) -> AnyView {
    let screen = cx.new(|cx| Screen::new(view, sessions(), cx));
    let screens = screen.read(cx).screens.clone();
    screens.update(cx, |screens, cx| then(screens, window, cx));
    screen.into()
}

const WAITING_WAYS: [E2eeWayOut; 2] = [E2eeWayOut::UseRecoveryKey, E2eeWayOut::StartOver];

fn asked(change: impl FnOnce(&mut E2eeQuestion), cx: &mut App) -> AnyView {
    let mut q = question();
    change(&mut q);
    page(asking(Some(q)), cx)
}

fn recovering(answer: Option<E2eeAnswer>, window: &mut Window, cx: &mut App) -> AnyView {
    pressed(waiting(&WAITING_WAYS), window, cx, |screens, window, cx| {
        screens.open(E2eeWayOut::UseRecoveryKey, window, cx);
        if let Some(answer) = answer {
            screens.show_answer(answer, window, cx);
        }
    })
}

fn starting(view: E2eeView, answers: &[E2eeAnswer], window: &mut Window, cx: &mut App) -> AnyView {
    pressed(view, window, cx, |screens, window, cx| {
        screens.open(E2eeWayOut::StartOver, window, cx);
        for &answer in answers {
            screens.show_answer(answer, window, cx);
        }
    })
}

fn set_up(deletes_keys: bool, window: &mut Window, cx: &mut App) -> AnyView {
    let way = E2eeWayOut::SetUpAgain { deletes_keys };
    let view = unavailable(E2eeUnavailable::KeysUnreadable, &[way], true);
    pressed(view, window, cx, |screens, window, cx| {
        screens.open(way, window, cx)
    })
}

fn older(older: E2eeOlder) -> E2eeView {
    let ways_out = match older {
        E2eeOlder::NeedsRecoveryKey => vec![E2eeWayOut::UseRecoveryKey],
        _ => Vec::new(),
    };
    E2eeView {
        older: Some(older),
        ways_out,
        ..listed()
    }
}

const WARN: E2eeAnswer = E2eeAnswer::NeedsProof { warn: true };

pub(super) fn stories() -> Vec<Story> {
    macro_rules! story {
        ($name:literal, $build:expr) => {
            Story::new(concat!("settings-e2ee-", $name), $build)
        };
    }
    vec![
        story!("listed", |_, _, cx| page(listed(), cx)),
        story!("ten-devices", |_, _, cx| page(ten(), cx)),
        story!("row-waiting", |_, _, cx| page(asking(None), cx)),
        story!("waiting", |_, _, cx| page(waiting(&WAITING_WAYS), cx)),
        story!("waiting-start-over-only", |_, _, cx| {
            page(waiting(&[E2eeWayOut::StartOver]), cx)
        }),
        story!("stopped-started-over", |_, _, cx| {
            page(stopped(E2eeStopped::StartedOver), cx)
        }),
        story!("stopped-forked", |_, _, cx| {
            page(stopped(E2eeStopped::Forked), cx)
        }),
        story!("stopped-light", |_, _, cx| {
            light_theme(cx);
            page(stopped(E2eeStopped::StartedOver), cx)
        }),
        story!("keys-unreadable", |_, _, cx| {
            let way = E2eeWayOut::SetUpAgain { deletes_keys: true };
            page(
                unavailable(E2eeUnavailable::KeysUnreadable, &[way], true),
                cx,
            )
        }),
        story!("keys-gone", |_, _, cx| {
            let way = E2eeWayOut::SetUpAgain {
                deletes_keys: false,
            };
            page(unavailable(E2eeUnavailable::KeysMissing, &[way], false), cx)
        }),
        story!("other-run", |_, _, cx| {
            page(unavailable(E2eeUnavailable::OtherRun, &[], true), cx)
        }),
        story!("older-needs-key", |_, _, cx| {
            page(older(E2eeOlder::NeedsRecoveryKey), cx)
        }),
        story!("older-coming", |_, _, cx| {
            page(older(E2eeOlder::ComingBack), cx)
        }),
        story!("older-back-some-missing", |_, _, cx| {
            page(older(E2eeOlder::Back { some_missing: true }), cx)
        }),
        story!("listed-disagree", |_, _, cx| {
            let view = E2eeView {
                ways_out: vec![E2eeWayOut::UseServerDevices],
                doubt: Some("shown".into()),
                ..listed()
            };
            page(view, cx)
        }),
        // The question about a new device.
        story!("question", |_, _, cx| asked(|_| {}, cx)),
        story!("question-server-named", |_, window, cx| {
            let view = asking(Some(question()));
            pressed(view, window, cx, |screens, _, cx| {
                screens.set_server(Some("Board Game Society".into()), cx)
            })
        }),
        story!("question-long-name", |_, _, cx| {
            asked(|q| q.name = LONG_NAME.into(), cx)
        }),
        story!("question-light", |_, _, cx| {
            light_theme(cx);
            asked(|_| {}, cx)
        }),
        story!("question-busy", |_, _, cx| {
            asked(|q| q.busy = Some(E2eeBusy::Yes), cx)
        }),
        story!("question-full-error", |_, _, cx| {
            asked(
                |q| {
                    q.yes = None;
                    q.older_label = None;
                    q.warning = None;
                    q.note = Some(words::FULL.into());
                    q.error = Some(words::FAILED.into());
                },
                cx,
            )
        }),
        story!("question-signed-out", |_, _, cx| {
            asked(
                |q| {
                    q.title = words::DENIED_TITLE.into();
                    q.step = E2eeStep::SignedOut;
                    (q.yes, q.no, q.older_label, q.warning) = (None, None, None, None);
                    q.done = Some(words::DONE.into());
                    q.note = Some(words::DENIED_BODY.into());
                },
                cx,
            )
        }),
        // The recovery key.
        story!("recover", |_, window, cx| recovering(None, window, cx)),
        story!("recover-replaced", |_, window, cx| {
            recovering(Some(E2eeAnswer::Replaced), window, cx)
        }),
        story!("recover-full", |_, window, cx| {
            let view = E2eeView {
                devices: ten().devices.into_iter().skip(1).collect(),
                ..waiting(&WAITING_WAYS)
            };
            pressed(view, window, cx, |screens, window, cx| {
                screens.show_full(window, cx)
            })
        }),
        // One entry still holds older messages, and stays.
        story!("recover-full-older-moving", |_, window, cx| {
            let mut view = E2eeView {
                devices: ten().devices.into_iter().skip(1).collect(),
                ..waiting(&WAITING_WAYS)
            };
            view.devices[0].note = Some(words::OLDER_MOVE_WAITS.into());
            pressed(view, window, cx, |screens, window, cx| {
                screens.show_full(window, cx)
            })
        }),
        // "Sign out all other devices", while their entries go.
        story!("signing-out-others", |_, window, cx| {
            pressed(listed(), window, cx, |screens, _, cx| {
                screens.sign_out_others(vec!["d-phone".into()], cx)
            })
        }),
        // Starting over.
        story!("start-over-checking", |_, window, cx| {
            starting(waiting(&WAITING_WAYS), &[], window, cx)
        }),
        story!("start-over", |_, window, cx| {
            starting(waiting(&[E2eeWayOut::StartOver]), &[WARN], window, cx)
        }),
        story!("start-over-key-lost-light", |_, window, cx| {
            light_theme(cx);
            starting(waiting(&WAITING_WAYS), &[WARN], window, cx)
        }),
        story!("start-over-in-browser", |_, window, cx| {
            let answers = [E2eeAnswer::StartOverInBrowser];
            starting(waiting(&[E2eeWayOut::StartOver]), &answers, window, cx)
        }),
        story!("start-over-not-me", |_, window, cx| {
            starting(stopped(E2eeStopped::StartedOver), &[WARN], window, cx)
        }),
        story!("set-up-again", |_, window, cx| set_up(false, window, cx)),
        story!("set-up-again-deletes", |_, window, cx| set_up(
            true, window, cx
        )),
        story!("set-up-again-deletes-light", |_, window, cx| {
            light_theme(cx);
            set_up(true, window, cx)
        }),
        story!("server-devices", |_, window, cx| {
            pressed(
                stopped(E2eeStopped::Forked),
                window,
                cx,
                |screens, window, cx| screens.open(E2eeWayOut::UseServerDevices, window, cx),
            )
        }),
        story!("server-devices-ten", |_, window, cx| {
            let view = E2eeView {
                devices: ten().devices,
                ..stopped(E2eeStopped::Forked)
            };
            pressed(view, window, cx, |screens, window, cx| {
                screens.open(E2eeWayOut::UseServerDevices, window, cx)
            })
        }),
    ]
}
