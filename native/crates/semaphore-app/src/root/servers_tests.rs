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
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use std::time::Instant;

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
                settings.voice.openh264 = false;
                settings.server_name = last_server.map(|url| crate::settings::SavedServerName {
                    url,
                    name: "Home".into(),
                });
            });
            root.started(services, window, cx)
        });
    })
    .expect("window");
    Launched { rig, core, dir }
}

impl Launched {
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
    let (mut before, core) = crate::services::test_services(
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
    assert!(!list.servers[0].legacy);
    assert_ne!(list.servers[0].id, id);
    app.until(cx, "last-server", |_| {
        read_last_server(&app.dir).as_deref() == Some(other_url.as_str())
    });
}
