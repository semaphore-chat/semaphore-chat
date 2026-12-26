//! A server too old for this app, through the app over `semaphore-fake-server`: at start with a
//! stored session, "Try again" once it is updated, "Change server", and the sign-in screen.

use super::super::inbox::tests::{AppRig, app_rig};
use super::super::server::tests::TestClock;
use super::super::{AppRoot, Restore};
use crate::runtime::Exec;
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use semaphore_core::CoreError;
use semaphore_core::backend::SessionBackend as _;
use semaphore_core::model::SessionState;
use semaphore_core::platform::SecretStore;
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_ui::auth::AuthStep;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

struct Run {
    server: FakeServer,
    rig: AppRig,
    core: Arc<semaphore_core::Core>,
    secrets: Arc<MemSecrets>,
    _net: tokio::runtime::Runtime,
}

/// The app at start over a server it remembers, with a session stored for it when `signed_in`.
fn start(cx: &mut TestAppContext, signed_in: bool) -> Run {
    cx.executor().allow_parking();
    let net = crate::runtime::net_runtime();
    let server = net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario loads");
    let url = server.base_url();
    let secrets = Arc::new(MemSecrets::default());
    let services = |secrets: &Arc<MemSecrets>| {
        let backend = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
        backend.set_server_url(url.clone());
        let (mut services, core) = crate::services::test_services(
            backend.clone(),
            Arc::new(TestClock),
            Arc::new(crate::runtime::Activity::default()),
        );
        // The rig's results stay on the net runtime otherwise: these tests want them.
        services.exec = Exec::new(services.exec.handle().clone(), Default::default());
        (services, core, backend)
    };
    if signed_in {
        let (_, earlier, _) = services(&secrets);
        net.block_on(earlier.sign_in(url.clone(), "me".into(), "pw".into()))
            .expect("signed in");
        let deadline = Instant::now() + Duration::from_secs(10);
        while secrets.0.lock().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "no stored session");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    server.set_old_server(true);
    let (services, core, backend) = services(&secrets);
    net.block_on(backend.reread_session(url.clone()));
    let rig = app_rig(cx, false);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            // A test never reaches outside: started as it is, the app would fetch OpenH264.
            root.update_settings(cx, |settings| settings.voice.openh264 = false);
            let mut services = services;
            services.last_server = Some(url.clone());
            // Nothing a test writes lands in the source tree.
            services.data_dir = std::env::temp_dir().join("semaphore-app-too-old-tests");
            root.started(services, window, cx);
        });
    })
    .expect("window");
    Run {
        server,
        rig,
        core,
        secrets,
        _net: net,
    }
}

impl Run {
    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update_window(self.rig.window, |_, window, cx| window.render_frame(cx))
            .expect("window");
        cx.run_until_parked();
    }

    fn until(&self, cx: &mut TestAppContext, what: &str, done: impl Fn(&AppRoot, &App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.draw(cx);
            if self.rig.root.read_with(cx, |root, cx| done(root, cx)) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?}, {:?}, auth {:?}",
                self.rig.root.read_with(cx, |root, _| root.restore.clone()),
                self.core.session(),
                self.step(cx)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        cx.update_window(self.rig.window, |_, window, cx| window.click(id, cx))
            .expect("window");
        self.draw(cx);
    }

    fn step(&self, cx: &mut TestAppContext) -> Option<AuthStep> {
        self.rig.root.read_with(cx, |root, cx| {
            root.auth.as_ref().map(|auth| auth.read(cx).step().clone())
        })
    }
}

fn too_old(root: &AppRoot, _: &App) -> bool {
    matches!(root.restore, Restore::TooOld { .. }) && !root.startup.retry.running()
}

fn connect_error(root: &AppRoot, cx: &App) -> Option<String> {
    match root.auth.as_ref()?.read(cx).step() {
        AuthStep::ServerUrl { error, .. } => error.clone(),
        _ => None,
    }
}

