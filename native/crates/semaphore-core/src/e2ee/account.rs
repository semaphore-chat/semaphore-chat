//! What is stored for one account, what an opening does with it, and the order of every change.
//! Nothing here reads or writes: it takes what was read and says what to write ([`Plan`]).
//!
//! **The secret**, ASCII: `1;<flag>;<pair>[;<pair>];old[;<old>…]`
//! - `flag`: `n` while no file was written for the first pair, `s` from then on.
//! - `pair`: base64url of the sign seed and the seal secret (86 characters). Newest first, two
//!   at most.
//! - `old`: a device id (22 characters) and its seal secret (43), for reading only, 16 at most.
//!
//! **The file**: JSON with the number of its saves, the account, the registration, the ids of the
//! old keys and the rules' state as text.
//!
//! **The order.** New keys and deleting keys first compare the file's number, so that nothing is
//! changed for a file that is another one. New keys then: the secret with the new pair beside the
//! file's (1), read back (2), the file naming the new device (3), the secret without what the file
//! no longer names (4). Deleting: the secret, the file saying so, and at the end the file itself.
//! After a stop anywhere the file's keys are still there, or the deleting is done again.
//!
//! An older file for the same device opens as it is.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;

use semaphore_e2ee::rules::{Action, Answer, Event, LoadError, State, Status};
use semaphore_e2ee::{DeviceId, Kind, SealSecret, SigningKey, base64url, from_base64url};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::store::{Account, StoreError};

const SECRET_VERSION: &str = "1";
const FILE_VERSION: u64 = 1;
/// The most old keys kept. More is refused: none is ever dropped to make room.
pub const MAX_OLD: usize = 16;
const PAIR_CHARS: usize = 86;
const DEVICE_CHARS: usize = 22;
const OLD_CHARS: usize = DEVICE_CHARS + 43;

fn bytes<const N: usize>(text: &str) -> Option<Zeroizing<[u8; N]>> {
    let decoded = from_base64url(text)?;
    let mut out = Zeroizing::new([0; N]);
    if decoded.len() != N {
        return None;
    }
    out.copy_from_slice(&decoded);
    Some(out)
}

/// An id or key as the state writes it.
fn mark<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => unreachable!("ids and keys are written as strings"),
    }
}

/// One device's private keys.
#[derive(Clone, PartialEq, Eq)]
pub struct Pair {
    sign: Zeroizing<[u8; 32]>,
    seal: Zeroizing<[u8; 32]>,
}

impl Pair {
    /// New keys from the operating system's random source.
    pub fn random() -> Result<Self, getrandom::Error> {
        let mut sign = Zeroizing::new([0; 32]);
        let mut seal = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *sign)?;
        getrandom::fill(&mut *seal)?;
        Ok(Self { sign, seal })
    }

    pub fn signing_key(&self) -> SigningKey {
        SigningKey::from_seed(&self.sign)
    }

    pub fn seal_secret(&self) -> SealSecret {
        SealSecret::from_bytes(&self.seal)
    }

    /// The device id, as the state writes it.
    pub fn device(&self) -> String {
        mark(&self.signing_key().id())
    }

    /// The public seal key, as the state writes it.
    pub fn seal_mark(&self) -> String {
        base64url(self.seal_secret().public().as_bytes())
    }

    fn write(&self, out: &mut String) {
        let mut both = Zeroizing::new([0; 64]);
        both[..32].copy_from_slice(&*self.sign);
        both[32..].copy_from_slice(&*self.seal);
        out.push_str(&Zeroizing::new(base64url(&*both)));
    }

    fn read(text: &str) -> Option<Self> {
        if text.len() != PAIR_CHARS {
            return None;
        }
        let both = bytes::<64>(text)?;
        let mut sign = Zeroizing::new([0; 32]);
        let mut seal = Zeroizing::new([0; 32]);
        sign.copy_from_slice(&both[..32]);
        seal.copy_from_slice(&both[32..]);
        Some(Self { sign, seal })
    }
}

impl fmt::Debug for Pair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Pair(..)")
    }
}

