//! `servers.json` as the app keeps it (`semaphore_core::servers`): data folders as 0.17.0 leaves
//! them, then signing in, out and on another server.

use super::inbox::tests::{AppRig, app_rig};
use super::server::tests::TestClock;
use super::*;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::model::SessionState;
use semaphore_core::platform::{CoreError, SecretStore};
use semaphore_core::servers::{ServerList, read_last_server};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use std::time::Instant;

/// A secret store that can be locked.
#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>, AtomicBool);

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        if self.1.load(Ordering::Relaxed) {
            return Err(CoreError::Unavailable {
                what: "locked".into(),
            });
        }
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

fn data_dir(last_server: Option<&str>) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "semaphore-app-servers-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(url) = last_server {
        std::fs::write(dir.join("last-server"), format!("{url}\n")).unwrap();
    }
    dir
}

struct Launched {
    rig: AppRig,
    core: Arc<semaphore_core::Core>,
    dir: PathBuf,
}

/// The app started on `dir` as `services::start` builds it, the server named "Home" in settings
/// when `dir` names one.
fn launch(cx: &mut TestAppContext, dir: PathBuf, secrets: Arc<MemSecrets>) -> Launched {
    launch_with(cx, dir, secrets, Default::default())
}

/// [`launch`] with `settings` as the last run left them.
fn launch_with(
    cx: &mut TestAppContext,
    dir: PathBuf,
    secrets: Arc<MemSecrets>,
    saved: crate::settings::Settings,
) -> Launched {
    let last_server = read_last_server(&dir);
    let rig = app_rig(cx, false);
    let backend = HttpBackend::restoring(secrets, last_server.clone(), ClientInfo::desktop());
    let activity = Arc::new(crate::runtime::Activity::default());
    let (mut services, core) =
        crate::services::test_services(backend, Arc::new(TestClock), activity.clone());
    // Unlike `test_services`' own, one whose answers reach the screens: a restore's counts here.
    services.exec = crate::runtime::Exec::new(services.exec.handle().clone(), activity);
    cx.executor().allow_parking();
    // As `services::start` does.
    let driver = core.clone();
    services
        .exec
        .handle()
        .spawn(async move { driver.drive().await });
    services.data_dir = dir.clone();
    services.last_server = last_server.clone();
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.update_settings(cx, |settings| {
                *settings = saved;
                settings.voice.openh264 = false;
                settings.server_name = last_server.map(|url| crate::settings::SavedServerName {
                    url,
                    name: "Home".into(),
                });
            });
            // As `AppRoot::new` does.
            let id = super::server_id_of(&services.data_dir, root.settings.get());
            root.server_root.update(cx, |server, _| server.id = id);
            root.started(services, window, cx)
        });
    })
    .expect("window");
    Launched { rig, core, dir }
}

