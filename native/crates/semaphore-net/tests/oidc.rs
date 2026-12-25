//! Signing in with the server's own provider (#287), by `Core` on `HttpBackend` against
//! `semaphore-fake-server`: what an older and a newer server say, passwords turned off, the
//! sign-in methods, the owner's sign-in settings and removing an account's provider link.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::until;
use semaphore_core::auth_forms::{SignInProblem, sign_in_problem};
use semaphore_core::model::{AdminUserQuery, LoadState, SessionState};
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};
use serde_json::{Value, json};

struct WallClock;
impl Clock for WallClock {
    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64)
    }
}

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

#[derive(Default)]
struct Quiet(Mutex<Vec<CoreEvent>>);
impl EventSink for Quiet {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

fn client() -> Core {
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    let mut config = SocketConfig::new("unused");
    config.reconnect_delay = Duration::from_millis(50);
    let realtime = SocketRealtime::new(config, backend.clone());
    let core = Core::with_services(
        Arc::new(WallClock),
        Arc::new(Quiet::default()),
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: None,
        },
    );
    realtime.attach(core.clone());
    let driver = core.clone();
    tokio::spawn(async move { driver.drive().await });
    core
}

async fn server(settings: Value) -> FakeServer {
    // reqwest 0.13 builds a client over rustls without a provider; the transport picks ring.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let server = FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .expect("the scenario loads");
    control(&server, settings).await;
    server
}

async fn control(server: &FakeServer, settings: Value) {
    reqwest::Client::new()
        .post(format!("{}/__control/public_settings", server.base_url()))
        .json(&settings)
        .send()
        .await
        .expect("the control answers")
        .error_for_status()
        .expect("accepted");
}

fn oidc() -> Value {
    json!({
        "buttonText": "Sign in with Acme",
        "autoLaunch": false,
        "startUrl": "https://chat.example.invalid/#/login",
    })
}

async fn signed_in(server: &FakeServer) -> Core {
    let core = client();
    core.probe_server(server.base_url()).await.unwrap();
    core.sign_in(server.base_url(), "me".into(), "pw".into())
        .await
        .unwrap();
    until("sign-in", || {
        matches!(core.session(), SessionState::SignedIn { .. })
    })
    .await;
    core
}

#[tokio::test]
async fn an_older_server_shows_nothing_of_the_feature() {
    let server = server(json!({ "passwordSignIn": null })).await;
    let core = signed_in(&server).await;
    let info = core.server_info().unwrap();
    assert!(info.password_sign_in && info.provider.is_none() && !info.provider_support);
    assert!(!core.sign_in_methods().shown);
    assert!(!core.instance_permissions().admin.sign_in);
}

#[tokio::test]
async fn passwords_turned_off_refuse_a_sign_in_and_the_server_is_asked_again() {
    let server = server(json!({})).await;
    let core = client();
    core.probe_server(server.base_url()).await.unwrap();
    assert!(core.register_requirements().can_register);
    control(&server, json!({ "passwordSignIn": false, "oidc": oidc() })).await;

    core.sign_in(server.base_url(), "me".into(), "pw".into())
        .await
        .unwrap();
    let SessionState::SignInFailed { error } = core.session() else {
        panic!("{:?}", core.session());
    };
    assert_eq!(sign_in_problem(&error), SignInProblem::PasswordSignInOff);
    let info = core.server_info().unwrap();
    assert!(!info.password_sign_in);
    assert_eq!(info.provider.unwrap().button_text, "Sign in with Acme");
    assert!(!core.register_requirements().can_register);
}

#[tokio::test]
async fn the_sign_in_methods_say_the_state_and_where_to_change_it() {
    let server = server(json!({ "oidc": oidc() })).await;
    let core = signed_in(&server).await;
    core.sign_in_methods();
    until("the methods", || {
        core.sign_in_methods().state == LoadState::Ready
    })
    .await;
    let methods = core.sign_in_methods();
    assert!(methods.shown && !methods.connected);
    assert_eq!(methods.password_line, "Set");
    assert_eq!(methods.provider_line, "Not connected");
    assert_eq!(
        methods.change_url,
        Some(format!("{}/#/settings/sessions", server.base_url()))
    );
}

