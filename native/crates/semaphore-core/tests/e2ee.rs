//! The device engine (`Core::drive_e2ee`) against a server and stores in memory, on a paused
//! clock: it moves only when nothing else can, so a wait ends the moment its condition holds and
//! "nothing happens" is checked over hours.

mod common;
#[path = "e2ee/devices.rs"]
mod devices;
#[path = "e2ee/edges.rs"]
mod edges;
#[path = "e2ee/history.rs"]
mod history;
#[path = "e2ee/limits.rs"]
mod limits;
#[path = "e2ee/opening.rs"]
mod opening;
#[path = "e2ee/records.rs"]
mod records;
#[path = "e2ee/recovery.rs"]
mod recovery_make;
#[path = "e2ee/recovery_use.rs"]
mod recovery_use;
#[path = "e2ee/scan.rs"]
mod scan;
#[path = "e2ee/ways.rs"]
mod ways;

use async_trait::async_trait;
use common::e2ee::*;
use common::*;
use semaphore_core::backend::E2eeSession;
use semaphore_core::e2ee::store::{Account, E2eeAccountStore, E2eeStore, StoreError};
use semaphore_core::model::{E2eePhase, E2eeStopped, E2eeUnavailable};
use semaphore_e2ee::{List, Role, SealKey, SignKey, SigningKey, Subject, from_base64url};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

// The device's stores

#[derive(Default)]
struct Disk {
    files: HashMap<String, String>,
    secrets: HashMap<String, String>,
    open: HashSet<String>,
    /// File writes that are still to fail.
    fail_files: u32,
    /// The next save of a state that holds a claim about this user fails.
    fail_claim: Option<&'static str>,
    /// Saves of a removed state still to work before one fails.
    fail_removed_after: Option<u32>,
    locked: bool,
    /// Reading the stored secret fails for good, until it is deleted.
    broken: bool,
    /// Reading the file fails.
    unreadable_file: bool,
    opened: u32,
    /// Secret deletes that are still to fail, and to never answer.
    fail_deletes: u32,
    hang_deletes: u32,
    /// How long deleting the secret takes.
    slow_delete: u64,
    secret_writes: u32,
    secret_reads: u32,
    /// The run is left hanging once this many more file writes are stored, as one that is
    /// killed there.
    killed_after: Option<u32>,
    killed: bool,
    /// Every pair ever written to the secret store.
    pairs: HashSet<String>,
}

#[derive(Clone)]
struct Store {
    disk: Arc<Mutex<Disk>>,
    journal: Journal,
    /// While true, the secret store answers no read: an unlock prompt left open.
    prompt: Arc<watch::Sender<bool>>,
    /// While true, writing the secret does not end.
    slow_write: Arc<watch::Sender<bool>>,
    /// While true, writing the file does not end.
    slow_file: Arc<watch::Sender<bool>>,
}

impl Store {
    fn new(server: &Server) -> Self {
        Self {
            disk: Arc::default(),
            journal: server.journal.clone(),
            prompt: Arc::new(watch::Sender::new(false)),
            slow_write: Arc::new(watch::Sender::new(false)),
            slow_file: Arc::new(watch::Sender::new(false)),
        }
    }

    fn disk(&self) -> std::sync::MutexGuard<'_, Disk> {
        self.disk.lock().unwrap()
    }

    fn file(&self) -> Option<Value> {
        self.disk()
            .files
            .values()
            .next()
            .map(|text| serde_json::from_str(text).unwrap())
    }

    fn secret(&self) -> Option<String> {
        self.disk().secrets.values().next().cloned()
    }

    fn keys_made(&self) -> usize {
        self.disk().pairs.len()
    }

    fn log(&self, line: impl Into<String>) {
        self.journal.lock().unwrap().push(line.into());
    }
}

struct Opened {
    store: Store,
    name: String,
    key: String,
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.store.disk().open.remove(&self.name);
    }
}

