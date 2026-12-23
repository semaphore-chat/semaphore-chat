//! #1415 through the app: what the shell draws in the middle column decides what core reads. The
//! session is the real one (`started`), over core's fake server.

use super::inbox::tests::{AppRig, app_rig_sized};
use super::server::tests::{TestClock, TestSecrets};
use crate::conversation::reopen_tests::common::{CHANNEL, Rig, history, new_message};
use crate::conversation::reopen_tests::{fake_server, marks, ready};
use crate::runtime::Exec;
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use semaphore_net::{ClientInfo, HttpBackend};
use std::sync::Arc;

struct App {
    core: Rig,
    app: AppRig,
    /// The runtime core's commands are queued on: they run when `pump` polls it.
    runtime: tokio::runtime::Runtime,
}

/// Signed in, with the app's own pane and shell, on the channel.
fn app(cx: &mut TestAppContext, width: f32) -> App {
    let rig = fake_server(10, 9, 0);
    rig.backend.set_messages(history("m", 10));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the exec runtime");
    let core = runtime.block_on(ready(rig));
    let app = app_rig_sized(cx, size(px(width), px(800.)), false);
    let activity = Arc::new(crate::runtime::Activity::default());
    let (mut services, _) = crate::services::test_services(
        HttpBackend::new(Arc::new(TestSecrets), ClientInfo::desktop()),
        Arc::new(TestClock),
        activity.clone(),
    );
    services.core = Arc::new(core.core.clone());
    services.exec = Exec::new(runtime.handle().clone(), activity);
    // Nothing a test writes lands in the source tree.
    services.data_dir = std::env::temp_dir().join("semaphore-app-reopen-tests");
    cx.update_window(app.window, |_, window, cx| {
        app.root.update(cx, |root, cx| {
            // A test never reaches outside: started as it is, the app would fetch OpenH264.
            root.update_settings(|settings| settings.voice.openh264 = false);
            root.started(services, window, cx)
        });
    })
    .expect("window");
    let mut app = App { core, app, runtime };
    app.pump(cx);
    // As the window's activation observer does in the app.
    app.core.core.set_focused(true);
    app.go(cx, &format!("/community/comm/channel/{CHANNEL}"));
    app
}

impl App {
    fn pump(&mut self, cx: &mut TestAppContext) {
        for _ in 0..6 {
            self.runtime.block_on(async {
                for _ in 0..16 {
                    tokio::task::yield_now().await;
                }
                self.core.core.run_until_idle().await;
            });
            cx.run_until_parked();
            for event in self.core.events.take() {
                cx.update(|cx| semaphore_ui::kit::emit_core_event(&event, cx));
            }
            cx.update_window(self.app.window, |_, window, cx| window.render_frame(cx))
                .expect("window");
            cx.run_until_parked();
        }
    }

    fn go(&mut self, cx: &mut TestAppContext, path: &str) {
        let route = semaphore_ui::nav::Route::parse(path);
        let shell = self.app.root.read_with(cx, |root, _| root.shell.clone());
        shell
            .expect("the shell")
            .update(cx, |shell, cx| shell.navigate(route, cx));
        self.pump(cx);
    }

    fn arrives(&mut self, cx: &mut TestAppContext, id: &str) {
        self.core.core.ingest(new_message(id, "someone", id));
        self.pump(cx);
    }
}

#[gpui_kit::test]
fn a_screen_drawn_over_the_channel_reads_nothing(cx: &mut TestAppContext) {
    for path in ["/settings", "/friends"] {
        let mut app = app(cx, 900.);
        assert_eq!(
            marks(&app.core),
            ["m-9"],
            "{path}: the channel is on screen"
        );
        app.go(cx, path);
        app.arrives(cx, "new-1");
        assert_eq!(marks(&app.core), ["m-9"], "{path}");
    }
}

#[gpui_kit::test]
fn a_phones_channel_list_reads_nothing(cx: &mut TestAppContext) {
    let mut app = app(cx, 390.);
    assert_eq!(marks(&app.core), ["m-9"]);
    cx.update_window(app.app.window, |_, window, cx| {
        window.click("phone-back", cx)
    })
    .expect("window");
    app.pump(cx);
    app.arrives(cx, "new-1");
    assert_eq!(marks(&app.core), ["m-9"]);
}

/// #1243: a pick from the app's picker is kept for this server and account, and the next pane
/// (after a restart or a sign-in) starts with it.
#[gpui_kit::test]
fn a_picked_emoji_is_recently_used_in_the_settings_and_in_the_next_pane(cx: &mut TestAppContext) {
    use crate::conversation::PickFor;
    use semaphore_core::backend::SessionBackend as _;

    let mut app = app(cx, 900.);
    app.app.root.read_with(cx, |root, _| {
        let backend = &root.services.as_ref().expect("services").backend;
        backend.set_server_url("https://a.example".into());
    });
    let pick = |app: &mut App, cx: &mut TestAppContext, keys: &[&str]| {
        cx.update_window(app.app.window, |_, window, cx| {
            let pane = app.app.root.read(cx).pane.clone().expect("the pane");
            pane.update(cx, |pane, cx| {
                let what = PickFor::React {
                    message_id: "m-9".into(),
                };
                pane.open_picker(what, point(px(100.), px(100.)), window, cx)
            });
            window.render_frame(cx);
            for key in keys {
                window.press(key, cx);
                window.render_frame(cx);
            }
        })
        .expect("window");
        app.pump(cx);
    };
    // The second of "Frequently Used", then the first again from there.
    pick(&mut app, cx, &["right", "enter"]);
    let kept = app.app.root.read_with(cx, |root, _| root.recent_emoji());
    assert_eq!(kept, ["\u{1F44E}"]);
    // The keyboard now starts on it, in "Recently used".
    pick(&mut app, cx, &["enter"]);
    pick(&mut app, cx, &["down", "enter"]);
    let kept = app.app.root.read_with(cx, |root, _| root.recent_emoji());
    assert_eq!(kept, ["\u{1F44D}", "\u{1F44E}"]);
    app.app.root.read_with(cx, |root, _| {
        assert_eq!(
            root.settings().recent_emoji.values().collect::<Vec<_>>(),
            [&kept]
        );
    });
    let next = cx
        .update_window(app.app.window, |_, window, cx| {
            app.app.root.update(cx, |root, cx| {
                let pane = root.build_pane(window, cx);
                pane.read(cx).recent_emoji.clone()
            })
        })
        .expect("window");
    assert_eq!(next, kept);
}