#[tokio::test]
async fn a_linked_account_with_passwords_off_can_change_nothing() {
    let server = server(json!({ "oidc": oidc() })).await;
    let core = signed_in(&server).await;
    let SessionState::SignedIn { me } = core.session() else {
        unreachable!()
    };
    server.link_to_provider(&me.id, false);
    control(&server, json!({ "passwordSignIn": false })).await;
    core.probe_server(server.base_url()).await.unwrap();
    core.sign_in_methods();
    until("the methods", || {
        core.sign_in_methods().state == LoadState::Ready
    })
    .await;
    let methods = core.sign_in_methods();
    assert!(methods.connected && methods.change_url.is_none());
    assert_eq!(methods.password_line, "This account has no password");
    assert!(methods.provider_line.starts_with("Connected as "));
    assert!(methods.note.unwrap().contains("can't be disconnected"));
}

#[tokio::test]
async fn the_owner_reads_the_sign_in_settings() {
    let server = server(json!({ "oidc": oidc() })).await;
    let core = signed_in(&server).await;
    assert!(core.instance_permissions().admin.sign_in);
    core.sign_in_settings();
    until("the settings", || {
        core.sign_in_settings().state == LoadState::Ready
    })
    .await;
    let view = core.sign_in_settings();
    assert_eq!(
        view.change_url,
        format!("{}/#/admin/sign-in", server.base_url())
    );
    let value = |label: &str| {
        view.rows
            .iter()
            .find(|row| row.label == label)
            .map(|row| row.value.clone())
    };
    assert_eq!(value("Sign in with your provider"), Some("On".into()));
    assert_eq!(value("Button text"), Some("Sign in with Acme".into()));
    assert_eq!(value("Client secret"), Some("Saved".into()));
    assert_eq!(value("Admin claim"), Some("None".into()));
}

#[tokio::test]
async fn a_provider_link_is_labelled_and_removed() {
    let server = server(json!({ "oidc": oidc() })).await;
    let core = signed_in(&server).await;
    let query = AdminUserQuery::default();
    core.admin_users(query.clone());
    until("the users", || {
        core.admin_users(query.clone()).state == LoadState::Ready
    })
    .await;
    let rows = core.admin_users(query.clone()).rows;
    let other = rows
        .iter()
        .find(|row| !row.is_owner)
        .expect("another user")
        .clone();
    assert!(other.sign_in_notes.is_empty() && other.remove_link.is_none());
    assert!(other.delete_warning.is_some());
    let SessionState::SignedIn { me } = core.session() else {
        unreachable!()
    };
    // The owner's own link can go while passwords are on, not once they're off.
    server.link_to_provider(&me.id, true);
    let mine = |core: &Core| core.admin_user(me.id.clone()).user;
    until("my row", || {
        mine(&core).is_some_and(|row| row.remove_link.is_some())
    })
    .await;
    control(&server, json!({ "passwordSignIn": false })).await;
    core.probe_server(server.base_url()).await.unwrap();
    assert!(mine(&core).unwrap().remove_link.is_none());
    control(&server, json!({ "passwordSignIn": true })).await;
    core.probe_server(server.base_url()).await.unwrap();

    server.link_to_provider(&other.user.id, false);
    let row = |core: &Core| {
        core.admin_user(other.user.id.clone())
            .user
            .filter(|row| !row.sign_in_notes.is_empty())
    };
    until("the linked user", || row(&core).is_some()).await;
    let linked = row(&core).unwrap();
    assert_eq!(
        linked.sign_in_notes,
        ["Linked to the provider", "No password"]
    );
    assert!(
        linked
            .remove_link
            .unwrap()
            .description
            .contains("Reset password")
    );

    core.remove_provider_link(other.user.id.clone())
        .await
        .unwrap();
    let after = core.admin_user(other.user.id.clone()).user.unwrap();
    assert_eq!(after.sign_in_notes, ["No password"]);
    assert!(after.remove_link.is_none());
}
