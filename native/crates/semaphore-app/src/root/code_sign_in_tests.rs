//! Signing in with a code through the app, over the fake server: what ends the code, what hears
//! that the window is hidden, and the admin switch when a save fails.

use super::inbox::tests::{AppRig, app_rig_sized};
use super::server::tests::{TestClock, TestSecrets};
use core::prelude::v1::test;
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, WindowVisibility, px, size};
use semaphore_core::model::{AdminPage, ShowCodeStep};
use semaphore_core::{Core, CoreEvent};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_ui::nav::Route;
use semaphore_ui::settings::SettingsTab;
use std::sync::Arc;
use std::time::{Duration, Instant};

const REFUSE: &str = "DeviceLinkController_refuse";
const STATUS: &str = "DeviceLinkController_status";
const SWITCH: &str = "sign-in-with-code";

struct App {
    rig: AppRig,
    core: Arc<Core>,
    events: async_channel::Receiver<CoreEvent>,
    server: FakeServer,
    net: tokio::runtime::Runtime,
}

/// The app signed in as the showcase's owner, with what core announces reaching its screens.
fn app(cx: &mut TestAppContext, before: impl FnOnce(&FakeServer)) -> App {
    let net = crate::runtime::net_runtime();
    let server = net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario loads");
    // On 127.0.0.1 the dialog would say a phone can't reach the server.
    server.set_public_url(Some("https://chat.example.com"));
    before(&server);
    // Tall enough for the whole sign-in page, the switch included.
    let rig = app_rig_sized(cx, size(px(900.), px(1600.)), false);
    let backend = HttpBackend::new(Arc::new(TestSecrets), ClientInfo::desktop());
    let activity = Arc::new(crate::runtime::Activity::default());
    let (mut services, core, events) =
        crate::services::test_services_heard(backend, Arc::new(TestClock), activity.clone());
    services.exec = crate::runtime::Exec::new(services.exec.handle().clone(), activity);
    cx.executor().allow_parking();
    let driver = core.clone();
    services
        .exec
        .handle()
        .spawn(async move { driver.drive().await });
    // Nothing a test writes lands in the source tree.
    services.data_dir =
        std::env::temp_dir().join(format!("semaphore-app-code-{}", std::process::id()));
    net.block_on(core.sign_in(server.base_url(), "alexk".into(), "hunter2".into()))
        .expect("signed in");
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.update_settings(cx, |settings| settings.voice.openh264 = false);
            root.started(services, window, cx)
        });
    })
    .expect("window");
    let app = App {
        rig,
        core,
        events,
        server,
        net,
    };
    app.until(cx, "the shell", |app, cx| {
        app.rig.root.read_with(cx, |root, _| root.shell.is_some())
    });
    app
}

impl App {
    /// Passes core's announcements on and draws a frame.
    fn pump(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        let of = self
            .rig
            .root
            .update(cx, |root, cx| root.server_root.read(cx).id.clone());
        while let Ok(event) = self.events.try_recv() {
            cx.update(|cx| semaphore_ui::kit::emit_core_event(&of, &event, cx));
        }
        cx.update_window(self.rig.window, |_, window, cx| window.render_frame(cx))
            .expect("window");
        cx.run_until_parked();
    }