#[async_trait]
impl E2eeStore for Store {
    async fn open(&self, who: &Account) -> Result<Box<dyn E2eeAccountStore>, StoreError> {
        let mut disk = self.disk();
        disk.opened += 1;
        if !disk.open.insert(who.file_stem()) {
            return Err(StoreError::OtherRun);
        }
        Ok(Box::new(Opened {
            store: self.clone(),
            name: who.file_stem(),
            key: who.secret_key(),
        }))
    }

    async fn read_file(&self, who: &Account) -> Result<Option<String>, StoreError> {
        Ok(self.disk().files.get(&who.file_stem()).cloned())
    }

    async fn read_secret(&self, who: &Account) -> Result<Option<String>, StoreError> {
        Ok(self.disk().secrets.get(&who.secret_key()).cloned())
    }
}

fn claims_of(text: &str, user: &str) -> usize {
    let file: Value = serde_json::from_str(text).unwrap();
    let state: Value = serde_json::from_str(file["state"].as_str().unwrap()).unwrap();
    state["people"][user]["claims"]
        .as_array()
        .map_or(0, Vec::len)
}

fn status_of(text: &str) -> String {
    let file: Value = serde_json::from_str(text).unwrap();
    let state: Value = serde_json::from_str(file["state"].as_str().unwrap()).unwrap();
    state["own"]["status"].as_str().unwrap().to_owned()
}

#[async_trait]
impl E2eeAccountStore for Opened {
    async fn read_file(&self) -> Result<Option<String>, StoreError> {
        if self.store.disk().unreadable_file {
            return Err(StoreError::Failed);
        }
        Ok(self.store.disk().files.get(&self.name).cloned())
    }

    async fn write_file(&self, text: String, expect: Option<u64>) -> Result<(), StoreError> {
        let status = status_of(&text);
        let mut slow = self.store.slow_file.subscribe();
        let _ = slow.wait_for(|slow| !slow).await;
        {
            let mut disk = self.store.disk();
            if status == "removed"
                && let Some(left) = disk.fail_removed_after
            {
                disk.fail_removed_after = left.checked_sub(1);
                if left == 0 {
                    return Err(StoreError::Failed);
                }
            }
            if let Some(user) = disk.fail_claim
                && claims_of(&text, user) > 0
            {
                disk.fail_claim = None;
                return Err(StoreError::Failed);
            }
            if disk.fail_files > 0 {
                disk.fail_files -= 1;
                return Err(StoreError::Failed);
            }
            let stored = disk.files.get(&self.name).map(|text| {
                serde_json::from_str::<Value>(text).unwrap()["saves"]
                    .as_u64()
                    .unwrap()
            });
            if stored != expect {
                return Err(StoreError::Conflict);
            }
            disk.files.insert(self.name.clone(), text);
        }
        self.store.log(format!("file.write {status}"));
        let killed = {
            let mut disk = self.store.disk();
            let left = disk.killed_after.map(|left| left.saturating_sub(1));
            disk.killed_after = left.filter(|left| *left > 0);
            let killed = left == Some(0);
            disk.killed |= killed;
            killed
        };
        if killed {
            std::future::pending::<()>().await;
        }
        Ok(())
    }

    async fn delete_file(&self, _expect: u64) -> Result<(), StoreError> {
        self.store.disk().files.remove(&self.name);
        self.store.log("file.delete");
        Ok(())
    }

    async fn delete_damaged(&self, text: String) -> Result<(), StoreError> {
        let mut disk = self.store.disk();
        if disk.files.get(&self.name).is_some_and(|file| *file != text) {
            return Err(StoreError::Conflict);
        }
        disk.files.remove(&self.name);
        drop(disk);
        self.store.log("file.delete_damaged");
        Ok(())
    }

    async fn read_secret(&self) -> Result<Option<String>, StoreError> {
        self.store.disk().secret_reads += 1;
        let mut prompt = self.store.prompt.subscribe();
        prompt.wait_for(|waiting| !waiting).await.unwrap();
        let disk = self.store.disk();
        if disk.locked {
            return Err(StoreError::Locked);
        }
        if disk.broken && disk.secrets.contains_key(&self.key) {
            return Err(StoreError::Failed);
        }
        Ok(disk.secrets.get(&self.key).cloned())
    }

