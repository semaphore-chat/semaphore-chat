use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use semaphore_core::e2ee::account::{Pair, Write, new_keys};
use semaphore_core::e2ee::store::{Opened, execute, open};
use semaphore_core::platform::SecretStore;
use tokio::time::timeout;

use super::*;

/// A secret store whose saves can fail, or wait until let go.
#[derive(Default)]
struct Fake {
    entries: Mutex<HashMap<String, String>>,
    /// Every save asked for, stored or not.
    saves: Mutex<Vec<String>>,
    failing: Mutex<Option<CoreError>>,
    gate: Mutex<Option<mpsc::Receiver<()>>>,
}

impl SecretStore for Fake {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(lock(&self.entries).get(&key).cloned())
    }

    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        lock(&self.saves).push(key.clone());
        let gate = lock(&self.gate).take();
        if let Some(gate) = gate {
            let _ = gate.recv_timeout(Duration::from_secs(30));
        }
        if let Some(error) = lock(&self.failing).clone() {
            return Err(error);
        }
        lock(&self.entries).insert(key, value);
        Ok(())
    }

    fn delete(&self, key: String) -> Result<(), CoreError> {
        lock(&self.entries).remove(&key);
        Ok(())
    }
}

/// A folder of this test's own, removed when it ends.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "semaphore-e2ee-store-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup() -> (Folder, Arc<Fake>, DeviceStore, Secrets) {
    let folder = Folder::new();
    let fake = Arc::new(Fake::default());
    // A retry, were there one, would come at once.
    let secrets = Secrets::start(fake.clone(), None, Duration::from_millis(1));
    let store = DeviceStore::new(&folder.0, secrets.clone());
    (folder, fake, store, secrets)
}

fn who(user: &str) -> Account {
    Account::new("https://chat.example.com", user)
}

async fn make_keys(store: &DeviceStore, who: &Account) -> String {
    let account = store.open(who).await.unwrap();
    let plan = new_keys(who, None, Pair::random().unwrap(), false).unwrap();
    let device = execute(account.as_ref(), plan).await.unwrap().unwrap();
    device.state.own().device.clone()
}

