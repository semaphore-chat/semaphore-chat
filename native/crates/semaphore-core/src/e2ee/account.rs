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
//! **The order.** New keys: the secret with the new pair beside the file's (1), read back (2), the
//! file naming the new device (3), the secret without what the file no longer names (4). Deleting:
//! the secret, the file saying so, and at the end the file itself. After a stop anywhere the
//! file's keys are still there, or the deleting is done again.

use std::convert::Infallible;
use std::fmt;

use semaphore_e2ee::rules::{Event, LoadError, State, Status};
use semaphore_e2ee::{DeviceId, SealSecret, SigningKey, base64url, from_base64url};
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
    secret: Option<Secret>,
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Device(..)")
    }
}

impl Device {
    pub fn account(&self) -> &Account {
        &self.who
    }

    /// The private keys of the device the state names; `None` when they are deleted or can't be
    /// had.
    pub fn keys(&self) -> Option<&Pair> {
        self.secret.as_ref()?.pair_of(&self.state)
    }

    pub fn old_keys(&self) -> &[OldKey] {
        self.secret.as_ref().map_or(&[], |secret| &secret.old)
    }

    /// The file's text as the save after the stored one.
    fn file_write(&mut self) -> Write {
        let expect = self.saves;
        let saves = expect.map_or(1, |saves| saves.saturating_add(1));
        self.saves = Some(saves);
        let text = serde_json::to_string(&FileText {
            v: FILE_VERSION,
            saves,
            address: self.who.address().to_owned(),
            user: self.who.user().to_owned(),
            registered: self.registered.clone(),
            old: self.old.clone(),
            state: serde_json::to_string(&self.state)
                .expect("strings, numbers and maps with string keys"),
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
    }))
}

/// One write, or the check of one.
pub enum Write {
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
}

impl fmt::Debug for Write {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Secret(_) => "Secret(..)",
            Self::ReadBack(_) => "ReadBack(..)",
            Self::DeleteSecret => "DeleteSecret",
            Self::File { .. } => "File(..)",
            Self::DeleteFile { .. } => "DeleteFile",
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
        secret: None,
    };
    let removed = device.state.own().status == Status::Removed;
    let why = match secret {
        Ok(Some(secret)) if secret.pair_of(&device.state).is_some() => {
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

/// Stopped while making the first keys: a file for them, then the secret says there is one.
fn finish_first(who: &Account, secret: Secret) -> Opening {
    let pair = secret.pairs[0].clone();
    let mut device = Device {
        who: who.clone(),
        state: State::new(who.user().to_owned(), pair.device(), pair.seal_mark()),
        registered: None,
        saves: None,
        old: Vec::new(),
        secret: None,
    };
    let file = device.file_write();
    let secret = secret.pruned(&device.state, &[]);
    let settle = Write::Secret(secret.write());
    device.secret = Some(secret);
    Opening::Open(Box::new(Plan {
        steps: vec![must(file), must(settle)],
        then: Some(device),
    }))
}

/// There are [`MAX_OLD`] old keys already.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no room for another old key")]
pub struct TooManyOld;

/// New keys: the first ones (`current` is `None`, only after [`Opening::MakeKeys`]), or new ones
/// for the loaded state, which keeps the old seal key for reading if `keep_old`.
pub fn new_keys(
    who: &Account,
    current: Option<&Device>,
    pair: Pair,
    keep_old: bool,
) -> Result<Plan, TooManyOld> {
    let previous = current.and_then(Device::keys);
    let mut old = current.map_or_else(Vec::new, |device| device.old_keys().to_vec());
    let mut old_ids = Vec::new();
    if let (true, Some(device)) = (keep_old, current) {
        old_ids = device.old.clone();
        if let Some(previous) = previous {
            let id = previous.signing_key().id();
            if !old.iter().any(|key| key.device == id) {
                old.push(OldKey {
                    device: id,
                    seal: previous.seal.clone(),
                });
            }
            if !old_ids.contains(&mark(&id)) {
                old_ids.push(mark(&id));
            }
        }
    }
    if old.len() > MAX_OLD || old_ids.len() > MAX_OLD {
        return Err(TooManyOld);
    }
    let (device_id, seal) = (pair.device(), pair.seal_mark());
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
        old: old_ids,
        secret: None,
    };
    let both = Secret {
        settled: next.saves.is_some(),
        pairs: std::iter::once(pair).chain(previous.cloned()).collect(),
        old,
    };
    let file = next.file_write();
    let after = both.pruned(&next.state, &next.old);
    let steps = vec![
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

/// Stores what was changed in `state` and `registered`.
pub fn save(mut device: Device) -> Plan {
    let file = device.file_write();
    Plan {
        steps: vec![must(file)],
        then: Some(device),
    }
}

/// The task `DeleteKeys`, whose id is `task`: the secret first, then the file saying it is done.
pub fn delete_keys(mut device: Device, task: u64) -> Plan {
    device.secret = None;
    device.state = apply(device.state, Event::Did { id: task });
    let file = device.file_write();
    Plan {
        steps: vec![must(Write::DeleteSecret), must(file)],
        then: Some(device),
    }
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

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