impl Launched {
    /// Draws the app until `ready` holds.
    fn draw_until(&self, cx: &mut TestAppContext, what: &str, ready: impl Fn(&AppRoot) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.rig.root.update(cx, |_, cx| cx.notify());
            cx.update_window(self.rig.window, |_, window, cx| window.render_frame(cx))
                .expect("window");
            cx.run_until_parked();
            if self.rig.root.update(cx, |root, _| ready(root)) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits for every `servers.json` job asked for so far.
    fn jobs_done(&self, cx: &mut TestAppContext) {
        let (done, wait) = std::sync::mpsc::channel();
        self.rig.root.update(cx, |root, cx| {
            root.list_job(move || done.send(()).unwrap(), cx)
        });
        wait.recv_timeout(Duration::from_secs(10))
            .expect("the jobs ran");
    }

    /// Draws the app until the list says what `ready` waits for.
    fn until(
        &self,
        cx: &mut TestAppContext,
        what: &str,
        ready: impl Fn(&ServerList) -> bool,
    ) -> ServerList {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.rig.root.update(cx, |_, cx| cx.notify());
            cx.update_window(self.rig.window, |_, window, cx| window.render_frame(cx))
                .expect("window");
            cx.run_until_parked();
            let list = ServerList::load(&self.dir, read_last_server(&self.dir).as_deref());
            if ready(&list) {
                return list;
            }
            assert!(Instant::now() < deadline, "timed out: {what}: {list:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn fake(net: &tokio::runtime::Runtime) -> FakeServer {
    net.block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario loads")
}

fn has_account(list: &ServerList) -> bool {
    list.servers.iter().any(|entry| entry.account.is_some())
}

#[gpui_kit::test]
fn an_empty_data_folder_gets_no_list(cx: &mut TestAppContext) {
    let app = launch(cx, data_dir(None), Arc::default());
    cx.run_until_parked();
    assert!(!app.dir.join("servers.json").exists());
}

#[gpui_kit::test]
fn a_signed_out_data_folder_becomes_one_legacy_entry(cx: &mut TestAppContext) {
    let net = crate::runtime::net_runtime();
    let server = fake(&net);
    let url = server.base_url();
    let app = launch(cx, data_dir(Some(&url)), Arc::default());
    let list = app.until(cx, "the entry", |list| !list.servers.is_empty());
    assert!(app.dir.join("servers.json").exists());
    let entry = &list.servers[0];
    assert_eq!(
        (entry.url.as_str(), entry.name.as_deref()),
        (url.as_str(), Some("Home"))
    );
    assert!(entry.legacy && entry.account.is_none());
}

#[gpui_kit::test]
fn a_signed_in_data_folder_stays_signed_in_and_the_list_follows_the_session(
    cx: &mut TestAppContext,
) {
    let net = crate::runtime::net_runtime();
    let (server, other) = (fake(&net), fake(&net));
    let url = server.base_url();
    let secrets = Arc::new(MemSecrets::default());
    // What 0.17.0 left: a refresh token in the secret store.
    let backend = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
    let (before, core) = crate::services::test_services(
        backend,
        Arc::new(TestClock),
        Arc::new(crate::runtime::Activity::default()),
    );
    net.block_on(core.sign_in(url.clone(), "me".into(), "pw".into()))
        .expect("signed in");
    before.shutdown();

    let app = launch(cx, data_dir(Some(&url)), secrets);
    let list = app.until(cx, "the account", has_account);
    assert!(matches!(app.core.session(), SessionState::SignedIn { .. }));
    let entry = &list.servers[0];
    assert_eq!(entry.name.as_deref(), Some("Home"));
    assert!(entry.legacy);
    let id = entry.id.clone();

    net.block_on(app.core.sign_out()).expect("signed out");
    let list = app.until(cx, "the sign-out", |list| !has_account(list));
    assert_eq!(list.servers[0].id, id, "the entry stays");
    assert_eq!(read_last_server(&app.dir).as_deref(), Some(url.as_str()));

    let other_url = other.base_url();
    net.block_on(
        app.core
            .sign_in(other_url.clone(), "me".into(), "pw".into()),
    )
    .expect("signed in");
    let list = app.until(cx, "the other server", has_account);
    assert_eq!(list.servers.len(), 1);
    assert_eq!(list.servers[0].url, other_url);
    assert!(list.servers[0].legacy);
    assert_eq!(list.servers[0].id, id, "the app goes on under the same id");
    app.until(cx, "last-server", |_| {
        read_last_server(&app.dir).as_deref() == Some(other_url.as_str())
    });
}

/// A `servers.json` with an account on `url`, and the session 0.17.0 would have left for it.
fn signed_in_before(net: &tokio::runtime::Runtime, url: &str) -> (PathBuf, Arc<MemSecrets>) {
    let secrets = Arc::new(MemSecrets::default());
    let backend = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
    let (before, core) = crate::services::test_services(
        backend,
        Arc::new(TestClock),
        Arc::new(crate::runtime::Activity::default()),
    );
    net.block_on(core.sign_in(url.to_owned(), "me".into(), "pw".into()))
        .expect("signed in");
    before.shutdown();
    let dir = data_dir(Some(url));
    semaphore_core::servers::record_session(&dir, &core, url, None);
    assert!(has_account(&ServerList::load(&dir, Some(url))));
    (dir, secrets)
}

#[gpui_kit::test]
fn a_server_that_is_unreachable_at_start_keeps_its_account(cx: &mut TestAppContext) {
    let net = crate::runtime::net_runtime();
    let server = fake(&net);
    let url = server.base_url();
    let (dir, secrets) = signed_in_before(&net, &url);
    drop(server);

    let app = launch(cx, dir, secrets);
    app.draw_until(cx, "the retry screen", |root| {
        matches!(root.restore, Restore::Unreachable { .. })
    });
    // "Sign in again": the screens follow the session, signed out, and it is recorded.
    app.rig.root.update(cx, |root, cx| root.cancel_restore(cx));
    app.draw_until(cx, "the sign-in screen", |root| root.auth.is_some());
    app.jobs_done(cx);
    assert!(matches!(app.core.session(), SessionState::SignedOut));
    assert!(has_account(&ServerList::load(&app.dir, Some(&url))));
}

#[gpui_kit::test]
fn a_locked_password_store_keeps_the_account(cx: &mut TestAppContext) {
    let net = crate::runtime::net_runtime();
    let server = fake(&net);
    let url = server.base_url();
    let (dir, secrets) = signed_in_before(&net, &url);
    secrets.1.store(true, Ordering::Relaxed);

    let app = launch(cx, dir, secrets);
    app.draw_until(cx, "the sign-in screen", |root| root.auth.is_some());
    app.jobs_done(cx);
    assert!(matches!(app.core.session(), SessionState::SignedOut));
    assert!(has_account(&ServerList::load(&app.dir, Some(&url))));
}

#[gpui_kit::test]
fn clearing_the_typed_name_leaves_the_servers_own(cx: &mut TestAppContext) {
    let net = crate::runtime::net_runtime();
    let server = fake(&net);
    let url = server.base_url();
    let (dir, secrets) = signed_in_before(&net, &url);

    // A restored start: only core has asked the server about itself.
    let app = launch(cx, dir, secrets);
    app.draw_until(cx, "the server's name", |_| {
        app.core
            .server_info()
            .is_some_and(|info| info.name.is_some())
    });
    let own = app.core.server_info().and_then(|info| info.name);
    app.until(cx, "the typed name", |list| {
        list.servers[0].name.as_deref() == Some("Home")
    });
    app.rig
        .root
        .update(cx, |root, cx| root.rename_server(url.clone(), None, cx));
    app.jobs_done(cx);
    assert_eq!(ServerList::load(&app.dir, Some(&url)).servers[0].name, own);
}

#[gpui_kit::test]
fn list_jobs_run_one_at_a_time_in_order(cx: &mut TestAppContext) {
    let app = launch(cx, data_dir(None), Arc::default());
    let (release, held) = std::sync::mpsc::channel();
    let (done, ran) = std::sync::mpsc::channel();
    let second = done.clone();
    app.rig.root.update(cx, |root, cx| {
        root.list_job(
            move || {
                held.recv_timeout(Duration::from_secs(10)).unwrap();
                done.send(1).unwrap();
            },
            cx,
        );
        root.list_job(move || second.send(2).unwrap(), cx);
    });
    assert!(ran.recv_timeout(Duration::from_millis(100)).is_err());
    release.send(()).unwrap();
    let next = || ran.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!((next(), next()), (1, 2));
}

/// The id the app starts with is the one `servers.json` keeps, on the first start with a list too.
#[test]
fn the_server_id_a_run_uses_is_the_saved_one() {
    let url = "https://a.example";
    let dir = data_dir(Some(url));
    let id = super::server_id_of(&dir, &Default::default());
    semaphore_core::servers::start(&dir, |_| None);
    let list = ServerList::load(&dir, Some(url));
    assert_eq!(list.entry(url).expect("the entry").id, id);
}

/// Volumes saved before keys named an account stay with the server the install had, also when
/// that changes before any sign-in there.
#[gpui_kit::test]
fn bare_volumes_go_to_the_server_the_install_had_and_no_other(cx: &mut TestAppContext) {
    let net = crate::runtime::net_runtime();
    let (server, other) = (fake(&net), fake(&net));
    let (old, new) = (server.base_url(), other.base_url());
    let secrets = Arc::new(MemSecrets::default());
    let mut saved = crate::settings::Settings::default();
    saved.user_volumes.insert("u1".into(), 40);
    let own = |root: &AppRoot, cx: &App| {
        let account = root.people(cx).expect("signed in");
        root.settings.get().user_volumes_of(&account)
    };
    let on = |url: &str, dir: &std::path::Path| read_last_server(dir).as_deref() == Some(url);

    // The first start of this version, signed out: the person changes server.
    let first = launch_with(cx, data_dir(Some(&old)), secrets.clone(), saved);
    net.block_on(first.core.sign_in(new.clone(), "me".into(), "pw".into()))
        .expect("signed in");
    first.until(cx, "the new server", |_| on(&new, &first.dir));
    let settings = first.rig.root.update(cx, |root, cx| {
        assert!(own(root, cx).is_empty());
        root.settings().clone()
    });

    // A restart, on the new server now.
    let second = launch_with(cx, first.dir.clone(), secrets, settings);
    second.until(cx, "the session", has_account);
    second.draw_until(cx, "the screens", |root| root.shell.is_some());
    second.rig.root.update(cx, |root, cx| {
        assert!(own(root, cx).is_empty(), "not the new server's");
    });
    net.block_on(second.core.sign_out()).expect("signed out");
    second.draw_until(cx, "signed out", |root| root.shell.is_none());
    net.block_on(second.core.sign_in(old.clone(), "me".into(), "pw".into()))
        .expect("signed in");
    second.draw_until(cx, "the old server", |root| root.settings().bare_moved);
    second.rig.root.update(cx, |root, cx| {
        assert_eq!(own(root, cx), [("u1".to_owned(), 40)].into());
        assert_eq!(
            root.settings().user_volumes["u1"],
            40,
            "kept for an older build"
        );
    });
}
