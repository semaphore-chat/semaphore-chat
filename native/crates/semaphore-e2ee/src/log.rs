//! The device log: a chain of signed "device added" and "device removed" entries.
//!
//! # Encoding, version 1
//!
//! A log is its entries one after another. All numbers are big-endian. One entry:
//!
//! | bytes | field |
//! |------:|-------|
//! | 2  | length of everything after these two bytes |
//! | 1  | version, 1 |
//! | 1  | kind: 1 first device, 2 add, 3 remove |
//! | 4  | number, from 1 |
//! | 32 | SHA-256 of the previous entry, all of its bytes; zeros for entry 1 |
//! | 32 | subject's key |
//! | 32 | signer's key |
//! | 4  | add only: the entry number the new device saw as the head when it signed |
//! | 64 | add only: the new device's proof that it holds its key |
//! | 64 | signer's signature |
//!
//! The signature covers the entry label, the scope with its length (8 bytes), and the entry from
//! the version up to the signature. The scope is not stored: the reader knows whose log it asked
//! for. The proof covers the proof label, the scope with its length, the identity, the number and
//! hash of the entry the new device saw, and its key. It does not fix the new entry's own number:
//! the log may grow while a person compares digits. A key can be added once only, so a proof
//! can't be used twice.

use crate::{
    DeviceId, DeviceKey, Hash, PublicKey, Standing, device_id, framed, hash, label, parse_key,
    verify,
};

const VERSION: u8 = 1;
const FIRST: u8 = 1;
const ADD: u8 = 2;
const REMOVE: u8 = 3;

/// The longest entry (an add), with its two length bytes.
pub const MAX_ENTRY_BYTES: usize = 236;
/// Ten devices at a time, added and removed about fifty times each.
pub const MAX_ENTRIES: usize = 1024;
pub const MAX_LOG_BYTES: usize = MAX_ENTRIES * MAX_ENTRY_BYTES;

/// Why a log, or an entry someone wants to write, is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LogError {
    #[error("the log is too long")]
    TooLong,
    #[error("the log is empty")]
    Empty,
    #[error("an entry is cut off or not encoded as version 1")]
    Encoding,
    #[error("an entry is out of place")]
    Number,
    #[error("an entry does not follow the one before")]
    PreviousHash,
    #[error("the log does not start with a first device, or has a second one")]
    First,
    #[error("an entry is signed by a device that was not active")]
    SignerNotActive,
    #[error("a key was added that the log already had")]
    KeyUsedBefore,
    #[error("a device was removed that was not active")]
    NotActive,
    #[error("a key is not a valid Ed25519 key")]
    BadKey,
    #[error("a signature is wrong")]
    Signature,
    #[error("an added device did not prove that it holds its key")]
    Proof,
}

/// A new device's signature saying it wants to be on this log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub(crate) seen: u32,
    pub(crate) signature: [u8; 64],
}

impl Proof {
    pub(crate) fn sign(
        key: &DeviceKey,
        scope: &[u8],
        identity: &Hash,
        seen: u32,
        head: &Hash,
    ) -> Self {
        let message = proof_message(scope, identity, seen, head, &key.public());
        Self {
            seen,
            signature: key.sign(&message),
        }
    }
}

pub(crate) fn proof_message(
    scope: &[u8],
    identity: &Hash,
    seen: u32,
    head: &Hash,
    subject: &PublicKey,
) -> Vec<u8> {
    [
        label::PROOF,
        &framed(scope),
        identity,
        &seen.to_be_bytes(),
        head,
        subject,
    ]
    .concat()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    First,
    Add(Proof),
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub number: u32,
    pub previous: Hash,
    pub kind: Kind,
    pub subject: PublicKey,
    pub signer: PublicKey,
    pub signature: [u8; 64],
}

