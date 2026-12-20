//! The restore retry on a clock of its own (the test's: `advance_clock`), and a sign-in ending.

use super::*;
use core::prelude::v1::test;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use semaphore_core::NetworkState;
use semaphore_core::model::ErrorView;
use semaphore_ui::auth::{AuthEvent, AuthStep, BrowserLogin};
use std::cell::RefCell;
use std::rc::Rc;

/// The root's part in the retry: what `AppRoot::restore_session` and `retry_restore` do to it.
#[derive(Default)]
struct Probe {
    retry: RestoreRetry,
    started: u32,
    last: u64,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Probe {
    fn retry_restore(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(attempt) = self.retry.begin() {
            self.started += 1;
            self.last = attempt;
        }
    }

    /// The running attempt found the server unreachable.
    fn unreachable(
        &mut self,
        retry_after_ms: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.retry.finish(self.last) {
            self.retry
                .failed(retry_after_ms, window, cx, Self::retry_restore);
        }
    }
}

fn probe(cx: &mut TestAppContext) -> WindowHandle<Probe> {
    cx.update(gpui_kit::init);
    cx.add_window(|_, _| Probe::default())
}

fn started(window: &WindowHandle<Probe>, cx: &mut TestAppContext) -> u32 {
    window
        .read_with(cx, |probe, _| probe.started)
        .expect("view")
}

fn first_attempt(window: &WindowHandle<Probe>, cx: &mut TestAppContext) {
    window
        .update(cx, |probe, window, cx| probe.retry_restore(window, cx))
        .expect("view");
}

fn fail(window: &WindowHandle<Probe>, cx: &mut TestAppContext, retry_after_ms: Option<u64>) {
    window
        .update(cx, |probe, window, cx| {
            probe.unreachable(retry_after_ms, window, cx)
        })
        .expect("view");
}

fn pass(cx: &mut TestAppContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

fn event(window: &WindowHandle<Probe>, cx: &mut TestAppContext, event: OsEvent) {
    window
        .update(cx, |probe, window, cx| {
            probe
                .retry
                .os_event(event, window, cx, Probe::retry_restore)
        })
        .expect("view");
}

#[gpui_kit::test]
fn the_delay_grows_to_a_minute_and_never_undercuts_the_server(cx: &mut TestAppContext) {
    let window = probe(cx);
    first_attempt(&window, cx);
    let mut seen = 1;
    for (step, wait_s) in [2, 4, 8, 16, 30, 60, 60].into_iter().enumerate() {
        fail(&window, cx, None);
        let wait = Duration::from_secs(wait_s);
        pass(cx, wait - Duration::from_millis(1));
        assert_eq!(
            started(&window, cx),
            seen,
            "step {step}: not before {wait_s} s"
        );
        pass(cx, Duration::from_millis(1));
        seen += 1;
        assert_eq!(started(&window, cx), seen, "step {step}: at {wait_s} s");
    }
    // The server asked for longer than the next step.
    fail(&window, cx, Some(90_000));
    pass(cx, Duration::from_secs(89));
    assert_eq!(started(&window, cx), seen);
    pass(cx, Duration::from_secs(1));
    assert_eq!(started(&window, cx), seen + 1);
}

#[gpui_kit::test]
fn network_back_retries_once(cx: &mut TestAppContext) {
    let window = probe(cx);
    first_attempt(&window, cx);
    fail(&window, cx, None);
    // Events that aren't "back" start nothing.
    event(&window, cx, OsEvent::Suspending);
    event(&window, cx, OsEvent::Network(NetworkState::Unavailable));
    pass(cx, Duration::from_millis(1_000));
    assert_eq!(
        started(&window, cx),
        1,
        "the 2 s timer is not up, nothing else asked"
    );
    // Two events close together: one attempt, 750 ms after the last.
    event(&window, cx, OsEvent::Network(NetworkState::Available));
    pass(cx, Duration::from_millis(100));
    event(&window, cx, OsEvent::Resumed);
    pass(cx, Duration::from_millis(749));
    assert_eq!(started(&window, cx), 1);
    pass(cx, Duration::from_millis(1));
    assert_eq!(started(&window, cx), 2);
    // The attempt dropped the failure timer: nothing else starts while it runs.
    pass(cx, Duration::from_secs(120));
    assert_eq!(started(&window, cx), 2);
}

#[gpui_kit::test]
fn try_again_during_a_retry_is_one_attempt(cx: &mut TestAppContext) {
    let window = probe(cx);
    first_attempt(&window, cx);
    fail(&window, cx, None);
    for _ in 0..3 {
        first_attempt(&window, cx);
    }
    assert_eq!(
        started(&window, cx),
        2,
        "the button three times, one attempt"
    );
    // An event that lands while it runs asks again when its time comes, and still no second.
    event(&window, cx, OsEvent::Resumed);
    pass(cx, Duration::from_secs(1));
    assert_eq!(started(&window, cx), 2);
}

#[gpui_kit::test]
fn sign_in_again_stops_the_timer(cx: &mut TestAppContext) {
    let window = probe(cx);
    first_attempt(&window, cx);
    fail(&window, cx, None);
    event(&window, cx, OsEvent::Resumed);
    window
        .update(cx, |probe, _, _| probe.retry.cancel())
        .expect("view");
    pass(cx, Duration::from_secs(300));
    assert_eq!(
        started(&window, cx),
        1,
        "neither the timer nor the event fires"
    );
    // An attempt that was running when it was cancelled comes back late: it is dropped.
    first_attempt(&window, cx);
    window
        .update(cx, |probe, window, cx| {
            let late = probe.last;
            probe.retry.cancel();
            assert!(!probe.retry.finish(late), "a stale result");
            probe.unreachable(None, window, cx);
        })
        .expect("view");
    pass(cx, Duration::from_secs(300));
    assert_eq!(started(&window, cx), 2, "and arms nothing");
    // A new attempt after a cancel is allowed.
    first_attempt(&window, cx);
    assert_eq!(started(&window, cx), 3);
}

fn failed_sign_in() -> SessionState {
    SessionState::SignInFailed {
        error: ErrorView {
            code: "UNAUTHENTICATED".into(),
            message: "Unauthorized".into(),
            retryable: false,
            retry_after_ms: None,
        },
    }
}

#[gpui_kit::test]
fn a_second_identical_failure_clears_the_spinner(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        semaphore_ui::theme::init(cx);
        semaphore_ui::kit::set_reduced_motion(true, cx);
    });
    let window = cx.add_window(|window, cx| {
        AuthScreen::new(
            AuthStep::SignIn {
                server_url: "https://chat.example.com".into(),
                server_name: "Ladle".into(),
                browser: BrowserLogin::Idle,
                notice: None,
                password_reset: true,
            },
            window,
            cx,
        )
    });
    let screen = window.root(cx).expect("screen");
    let sent = Rc::new(RefCell::new(Vec::new()));
    let count = sent.clone();
    cx.update(|cx| {
        cx.subscribe(&screen, move |_, event: &AuthEvent, _| {
            if let AuthEvent::SignIn { number, .. } = event {
                count.borrow_mut().push(*number);
            }
        })
        .detach();
    });
    let weak = screen.downgrade();
    let on_screen = |cx: &mut TestAppContext, f: &dyn Fn(&mut Window, &mut App)| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            f(window, cx);
            window.render_frame(cx);
        })
        .expect("window");
        cx.run_until_parked();
    };
    let busy = |cx: &mut TestAppContext| screen.read_with(cx, |screen, _| screen.is_busy());
    let text_shown = |cx: &mut TestAppContext, text: &str| {
        cx.update_window(window.into(), |_, window, _| {
            window.try_find_by_label(text).is_some()
        })
        .expect("window")
    };

    on_screen(cx, &|window, cx| {
        window.click("auth-username", cx);
        window.input("ava", cx);
        window.click("auth-password", cx);
        window.input("hunter2hunter2", cx);
        window.press("enter", cx);
    });
    assert_eq!(sent.borrow().len(), 1);
    let first = sent.borrow()[0];
    assert!(busy(cx), "the sign-in is on its way");

    // The first failure changes the session: the screen is told, then the sign-in ends.
    screen.update(cx, |screen, cx| screen.set_session(failed_sign_in(), cx));
    sign_in_ended(&weak, first, &Ok(()), cx);
    assert!(!busy(cx));
    assert!(text_shown(cx, "Wrong username or password."));

    // The second is the same failure: `reconcile` sees no change and tells the screen nothing.
    on_screen(cx, &|window, cx| window.press("enter", cx));
    assert_eq!(sent.borrow().len(), 2, "Enter sends again");
    let second = sent.borrow()[1];
    assert!(busy(cx));
    sign_in_ended(&weak, second, &Ok(()), cx);
    assert!(
        !busy(cx),
        "the spinner is off, with no session change to say so"
    );
    assert!(text_shown(cx, "Wrong username or password."));

    // However it ends, even when core refused to start it.
    on_screen(cx, &|window, cx| window.press("enter", cx));
    assert_eq!(sent.borrow().len(), 3);
    let third = sent.borrow()[2];
    let refused = Err(CoreError::Failed {
        message: "no".into(),
    });
    sign_in_ended(&weak, third, &refused, cx);
    assert!(!busy(cx));
}