/// An earlier device's seal key, kept to read what was sealed to it.
#[derive(Clone, PartialEq, Eq)]
pub struct OldKey {
    device: DeviceId,
    seal: Zeroizing<[u8; 32]>,
}

impl OldKey {
    pub fn device(&self) -> String {
        mark(&self.device)
    }

    pub fn seal_secret(&self) -> SealSecret {
        SealSecret::from_bytes(&self.seal)
    }
}

impl fmt::Debug for OldKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OldKey(..)")
    }
}

/// The entry in the secret store.
#[derive(Clone, PartialEq, Eq)]
struct Secret {
    /// A file has been written for these keys.
    settled: bool,
    pairs: Vec<Pair>,
    old: Vec<OldKey>,
}

impl Secret {
    fn write(&self) -> Zeroizing<String> {
        // Never grown: growing would leave copies behind.
        let mut out = Zeroizing::new(String::with_capacity(1280));
        out.push_str(SECRET_VERSION);
        out.push_str(if self.settled { ";s" } else { ";n" });
        for pair in &self.pairs {
            out.push(';');
            pair.write(&mut out);
        }
        out.push_str(";old");
        for old in &self.old {
            out.push(';');
            out.push_str(&base64url(old.device.as_bytes()));
            out.push_str(&Zeroizing::new(base64url(&*old.seal)));
        }
        out
    }

    /// `None` for a version or a value this build doesn't read. That is not the same as none.
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(';');
        if parts.next()? != SECRET_VERSION {
            return None;
        }
        let settled = match parts.next()? {
            "s" => true,
            "n" => false,
            _ => return None,
        };
        let mut pairs = Vec::new();
        loop {
            match parts.next()? {
                "old" => break,
                pair if pairs.len() < 2 => pairs.push(Pair::read(pair)?),
                _ => return None,
            }
        }
        let mut old = Vec::new();
        for part in parts {
            if old.len() == MAX_OLD || part.len() != OLD_CHARS || !part.is_ascii() {
                return None;
            }
            let (device, seal) = part.split_at(DEVICE_CHARS);
            old.push(OldKey {
                device: DeviceId::new(*bytes::<16>(device)?),
                seal: bytes::<32>(seal)?,
            });
        }
        (!pairs.is_empty()).then_some(Self {
            settled,
            pairs,
            old,
        })
    }

    /// The pair of the device a state names.
    fn pair_of(&self, state: &State) -> Option<&Pair> {
        let own = state.own();
        self.pairs
            .iter()
            .find(|pair| pair.device() == own.device && pair.seal_mark() == own.seal)
    }

    /// Only what a file with this device and these old ids names.
    fn pruned(&self, state: &State, old: &[String]) -> Self {
        Self {
            settled: true,
            pairs: self.pair_of(state).cloned().into_iter().collect(),
            old: self
                .old
                .iter()
                .filter(|key| old.contains(&key.device()))
                .cloned()
                .collect(),
        }
    }
}

/// The session the server knows this device's keys for.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registered {
    pub session: String,
    pub device: String,
    pub identity: String,
}

impl fmt::Debug for Registered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Registered(..)")
    }
}

#[derive(Serialize, Deserialize)]
struct FileText {
    v: u64,
    saves: u64,
    address: String,
    user: String,
    registered: Option<Registered>,
    old: Vec<String>,
    state: String,
    /// How far older keys got, by the device they go to. A build without this field drops it,
    /// and starts again from the newest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    history: BTreeMap<String, HistoryMark>,
    /// Where older keys were sent to the end from here: whether some could not be, by the
    /// device they went to. Kept while that device is on my list.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    older: BTreeMap<String, bool>,
    /// "Later" was said to the offer of a recovery key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    recovery_later: bool,
    /// Older messages are still to be sealed to this device itself with the recovery key, whose
    /// entry has this device id. The key is not stored: it has to be typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reseal: Option<String>,
    /// Older messages are still to be moved from the keys this device keeps from earlier to
    /// its new ones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reseal_old: bool,
    /// The person closed what is said once this device's older messages are back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    older_seen: bool,
}

/// Where the last page of one task's keys ended.
#[derive(Clone, Serialize, Deserialize)]
struct HistoryMark {
    task: u64,
    before: String,
    /// Some key up to here could not be passed on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    missing: bool,
}