    async fn write_secret(&self, text: String) -> Result<(), StoreError> {
        self.store.disk().secret_writes += 1;
        let mut slow = self.store.slow_write.subscribe();
        slow.wait_for(|slow| !slow).await.unwrap();
        {
            let mut disk = self.store.disk();
            let pairs: Vec<String> = text
                .split(';')
                .skip(2)
                .take_while(|part| *part != "old")
                .map(str::to_owned)
                .collect();
            disk.pairs.extend(pairs);
            disk.secrets.insert(self.key.clone(), text);
        }
        self.store.log("secret.write");
        Ok(())
    }

    async fn delete_secret(&self) -> Result<(), StoreError> {
        let (hang, slow) = {
            let mut disk = self.store.disk();
            if disk.fail_deletes > 0 {
                disk.fail_deletes -= 1;
                return Err(StoreError::Failed);
            }
            let hang = disk.hang_deletes > 0;
            disk.hang_deletes = disk.hang_deletes.saturating_sub(1);
            (hang, disk.slow_delete)
        };
        if hang {
            std::future::pending::<()>().await;
        }
        sleep(Duration::from_millis(slow)).await;
        {
            let mut disk = self.store.disk();
            disk.secrets.remove(&self.key);
            disk.broken = false;
        }
        self.store.log("secret.delete");
        Ok(())
    }
}

// A device

struct Phone {
    rig: Rig,
    store: Store,
    server: Arc<Server>,
    engine: JoinHandle<()>,
}

impl Phone {
    async fn start(server: &Arc<Server>, store: &Store, sid: &str) -> Self {
        Self::start_as(server, store, USER, sid).await
    }

    async fn start_as(server: &Arc<Server>, store: &Store, user: &str, sid: &str) -> Self {
        Self::start_on(server, store, user, sid, Vec::new()).await
    }

    /// With the socket in its rooms before the engine starts.
    async fn start_joined(server: &Arc<Server>, store: &Store, sid: &str) -> Self {
        Self::start_on(server, store, USER, sid, vec![subscribed()]).await
    }

    /// `socket`: what it reported after it connected and before the engine started.
    async fn start_on(
        server: &Arc<Server>,
        store: &Store,
        user: &str,
        sid: &str,
        socket: Vec<semaphore_core::realtime::RealtimeEvent>,
    ) -> Self {
        let rig = Rig::new();
        *rig.backend.e2ee.server.lock().unwrap() = Some(server.clone());
        *rig.backend.e2ee.session.lock().unwrap() = Some(session(user, sid));
        server.rows.lock().unwrap().sessions.push(sid.to_owned());
        rig.backend
            .w3
            .answer("sign_in_methods", methods(true, true));
        rig.backend.w3.answer("profile", user_json(user));
        // Signed in and connected, the rooms not joined: repair, which comes once per joined
        // connection, then runs only where a test reconnects.
        rig.core
            .sign_in("http://server".into(), "me".into(), "pw".into())
            .await
            .unwrap();
        rig.core.run_until_idle().await;
        rig.core.ingest(connected());
        for event in socket {
            rig.core.ingest(event);
        }
        rig.events.take();
        let (core, stores) = (rig.core.clone(), Arc::new(store.clone()));
        let engine = tokio::spawn(async move { core.drive_e2ee(stores).await });
        Self {
            rig,
            store: store.clone(),
            server: server.clone(),
            engine,
        }
    }

    /// The app ends.
    async fn stop(self) {
        self.rig.core.shutdown();
        timeout(Duration::from_secs(1), self.engine)
            .await
            .expect("the engine ends at once")
            .unwrap();
    }