#[gpui_kit::test]
fn try_again_after_the_update_goes_into_the_app(cx: &mut TestAppContext) {
    let run = start(cx, true);
    run.until(cx, "the too-old screen", too_old);
    let stored = run.secrets.0.lock().unwrap().clone();
    assert!(!stored.is_empty(), "the session is kept");
    assert_eq!(run.core.session(), SessionState::SignedOut);
    assert_eq!(run.core.last_sign_out(), None);

    run.click(cx, "restore-retry");
    run.until(cx, "the screen still", too_old);
    assert_eq!(*run.secrets.0.lock().unwrap(), stored);

    run.server.set_old_server(false);
    run.click(cx, "restore-retry");
    run.until(cx, "the sign-in", |root, _| root.restore == Restore::Idle);
    assert!(matches!(run.core.session(), SessionState::SignedIn { .. }));
}

#[gpui_kit::test]
fn change_server_opens_the_address_and_keeps_the_session(cx: &mut TestAppContext) {
    let run = start(cx, true);
    run.until(cx, "the too-old screen", too_old);
    let stored = run.secrets.0.lock().unwrap().clone();

    run.click(cx, "restore-change-server");
    assert!(
        matches!(run.step(cx), Some(AuthStep::ServerUrl { .. })),
        "{:?}",
        run.step(cx)
    );
    assert_eq!(*run.secrets.0.lock().unwrap(), stored);
}

#[gpui_kit::test]
fn cancel_after_change_server_goes_back_to_the_update_screen(cx: &mut TestAppContext) {
    let run = start(cx, true);
    run.until(cx, "the too-old screen", too_old);

    run.click(cx, "restore-change-server");
    run.click(cx, "auth-server-cancel");
    run.until(cx, "the too-old screen again", too_old);
    // Try again is there, and works once the server is updated.
    run.server.set_old_server(false);
    run.click(cx, "restore-retry");
    run.until(cx, "the sign-in", |root, _| root.restore == Restore::Idle);
    assert!(matches!(run.core.session(), SessionState::SignedIn { .. }));
}

#[gpui_kit::test]
fn a_sign_in_that_overtakes_change_server_leaves_nothing_behind(cx: &mut TestAppContext) {
    let run = start(cx, true);
    run.until(cx, "the too-old screen", too_old);
    run.server.set_old_server(false);
    // As when "Change server" is pressed after core signed in and before the result landed.
    let url = run.server.base_url();
    run.rig
        .root
        .update(cx, |root, _| root.startup.open_connect = true);
    run._net
        .block_on(run.core.check_server(url.clone()))
        .expect("asked again");
    run._net
        .block_on(run.core.sign_in(url, "me".into(), "pw".into()))
        .expect("signed in");
    run.rig.root.update(cx, |root, cx| {
        root.restore = Restore::Idle;
        root.shown = None;
        cx.notify();
    });
    run.until(cx, "the app", |root, _| root.shell.is_some());
    assert!(
        !run.rig
            .root
            .read_with(cx, |root, _| root.startup.open_connect)
    );
}

#[gpui_kit::test]
fn a_remembered_server_too_old_is_said_on_the_connect_step(cx: &mut TestAppContext) {
    let run = start(cx, false);
    run.draw(cx);
    run.until(cx, "the message", |root, cx| {
        connect_error(root, cx).is_some()
    });
    let error = run.rig.root.read_with(cx, connect_error);
    let error = error.expect("said");
    assert!(error.starts_with("This server needs an update."), "{error}");
    // The address is there to change, and connecting to it says the same.
    let address = run.rig.root.read_with(cx, |root, cx| {
        root.auth
            .as_ref()
            .map(|auth| auth.read(cx).server_fields(cx).0)
    });
    assert!(address.is_some_and(|address| !address.is_empty()));
    run.click(cx, "auth-connect");
    run.until(cx, "the answer", |root, cx| {
        connect_error(root, cx).is_some_and(|said| said == error)
    });
}