/// The number of saves a stored file says it has, for [`StoreError::Conflict`].
pub fn saves_of(text: &str) -> Option<u64> {
    #[derive(Deserialize)]
    struct Saves {
        saves: u64,
    }
    serde_json::from_str::<Saves>(text)
        .ok()
        .map(|file| file.saves)
}

/// Everything one account has on this device, as last stored.
#[derive(Clone)]
pub struct Device {
    who: Account,
    /// The rules' state. Change it, then [`save`].
    pub state: State,
    pub registered: Option<Registered>,
    /// The stored file's number; `None` before there is one.
    saves: Option<u64>,
    old: Vec<String>,
    history: BTreeMap<String, HistoryMark>,
    older: BTreeMap<String, bool>,
    recovery_later: bool,
    reseal: Option<String>,
    reseal_old: bool,
    older_seen: bool,
    /// The secret store answered with something this build reads, or with nothing.
    secret_read: bool,
    secret: Option<Secret>,
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Device(..)")
    }
}

impl Device {
    /// A device with no file yet, for `pair`, keeping the earlier keys `old`.
    fn first(who: &Account, pair: &Pair, old: Vec<String>) -> Self {
        Self {
            who: who.clone(),
            state: State::new(who.user().to_owned(), pair.device(), pair.seal_mark()),
            registered: None,
            saves: None,
            reseal_old: !old.is_empty(),
            old,
            history: BTreeMap::new(),
            older: BTreeMap::new(),
            recovery_later: false,
            reseal: None,
            older_seen: false,
            secret_read: true,
            secret: None,
        }
    }

    pub fn account(&self) -> &Account {
        &self.who
    }

    /// The private keys of the device the state names; `None` when they are deleted or can't be
    /// had.
    pub fn keys(&self) -> Option<&Pair> {
        self.secret.as_ref()?.pair_of(&self.state)
    }

    /// Applies `event` to the state in memory. Nothing is stored until [`save`] is carried out.
    pub fn apply(&mut self, event: Event) -> Answer {
        match self
            .state
            .clone()
            .apply(event)
            .save(|_, _, _| Ok::<_, Infallible>(()))
        {
            Ok((state, answer)) => {
                self.state = state;
                answer
            }
            Err((_, never)) => match never {},
        }
    }

    /// The key ref the task `task`, which sends older keys to `target`, goes on after, and
    /// whether some key up to there could not be passed on.
    pub(crate) fn history_mark(&self, target: &str, task: u64) -> Option<(String, bool)> {
        let mark = self.history.get(target).filter(|mark| mark.task == task)?;
        Some((mark.before.clone(), mark.missing))
    }

    /// Nothing is stored until [`save`] is carried out.
    pub(crate) fn set_history_mark(
        &mut self,
        target: &str,
        task: u64,
        before: Option<String>,
        missing: bool,
    ) {
        match before {
            Some(before) => {
                let mark = HistoryMark {
                    task,
                    before,
                    missing,
                };
                self.history.insert(target.to_owned(), mark);
            }
            None => {
                self.history.remove(target);
            }
        }
    }

    /// Whether the last sending of older keys to `target` that ended here left some out; `None`
    /// if none ended here.
    pub(crate) fn older_missing(&self, target: &str) -> Option<bool> {
        self.older.get(target).copied()
    }

    /// Nothing is stored until [`save`] is carried out.
    pub(crate) fn set_older_missing(&mut self, target: &str, missing: bool) {
        self.older.insert(target.to_owned(), missing);
    }

    /// Whether some of this device's own older messages are not coming.
    pub(crate) fn own_older_missing(&self) -> bool {
        self.older_missing(&self.state.own().device) == Some(true)
    }

    /// What this device's own older messages came to, to be said again. Nothing is stored
    /// until [`save`] is carried out.
    pub(crate) fn set_own_older(&mut self, missing: bool) {
        let own = self.state.own().device.clone();
        self.set_older_missing(&own, missing);
        self.older_seen = false;
    }

    pub(crate) fn older_seen(&self) -> bool {
        self.older_seen
    }