async fn device_of(store: &DeviceStore, who: &Account) -> String {
    let account = store.open(who).await.unwrap();
    match open(account.as_ref(), who).await.unwrap() {
        Opened::Ready(device) => device.keys().unwrap().device(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn two_accounts_of_one_server_keep_their_own_keys() {
    let (folder, _, store, _) = setup();
    let (a, b) = (who("a"), who("b"));
    let first = make_keys(&store, &a).await;
    let second = make_keys(&store, &b).await;
    assert_ne!(first, second);
    assert_eq!(device_of(&store, &a).await, first);
    assert_eq!(device_of(&store, &b).await, second);
    assert!(store.read_file(&a).await.unwrap().is_some());
    assert!(store.read_secret(&a).await.unwrap().is_some());
    let mut names: Vec<_> = std::fs::read_dir(folder.0.join(STATE_FOLDER))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut expected = [&a, &b]
        .map(|who| {
            [
                format!("{}.json", who.file_stem()),
                format!("{}.lock", who.file_stem()),
            ]
        })
        .concat();
    expected.sort();
    assert_eq!(names, expected, "no temporary file left");
    assert_eq!(a.file_stem().len(), 32);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: PathBuf| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(folder.0.join(STATE_FOLDER)), 0o700);
        assert_eq!(mode(store.path(&a, "json")), 0o600);
    }
}

#[tokio::test]
async fn a_second_opener_waits_for_the_first_to_be_dropped() {
    let (_folder, _, store, _) = setup();
    let who = who("a");
    let first = store.open(&who).await.unwrap();
    assert_eq!(store.open(&who).await.err(), Some(StoreError::OtherRun));
    // Reading needs no lock.
    assert_eq!(store.read_file(&who).await, Ok(None));
    assert_eq!(store.read_secret(&who).await, Ok(None));
    drop(first);
    assert!(store.open(&who).await.is_ok());
}

#[tokio::test]
async fn a_lock_held_by_another_run_is_seen() {
    let (folder, _, store, _) = setup();
    let who = who("a");
    create_folder(&folder.0.join(STATE_FOLDER)).unwrap();
    // As another process would hold it: a handle that is not in this one's set.
    let other = options()
        .create(true)
        .truncate(false)
        .open(store.path(&who, "lock"))
        .unwrap();
    other.try_lock().unwrap();
    assert_eq!(store.open(&who).await.err(), Some(StoreError::OtherRun));
    drop(other);
    assert!(store.open(&who).await.is_ok());
}

#[tokio::test]
async fn the_lock_lives_until_the_last_write_is_done() {
    let (_folder, fake, store, _) = setup();
    let who = who("a");
    let account = store.open(&who).await.unwrap();
    let (go, gate) = mpsc::channel();
    *lock(&fake.gate) = Some(gate);
    // Given up on while the store sits at its prompt, then signed out: the account is dropped.
    let waited = timeout(
        Duration::from_millis(100),
        account.write_secret("value".into()),
    )
    .await;
    assert!(waited.is_err());
    drop(account);
    assert_eq!(store.open(&who).await.err(), Some(StoreError::OtherRun));
    go.send(()).unwrap();
    // Queued behind that write.
    let stored = timeout(Duration::from_secs(30), store.read_secret(&who))
        .await
        .unwrap();
    assert_eq!(stored, Ok(Some("value".into())));
    assert!(store.open(&who).await.is_ok());
}

#[tokio::test]
async fn a_failed_secret_save_is_not_tried_again() {
    for (error, expected) in [
        (
            CoreError::Failed {
                message: "x".into(),
            },
            StoreError::Failed,
        ),
        (
            CoreError::Unavailable { what: "x".into() },
            StoreError::Locked,
        ),
    ] {
        let (_folder, fake, store, secrets) = setup();
        let who = who("a");
        let account = store.open(&who).await.unwrap();
        *lock(&fake.failing) = Some(error);
        assert_eq!(account.write_secret("value".into()).await, Err(expected));
        *lock(&fake.failing) = None;
        // Another save working, a flush and time are what bring back a sign-in's failed save.
        account.delete_secret().await.unwrap();
        secrets.forget("https://chat.example.com", Duration::from_secs(5));
        let other = store
            .open(&Account::new("https://other.example", "a"))
            .await;
        other.unwrap().write_secret("other".into()).await.unwrap();
        assert!(secrets.flushed());
        assert_eq!(account.read_secret().await, Ok(None));
        let asked = lock(&fake.saves)
            .iter()
            .filter(|key| **key == who.secret_key())
            .count();
        assert_eq!(asked, 1);
    }
}

#[tokio::test]
async fn removing_a_server_keeps_its_keys() {
    let (_folder, fake, store, secrets) = setup();
    let who = who("a");
    let device = make_keys(&store, &who).await;
    assert!(secrets.forget("https://chat.example.com", Duration::from_secs(5)));
    assert!(lock(&fake.entries).contains_key(&who.secret_key()));
    assert_eq!(device_of(&store, &who).await, device);
}

#[tokio::test]
async fn a_file_changed_by_another_is_a_conflict() {
    let (_folder, _, store, _) = setup();
    let who = who("a");
    make_keys(&store, &who).await;
    let account = store.open(&who).await.unwrap();
    let stored = account.read_file().await.unwrap().unwrap();
    let saves = saves_of(&stored).unwrap();
    for wrong in [None, Some(saves + 1), Some(saves - 1)] {
        assert_eq!(
            account.write_file("{}".into(), wrong).await,
            Err(StoreError::Conflict)
        );
    }
    assert_eq!(
        account.delete_file(saves + 1).await,
        Err(StoreError::Conflict)
    );
    assert_eq!(account.read_file().await, Ok(Some(stored)));
    account.delete_file(saves).await.unwrap();
    assert_eq!(account.read_file().await, Ok(None));
    assert_eq!(
        account.write_file("{}".into(), Some(saves)).await,
        Err(StoreError::Conflict)
    );
    std::fs::write(store.path(&who, "json"), [0xff, 0xfe]).unwrap();
    assert_eq!(account.read_file().await, Ok(Some(String::new())));
}

/// A file write on a slow disk, under way until the sender is used; its caller has stopped
/// waiting.
async fn slow_write(account: &AccountStore, text: String) -> mpsc::Sender<()> {
    let (go, gate) = mpsc::channel();
    let write = account.on_file(move |path| {
        let _ = gate.recv_timeout(Duration::from_secs(30));
        replace(path, &text)
    });
    assert!(timeout(Duration::from_millis(100), write).await.is_err());
    go
}

async fn account_of(store: &DeviceStore, who: &Account) -> AccountStore {
    create_folder(&store.folder).unwrap();
    AccountStore {
        file: store.path(who, "json"),
        key: who.secret_key(),
        secrets: store.secrets.clone(),
        held: Arc::new(Held::take(store.path(who, "lock")).unwrap()),
    }
}

#[tokio::test]
async fn an_opening_waits_for_a_file_write_under_way() {
    let (_folder, _, store, _) = setup();
    let who = who("a");
    make_keys(&store, &who).await;
    let account = account_of(&store, &who).await;
    let Opened::Ready(device) = open(&account, &who).await.unwrap() else {
        panic!("not ready");
    };
    let plan = new_keys(&who, Some(&device), Pair::random().unwrap(), true).unwrap();
    let new = plan.then.as_ref().unwrap().state.own().device.clone();
    // As far as the file write, which is slow.
    let mut secret = None;
    let mut file = None;
    for step in plan.steps {
        match step.write {
            Write::Secret(text) if secret.is_none() => secret = Some(text.to_string()),
            Write::File { text, .. } => file = Some(text),
            _ => {}
        }
    }
    account.write_secret(secret.unwrap()).await.unwrap();
    let go = slow_write(&account, file.unwrap()).await;
    let mut opening = std::pin::pin!(open(&account, &who));
    assert!(
        timeout(Duration::from_millis(300), &mut opening)
            .await
            .is_err(),
        "read past the write"
    );
    go.send(()).unwrap();
    let Opened::Ready(device) = timeout(Duration::from_secs(30), opening)
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("not ready");
    };
    assert_eq!(device.keys().unwrap().device(), new);
}

