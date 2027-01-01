use std::sync::Mutex;

use async_trait::async_trait;
use semaphore_e2ee::rules::Action;

use super::*;
use crate::e2ee::store::{E2eeAccountStore, ExecuteError, Opened, execute, open as open_account};

/// Both stores in memory. A write can be made to end the run: it happens or it doesn't, is not
/// reported as done either way, and nothing works after it until [`Mem::restart`].
#[derive(Default)]
struct Mem(Mutex<Inner>);

#[derive(Default, Clone)]
struct Inner {
    file: Option<String>,
    secret: Option<String>,
    writes: usize,
    /// End at the write with this number (from 1); `true` if it still happens.
    end: Option<(usize, bool)>,
    dead: bool,
    file_error: Option<StoreError>,
    secret_error: Option<StoreError>,
    write_error: Option<StoreError>,
    /// No space: the file can't be written, the secret can.
    disk_full: bool,
    /// The secret store keeps something else than it is given.
    mangle: bool,
    secret_reads: usize,
}

impl Mem {
    fn get(&self) -> Inner {
        self.0.lock().unwrap().clone()
    }

    fn set(&self, change: impl FnOnce(&mut Inner)) {
        change(&mut self.0.lock().unwrap());
    }

    fn restart(&self) {
        self.set(|inner| {
            inner.dead = false;
            inner.end = None;
            inner.writes = 0;
        });
    }

    fn write(&self, change: impl FnOnce(&mut Inner)) -> Result<(), StoreError> {
        let mut inner = self.0.lock().unwrap();
        if inner.dead {
            return Err(StoreError::Failed);
        }
        if let Some(error) = inner.write_error {
            return Err(error);
        }
        inner.writes += 1;
        if let Some((at, happens)) = inner.end
            && at == inner.writes
        {
            if happens {
                change(&mut inner);
            }
            inner.dead = true;
            return Err(StoreError::Failed);
        }
        change(&mut inner);
        Ok(())
    }
}

#[async_trait]
impl E2eeAccountStore for Mem {
    async fn read_file(&self) -> Result<Option<String>, StoreError> {
        let inner = self.get();
        match inner.file_error {
            Some(error) => Err(error),
            None if inner.dead => Err(StoreError::Failed),
            None => Ok(inner.file),
        }
    }

    async fn write_file(&self, text: String, expect_saves: Option<u64>) -> Result<(), StoreError> {
        if !self.get().dead && self.get().file.as_deref().map(saves_of) != expect_saves.map(Some) {
            return Err(StoreError::Conflict);
        }
        if self.get().disk_full {
            return Err(StoreError::Failed);
        }
        self.write(|inner| inner.file = Some(text))
    }

    async fn delete_file(&self, expect_saves: u64) -> Result<(), StoreError> {
        if !self.get().dead
            && self
                .get()
                .file
                .is_some_and(|file| saves_of(&file) != Some(expect_saves))
        {
            return Err(StoreError::Conflict);
        }
        self.write(|inner| inner.file = None)
    }

    async fn delete_damaged(&self, text: String) -> Result<(), StoreError> {
        if !self.get().dead && self.get().file.is_some_and(|file| file != text) {
            return Err(StoreError::Conflict);
        }
        self.write(|inner| inner.file = None)
    }

    async fn read_secret(&self) -> Result<Option<String>, StoreError> {
        self.set(|inner| inner.secret_reads += 1);
        let inner = self.get();
        match inner.secret_error {
            Some(error) => Err(error),
            None if inner.dead => Err(StoreError::Failed),
            None => Ok(inner.secret),
        }
    }

    async fn write_secret(&self, text: String) -> Result<(), StoreError> {
        self.write(|inner| {
            inner.secret = Some(if inner.mangle {
                format!("{text}x")
            } else {
                text
            });
        })
    }

    async fn delete_secret(&self) -> Result<(), StoreError> {
        self.write(|inner| inner.secret = None)
    }
}

fn who() -> Account {
    Account::new("chat.example.com/", "11111111-1111-1111-1111-111111111111")
}

fn pair(n: u8) -> Pair {
    Pair {
        sign: Zeroizing::new([n; 32]),
        seal: Zeroizing::new([n.wrapping_add(100); 32]),
    }
}

async fn reopen(mem: &Mem) -> Opened {
    mem.restart();
    open_account(mem, &who()).await.expect("opens")
}

async fn ready(mem: &Mem) -> Device {
    match reopen(mem).await {
        Opened::Ready(device) => *device,
        other => panic!("{other:?}"),
    }
}

/// Every opening that goes on has keys matching the file, and a secret holding nothing else.
fn check(mem: &Mem, device: &Device) {
    let keys = device.keys().expect("keys");
    assert_eq!(keys.device(), device.state.own().device);
    assert_eq!(keys.seal_mark(), device.state.own().seal);
    let secret = Secret::parse(mem.get().secret.as_deref().unwrap()).unwrap();
    assert!(secret.settled);
    assert_eq!(secret.pairs.len(), 1);
    let mut old: Vec<_> = secret.old.iter().map(OldKey::device).collect();
    let mut listed = device.old.clone();
    old.sort();
    listed.sort();
    assert_eq!(old, listed);
}

async fn first(mem: &Mem, n: u8) -> Device {
    let plan = new_keys(&who(), None, pair(n), false).unwrap();
    execute(mem, plan).await.unwrap().unwrap()
}

fn settled(n: u8) -> String {
    Secret {
        settled: true,
        pairs: vec![pair(n)],
        old: Vec::new(),
    }
    .write()
    .to_string()
}