    /// Nothing is stored until [`save`] is carried out.
    pub(crate) fn set_older_seen(&mut self) {
        self.older_seen = true;
    }

    /// The recovery key whose older messages are still to come.
    pub(crate) fn reseal(&self) -> Option<&str> {
        self.reseal.as_deref()
    }

    /// Nothing is stored until [`save`] is carried out.
    pub(crate) fn set_reseal(&mut self, reseal: Option<String>) {
        self.reseal = reseal;
    }

    pub(crate) fn recovery_later(&self) -> bool {
        self.recovery_later
    }

    /// Nothing is stored until [`save`] is carried out.
    pub(crate) fn set_recovery_later(&mut self) {
        self.recovery_later = true;
    }

    /// Whether older messages are still to be moved from the earlier keys to the new ones.
    pub(crate) fn reseal_old(&self) -> bool {
        self.reseal_old
    }

    /// Nothing is stored until [`save`] is carried out.
    pub(crate) fn set_reseal_old(&mut self, reseal_old: bool) {
        self.reseal_old = reseal_old;
    }

    /// The device ids of the earlier keys the file names, also while they can't be read.
    pub(crate) fn old_ids(&self) -> &[String] {
        &self.old
    }

    pub fn old_keys(&self) -> &[OldKey] {
        self.secret.as_ref().map_or(&[], |secret| &secret.old)
    }

    /// The file's text as the save after the stored one.
    fn file_write(&mut self) -> Write {
        let expect = self.saves;
        let saves = expect.map_or(1, |saves| saves.saturating_add(1));
        self.saves = Some(saves);
        // A mark goes with its task.
        let todo = self.state.todo();
        self.history.retain(|target, mark| {
            todo.iter().any(|task| {
                task.id == mark.task
                    && matches!(&task.action, Action::SealHistory { device } if device == target)
            })
        });
        // What was sent to a device or key goes with its entry. This device's own stays, also
        // while it waits to be on the list.
        let own = &self.state.own().device;
        let list =
            (self.state.person(&self.state.own().user)).and_then(|person| person.lists.last());
        self.older.retain(|target, _| {
            if target == own {
                return true;
            }
            let last = list.and_then(|list| {
                let mut entries = list.entries.iter().rev();
                entries.find(|entry| entry.device == *target)
            });
            last.is_some_and(|entry| entry.kind != Kind::Remove)
        });
        let text = serde_json::to_string(&FileText {
            v: FILE_VERSION,
            saves,
            address: self.who.address().to_owned(),
            user: self.who.user().to_owned(),
            registered: self.registered.clone(),
            old: self.old.clone(),
            state: serde_json::to_string(&self.state)
                .expect("strings, numbers and maps with string keys"),
            history: self.history.clone(),
            older: self.older.clone(),
            recovery_later: self.recovery_later,
            reseal: self.reseal.clone(),
            reseal_old: self.reseal_old,
            older_seen: self.older_seen,
        })
        .expect("strings and numbers");
        Write::File { text, expect }
    }
}

/// Why an account can't be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The file could not be read. Try again.
    StateUnreadable(StoreError),
    /// There were keys with a file, and the file is gone.
    StateMissing,
    StateDamaged,
    /// Written by a newer version.
    StateTooNew,
    /// The secret store didn't answer, or holds what this build doesn't read.
    KeysUnreadable(StoreError),
    /// The secret store answered, and the keys of the file's device are not there.
    KeysMissing,
}

/// A file that was read.
pub struct StoredFile {
    state: State,
    saves: u64,
    registered: Option<Registered>,
    old: Vec<String>,
    history: BTreeMap<String, HistoryMark>,
    older: BTreeMap<String, bool>,
    recovery_later: bool,
    reseal: Option<String>,
    reseal_old: bool,
    older_seen: bool,
}

impl fmt::Debug for StoredFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StoredFile(..)")
    }
}