    async fn phase(&self, phase: E2eePhase) {
        let mut view = self.rig.core.e2ee_changes();
        timeout(
            Duration::from_secs(3600),
            view.wait_for(|view| view.phase == phase),
        )
        .await
        .unwrap_or_else(|_| {
            panic!(
                "waiting for {phase:?}, at {:?}: {:?}",
                self.rig.core.e2ee().phase,
                self.server.journal.lock().unwrap()
            )
        })
        .unwrap();
    }

    /// The server says something changed.
    fn nudge(&self) {
        self.rig
            .core
            .ingest(event("e2eeDeviceAdded", json!({ "deviceId": "any" })));
    }

    fn reconnect(&self) {
        self.rig.core.ingest(dropped());
        self.rig.core.ingest(connected());
        self.rig.core.ingest(subscribed());
    }
}

/// How the account can prove who it is.
fn methods(password: bool, passwords_on: bool) -> Value {
    json!({ "hasPassword": password, "passwordSignIn": passwords_on, "provider": null })
}

fn session(user: &str, sid: &str) -> E2eeSession {
    E2eeSession {
        address: ADDRESS.into(),
        user: user.into(),
        session: sid.into(),
        generation: 1,
    }
}

const SID: &str = "5e551011-0000-4000-8000-000000000001";
const SID2: &str = "5e551011-0000-4000-8000-000000000002";

fn server() -> Arc<Server> {
    Arc::default()
}

async fn until(what: &str, condition: impl Fn() -> bool) {
    for _ in 0..36_000 {
        if condition() {
            return;
        }
        sleep(Duration::from_millis(100)).await;
    }
    panic!("never: {what}");
}

async fn hours() {
    sleep(Duration::from_secs(6 * 3600)).await;
}

fn journal(server: &Server) -> Vec<String> {
    server.journal.lock().unwrap().clone()
}

fn first(server: &Server, line: &str) -> usize {
    journal(server)
        .iter()
        .position(|l| l == line)
        .unwrap_or_else(|| panic!("no {line} in {:?}", journal(server)))
}