#[tokio::test]
async fn keys_are_made_only_when_both_answered_and_both_are_empty() {
    assert!(matches!(reopen(&Mem::default()).await, Opened::Nothing));

    let good = Mem::default();
    first(&good, 1).await;
    let (file, secret) = (good.get().file, good.get().secret);
    let other = settled(9);
    let newer_file = file.as_ref().map(|f| f.replace("{\"v\":1,", "{\"v\":2,"));
    let foreign = file
        .as_ref()
        .map(|f| f.replace("chat.example.com", "other.example.com"));
    let other_seal = Secret {
        settled: true,
        pairs: vec![Pair {
            seal: pair(9).seal.clone(),
            ..pair(1)
        }],
        old: Vec::new(),
    }
    .write()
    .to_string();
    // The same account's file, saying the device was removed.
    let removed = Mem::default();
    let mut device = first(&removed, 1).await;
    device.state = apply(device.state, Event::TapSignOutDelete);
    execute(&removed, save(device)).await.unwrap();
    let removed = removed.get().file;
    // Another user's state under this account's name.
    let stranger = Account::new(who().address(), "22222222-2222-2222-2222-222222222222");
    let strange = Mem::default();
    let plan = new_keys(&stranger, None, pair(1), false).unwrap();
    execute(&strange, plan).await.unwrap();
    let strange = strange.get().file.map(|f| {
        f.replace(
            &format!("\"user\":\"{}\"", stranger.user()),
            &format!("\"user\":\"{}\"", who().user()),
        )
    });
    type Row = (
        &'static str,
        Option<String>,
        Option<String>,
        Option<StoreError>,
        Option<StoreError>,
        Stop,
    );
    let held: Vec<Row> = vec![
        (
            "no secret",
            file.clone(),
            None,
            None,
            None,
            Stop::KeysMissing,
        ),
        (
            "another pair",
            file.clone(),
            Some(other.clone()),
            None,
            None,
            Stop::KeysMissing,
        ),
        (
            "another seal key",
            file.clone(),
            Some(other_seal),
            None,
            None,
            Stop::KeysMissing,
        ),
        (
            "removed, another pair",
            removed,
            Some(other),
            None,
            None,
            Stop::KeysMissing,
        ),
        (
            "locked",
            file.clone(),
            secret.clone(),
            None,
            Some(StoreError::Locked),
            Stop::KeysUnreadable(StoreError::Locked),
        ),
        (
            "garbled",
            file.clone(),
            Some("2;s;x;old".into()),
            None,
            None,
            Stop::KeysUnreadable(StoreError::Failed),
        ),
    ];
    for (name, file, secret, file_error, secret_error, expected) in held {
        let mem = Mem::default();
        mem.set(|inner| {
            (inner.file, inner.secret) = (file, secret);
            (inner.file_error, inner.secret_error) = (file_error, secret_error);
        });
        let before = mem.get();
        match reopen(&mem).await {
            Opened::Held { why, device } => {
                assert_eq!(why, expected, "{name}");
                assert!(device.state.own().unreadable, "{name}");
                assert!(device.keys().is_none(), "{name}");
            }
            other => panic!("{name}: {other:?}"),
        }
        assert_eq!(mem.get().file, before.file, "{name}: wrote the file");
        assert_eq!(mem.get().secret, before.secret, "{name}: wrote the secret");
        assert_eq!(mem.get().writes, 0, "{name}");
    }

    let stopped: Vec<Row> = vec![
        (
            "file lost",
            None,
            secret.clone(),
            None,
            None,
            Stop::StateMissing,
        ),
        (
            "no file, locked",
            None,
            None,
            None,
            Some(StoreError::Locked),
            Stop::KeysUnreadable(StoreError::Locked),
        ),
        (
            "no file, failed",
            None,
            secret.clone(),
            None,
            Some(StoreError::Failed),
            Stop::KeysUnreadable(StoreError::Failed),
        ),
        (
            "no file, garbled",
            None,
            Some(String::new()),
            None,
            None,
            Stop::KeysUnreadable(StoreError::Failed),
        ),
        (
            "file unreadable",
            None,
            None,
            Some(StoreError::Failed),
            None,
            Stop::StateUnreadable(StoreError::Failed),
        ),
        (
            "damaged",
            Some("{".into()),
            None,
            None,
            None,
            Stop::StateDamaged,
        ),
        (
            "empty file",
            Some(String::new()),
            None,
            None,
            None,
            Stop::StateDamaged,
        ),
        (
            "another account's",
            foreign,
            secret.clone(),
            None,
            None,
            Stop::StateDamaged,
        ),
        (
            "another user's state",
            strange,
            secret.clone(),
            None,
            None,
            Stop::StateDamaged,
        ),
        (
            "newer",
            newer_file,
            secret.clone(),
            None,
            None,
            Stop::StateTooNew,
        ),
    ];
    for (name, file, secret, file_error, secret_error, expected) in stopped {
        let mem = Mem::default();
        mem.set(|inner| {
            (inner.file, inner.secret) = (file, secret);
            (inner.file_error, inner.secret_error) = (file_error, secret_error);
        });
        let before = mem.get();
        match reopen(&mem).await {
            Opened::Stopped(why) => assert_eq!(why, expected, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
        assert_eq!(mem.get().writes, 0, "{name}");
        assert_eq!(mem.get().file, before.file, "{name}");
        assert_eq!(mem.get().secret, before.secret, "{name}");
        if matches!(
            expected,
            Stop::StateDamaged | Stop::StateTooNew | Stop::StateUnreadable(_)
        ) {
            assert_eq!(mem.get().secret_reads, before.secret_reads, "{name}: asked");
        }
    }
}

#[tokio::test]
async fn readable_keys_again_are_noted() {
    let mem = Mem::default();
    let device = first(&mem, 1).await;
    let mut held = device.clone();
    held.state = apply(held.state, Event::KeysReadable { readable: false });
    execute(&mem, save(held)).await.unwrap();
    let device = ready(&mem).await;
    assert!(!device.state.own().unreadable);
    check(&mem, &device);
    assert!(!ready(&mem).await.state.own().unreadable);
    assert_eq!(mem.get().writes, 0, "noted once");
}

#[tokio::test]
async fn first_keys_stopped_after_any_write() {
    for happens in [false, true] {
        for at in 1.. {
            let mem = Mem::default();
            mem.set(|inner| inner.end = Some((at, happens)));
            let plan = new_keys(&who(), None, pair(1), false).unwrap();
            if execute(&mem, plan).await.is_ok() {
                assert_eq!(at, 4, "three writes");
                break;
            }
            match reopen(&mem).await {
                // Nothing was written.
                Opened::Nothing => assert!(at == 1 && !happens, "{at} {happens}"),
                Opened::Ready(device) => {
                    check(&mem, &device);
                    assert_eq!(device.state.own().device, pair(1).device());
                }
                other => panic!("{at} {happens}: {other:?}"),
            }
        }
    }
}

#[tokio::test]
async fn finishing_the_first_keys_stopped_after_any_write() {
    for happens in [false, true] {
        for at in 1..=2 {
            let mem = Mem::default();
            mem.set(|inner| inner.end = Some((1, true)));
            let plan = new_keys(&who(), None, pair(1), false).unwrap();
            assert!(execute(&mem, plan).await.is_err());
            mem.restart();
            mem.set(|inner| inner.end = Some((at, happens)));
            assert!(open_account(&mem, &who()).await.is_err(), "{at} {happens}");
            check(&mem, &ready(&mem).await);
        }
    }
}

#[tokio::test]
async fn new_keys_stopped_after_any_write() {
    for keep_old in [false, true] {
        for happens in [false, true] {
            for at in 1.. {
                let mem = Mem::default();
                first(&mem, 1).await;
                let replaced = new_keys(&who(), Some(&ready(&mem).await), pair(2), true).unwrap();
                execute(&mem, replaced).await.unwrap();
                let device = ready(&mem).await;
                mem.set(|inner| inner.end = Some((at, happens)));
                let plan = new_keys(&who(), Some(&device), pair(3), keep_old).unwrap();
                let done = execute(&mem, plan).await;
                let after = ready(&mem).await;
                check(&mem, &after);
                let new = after.state.own().device == pair(3).device();
                if !new {
                    assert_eq!(after.state.own().device, pair(2).device());
                }
                // The new file is the third write; the read-back is none.
                assert_eq!(new, at > 3 || (at == 3 && happens));
                let old: Vec<_> = after.old_keys().iter().map(OldKey::device).collect();
                let expected = match (new, keep_old) {
                    (false, _) => vec![pair(1).device()],
                    (true, true) => vec![pair(1).device(), pair(2).device()],
                    (true, false) => Vec::new(),
                };
                assert_eq!(old, expected, "{at} {happens} {keep_old}");
                if done.is_ok() {
                    assert_eq!(at, 5, "four writes");
                    break;
                }
            }
        }
    }
}

/// The deleting as the engine does it, from whatever an opening gives.
async fn delete(mem: &Mem, mut device: Device) -> Result<(), ExecuteError> {
    let task = |device: &Device, wanted: Action| {
        device
            .state
            .todo()
            .iter()
            .find(|task| task.action == wanted)
            .map(|task| task.id)
    };
    if let Some(id) = task(&device, Action::DeleteKeys) {
        let plan = delete_keys(device, id).map_err(|_| ExecuteError::KeysUnreadable)?;
        device = execute(mem, plan).await?.unwrap();
    }
    assert!(task(&device, Action::DeleteState).is_some());
    execute(mem, delete_state(&device)).await?;
    Ok(())
}

#[tokio::test]
async fn deleting_stopped_after_any_write() {
    for happens in [false, true] {
        for at in 1.. {
            let mem = Mem::default();
            let mut device = first(&mem, 1).await;
            device.state = apply(device.state, Event::TapSignOutDelete);
            let device = execute(&mem, save(device)).await.unwrap().unwrap();
            mem.set(|inner| {
                inner.writes = 0;
                inner.end = Some((at, happens));
            });
            if delete(&mem, device).await.is_ok() {
                assert_eq!(at, 4, "three writes");
                assert!(mem.get().file.is_none() && mem.get().secret.is_none());
                break;
            }
            match reopen(&mem).await {
                // The file went.
                Opened::Nothing => assert!(at == 3 && happens, "{at} {happens}"),
                Opened::Ready(device) => {
                    assert_eq!(device.state.own().status, Status::Removed);
                    // Gone, or still the file's.
                    match mem.get().secret {
                        Some(_) => check(&mem, &device),
                        None => assert!(device.keys().is_none()),
                    }
                    delete(&mem, *device).await.unwrap();
                    assert!(matches!(reopen(&mem).await, Opened::Nothing));
                }
                other => panic!("{at} {happens}: {other:?}"),
            }
        }
    }
}

#[tokio::test]
async fn a_secret_that_is_not_kept_stops_before_the_file() {
    let mem = Mem::default();
    mem.set(|inner| inner.mangle = true);
    let plan = new_keys(&who(), None, pair(1), false).unwrap();
    assert_eq!(
        execute(&mem, plan).await.err(),
        Some(ExecuteError::KeysUnreadable)
    );
    assert!(mem.get().file.is_none());
}

#[tokio::test]
async fn an_unsettled_secret_must_be_settled_a_settled_one_may_wait() {
    // Two pairs left by a stop: tidying that fails doesn't stop a settled account.
    let mem = Mem::default();
    first(&mem, 1).await;
    let device = ready(&mem).await;
    mem.set(|inner| inner.end = Some((1, true)));
    let plan = new_keys(&who(), Some(&device), pair(2), true).unwrap();
    assert!(execute(&mem, plan).await.is_err());
    mem.restart();
    mem.set(|inner| inner.write_error = Some(StoreError::Locked));
    assert!(matches!(
        open_account(&mem, &who()).await,
        Ok(Opened::Ready(_))
    ));
    // Stopped before the first keys were marked: it does.
    let mem = Mem::default();
    mem.set(|inner| inner.end = Some((2, true)));
    let plan = new_keys(&who(), None, pair(1), false).unwrap();
    assert!(execute(&mem, plan).await.is_err());
    mem.restart();
    mem.set(|inner| inner.write_error = Some(StoreError::Locked));
    assert_eq!(
        open_account(&mem, &who()).await.err(),
        Some(ExecuteError::Store(StoreError::Locked))
    );
}

#[tokio::test]
async fn a_file_that_changed_is_not_replaced() {
    let mem = Mem::default();
    let device = first(&mem, 1).await;
    execute(&mem, save(device.clone())).await.unwrap();
    let before = mem.get().file;
    assert_eq!(
        execute(&mem, save(device.clone())).await.err(),
        Some(ExecuteError::Store(StoreError::Conflict))
    );
    assert_eq!(
        execute(&mem, delete_state(&device)).await.err(),
        Some(ExecuteError::Store(StoreError::Conflict))
    );
    let secret = mem.get().secret;
    for plan in [
        delete_keys(device.clone(), 0).unwrap(),
        new_keys(&who(), Some(&device), pair(2), true).unwrap(),
    ] {
        assert_eq!(
            execute(&mem, plan).await.err(),
            Some(ExecuteError::Store(StoreError::Conflict))
        );
    }
    assert_eq!(mem.get().secret, secret);
    assert_eq!(mem.get().file, before);
}

#[tokio::test]
async fn keys_missing_keeps_the_old_keys_for_new_ones() {
    let mem = Mem::default();
    first(&mem, 1).await;
    let plan = new_keys(&who(), Some(&ready(&mem).await), pair(2), true).unwrap();
    execute(&mem, plan).await.unwrap();
    // The pair is another one, the old key is there.
    let mut secret = Secret::parse(&mem.get().secret.unwrap()).unwrap();
    secret.pairs = vec![pair(9)];
    mem.set(|inner| inner.secret = Some(secret.write().to_string()));
    let Opened::Held { device, .. } = reopen(&mem).await else {
        panic!("not held");
    };
    let plan = new_keys(&who(), Some(&device), pair(3), true).unwrap();
    let after = execute(&mem, plan).await.unwrap().unwrap();
    let old: Vec<_> = after.old_keys().iter().map(OldKey::device).collect();
    assert_eq!(old, [pair(1).device(), pair(9).device()]);
    check(&mem, &after);
}

fn full_secret() -> Secret {
    Secret {
        settled: true,
        pairs: vec![pair(1), pair(2)],
        old: (0..MAX_OLD)
            .map(|n| OldKey {
                device: DeviceId::new([n as u8 + 1; 16]),
                seal: Zeroizing::new([0xff; 32]),
            })
            .collect(),
    }
}

#[test]
fn the_largest_secret_fits_in_windows() {
    let text = full_secret().write();
    // Credential Manager takes 2560 bytes of UTF-16.
    assert!(text.encode_utf16().count() <= 1280);
    assert_eq!(text.encode_utf16().count(), 4 + 2 * 87 - 1 + 4 + 16 * 66);
    assert!(Secret::parse(&text).unwrap() == full_secret());
}

#[test]
fn a_secret_that_does_not_read_is_not_none() {
    let good = full_secret().write().to_string();
    let one_more = format!("{good};{}", &good[good.len() - OLD_CHARS..]);
    let three = good.replacen(";old", &format!(";{};old", &good[4..4 + PAIR_CHARS]), 1);
    for bad in [
        "",
        "1",
        "1;s",
        "1;s;old",
        "1;x;old",
        "2;s;old",
        "1;s;AAAA;old",
        &good[..good.len() - 1],
        &format!("{good};"),
        &one_more,
        &three,
    ] {
        assert!(Secret::parse(bad).is_none(), "{} chars", bad.len());
    }
    let empty_old = settled(1);
    assert!(empty_old.ends_with(";old"));
    assert!(Secret::parse(&empty_old).is_some());
}

#[tokio::test]
async fn a_seventeenth_old_key_is_refused() {
    let mem = Mem::default();
    let mut device = first(&mem, 1).await;
    for n in 2..=17 {
        let plan = new_keys(&who(), Some(&device), pair(n), true).unwrap();
        device = execute(&mem, plan).await.unwrap().unwrap();
    }
    assert_eq!(device.old_keys().len(), MAX_OLD);
    assert_eq!(
        new_keys(&who(), Some(&device), pair(18), true).err(),
        Some(Refused::TooManyOld)
    );
    assert!(new_keys(&who(), Some(&device), pair(18), false).is_ok());
}

#[tokio::test]
async fn debug_shows_no_key_value_or_file_content() {
    let mem = Mem::default();
    let mut device = first(&mem, 1).await;
    device.registered = Some(Registered {
        session: "session-mark".into(),
        device: "device-mark".into(),
        identity: "identity-mark".into(),
    });
    let replaced = new_keys(&who(), Some(&device), pair(2), true).unwrap();
    let plan_shown = format!("{replaced:?}");
    let device = execute(&mem, replaced).await.unwrap().unwrap();
    let file = mem.get().file.unwrap();
    let secret = mem.get().secret.unwrap();
    let read = read_file(&who(), Ok(Some(file.clone()))).unwrap().unwrap();
    let parsed = Secret::parse(&secret).unwrap();
    let held = open(&who(), None, Err(StoreError::Failed));
    let opening = open(&who(), Some(read), Ok(Some(secret.clone())));
    let read = read_file(&who(), Ok(Some(file.clone()))).unwrap();
    let mut shown = vec![
        plan_shown,
        format!("{:?}", pair(1)),
        format!("{:?}", parsed.old[0]),
        format!("{:?}", device),
        format!("{:?}", save(device.clone())),
        format!("{:?}", read),
        format!("{:?}", held),
        format!("{:?}", opening),
        format!("{:?}", reopen(&mem).await),
        format!(
            "{:?}",
            Registered {
                session: "session-mark".into(),
                device: "device-mark".into(),
                identity: "identity-mark".into(),
            }
        ),
        format!("{:?}", Write::Secret(Zeroizing::new(secret.clone()))),
        format!("{:?}", Write::ReadBack(Zeroizing::new(secret.clone()))),
    ];
    shown.push(format!("{:#?}", reopen(&mem).await));
    let mut not_shown = vec![
        "-mark".to_owned(),
        device.state.own().device.clone(),
        device.state.own().seal.clone(),
        device.old[0].clone(),
        secret.split(';').nth(2).unwrap()[..20].to_owned(),
        // The keys' bytes, as a derived Debug would print them.
        "1, 1, 1".to_owned(),
        "101, 101".to_owned(),
    ];
    not_shown.push(secret);
    not_shown.push(file);
    for text in &shown {
        for part in &not_shown {
            assert!(!text.contains(part.as_str()), "{text}");
        }
    }
}

#[tokio::test]
async fn new_keys_after_a_rolled_back_file_keep_every_old_key() {
    let mem = Mem::default();
    first(&mem, 1).await;
    let backup = mem.get().file;
    let plan = new_keys(&who(), Some(&ready(&mem).await), pair(2), true).unwrap();
    execute(&mem, plan).await.unwrap();
    mem.set(|inner| inner.file = backup);
    let Opened::Held { why, device } = reopen(&mem).await else {
        panic!("not held");
    };
    assert_eq!(why, Stop::KeysMissing);
    let plan = new_keys(&who(), Some(&device), pair(3), true).unwrap();
    let after = execute(&mem, plan).await.unwrap().unwrap();
    let old: Vec<_> = after.old_keys().iter().map(OldKey::device).collect();
    assert_eq!(old, [pair(1).device(), pair(2).device()]);
    check(&mem, &after);
}

#[tokio::test]
async fn no_new_keys_while_the_secret_was_not_read() {
    for error in [StoreError::Locked, StoreError::Failed] {
        let mem = Mem::default();
        first(&mem, 1).await;
        let plan = new_keys(&who(), Some(&ready(&mem).await), pair(2), true).unwrap();
        execute(&mem, plan).await.unwrap();
        mem.set(|inner| inner.secret_error = Some(error));
        let Opened::Held { device, .. } = reopen(&mem).await else {
            panic!("not held");
        };
        mem.set(|inner| inner.secret_error = None);
        for keep_old in [false, true] {
            assert_eq!(
                new_keys(&who(), Some(&device), pair(3), keep_old).err(),
                Some(Refused::SecretNotRead)
            );
        }
    }
}

#[tokio::test]
async fn first_keys_again_leave_the_stored_ones_alone() {
    let mem = Mem::default();
    // The file is written and reported failed (as a folder sync that fails does).
    mem.set(|inner| inner.end = Some((2, true)));
    let plan = new_keys(&who(), None, pair(1), false).unwrap();
    assert!(execute(&mem, plan).await.is_err());
    mem.restart();
    let before = mem.get().secret;
    let plan = new_keys(&who(), None, pair(2), false).unwrap();
    assert_eq!(
        execute(&mem, plan).await.err(),
        Some(ExecuteError::Store(StoreError::Conflict))
    );
    assert_eq!(mem.get().secret, before);
    let device = ready(&mem).await;
    assert_eq!(device.state.own().device, pair(1).device());
    check(&mem, &device);
}

#[tokio::test]
async fn first_keys_beside_a_damaged_file_leave_the_secret_alone() {
    let mem = Mem::default();
    first(&mem, 1).await;
    mem.set(|inner| inner.file = Some("{".into()));
    let before = mem.get().secret;
    let plan = new_keys(&who(), None, pair(2), false).unwrap();
    assert_eq!(
        execute(&mem, plan).await.err(),
        Some(ExecuteError::Store(StoreError::Conflict))
    );
    assert_eq!(mem.get().secret, before);
}

#[test]
fn every_account_has_its_own_secret_name() {
    let a = Account::new("https://a.example", "8443:u");
    let b = Account::new("https://a.example:8443", "u");
    assert_ne!(a.secret_key(), b.secret_key());
    assert_eq!(a.secret_key(), format!("e2ee:{}", a.file_stem()));
}

#[tokio::test]
async fn a_restored_removed_file_does_not_delete_newer_keys() {
    let mem = Mem::default();
    let mut device = first(&mem, 1).await;
    device.state = apply(device.state, Event::TapSignOutDelete);
    let device = execute(&mem, save(device)).await.unwrap().unwrap();
    let backup = mem.get().file;
    delete(&mem, device).await.unwrap();
    first(&mem, 2).await;
    mem.set(|inner| inner.file = backup);
    let Opened::Held { why, device } = reopen(&mem).await else {
        panic!("not held");
    };
    assert_eq!(why, Stop::KeysMissing);
    let secret = mem.get().secret;
    let id = device.state.todo()[0].id;
    assert_eq!(
        delete_keys((*device).clone(), id).err(),
        Some(Refused::OtherKeys)
    );
    let _ = delete(&mem, *device).await;
    assert_eq!(mem.get().secret, secret);
}

#[tokio::test]
async fn a_removed_device_with_a_second_pair_keeps_both() {
    let mem = Mem::default();
    let mut device = first(&mem, 1).await;
    device.state = apply(device.state, Event::TapSignOutDelete);
    execute(&mem, save(device)).await.unwrap();
    let mut secret = Secret::parse(&mem.get().secret.unwrap()).unwrap();
    secret.pairs.insert(0, pair(2));
    mem.set(|inner| inner.secret = Some(secret.write().to_string()));
    let Opened::Held { why, device } = reopen(&mem).await else {
        panic!("not held");
    };
    assert_eq!(why, Stop::KeysMissing);
    let id = device.state.todo()[0].id;
    assert_eq!(delete_keys(*device, id).err(), Some(Refused::OtherKeys));
}

#[tokio::test]
async fn the_marks_of_older_keys_are_read_both_ways_round() {
    /// The file as a build without the marks reads it.
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct Before {
        v: u64,
        saves: u64,
        address: String,
        user: String,
        registered: Option<Registered>,
        old: Vec<String>,
        state: String,
    }

    let mem = Mem::default();
    first(&mem, 1).await;
    // Without marks the file is the one written before there were any.
    let text = mem.get().file.unwrap();
    assert!(!text.contains("history"));
    let mut file: serde_json::Value = serde_json::from_str(&text).unwrap();
    file["history"] = serde_json::json!({ "someone": { "task": 4, "before": "ref" } });
    let marked = file.to_string();
    let _: Before = serde_json::from_str(&marked).unwrap();

    let read = read_file(&who(), Ok(Some(marked))).unwrap().unwrap();
    let secret = mem.get().secret;
    let Opening::Open(plan) = open(&who(), Some(read), Ok(secret)) else {
        panic!("it opens");
    };
    let mut device = plan.then.unwrap();
    // A mark without `missing`, and a file without `older`, are from before there were any.
    assert_eq!(
        device.history_mark("someone", 4),
        Some(("ref".into(), false))
    );
    assert_eq!(device.history_mark("someone", 5), None);
    assert_eq!(device.older_missing("someone"), None);
    // No such task is to be done, so the next write leaves the mark out.
    device.set_history_mark("other", 7, Some("ref".into()), true);
    execute(&mem, save(device)).await.unwrap();
    assert!(!mem.get().file.unwrap().contains("history"));
}

/// Changes the state in `mem`'s file.
fn edit_state(mem: &Mem, change: impl FnOnce(&mut serde_json::Value)) {
    let mut file: serde_json::Value = serde_json::from_str(&mem.get().file.unwrap()).unwrap();
    let mut state = serde_json::from_str(file["state"].as_str().unwrap()).unwrap();
    change(&mut state);
    file["state"] = state.to_string().into();
    mem.set(|inner| inner.file = Some(file.to_string()));
}

/// My list as the state holds it, with these entries.
fn with_list(state: &mut serde_json::Value, entries: &[(&str, Kind)]) {
    let entries: Vec<_> = (entries.iter().enumerate())
        .map(|(at, (device, kind))| {
            serde_json::json!({
                "hash": format!("hash{at}"), "kind": kind, "role": "app",
                "device": device, "seal": "seal", "by": "mine",
            })
        })
        .collect();
    state["people"][who().user()] = serde_json::json!({
        "lists": [{ "generation": 1, "entries": entries }],
        "restarts": 0, "claims": [], "claims_over": false, "contradicted": [], "wanted": [],
        "offered": null, "too_new": false, "met": 0,
    });
}

#[tokio::test]
async fn a_mark_keeps_whether_something_was_missing_while_its_task_is_there() {
    let mem = Mem::default();
    first(&mem, 1).await;
    edit_state(&mem, |state| {
        state["todo"] = serde_json::json!([
            { "id": 4, "do": { "type": "seal_history", "device": "one" } },
            { "id": 5, "do": { "type": "seal_history", "device": "two" } },
        ]);
    });
    let mut device = ready(&mem).await;
    device.set_history_mark("one", 4, Some("a".into()), true);
    device.set_history_mark("two", 5, Some("b".into()), false);
    execute(&mem, save(device)).await.unwrap();
    // One that says nothing is missing is written as before there was anything to say.
    assert_eq!(mem.get().file.unwrap().matches("\"missing\"").count(), 1);

    let mut device = ready(&mem).await;
    assert_eq!(device.history_mark("one", 4), Some(("a".into(), true)));
    assert_eq!(device.history_mark("one", 5), None);
    assert_eq!(device.history_mark("two", 5), Some(("b".into(), false)));
    device.set_history_mark("one", 4, None, true);
    execute(&mem, save(device)).await.unwrap();
    let device = ready(&mem).await;
    assert_eq!(device.history_mark("one", 4), None);
    assert_eq!(device.history_mark("two", 5), Some(("b".into(), false)));
}

#[tokio::test]
async fn what_older_keys_came_to_is_kept_while_the_device_is_on_the_list() {
    let mem = Mem::default();
    first(&mem, 1).await;
    edit_state(&mem, |state| {
        with_list(
            state,
            &[
                ("mine", Kind::First),
                ("one", Kind::Add),
                ("two", Kind::Add),
            ],
        );
    });
    let mut device = ready(&mem).await;
    assert!(!mem.get().file.unwrap().contains("\"older\""));
    for (to, missing) in [("one", true), ("two", false), ("stranger", true)] {
        assert_eq!(device.older_missing(to), None, "{to}");
        device.set_older_missing(to, missing);
        assert_eq!(device.older_missing(to), Some(missing), "{to}");
    }
    execute(&mem, save(device)).await.unwrap();
    let mut device = ready(&mem).await;
    assert_eq!(device.older_missing("one"), Some(true));
    assert_eq!(device.older_missing("two"), Some(false));
    assert_eq!(device.older_missing("stranger"), None, "never on the list");
    // A later sending has the last word.
    device.set_older_missing("one", false);
    device.set_older_missing("two", true);
    execute(&mem, save(device)).await.unwrap();

    edit_state(&mem, |state| {
        with_list(
            state,
            &[
                ("mine", Kind::First),
                ("one", Kind::Add),
                ("two", Kind::Add),
                ("one", Kind::NewSealKey),
                ("two", Kind::Remove),
            ],
        );
    });
    let device = ready(&mem).await;
    execute(&mem, save(device)).await.unwrap();
    let device = ready(&mem).await;
    assert_eq!(device.older_missing("one"), Some(false));
    assert_eq!(device.older_missing("two"), None, "removed");

    // Without the field the file reads as before there was one.
    let mut file: serde_json::Value = serde_json::from_str(&mem.get().file.unwrap()).unwrap();
    assert!(file.as_object_mut().unwrap().remove("older").is_some());
    mem.set(|inner| inner.file = Some(file.to_string()));
    assert_eq!(ready(&mem).await.older_missing("one"), None);
}

/// Reads both stores and plans "Set up again" as a tap would.
fn again(mem: &Mem, n: u8, delete_keys: bool) -> Result<Plan, NotSetUp> {
    let inner = mem.get();
    let secret = inner.secret_error.map_or(Ok(inner.secret), Err);
    set_up_again(&who(), inner.file, secret, pair(n), delete_keys)
}

/// The device ids of every pair the secret holds.
fn held(mem: &Mem) -> Vec<String> {
    let Some(text) = mem.get().secret else {
        return Vec::new();
    };
    let secret = Secret::parse(&text).unwrap();
    let pairs = secret.pairs.iter().map(Pair::device);
    let old = secret.old.iter().map(OldKey::device);
    pairs.chain(old).collect()
}

/// Stops after each write of a set-up-again in turn, with the write done or not. After each the
/// account opens to a state that takes the button again or needs nothing, and in the end every
/// key that could be read is still there.
async fn set_up_stopped_after_any_write(damaged: Option<&str>, lost: fn(&mut Inner), keep: bool) {
    for at in 1..=6 {
        for happens in [false, true] {
            let mem = Mem::default();
            let before = first(&mem, 1).await.state.own().device.clone();
            mem.set(lost);
            if let Some(text) = damaged {
                mem.set(|inner| inner.file = Some(text.into()));
            }
            mem.restart();
            let plan = again(&mem, 2, false).expect("offered");
            mem.set(|inner| inner.end = Some((at, happens)));
            let _ = execute(&mem, plan).await;
            mem.restart();
            let opened = open_account(&mem, &who()).await;
            if !matches!(opened, Ok(Opened::Ready(_) | Opened::Nothing)) {
                let plan = again(&mem, 3, false).expect("the button is still there");
                execute(&mem, plan).await.unwrap();
            }
            // First keys, where nothing was left to keep.
            if matches!(reopen(&mem).await, Opened::Nothing) {
                first(&mem, 4).await;
            }
            let device = ready(&mem).await;
            assert_ne!(device.state.own().device, before, "{at} {happens}");
            if keep {
                assert!(held(&mem).contains(&before), "{at} {happens}");
                assert!(device.old_ids().contains(&before), "{at} {happens}");
                assert!(device.reseal_old(), "{at} {happens}");
            }
        }
    }
}

#[tokio::test]
async fn setting_up_again_without_a_file_stopped_after_any_write() {
    set_up_stopped_after_any_write(None, |inner| inner.file = None, true).await;
}

#[tokio::test]
async fn setting_up_again_beside_a_damaged_file_stopped_after_any_write() {
    set_up_stopped_after_any_write(Some("{"), |_| {}, true).await;
}

#[tokio::test]
async fn setting_up_again_with_the_keys_gone_stopped_after_any_write() {
    set_up_stopped_after_any_write(None, |inner| inner.secret = None, false).await;
}

#[tokio::test]
async fn only_a_secret_that_never_reads_is_deleted_and_only_when_asked() {
    for (secret, error, deletes) in [
        (Some("1;nothing"), None, true),
        (None, Some(StoreError::Failed), true),
        (None, Some(StoreError::Locked), false),
        (Some("2;later"), None, false),
    ] {
        let mem = Mem::default();
        first(&mem, 1).await;
        mem.set(|inner| {
            inner.secret = secret.map(str::to_owned).or(inner.secret.take());
            inner.secret_error = error;
        });
        assert_eq!(again(&mem, 2, false).err(), Some(NotSetUp::Failed));
        match again(&mem, 2, true) {
            Ok(plan) => {
                assert!(deletes, "{secret:?} {error:?}");
                let last = &plan.steps.last().unwrap().write;
                assert!(matches!(last, Write::DeleteSecret));
                assert!(plan.then.is_none());
            }
            Err(_) => assert!(!deletes, "{secret:?} {error:?}"),
        }
    }
}

#[tokio::test]
async fn a_damaged_file_stays_while_the_secret_says_nothing() {
    for (secret, error) in [(None, Some(StoreError::Locked)), (Some("2;later"), None)] {
        let mem = Mem::default();
        first(&mem, 1).await;
        mem.set(|inner| {
            inner.file = Some("{".into());
            inner.secret = secret.map(str::to_owned);
            inner.secret_error = error;
        });
        assert_eq!(again(&mem, 2, true).err(), Some(NotSetUp::Failed));
    }
}

#[tokio::test]
async fn a_damaged_file_that_changed_is_not_deleted() {
    let mem = Mem::default();
    first(&mem, 1).await;
    mem.set(|inner| inner.file = Some("{".into()));
    let plan = again(&mem, 2, false).unwrap();
    mem.set(|inner| inner.file = Some("{{".into()));
    assert!(execute(&mem, plan).await.is_err());
    assert_eq!(mem.get().file.as_deref(), Some("{{"));
}

#[tokio::test]
async fn an_account_that_opens_by_itself_is_not_set_up_again() {
    let mem = Mem::default();
    assert_eq!(again(&mem, 2, true).err(), Some(NotSetUp::Stale));
    first(&mem, 1).await;
    assert_eq!(again(&mem, 2, true).err(), Some(NotSetUp::Stale));
}

#[tokio::test]
async fn setting_up_again_drops_no_old_key_to_make_room() {
    let mem = Mem::default();
    mem.set(|inner| inner.secret = Some(full_secret().write().to_string()));
    assert_eq!(again(&mem, 2, false).err(), Some(NotSetUp::Failed));
}

#[tokio::test]
async fn new_keys_that_keep_old_ones_mark_their_messages_to_be_moved() {
    let mem = Mem::default();
    let device = first(&mem, 1).await;
    assert!(!device.reseal_old());
    let plan = new_keys(&who(), Some(&device), pair(2), true).unwrap();
    assert!(plan.then.as_ref().unwrap().reseal_old());
    execute(&mem, plan).await.unwrap();
    assert!(ready(&mem).await.reseal_old());
}

#[tokio::test]
async fn a_damaged_file_goes_alone_where_the_secret_fails_for_good() {
    let mem = Mem::default();
    first(&mem, 1).await;
    let secret = mem.get().secret;
    mem.set(|inner| {
        inner.file = Some("{".into());
        inner.secret_error = Some(StoreError::Failed);
    });
    let plan = again(&mem, 2, false).unwrap();
    assert!(
        matches!(plan.steps[..], [Step { write: Write::DeleteDamaged(ref text), .. }] if text == "{")
    );
    execute(&mem, plan).await.unwrap();
    assert_eq!((mem.get().file, mem.get().secret), (None, secret));
}

/// A device whose keys are gone, with its file.
async fn keys_gone() -> Mem {
    let mem = Mem::default();
    first(&mem, 1).await;
    mem.set(|inner| inner.secret = None);
    mem
}

#[tokio::test]
async fn a_full_disk_tapped_again_and_again_leaves_no_more_old_keys() {
    let mem = keys_gone().await;
    mem.set(|inner| inner.disk_full = true);
    for n in 2..22 {
        let plan = again(&mem, n, false).expect("offered");
        assert!(execute(&mem, plan).await.is_err());
        assert_eq!(held(&mem), Vec::<String>::new(), "{n}");
    }
    mem.set(|inner| inner.disk_full = false);
    execute(&mem, again(&mem, 30, false).unwrap())
        .await
        .unwrap();
    let device = ready(&mem).await;
    check(&mem, &device);
    assert!(device.old_ids().is_empty());
}

#[tokio::test]
async fn stops_twice_in_a_row_leave_at_most_one_old_key_each() {
    for (first_at, first_happens) in (1..=4).flat_map(|at| [(at, false), (at, true)]) {
        for (at, happens) in (1..=4).flat_map(|at| [(at, false), (at, true)]) {
            let mem = keys_gone().await;
            for (n, end) in [(2, (first_at, first_happens)), (3, (at, happens))] {
                mem.restart();
                // The account may open by itself after the first.
                let Ok(plan) = again(&mem, n, false) else {
                    continue;
                };
                mem.set(|inner| inner.end = Some(end));
                let _ = execute(&mem, plan).await;
            }
            mem.restart();
            if let Ok(plan) = again(&mem, 4, false) {
                execute(&mem, plan).await.unwrap();
            }
            let device = ready(&mem).await;
            check(&mem, &device);
            let left = device.old_ids().len();
            // A pair is left only where its secret was written and its file was not.
            let pairs = [(first_at, first_happens), (at, happens)]
                .into_iter()
                .filter(|&(at, happens)| at == 3 || (at == 2 && happens))
                .count();
            assert!(
                left <= pairs,
                "{first_at} {first_happens} {at} {happens}: {left}"
            );
        }
    }
}

#[tokio::test]
async fn new_keys_still_say_that_some_of_my_older_messages_are_missing() {
    let mem = Mem::default();
    let mut device = first(&mem, 1).await;
    device.set_own_older(true);
    execute(&mem, save(device)).await.unwrap();
    let plan = new_keys(&who(), Some(&ready(&mem).await), pair(2), true).unwrap();
    execute(&mem, plan).await.unwrap();
    assert!(ready(&mem).await.own_older_missing());
}