/// What reading the file gave. An error here stops everything: don't ask the secret store.
pub fn read_file(
    who: &Account,
    read: Result<Option<String>, StoreError>,
) -> Result<Option<StoredFile>, Stop> {
    let Some(text) = read.map_err(Stop::StateUnreadable)? else {
        return Ok(None);
    };
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| Stop::StateDamaged)?;
    match value.get("v").and_then(serde_json::Value::as_u64) {
        Some(FILE_VERSION) => {}
        Some(v) if v > FILE_VERSION => return Err(Stop::StateTooNew),
        _ => return Err(Stop::StateDamaged),
    }
    let file: FileText = serde_json::from_value(value).map_err(|_| Stop::StateDamaged)?;
    if file.address != who.address() || file.user != who.user() {
        return Err(Stop::StateDamaged);
    }
    let state = State::load(&file.state).map_err(|error| match error {
        LoadError::TooNew => Stop::StateTooNew,
        LoadError::Damaged => Stop::StateDamaged,
    })?;
    if state.own().user != who.user() {
        return Err(Stop::StateDamaged);
    }
    Ok(Some(StoredFile {
        state,
        saves: file.saves,
        registered: file.registered,
        old: file.old,
        history: file.history,
        older: file.older,
        recovery_later: file.recovery_later,
        reseal: file.reseal,
        reseal_old: file.reseal_old,
        older_seen: file.older_seen,
    }))
}

/// One write, or a check around one.
pub enum Write {
    /// The stored file must have this number, `None` for no file, or nothing more is done.
    Expect {
        saves: Option<u64>,
    },
    Secret(Zeroizing<String>),
    /// The secret store must give back exactly this.
    ReadBack(Zeroizing<String>),
    DeleteSecret,
    File {
        text: String,
        expect: Option<u64>,
    },
    DeleteFile {
        expect: u64,
    },
    /// Deletes a file that does not read, only if it still holds exactly this.
    DeleteDamaged(String),
}

impl fmt::Debug for Write {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Expect { .. } => "Expect",
            Self::Secret(_) => "Secret(..)",
            Self::ReadBack(_) => "ReadBack(..)",
            Self::DeleteSecret => "DeleteSecret",
            Self::File { .. } => "File(..)",
            Self::DeleteFile { .. } => "DeleteFile",
            Self::DeleteDamaged(_) => "DeleteDamaged(..)",
        })
    }
}

#[derive(Debug)]
pub struct Step {
    pub write: Write,
    /// Only tidies up: a failure is left for the next opening.
    pub optional: bool,
}

/// Writes in their order, and what is in memory once all are done. Keys in memory change only
/// then.
#[derive(Debug)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// `None` once the file is deleted.
    pub then: Option<Device>,
}

fn must(write: Write) -> Step {
    Step {
        write,
        optional: false,
    }
}

/// What an opening does.
#[derive(Debug)]
pub enum Opening {
    /// Nothing is there: the only case in which new keys are made by themselves.
    MakeKeys,
    /// Do the plan, which may be empty, and go on.
    Open(Box<Plan>),
    /// The state is loaded, so that readable sends can still be refused; nothing is written.
    Held { why: Stop, device: Box<Device> },
    /// Nothing is loaded and nothing is written.
    Stopped(Stop),
}

/// An event that cannot fail to be saved in memory.
fn apply(state: State, event: Event) -> State {
    match state.apply(event).save(|_, _, _| Ok::<_, Infallible>(())) {
        Ok((state, _)) => state,
        Err((_, never)) => match never {},
    }
}