#[tokio::test]
async fn the_lock_lives_until_a_file_write_is_done() {
    let (_folder, _, store, _) = setup();
    let who = who("a");
    let account = account_of(&store, &who).await;
    let go = slow_write(&account, "{}".into()).await;
    drop(account);
    assert_eq!(store.open(&who).await.err(), Some(StoreError::OtherRun));
    go.send(()).unwrap();
    timeout(Duration::from_secs(30), async {
        while store.open(&who).await.is_err() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(store.read_file(&who).await, Ok(Some("{}".into())));
}

#[test]
fn only_a_single_process_goes_on_without_file_locks() {
    let unsupported = io::Error::from(io::ErrorKind::Unsupported);
    assert!(without_file_locks(&unsupported, true));
    assert!(!without_file_locks(&unsupported, false));
    let other = io::Error::from(io::ErrorKind::PermissionDenied);
    assert!(!without_file_locks(&other, true));
}

#[tokio::test]
async fn an_opening_removes_what_a_stopped_write_left() {
    let (folder, _, store, _) = setup();
    let (a, b) = (who("a"), who("b"));
    make_keys(&store, &a).await;
    let folder = folder.0.join(STATE_FOLDER);
    let left = folder.join(format!("{}.json.tmp-1-0", a.file_stem()));
    let another = folder.join(format!("{}.json.tmp-1-0", b.file_stem()));
    std::fs::write(&left, "old").unwrap();
    std::fs::write(&another, "old").unwrap();
    let account = store.open(&a).await.unwrap();
    assert!(!left.exists());
    assert!(another.exists(), "another account's");
    assert!(account.read_file().await.unwrap().is_some());
}

#[tokio::test]
async fn a_damaged_file_is_deleted_only_as_it_was_read() {
    let (_folder, _fake, store, _secrets) = setup();
    let account = account_of(&store, &who("u1")).await;
    account.write_file("{".into(), None).await.unwrap();
    let changed = account.delete_damaged("{{".into()).await;
    assert_eq!(changed, Err(StoreError::Conflict));
    assert_eq!(account.read_file().await.unwrap().as_deref(), Some("{"));
    account.delete_damaged("{".into()).await.unwrap();
    assert_eq!(account.read_file().await.unwrap(), None);
    account.delete_damaged("{".into()).await.unwrap();
}