impl Entry {
    /// From the version up to the signature.
    fn body(&self) -> Vec<u8> {
        let kind = match self.kind {
            Kind::First => FIRST,
            Kind::Add(_) => ADD,
            Kind::Remove => REMOVE,
        };
        let mut out = vec![VERSION, kind];
        out.extend(self.number.to_be_bytes());
        out.extend(self.previous);
        out.extend(self.subject);
        out.extend(self.signer);
        if let Kind::Add(proof) = &self.kind {
            out.extend(proof.seen.to_be_bytes());
            out.extend(proof.signature);
        }
        out
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let body = self.body();
        let mut out = ((body.len() + 64) as u16).to_be_bytes().to_vec();
        out.extend(body);
        out.extend(self.signature);
        out
    }

    /// `raw` is one whole entry, length bytes included. Anything [`Entry::encode`] would not
    /// write is refused.
    fn decode(raw: &[u8]) -> Result<Self, LogError> {
        let mut r = Reader(raw);
        r.take::<2>()?;
        let [version] = r.take()?;
        let [kind] = r.take()?;
        if version != VERSION {
            return Err(LogError::Encoding);
        }
        let number = u32::from_be_bytes(r.take()?);
        let previous = r.take()?;
        let subject = r.take()?;
        let signer = r.take()?;
        let kind = match kind {
            FIRST => Kind::First,
            ADD => Kind::Add(Proof {
                seen: u32::from_be_bytes(r.take()?),
                signature: r.take()?,
            }),
            REMOVE => Kind::Remove,
            _ => return Err(LogError::Encoding),
        };
        let entry = Self {
            number,
            previous,
            kind,
            subject,
            signer,
            signature: r.take()?,
        };
        if entry.encode() != raw {
            return Err(LogError::Encoding);
        }
        Ok(entry)
    }

    pub(crate) fn signed_message(&self, scope: &[u8]) -> Vec<u8> {
        [label::ENTRY, &framed(scope), &self.body()].concat()
    }

    pub(crate) fn sign(mut self, scope: &[u8], key: &DeviceKey) -> Self {
        self.signature = key.sign(&self.signed_message(scope));
        self
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], LogError> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(LogError::Encoding)?;
        self.0 = rest;
        Ok(*head)
    }
}

/// Cuts a log into entries, checking the caps before any other work.
fn split(mut bytes: &[u8]) -> Result<Vec<&[u8]>, LogError> {
    if bytes.len() > MAX_LOG_BYTES {
        return Err(LogError::TooLong);
    }
    let mut entries = Vec::new();
    while !bytes.is_empty() {
        if entries.len() == MAX_ENTRIES {
            return Err(LogError::TooLong);
        }
        let length = bytes.first_chunk::<2>().ok_or(LogError::Encoding)?;
        let end = 2 + usize::from(u16::from_be_bytes(*length));
        if end > MAX_ENTRY_BYTES || end > bytes.len() {
            return Err(LogError::Encoding);
        }
        let (entry, rest) = bytes.split_at(end);
        entries.push(entry);
        bytes = rest;
    }
    if entries.is_empty() {
        return Err(LogError::Empty);
    }
    Ok(entries)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Checked {
    /// Where the entry ends in `bytes`.
    end: usize,
    hash: Hash,
    subject: PublicKey,
    signer: PublicKey,
    added: bool,
}

/// What an app remembers about a person's log, to refuse an older or different one later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub identity: Hash,
    pub number: u32,
    pub head: Hash,
}

/// A log that agrees with the pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Same,
    /// Save the new pin.
    Longer(Pinned),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PinError {
    #[error("the log is shorter than the one seen before")]
    Shorter,
    #[error("the log differs from the one seen before")]
    Different,
    /// The person started again, or the server is lying. Only a person may accept this.
    #[error("the log belongs to another identity")]
    OtherIdentity,
}

/// A checked log. It is only made by checking, so everything it answers can be trusted as far as
/// the crate's promises go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceLog {
    scope: Vec<u8>,
    bytes: Vec<u8>,
    entries: Vec<Checked>,
    identity: Hash,
    active: Vec<PublicKey>,
    removed: Vec<PublicKey>,
}