/// The opening table: what was read from both places.
pub fn open(
    who: &Account,
    file: Option<StoredFile>,
    secret: Result<Option<String>, StoreError>,
) -> Opening {
    let secret = secret.and_then(|text| match text.map(Zeroizing::new) {
        None => Ok(None),
        Some(text) => Secret::parse(&text).map(Some).ok_or(StoreError::Failed),
    });
    let Some(file) = file else {
        return match secret {
            Ok(None) => Opening::MakeKeys,
            Ok(Some(secret)) if !secret.settled => finish_first(who, secret),
            Ok(Some(_)) => Opening::Stopped(Stop::StateMissing),
            Err(error) => Opening::Stopped(Stop::KeysUnreadable(error)),
        };
    };
    let mut device = Device {
        who: who.clone(),
        state: file.state,
        registered: file.registered,
        saves: Some(file.saves),
        old: file.old,
        history: file.history,
        older: file.older,
        recovery_later: file.recovery_later,
        reseal: file.reseal,
        reseal_old: file.reseal_old,
        older_seen: file.older_seen,
        secret_read: secret.is_ok(),
        secret: None,
    };
    let removed = device.state.own().status == Status::Removed;
    let why = match secret {
        // A removed device's keys are to be deleted: only a secret with no other pair will do.
        Ok(Some(secret))
            if secret.pair_of(&device.state).is_some() && (!removed || secret.pairs.len() == 1) =>
        {
            device.secret = Some(secret);
            None
        }
        Ok(None) if removed => None,
        Ok(secret) => {
            // Its old keys are still good: new keys made from here keep them.
            device.secret = secret;
            Some(Stop::KeysMissing)
        }
        Err(error) => Some(Stop::KeysUnreadable(error)),
    };
    if let Some(why) = why {
        device.state = apply(device.state, Event::KeysReadable { readable: false });
        return Opening::Held {
            why,
            device: Box::new(device),
        };
    }
    let mut steps = Vec::new();
    if device.state.own().unreadable {
        device.state = apply(device.state, Event::KeysReadable { readable: true });
        steps.push(must(device.file_write()));
    }
    if let Some(secret) = &device.secret {
        let pruned = secret.pruned(&device.state, &device.old);
        if pruned != *secret {
            steps.push(Step {
                write: Write::Secret(pruned.write()),
                // An unsettled secret must not stay so: were the file lost, it would pass for
                // keys that never had one.
                optional: secret.settled,
            });
            device.secret = Some(pruned);
        }
    }
    Opening::Open(Box::new(Plan {
        steps,
        then: Some(device),
    }))
}

/// Stopped while making the first keys, or new ones where the file was gone: a file for them,
/// then the secret says there is one. Earlier keys in the secret stay.
fn finish_first(who: &Account, secret: Secret) -> Opening {
    let pair = secret.pairs[0].clone();
    let old: Vec<String> = secret.old.iter().map(OldKey::device).collect();
    let mut device = Device::first(who, &pair, old);
    let file = device.file_write();
    let secret = secret.pruned(&device.state, &device.old);
    let settle = Write::Secret(secret.write());
    device.secret = Some(secret);
    Opening::Open(Box::new(Plan {
        steps: vec![must(file), must(settle)],
        then: Some(device),
    }))
}

/// Why keys are not changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// There are [`MAX_OLD`] old keys already.
    #[error("no room for another old key")]
    TooManyOld,
    /// What the secret store holds is not known.
    #[error("the secret was not read")]
    SecretNotRead,
    /// The secret holds a pair that is not the file's.
    #[error("the secret holds other keys than the file's")]
    OtherKeys,
}

/// Whether `device` is the state's own and is known to have been on no list: lists of mine are
/// held, and none names it.
fn never_listed(state: &State, device: &str) -> bool {
    device == state.own().device
        && state.person(&state.own().user).is_some_and(|person| {
            !person.lists.is_empty()
                && !person
                    .lists
                    .iter()
                    .any(|list| list.entries.iter().any(|entry| entry.device == device))
        })
}

