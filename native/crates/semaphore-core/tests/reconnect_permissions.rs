//! What a socket gap hides: the channel capabilities the composer reads. A timeout issued while
//! core was disconnected must lock the composer once the socket connects, with no event and no
//! other read to prompt it. Over the real transports, against the fake server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use semaphore_core::cache::{QueryKey, keys};
use semaphore_core::lifecycle::ConnectionState;
use semaphore_core::model::SessionState;
use semaphore_core::platform::{Clock, CoreError, CoreEvent, EventSink, SecretStore};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};
use serde_json::json;

const COMMUNITY: &str = "community-1";
const CHANNEL: &str = "channel-13";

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

struct WallClock;

impl Clock for WallClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64)
    }
}

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);

impl EventSink for Recorder {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Recorder {
    fn invalidated(&self, key: &QueryKey) -> bool {
        self.0.lock().unwrap().iter().any(|event| {
            matches!(
                event,
                CoreEvent::QueriesInvalidated { keys } if keys.contains(key)
            )
        })
    }
}

/// Waits for a condition, polling, for at most 10 s.
async fn until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_timeout_issued_while_the_socket_was_down_locks_the_composer_on_connect() {
    let server = FakeServer::start(ScenarioSource::Named("big-community"))
        .await
        .expect("the scenario loads");
    // Sign-in and REST work; the socket's upgrade is refused, so no event can reach core.
    server.refuse_connections(true);
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    let mut config = SocketConfig::new("unused");
    config.reconnect_delay = Duration::from_millis(50);
    let realtime = SocketRealtime::new(config, backend.clone());
    let events = Arc::new(Recorder::default());
    let core = Core::with_services(
        Arc::new(WallClock),
        events.clone(),
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: None,
        },
    );
    realtime.attach(core.clone());
    let driver = core.clone();
    tokio::spawn(async move { driver.drive().await });

    core.sign_in(server.base_url(), "me".into(), "pw".into())
        .await
        .unwrap();
    until("sign-in", || {
        matches!(core.session(), SessionState::SignedIn { .. })
    })
    .await;
    assert_ne!(core.connection(), ConnectionState::Connected);

    // The channel list and its capabilities load while the socket is down: the composer is open.
    until("the channel capabilities", || {
        core.channels(COMMUNITY.into())
            .iter()
            .any(|row| row.id == CHANNEL && row.permissions.is_some())
    })
    .await;
    let open = core
        .channels(COMMUNITY.into())
        .into_iter()
        .find(|row| row.id == CHANNEL)
        .and_then(|row| row.permissions)
        .expect("the capabilities loaded");
    assert_eq!(open.timed_out_until_ms, None);

    // A moderator times the user out. `userTimedOut` goes to the user's sockets, and there are
    // none; the server stores the timeout all the same.
    let response = reqwest::Client::new()
        .post(format!("{}/__control/time_out", server.base_url()))
        .json(&json!({
            "communityId": COMMUNITY,
            "userId": "me",
            "seconds": 600,
        }))
        .send()
        .await
        .expect("the control answers");
    assert!(response.status().is_success(), "{}", response.status());

    // Let the socket in. Nothing else has read the user's permissions since the timeout.
    server.refuse_connections(false);
    until("the socket", || {
        core.connection() == ConnectionState::Connected
    })
    .await;

    // The connection itself read them again: the capabilities are invalidated before any view
    // asks, and their answer says the user is timed out.
    let capabilities = keys::scoped(keys::CAPABILITIES, COMMUNITY);
    until("the capabilities invalidated", || {
        events.invalidated(&capabilities)
    })
    .await;
    until("the timeout", || {
        core.channels(COMMUNITY.into())
            .into_iter()
            .find(|row| row.id == CHANNEL)
            .and_then(|row| row.permissions)
            .is_some_and(|permissions| permissions.timed_out_until_ms.is_some())
    })
    .await;

    core.shutdown();
}