    /// Draws the app until `ready` holds.
    fn until(
        &self,
        cx: &mut TestAppContext,
        what: &str,
        ready: impl Fn(&Self, &mut TestAppContext) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.pump(cx);
            if ready(self, cx) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Draws the app for `time`.
    fn run_for(&self, cx: &mut TestAppContext, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.pump(cx);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn has(&self, cx: &mut TestAppContext, id: &str) -> bool {
        let id = id.to_owned();
        cx.update_window(self.rig.window, |_, window, _| {
            window.try_find(id).is_some()
        })
        .expect("window")
    }

    fn click(&self, cx: &mut TestAppContext, id: &str) {
        let id = id.to_owned();
        cx.update_window(self.rig.window, |_, window, cx| window.click(id, cx))
            .expect("window");
    }

    fn go(&self, cx: &mut TestAppContext, route: Route) {
        let shell = self.rig.root.read_with(cx, |root, _| root.shell.clone());
        shell
            .expect("the shell")
            .update(cx, |shell, cx| shell.navigate(route, cx));
        self.pump(cx);
    }

    fn requests(&self, operation: &str) -> usize {
        self.server
            .requests()
            .iter()
            .filter(|record| {
                matches!(record, Record::Http { operation: Some(of), .. } if *of == operation)
            })
            .count()
    }

    fn sessions(&self, cx: &mut TestAppContext) {
        self.go(
            cx,
            Route::Settings {
                tab: SettingsTab::Sessions,
            },
        );
    }

    /// The dialog open on the sessions tab with a code up, watched by core.
    fn code_up(&self, cx: &mut TestAppContext) {
        self.sessions(cx);
        self.until(cx, "the row", |app, cx| app.has(cx, "show-code-open"));
        self.click(cx, "show-code-open");
        self.until(cx, "the password", |app, cx| {
            app.has(cx, "show-code-password")
        });
        self.net
            .block_on(self.core.prove_with_password("hunter2".into()))
            .expect("proved");
        self.until(cx, "the code", |app, cx| app.has(cx, "show-code-qr"));
    }
}

#[gpui_kit::test]
fn leaving_the_sessions_tab_ends_the_code(cx: &mut TestAppContext) {
    let app = app(cx, |_| {});
    app.code_up(cx);
    assert_eq!(app.requests(REFUSE), 0);
    app.go(
        cx,
        Route::Settings {
            tab: SettingsTab::Notifications,
        },
    );
    app.until(cx, "the code closed", |app, _| app.requests(REFUSE) == 1);
    assert_eq!(app.core.show_code().step, ShowCodeStep::Closed);
}

/// Core stops asking about the code while the window is hidden, and asks again once it is back.
#[gpui_kit::test]
fn hiding_the_window_reaches_core(cx: &mut TestAppContext) {
    let app = app(cx, |_| {});
    app.code_up(cx);
    app.until(cx, "the watch", |app, _| app.requests(STATUS) >= 1);
    cx.simulate_window_visibility_change(app.rig.window, WindowVisibility::Hidden);
    // One already on its way may still arrive.
    app.run_for(cx, Duration::from_millis(500));
    let asked = app.requests(STATUS);
    // Two of core's two-second turns.
    app.run_for(cx, Duration::from_millis(4500));
    assert_eq!(app.requests(STATUS), asked);
    cx.simulate_window_visibility_change(app.rig.window, WindowVisibility::Visible);
    app.until(cx, "the watch again", |app, _| app.requests(STATUS) > asked);
}

#[gpui_kit::test]
fn opening_sessions_asks_the_server_again_whether_codes_are_offered(cx: &mut TestAppContext) {
    let app = app(cx, |server| server.set_device_link_sign_in(Some(false)));
    app.sessions(cx);
    app.until(cx, "the list", |app, cx| app.has(cx, "sessions-list"));
    assert!(!app.has(cx, "show-code-open"));
    app.go(cx, Route::Home);
    app.server.set_device_link_sign_in(Some(true));
    app.sessions(cx);
    app.until(cx, "the row", |app, cx| app.has(cx, "show-code-open"));
}

#[gpui_kit::test]
fn a_switch_that_could_not_be_saved_stays_as_it_was_and_says_so(cx: &mut TestAppContext) {
    const SAVE: &str = "InstanceController_updateSettings";
    const SAID: &str = "Couldn't save the setting. Try again.";
    let app = app(cx, |_| {});
    app.go(
        cx,
        Route::Admin {
            page: AdminPage::SignIn,
        },
    );
    app.until(cx, "the switch", |app, cx| app.has(cx, SWITCH));
    let on = |cx: &mut TestAppContext| {
        cx.update_window(app.rig.window, |_, window, _| window.find(SWITCH).checked())
            .expect("window")
    };
    assert_eq!(on(cx), Some(true));
    app.server.fail_route(SAVE, 500, "INTERNAL_ERROR");
    app.click(cx, SWITCH);
    app.until(cx, "the toast", |app, cx| {
        cx.update_window(app.rig.window, |_, window, _| {
            !window.find_all_by_label(SAID).is_empty()
        })
        .expect("window")
    });
    assert_eq!(app.requests(SAVE), 1);
    assert_eq!(on(cx), Some(true));
}

/// What the server can do is read after signing in, so the admin page can be open before it.
#[gpui_kit::test]
fn the_sign_in_page_opened_before_the_server_answered_comes_up(cx: &mut TestAppContext) {
    const PROBE: &str = "InstanceController_getPublicSettings";
    let app = app(cx, |server| {
        server.hold_responses(PROBE, Some(Duration::from_secs(60)));
    });
    app.go(
        cx,
        Route::Admin {
            page: AdminPage::SignIn,
        },
    );
    app.until(cx, "the settings", |app, _| {
        app.core.sign_in_settings().code_sign_in.is_some()
    });
    app.pump(cx);
    assert!(!app.core.instance_permissions().admin.sign_in);
    assert!(!app.has(cx, SWITCH));
    app.until(cx, "the probe", |app, _| app.server.held_responses() == 1);
    app.server.hold_responses(PROBE, None);
    app.server.release_responses();
    app.until(cx, "the switch", |app, cx| app.has(cx, SWITCH));
}