/// New keys: the first ones (`current` is `None`, only after [`Opening::MakeKeys`]), or new ones
/// for the loaded state. `keep_old` keeps, for reading, the old keys and the seal key of every
/// pair in the secret, but not of the state's own device if it has been on no list: nothing is
/// sealed to it.
pub fn new_keys(
    who: &Account,
    current: Option<&Device>,
    pair: Pair,
    keep_old: bool,
) -> Result<Plan, Refused> {
    if current.is_some_and(|device| !device.secret_read) {
        return Err(Refused::SecretNotRead);
    }
    let secret = current.and_then(|device| device.secret.as_ref());
    let previous = current.and_then(Device::keys);
    let mut old = secret.map_or_else(Vec::new, |secret| secret.old.clone());
    let mut old_ids = Vec::new();
    if keep_old {
        for pair in secret.iter().flat_map(|secret| &secret.pairs) {
            let id = pair.signing_key().id();
            if !current.is_some_and(|device| never_listed(&device.state, &pair.device()))
                && !old.iter().any(|key| key.device == id)
            {
                old.push(OldKey {
                    device: id,
                    seal: pair.seal.clone(),
                });
            }
        }
        old_ids = old.iter().map(OldKey::device).collect();
    }
    if old.len() > MAX_OLD {
        return Err(Refused::TooManyOld);
    }
    let (device_id, seal) = (pair.device(), pair.seal_mark());
    // Still so under new keys: only a run that finishes with nothing missing ends it.
    let older = current
        .filter(|device| keep_old && device.own_older_missing())
        .map(|_| (device_id.clone(), true));
    let mut next = Device {
        who: who.clone(),
        state: match current {
            Some(current) => apply(
                current.state.clone(),
                Event::Keys {
                    device: device_id,
                    seal,
                },
            ),
            None => State::new(who.user().to_owned(), device_id, seal),
        },
        registered: None,
        saves: current.and_then(|device| device.saves),
        reseal_old: !old_ids.is_empty(),
        old: old_ids,
        history: BTreeMap::new(),
        older: older.into_iter().collect(),
        older_seen: false,
        recovery_later: current.is_some_and(|device| device.recovery_later),
        reseal: current.and_then(|device| device.reseal.clone()),
        secret_read: true,
        secret: None,
    };
    let both = Secret {
        settled: next.saves.is_some(),
        pairs: std::iter::once(pair).chain(previous.cloned()).collect(),
        old,
    };
    let mut steps = vec![must(Write::Expect { saves: next.saves })];
    // The file as it is, saved once more before the secret changes: a disk with no room
    // stops this before a new pair is anywhere.
    if let Some(mut unchanged) = current.filter(|device| device.saves.is_some()).cloned() {
        steps.push(must(unchanged.file_write()));
        next.saves = unchanged.saves;
    }
    let file = next.file_write();
    let after = both.pruned(&next.state, &next.old);
    steps.extend([
        must(Write::Secret(both.write())),
        must(Write::ReadBack(both.write())),
        must(file),
        must(Write::Secret(after.write())),
    ]);
    next.secret = Some(after);
    Ok(Plan {
        steps,
        then: Some(next),
    })
}

/// Stores what was changed in `state` and `registered`.
pub fn save(mut device: Device) -> Plan {
    let file = device.file_write();
    Plan {
        steps: vec![must(file)],
        then: Some(device),
    }
}

/// The task `DeleteKeys`, whose id is `task`: the secret first, then the file saying it is done.
/// Refused unless the secret was read and holds the file's pair and no other, or nothing.
pub fn delete_keys(mut device: Device, task: u64) -> Result<Plan, Refused> {
    if !device.secret_read {
        return Err(Refused::SecretNotRead);
    }
    if let Some(secret) = &device.secret
        && (secret.pairs.len() != 1 || secret.pair_of(&device.state).is_none())
    {
        return Err(Refused::OtherKeys);
    }
    device.secret = None;
    device.state = apply(device.state, Event::Did { id: task });
    let expect = Write::Expect {
        saves: device.saves,
    };
    let file = device.file_write();
    Ok(Plan {
        steps: vec![must(expect), must(Write::DeleteSecret), must(file)],
        then: Some(device),
    })
}

/// The task `DeleteState`, the last one: the file goes.
pub fn delete_state(device: &Device) -> Plan {
    Plan {
        steps: device
            .saves
            .map(|expect| must(Write::DeleteFile { expect }))
            .into_iter()
            .collect(),
        then: None,
    }
}

/// Why "Set up again" does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSetUp {
    /// The account opens by itself as the stores are now.
    Stale,
    /// Nothing may be changed as the stores are now.
    Failed,
}

/// The format of the secret is a later one than this build's.
fn newer_secret(text: &str) -> bool {
    text.split(';')
        .next()
        .and_then(|version| version.parse::<u64>().ok())
        .is_some_and(|version| version > 1)
}

/// Whether the secret store answered with something no build of this app can have meant to
/// keep: neither keys this one reads nor a later format.
pub(crate) fn damaged_secret(text: &str) -> bool {
    Secret::parse(text).is_none() && !newer_secret(text)
}