impl DeviceLog {
    fn empty(scope: &[u8]) -> Self {
        Self {
            scope: scope.to_vec(),
            bytes: Vec::new(),
            entries: Vec::new(),
            identity: [0; 32],
            active: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// Check a whole log. `scope` says whose it is meant to be (server and user id), in whatever
    /// bytes the caller always uses for that.
    pub fn verify(scope: &[u8], bytes: &[u8]) -> Result<Self, LogError> {
        let entries = split(bytes)?;
        let mut log = Self::empty(scope);
        for raw in entries {
            log.push(raw)?;
        }
        Ok(log)
    }

    /// The only way a log grows, when reading and when writing.
    fn push(&mut self, raw: &[u8]) -> Result<(), LogError> {
        if self.entries.len() == MAX_ENTRIES {
            return Err(LogError::TooLong);
        }
        let entry = Entry::decode(raw)?;
        if entry.number as usize != self.entries.len() + 1 {
            return Err(LogError::Number);
        }
        let previous = self.entries.last().map_or([0; 32], |last| last.hash);
        if entry.previous != previous {
            return Err(LogError::PreviousHash);
        }
        if self.entries.is_empty() {
            if entry.kind != Kind::First || entry.subject != entry.signer {
                return Err(LogError::First);
            }
        } else if entry.kind == Kind::First {
            return Err(LogError::First);
        } else if !self.active.contains(&entry.signer) {
            return Err(LogError::SignerNotActive);
        }
        match entry.kind {
            Kind::Remove if !self.active.contains(&entry.subject) => {
                return Err(LogError::NotActive);
            }
            Kind::Add(_) if self.has_key(&entry.subject) => return Err(LogError::KeyUsedBefore),
            _ => {}
        }
        if parse_key(&entry.subject).is_none() || parse_key(&entry.signer).is_none() {
            return Err(LogError::BadKey);
        }
        if !verify(
            &entry.signer,
            &entry.signed_message(&self.scope),
            &entry.signature,
        ) {
            return Err(LogError::Signature);
        }
        if let Kind::Add(proof) = &entry.kind {
            let head = self.hash_at(proof.seen).ok_or(LogError::Proof)?;
            let message = proof_message(
                &self.scope,
                &self.identity,
                proof.seen,
                &head,
                &entry.subject,
            );
            if !verify(&entry.subject, &message, &proof.signature) {
                return Err(LogError::Proof);
            }
        }

        if self.entries.is_empty() {
            self.identity = hash(&[label::IDENTITY, &framed(&self.scope), raw]);
        }
        let added = entry.kind != Kind::Remove;
        if added {
            self.active.push(entry.subject);
        } else {
            self.active.retain(|key| *key != entry.subject);
            self.removed.push(entry.subject);
        }
        self.bytes.extend_from_slice(raw);
        self.entries.push(Checked {
            end: self.bytes.len(),
            hash: hash(&[raw]),
            subject: entry.subject,
            signer: entry.signer,
            added,
        });
        Ok(())
    }

    fn append(&self, signer: &DeviceKey, kind: Kind, subject: PublicKey) -> Result<Self, LogError> {
        let entry = Entry {
            number: self.number() + 1,
            previous: self.entries.last().map_or([0; 32], |last| last.hash),
            kind,
            subject,
            signer: signer.public(),
            signature: [0; 64],
        }
        .sign(&self.scope, signer);
        let mut next = self.clone();
        next.push(&entry.encode())?;
        Ok(next)
    }

    /// A new identity: the log with its first device.
    pub fn first(scope: &[u8], key: &DeviceKey) -> Self {
        Self::empty(scope)
            .append(key, Kind::First, key.public())
            .expect("a first entry signed by its own key is valid")
    }

    /// The log with `subject` added. Approving a new device goes through
    /// [`crate::approval::Approver::approve`].
    pub fn add(
        &self,
        signer: &DeviceKey,
        subject: PublicKey,
        proof: Proof,
    ) -> Result<Self, LogError> {
        self.append(signer, Kind::Add(proof), subject)
    }

    /// The log with `subject` removed. A device may remove itself. Once none is left, nothing
    /// more can be written.
    pub fn remove(&self, signer: &DeviceKey, subject: PublicKey) -> Result<Self, LogError> {
        self.append(signer, Kind::Remove, subject)
    }

    /// The proof a device signs to be added after this log.
    pub fn prove(&self, key: &DeviceKey) -> Proof {
        let head = self.head();
        Proof::sign(key, &self.scope, &self.identity, self.number(), &head)
    }

    pub fn scope(&self) -> &[u8] {
        &self.scope
    }

    /// All entries, as they are stored and sent.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The exact bytes of entry `number`.
    pub fn entry(&self, number: u32) -> Option<&[u8]> {
        let index = (number as usize).checked_sub(1)?;
        let end = self.entries.get(index)?.end;
        let start = index.checked_sub(1).map_or(0, |i| self.entries[i].end);
        Some(&self.bytes[start..end])
    }

    /// The number of the last entry.
    pub fn number(&self) -> u32 {
        self.entries.len() as u32
    }

    /// The hash of the last entry.
    pub fn head(&self) -> Hash {
        self.entries.last().map_or([0; 32], |last| last.hash)
    }

    pub fn hash_at(&self, number: u32) -> Option<Hash> {
        let index = (number as usize).checked_sub(1)?;
        self.entries.get(index).map(|entry| entry.hash)
    }

    pub fn identity(&self) -> Hash {
        self.identity
    }

    /// The identity as 30 digits for two people to compare: six groups of five, each from five
    /// bytes of the identity hash. That is 99.6 bits. A server faking someone needs a second
    /// first entry with the same code, about 2^99 tries. The unevenness of each group is below
    /// one part in ten million.
    pub fn identity_code(&self) -> String {
        let (groups, _) = self.identity.as_chunks::<5>();
        groups
            .iter()
            .map(|chunk| {
                let value = chunk.iter().fold(0u64, |v, b| v << 8 | u64::from(*b));
                format!("{:05}", value % 100_000)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn active_devices(&self) -> &[PublicKey] {
        &self.active
    }

    pub fn is_active(&self, key: &PublicKey) -> bool {
        self.active.contains(key)
    }

    pub fn was_removed(&self, key: &PublicKey) -> bool {
        self.removed.contains(key)
    }

    pub(crate) fn has_key(&self, key: &PublicKey) -> bool {
        self.is_active(key) || self.was_removed(key)
    }

    /// The number of the entry that added `subject`, and who signed it.
    pub(crate) fn added(&self, subject: &PublicKey) -> Option<(u32, PublicKey)> {
        self.entries
            .iter()
            .position(|e| e.added && e.subject == *subject)
            .map(|i| (i as u32 + 1, self.entries[i].signer))
    }

    pub fn standing(&self, id: &DeviceId, key: &PublicKey) -> Standing {
        if *id != device_id(key) {
            Standing::Unknown
        } else if self.is_active(key) {
            Standing::Active
        } else if self.was_removed(key) {
            Standing::Revoked
        } else {
            Standing::Unknown
        }
    }

    /// What to remember about this log.
    pub fn pin(&self) -> Pinned {
        Pinned {
            identity: self.identity,
            number: self.number(),
            head: self.head(),
        }
    }

    pub fn check(&self, pin: &Pinned) -> Result<Seen, PinError> {
        if self.identity != pin.identity {
            return Err(PinError::OtherIdentity);
        }
        if self.number() < pin.number {
            return Err(PinError::Shorter);
        }
        if self.hash_at(pin.number) != Some(pin.head) {
            return Err(PinError::Different);
        }
        Ok(if self.number() == pin.number {
            Seen::Same
        } else {
            Seen::Longer(self.pin())
        })
    }
}

#[cfg(test)]
mod tests;