/// One list with one entry, one device with one pair of keys, however the run went.
async fn settled(phone: &Phone) {
    phone.phase(E2eePhase::Listed).await;
    hours().await;
    let server = &phone.server;
    let list = server.list(USER).expect("a list");
    assert_eq!(list.number(), 1);
    let rows = server.rows.lock().unwrap();
    assert_eq!(rows.devices.len(), 1);
    let keys: HashSet<&str> = rows
        .registered
        .iter()
        .map(|body| body["signKey"].as_str().unwrap())
        .collect();
    assert_eq!(keys.len(), 1, "one registration identity");
    let lists: HashSet<&String> = rows.created.iter().collect();
    assert!(lists.len() <= 1, "never a second different list");
    assert_eq!(phone.store.keys_made(), 1, "no new keys");
    assert_eq!(phone.rig.core.e2ee().devices.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_first_device_stores_its_keys_and_starts_its_list() {
    let server = server();
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    settled(&phone).await;

    let view = phone.rig.core.e2ee();
    assert!(view.devices[0].this_device);
    assert_eq!(view.device_id.as_deref(), Some(view.devices[0].id.as_str()));
    // Stored before anything is sent.
    let register = first(&server, "call register");
    assert!(first(&server, "secret.write") < first(&server, "file.write unstarted"));
    assert!(first(&server, "file.write unstarted") < register);
    assert!(register < first(&server, "call create_list"));
    assert_eq!(store.file().unwrap()["registered"]["session"], SID);
    // Quiet once it is done.
    let calls = server.calls();
    hours().await;
    assert_eq!(server.calls(), calls);
    phone.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_second_device_waits() {
    let server = server();
    let first = Phone::start(&server, &Store::new(&server), SID).await;
    first.phase(E2eePhase::Listed).await;
    let second = Phone::start(&server, &Store::new(&server), SID2).await;
    second.phase(E2eePhase::Waiting).await;
    hours().await;
    assert_eq!(server.list(USER).unwrap().number(), 1);
    let registered = server.rows.lock().unwrap().registered.clone();
    assert!(registered.last().unwrap()["consent"].is_string());
    assert_eq!(server.count("create_list"), 1);
}

#[tokio::test(start_paused = true)]
async fn two_that_start_at_once_end_with_one_list() {
    let server = server();
    server.hold("create_list");
    let one = Phone::start(&server, &Store::new(&server), SID).await;
    let two = Phone::start(&server, &Store::new(&server), SID2).await;
    until("both start a list", || server.count("create_list") == 2).await;
    server.release("create_list");
    until("one is listed and one waits", || {
        let phases = [one.rig.core.e2ee().phase, two.rig.core.e2ee().phase];
        phases.contains(&E2eePhase::Listed) && phases.contains(&E2eePhase::Waiting)
    })
    .await;
    assert_eq!(server.list(USER).unwrap().number(), 1);
}

#[tokio::test(start_paused = true)]
async fn with_the_setting_off_or_missing_nothing_happens() {
    for setting in [Some(false), None] {
        let server = server();
        *server.setting.lock().unwrap() = setting;
        let store = Store::new(&server);
        let phone = Phone::start(&server, &store, SID).await;
        hours().await;
        phone.reconnect();
        phone.nudge();
        hours().await;
        assert_eq!(server.calls(), 0, "{:?}", journal(&server));
        assert_eq!(store.disk().opened, 0);
        assert!(store.file().is_none() && store.secret().is_none());
        assert_eq!(phone.rig.core.e2ee().phase, E2eePhase::Off);
        phone.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn the_setting_can_go_on_off_and_on() {
    let server = server();
    *server.setting.lock().unwrap() = Some(false);
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    hours().await;
    assert_eq!(server.calls(), 0);

    *server.setting.lock().unwrap() = Some(true);
    phone.reconnect();
    phone.phase(E2eePhase::Listed).await;
    let id = phone.rig.core.e2ee().device_id;

    *server.setting.lock().unwrap() = Some(false);
    phone.reconnect();
    phone.phase(E2eePhase::Off).await;
    let calls = server.calls();
    until("the account is let go", || store.disk().open.is_empty()).await;
    phone.nudge();
    hours().await;
    assert_eq!(server.calls(), calls);

    *server.setting.lock().unwrap() = Some(true);
    phone.reconnect();
    settled(&phone).await;
    assert_eq!(phone.rig.core.e2ee().device_id, id);
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_to_any_call_changes_nothing() {
    for op in ["me", "register", "create_list"] {
        for lost in [1, 3] {
            let server = server();
            server.lose(op, lost);
            let phone = Phone::start(&server, &Store::new(&server), SID).await;
            settled(&phone).await;
            phone.stop().await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_stopped_after_a_lost_answer_goes_on_where_it_was() {
    for op in ["register", "create_list"] {
        let server = server();
        server.lose(op, 100);
        let store = Store::new(&server);
        let phone = Phone::start(&server, &store, SID).await;
        until("the lost call", || server.count(op) >= 1).await;
        phone.stop().await;
        server.lose(op, 0);
        let phone = Phone::start(&server, &store, SID).await;
        settled(&phone).await;
        phone.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_session_registers_again_also_past_a_lost_answer() {
    let server = server();
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    phone.phase(E2eePhase::Listed).await;
    phone.stop().await;

    server.lose("register", 1);
    let before = server.count("register");
    let phone = Phone::start(&server, &store, SID2).await;
    settled(&phone).await;
    assert_eq!(server.count("register"), before + 2);
    // With its consent to the list, for a server that has lost the device.
    let registered = server.rows.lock().unwrap().registered.clone();
    assert!(registered.last().unwrap()["consent"].is_string());
    assert_eq!(store.file().unwrap()["registered"]["session"], SID2);
}

#[tokio::test(start_paused = true)]
async fn after_the_last_pause_only_something_new_tries_again() {
    let server = server();
    server.refuse("me", 500, "INTERNAL");
    let phone = Phone::start(&server, &Store::new(&server), SID).await;
    until("the call", || server.count("me") >= 1).await;
    hours().await;
    // The reconnect of the sign-in may or may not have come before the first try.
    let tries = server.count("me");
    assert!((7..=8).contains(&tries), "{tries}");
    hours().await;
    assert_eq!(server.count("me"), tries);
    server.allow("me");
    phone.nudge();
    phone.phase(E2eePhase::Listed).await;
}

#[tokio::test(start_paused = true)]
async fn a_server_that_says_encryption_is_off_is_not_asked_again() {
    let server = server();
    server.refuse("me", 403, "E2EE_OFF");
    let phone = Phone::start(&server, &Store::new(&server), SID).await;
    until("the call", || server.count("me") >= 1).await;
    hours().await;
    let tries = server.count("me");
    assert!(tries <= 2, "{tries}");
    hours().await;
    phone.nudge();
    hours().await;
    assert_eq!(server.count("me"), tries);
    assert_eq!(server.count("register"), 0);
    assert_eq!(phone.rig.core.e2ee().phase, E2eePhase::Off);
}

#[tokio::test(start_paused = true)]
async fn signing_out_and_stopping_end_work_under_way() {
    for op in ["me", "register", "create_list"] {
        let server = server();
        server.hold(op);
        let store = Store::new(&server);
        let phone = Phone::start(&server, &store, SID).await;
        until("the held call", || server.count(op) == 1).await;
        phone.rig.core.sign_out().await.unwrap();
        until("the account is let go", || store.disk().open.is_empty()).await;
        assert_eq!(phone.rig.core.e2ee().phase, E2eePhase::Off);
        let journal_then = journal(&server);
        server.release(op);
        hours().await;
        assert_eq!(journal(&server), journal_then, "{op}");
        phone.stop().await;

        server.hold(op);
        let phone = Phone::start(&server, &Store::new(&server), SID2).await;
        hours().await;
        phone.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn another_accounts_token_ends_the_run_and_its_answer_is_dropped() {
    let server = server();
    server.hold("me");
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    until("the held call", || server.count("me") == 1).await;
    *phone.rig.backend.e2ee.session.lock().unwrap() = Some(session(OTHER_USER, SID));
    server.release("me");
    let other = Account::new(ADDRESS, OTHER_USER).file_stem();
    until("the other account's own file", || {
        store.disk().files.contains_key(&other) && server.list(OTHER_USER).is_some()
    })
    .await;
    let mine = Account::new(ADDRESS, USER).file_stem();
    let text = store.disk().files.get(&mine).cloned().unwrap();
    assert_eq!(status_of(&text), "unstarted");
    assert!(server.list(USER).is_none());
}

#[tokio::test(start_paused = true)]
async fn an_unlock_prompt_left_open_does_not_stop_the_list_from_being_read() {
    let server = server();
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    phone.phase(E2eePhase::Listed).await;
    phone.stop().await;

    store.prompt.send_replace(true);
    let calls = server.count("me");
    let registers = server.count("register");
    let phone = Phone::start(&server, &store, SID2).await;
    phone.phase(E2eePhase::Listed).await;
    until("the list is read", || server.count("me") > calls).await;
    phone.nudge();
    until("and read again", || server.count("me") > calls + 1).await;
    // What needs the keys waits.
    hours().await;
    assert_eq!(server.count("register"), registers);
    store.prompt.send_replace(false);
    settled(&phone).await;
    assert_eq!(server.count("register"), registers + 1);

    // The prompt does not keep the app from signing out or stopping.
    phone.stop().await;
    store.prompt.send_replace(true);
    let phone = Phone::start(&server, &store, SID).await;
    hours().await;
    phone.rig.core.sign_out().await.unwrap();
    phone.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_locked_secret_store_is_asked_once_and_no_keys_are_made() {
    let server = server();
    let store = Store::new(&server);
    store.disk().locked = true;
    let phone = Phone::start(&server, &store, SID).await;
    phone
        .phase(E2eePhase::Unavailable(E2eeUnavailable::KeysUnreadable))
        .await;
    phone.nudge();
    phone.reconnect();
    hours().await;
    assert_eq!(store.disk().secret_reads, 1);
    assert_eq!(store.keys_made(), 0);
    assert_eq!(server.calls(), 0);
    phone.stop().await;

    // With a file, the list is still read and nothing replaced.
    store.disk().locked = false;
    let phone = Phone::start(&server, &store, SID).await;
    phone.phase(E2eePhase::Listed).await;
    phone.stop().await;
    store.disk().locked = true;
    let reads = store.disk().secret_reads;
    let calls = server.count("me");
    let phone = Phone::start(&server, &store, SID2).await;
    phone
        .phase(E2eePhase::Unavailable(E2eeUnavailable::KeysUnreadable))
        .await;
    until("the list is read", || server.count("me") > calls).await;
    phone.nudge();
    hours().await;
    assert_eq!(store.disk().secret_reads, reads + 1);
    assert_eq!(store.keys_made(), 1);
    assert_eq!(server.count("register"), 1);
}

#[tokio::test(start_paused = true)]
async fn missing_or_unreadable_keys_and_a_missing_file_make_no_new_keys() {
    let server = server();
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    phone.phase(E2eePhase::Listed).await;
    phone.stop().await;
    let secret = store.secret().unwrap();
    let key = store.disk().secrets.keys().next().unwrap().clone();
    let file = store.disk().files.clone();

    for (held, unavailable) in [
        (None, E2eeUnavailable::KeysMissing),
        (Some("2;what"), E2eeUnavailable::KeysUnreadable),
    ] {
        store.disk().secrets.clear();
        if let Some(text) = held {
            store.disk().secrets.insert(key.clone(), text.into());
        }
        let phone = Phone::start(&server, &store, SID2).await;
        phone.phase(E2eePhase::Unavailable(unavailable)).await;
        phone.nudge();
        hours().await;
        assert_eq!(store.secret().as_deref(), held);
        assert_eq!(store.keys_made(), 1);
        assert_eq!(server.count("register"), 1);
        phone.stop().await;
    }

    store.disk().secrets.insert(key, secret.clone());
    store.disk().files.clear();
    let phone = Phone::start(&server, &store, SID2).await;
    phone
        .phase(E2eePhase::Unavailable(E2eeUnavailable::StateMissing))
        .await;
    hours().await;
    assert_eq!(store.secret(), Some(secret));
    assert!(store.file().is_none());
    phone.stop().await;

    store.disk().files = file;
    for text in store.disk().files.values_mut() {
        *text = "{".into();
    }
    let phone = Phone::start(&server, &store, SID2).await;
    phone
        .phase(E2eePhase::Unavailable(E2eeUnavailable::StateDamaged))
        .await;
    hours().await;
    assert_eq!(store.keys_made(), 1);
}

#[tokio::test(start_paused = true)]
async fn after_a_failed_write_the_account_is_opened_again() {
    // At the first file, and after the list was read.
    for failures in [1, 4] {
        let server = server();
        let store = Store::new(&server);
        store.disk().fail_files = failures;
        let phone = Phone::start(&server, &store, SID).await;
        phone.phase(E2eePhase::Listed).await;
        store.disk().fail_files = 1;
        phone.nudge();
        hours().await;
        assert_eq!(store.disk().fail_files, 0);
        settled(&phone).await;
        phone.stop().await;
    }

    // Nothing that depends on a state that could not be stored is sent.
    let server = server();
    let store = Store::new(&server);
    store.disk().fail_files = u32::MAX;
    let phone = Phone::start(&server, &store, SID).await;
    phone
        .phase(E2eePhase::Unavailable(E2eeUnavailable::CannotSave))
        .await;
    hours().await;
    assert_eq!(server.calls(), 0);
}

#[tokio::test(start_paused = true)]
async fn suspended_it_begins_nothing() {
    let server = server();
    let phone = Phone::start(&server, &Store::new(&server), SID).await;
    phone.phase(E2eePhase::Listed).await;
    hours().await;
    phone.rig.core.suspend();
    let before = journal(&server);
    phone.nudge();
    hours().await;
    assert_eq!(journal(&server), before);
    phone.rig.core.resume();
    until("it goes on", || journal(&server).len() > before.len()).await;
}

/// The list's other device, by hand.
fn helper() -> SigningKey {
    SigningKey::from_seed(&[7; 32])
}

fn helper_seal() -> SealKey {
    semaphore_e2ee::SealSecret::from_bytes(&[9; 32]).public()
}

fn bytes<const N: usize>(value: &Value) -> [u8; N] {
    from_base64url(value.as_str().unwrap()).unwrap()[..]
        .try_into()
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_removal_is_stored_before_the_keys_are_deleted_also_past_a_lost_answer() {
    let server = server();
    let user = user_bytes(USER);
    let mut list = List::start(user, 5, &helper(), &helper_seal(), &[]).unwrap();
    server.put_list(USER, &list);
    let store = Store::new(&server);
    let phone = Phone::start(&server, &store, SID).await;
    phone.phase(E2eePhase::Waiting).await;

    let row = server.rows.lock().unwrap().devices[0].clone();
    let subject = Subject {
        sign: SignKey::new(bytes(&row["signKey"])).unwrap(),
        seal: SealKey::new(bytes(&row["sealKey"])).unwrap(),
        role: Role::App,
    };
    list.append_add(&helper(), subject, bytes(&row["consent"]), &[])
        .unwrap();
    server.put_list(USER, &list);
    phone.nudge();
    phone.phase(E2eePhase::Listed).await;
    assert_eq!(phone.rig.core.e2ee().devices.len(), 2);

    list.append_remove(&helper(), subject, &[]).unwrap();
    server.put_list(USER, &list);
    server.lose("end_session", 1);
    phone.nudge();
    phone.phase(E2eePhase::Stopped(E2eeStopped::Removed)).await;
    hours().await;
    let removed = first(&server, "file.write removed");
    let deleted = first(&server, "secret.delete");
    assert!(removed < deleted, "{:?}", journal(&server));
    assert!(deleted < first(&server, "call end_session"));
    assert!(store.secret().is_none());
    // No new keys in the session that was ended.
    assert_eq!(store.keys_made(), 1);
    assert_eq!(server.count("register"), 1);
    phone.stop().await;

    // Signed in again, what was left is finished, and the device starts anew.
    let phone = Phone::start(&server, &store, SID2).await;
    phone.phase(E2eePhase::Waiting).await;
    assert!(first(&server, "file.delete") > deleted);
    assert_eq!(store.keys_made(), 2);
}

struct Captured(Mutex<Vec<String>>);

impl log::Log for Captured {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        self.0.lock().unwrap().push(record.args().to_string());
    }
    fn flush(&self) {}
}

static LOGGED: Captured = Captured(Mutex::new(Vec::new()));

/// Every line logged by any test from here on.
fn capture_log() {
    static SET: std::sync::Once = std::sync::Once::new();
    SET.call_once(|| {
        log::set_logger(&LOGGED).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    });
}

#[tokio::test(start_paused = true)]
async fn the_log_names_no_key_id_or_user() {
    capture_log();
    let server = server();
    server.refuse("register", 409, "CONFLICT");
    let store = Store::new(&server);
    store.disk().fail_files = 1;
    let phone = Phone::start(&server, &store, SID).await;
    until("the refusal", || server.count("register") >= 1).await;
    hours().await;
    let mut lines = LOGGED.0.lock().unwrap().clone();
    lines.retain(|line| line.contains("e2ee"));
    assert!(!lines.is_empty());
    let secret = store.secret().unwrap();
    let pair = secret.split(';').nth(2).unwrap();
    let device = phone.rig.core.e2ee().device_id.unwrap();
    for line in lines {
        for private in [USER, OTHER_USER, SID, SID2, pair, device.as_str()] {
            assert!(!line.contains(private), "{line}");
        }
    }
}