/// New keys beside those in `held`, where there is no file. The old ones are kept.
fn from_secret(who: &Account, held: &Secret, pair: Pair) -> Result<Plan, Refused> {
    let mut old = held.old.clone();
    for pair in &held.pairs {
        let id = pair.signing_key().id();
        if !old.iter().any(|key| key.device == id) {
            old.push(OldKey {
                device: id,
                seal: pair.seal.clone(),
            });
        }
    }
    if old.len() > MAX_OLD {
        return Err(Refused::TooManyOld);
    }
    let mut next = Device::first(who, &pair, old.iter().map(OldKey::device).collect());
    let both = Secret {
        settled: false,
        pairs: vec![pair],
        old,
    };
    let file = next.file_write();
    let after = both.pruned(&next.state, &next.old);
    let steps = vec![
        must(Write::Expect { saves: None }),
        must(Write::Secret(both.write())),
        must(Write::ReadBack(both.write())),
        must(file),
        must(Write::Secret(after.write())),
    ];
    next.secret = Some(after);
    Ok(Plan {
        steps,
        then: Some(next),
    })
}

/// "Set up again", from what both stores hold now. After a stop at any of its writes the
/// account opens to a state that has this button again, or that goes on by itself.
///
/// - The keys of the file's device are not there: new keys, and the state and old keys stay.
/// - There is no file: new keys beside the ones in the secret, which become old ones.
/// - The file does not read: it is deleted, and then as with no file. With a secret that fails
///   for good only the file goes, and the opening that follows says that the keys don't read.
/// - The secret does not read and `delete_keys` says the person was offered this: the secret is
///   deleted. The only way here that destroys a key.
pub fn set_up_again(
    who: &Account,
    file: Option<String>,
    secret: Result<Option<String>, StoreError>,
    pair: Pair,
    delete_keys: bool,
) -> Result<Plan, NotSetUp> {
    let failed = NotSetUp::Failed;
    let secret = secret.map(|text| text.map(Zeroizing::new));
    let held = secret.as_ref().ok().and_then(Option::as_deref);
    let newer = held.is_some_and(|text| newer_secret(text));
    let held = held.and_then(|text| Secret::parse(text));
    let stored = match read_file(who, Ok(file.clone())) {
        Ok(stored) => stored,
        Err(Stop::StateDamaged) => {
            // A store that can't be asked now says nothing about what would be left. One that
            // fails for good is not waited for.
            if matches!(&secret, Err(error) if *error != StoreError::Failed) || newer {
                return Err(failed);
            }
            let mut plan = match held.filter(|held| held.settled) {
                Some(held) => from_secret(who, &held, pair).map_err(|_| failed)?,
                // The opening that follows makes or finishes the first keys.
                None => Plan {
                    steps: Vec::new(),
                    then: None,
                },
            };
            let damaged = file.ok_or(failed)?;
            plan.steps.insert(0, must(Write::DeleteDamaged(damaged)));
            return Ok(plan);
        }
        Err(_) => return Err(failed),
    };
    let saves = stored.as_ref().map(|file| file.saves);
    let read = secret.map(|text| text.map(|text| String::from(text.as_str())));
    let delete = || {
        if !delete_keys || newer {
            return Err(failed);
        }
        Ok(Plan {
            steps: vec![must(Write::Expect { saves }), must(Write::DeleteSecret)],
            then: None,
        })
    };
    match open(who, stored, read) {
        Opening::Held {
            why: Stop::KeysMissing,
            device,
        } if device.state.own().status != Status::Removed => {
            let mut device = *device;
            device.state = apply(device.state, Event::KeysReadable { readable: true });
            new_keys(who, Some(&device), pair, true).map_err(|_| failed)
        }
        Opening::Held {
            why: Stop::KeysUnreadable(StoreError::Failed),
            ..
        }
        | Opening::Stopped(Stop::KeysUnreadable(StoreError::Failed)) => delete(),
        Opening::Stopped(Stop::StateMissing) => {
            let held = held.ok_or(failed)?;
            from_secret(who, &held, pair).map_err(|_| failed)
        }
        Opening::Held { .. } | Opening::Stopped(_) => Err(failed),
        Opening::MakeKeys | Opening::Open(_) => Err(NotSetUp::Stale),
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
