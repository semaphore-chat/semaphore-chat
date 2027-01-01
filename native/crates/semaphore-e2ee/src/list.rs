//! Device lists: a person's signed entries, one after another (2.2), and how an app compares a
//! server's newest list with its own (3.1).
//!
//! All numbers are big-endian. One entry:
//!
//! | at | bytes | field |
//! |---:|---:|---|
//! | 0 | 2 | length of the whole entry, these 2 bytes included |
//! | 2 | 1 | version, 1 |
//! | 3 | 1 | kind: 1 first, 2 add, 3 remove, 4 new seal key |
//! | 4 | 1 | role of the subject: 1 app, 2 recovery key |
//! | 5 | 1 | suite of the subject's keys, 1 |
//! | 6 | 4 | generation, the same in every entry of a list |
//! | 10 | 4 | number, from 1 |
//! | 14 | 32 | hash of the entry before; zeros in entry 1 |
//! | 46 | 32 | subject's sign key |
//! | 78 | 32 | subject's seal key |
//! | 110 | 32 | signer's sign key |
//! | 142 | 64 | kind 2 only: consent of the subject |
//! | then | 2 + x | extension, at most 2,048 bytes |
//! | last | 64 | `Sign(list entry; user id ‖ the entry from byte 0 up to here)` |
//!
//! Without an extension: 208 bytes, an add 272. The largest entry, an add with a 2,048-byte
//! extension, is 2,320 bytes. The length field is inside the signature. Every entry is checked in
//! the reader steps below; one failure refuses the list.

use crate::{
    DeviceId, Hash, KeyError, SealKey, SignKey, SignatureError, SigningKey, UserId, check_seal_key,
    check_sign_key, device_id, hash, label, verify,
};

const VERSION: u8 = 1;
pub(crate) const SUITE_DEVICE: u8 = 1;
const MIN_ENTRY_BYTES: usize = 208;
const MAX_ENTRY_BYTES: usize = 2320;
const MAX_EXTENSION: usize = 2048;
const MAX_ENTRIES: usize = 1024;
const MAX_ACTIVE_APP_DEVICES: usize = 10;
const MAX_ACTIVE_RECOVERY_KEYS: usize = 1;
/// Bytes from length through the signer's key, before consent, extension and signature.
const ENTRY_FIELDS_LEN: usize = 142;
const ADD_CONSENT_LEN: usize = 64;
const SIGNATURE_LEN: usize = 64;

/// The kind of a list entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Kind {
    First = 1,
    Add = 2,
    Remove = 3,
    NewSealKey = 4,
}

impl Kind {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::First),
            2 => Some(Self::Add),
            3 => Some(Self::Remove),
            4 => Some(Self::NewSealKey),
            _ => None,
        }
    }
}

/// The role of the subject of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Role {
    App = 1,
    Recovery = 2,
}

impl Role {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::App),
            2 => Some(Self::Recovery),
            _ => None,
        }
    }
}

/// Why a reader did not return good: the other two outcomes of 2.0, and "waiting" (2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    TooNew,
    Damaged,
    /// A device list that is needed to check this has not been accepted yet. Fetch the lists and
    /// read again.
    Waiting,
}

/// Why a list or an entry is refused, with the reader step of 2.2 that refused it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ListError {
    #[error("step 1: too few bytes for an entry")]
    TooFewBytes,
    #[error("step 1: entry length is out of range")]
    BadLength,
    #[error("step 1: entry length is past what is left")]
    LengthPastEnd,
    #[error("step 1: unknown version {0}")]
    UnknownVersion(u8),
    #[error("step 1: unknown kind {0}")]
    UnknownKind(u8),
    #[error("step 1: unknown role {0}")]
    UnknownRole(u8),
    #[error("step 1: unknown suite {0}")]
    UnknownSuite(u8),
    #[error("step 2: extension length {0} is over the limit")]
    ExtensionTooLong(usize),
    #[error("step 2: entry length does not fit its fields")]
    EntryLength,
    #[error("step 3: generation is zero")]
    GenerationZero,
    #[error("step 3: generation differs from entry 1")]
    GenerationChanged,
    #[error("step 3: entry number is out of place")]
    Number,
    #[error("step 3: previous hash does not match")]
    PreviousHash,
    #[error("step 4: first entry does not match number 1")]
    First,
    #[error("step 5: subject sign key: {0}")]
    SubjectSignKey(KeyError),
    #[error("step 5: subject seal key: {0}")]
    SubjectSealKey(KeyError),
    #[error("step 5: signer key: {0}")]
    SignerKey(KeyError),
    #[error("step 6: signer is not active")]
    SignerNotActive,
    #[error("step 6: signer is not allowed")]
    SignerNotAllowed,
    #[error("step 7: subject sign key was on the list before")]
    SubjectKeyUsedBefore,
    #[error("step 7: seal key was on the list before")]
    SealKeyUsedBefore,
    #[error("step 7: device id was on the list before")]
    DeviceIdUsedBefore,
    #[error("step 7: too many active app devices")]
    TooManyAppDevices,
    #[error("step 7: too many active recovery keys")]
    TooManyRecoveryKeys,
    #[error("step 7: subject is not active")]
    SubjectNotActive,
    #[error("step 7: subject keys or role differ")]
    SubjectKeysChanged,
    #[error("step 8: entry signature: {0}")]
    Signature(SignatureError),
    #[error("step 8: consent: {0}")]
    Consent(SignatureError),
    #[error("step 0: too many entries")]
    TooManyEntries,
    #[error("step 9: no room left to remove every active device")]
    NoRoomToRemove,
}

impl ListError {
    /// The reader step of 2.2 that refused.
    pub fn step(&self) -> u8 {
        match self {
            Self::TooFewBytes
            | Self::BadLength
            | Self::LengthPastEnd
            | Self::UnknownVersion(_)
            | Self::UnknownKind(_)
            | Self::UnknownRole(_)
            | Self::UnknownSuite(_) => 1,
            Self::ExtensionTooLong(_) | Self::EntryLength => 2,
            Self::GenerationZero | Self::GenerationChanged | Self::Number | Self::PreviousHash => 3,
            Self::First => 4,
            Self::SubjectSignKey(_) | Self::SubjectSealKey(_) | Self::SignerKey(_) => 5,
            Self::SignerNotActive | Self::SignerNotAllowed => 6,
            Self::SubjectKeyUsedBefore
            | Self::SealKeyUsedBefore
            | Self::DeviceIdUsedBefore
            | Self::TooManyAppDevices
            | Self::TooManyRecoveryKeys
            | Self::SubjectNotActive
            | Self::SubjectKeysChanged => 7,
            Self::Signature(_) | Self::Consent(_) => 8,
            Self::TooManyEntries => 0,
            Self::NoRoomToRemove => 9,
        }
    }

    /// `TooNew` for an unknown version, kind or suite, `Damaged` for everything else.
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::UnknownVersion(_) | Self::UnknownKind(_) | Self::UnknownSuite(_) => {
                Outcome::TooNew
            }
            _ => Outcome::Damaged,
        }
    }
}

/// A head (40 bytes): generation 4 ‖ number 4 ‖ entry hash 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub generation: u32,
    pub number: u32,
    pub hash: Hash,
}

impl Head {
    pub fn to_bytes(&self) -> [u8; 40] {
        let mut out = [0; 40];
        out[..4].copy_from_slice(&self.generation.to_be_bytes());
        out[4..8].copy_from_slice(&self.number.to_be_bytes());
        out[8..].copy_from_slice(self.hash.as_bytes());
        out
    }

    pub fn from_bytes(bytes: &[u8; 40]) -> Self {
        Self {
            generation: u32::from_be_bytes(bytes[..4].try_into().expect("4 bytes")),
            number: u32::from_be_bytes(bytes[4..8].try_into().expect("4 bytes")),
            hash: Hash(bytes[8..].try_into().expect("32 bytes")),
        }
    }
}

/// A device's keys and role, as an entry names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subject {
    pub sign: SignKey,
    pub seal: SealKey,
    pub role: Role,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Checked {
    end: usize,
    hash: Hash,
}

/// The generation for a new first entry: `max(highest known + 1, time in seconds)`, or `None` at
/// the highest number.
pub fn next_generation(highest_known: u32, now: u32) -> Option<u32> {
    highest_known.checked_add(1).map(|next| next.max(now))
}

/// Why two lists were not compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CompareError {
    #[error("lists belong to different users")]
    DifferentUsers,
}

/// How a server's newest list compares with the newest one an app accepted (3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comparison {
    Same,
    Longer,
    Shorter { missing: Vec<Vec<u8>> },
    Fork,
    StartedOver,
    Old,
}

/// Compare the newest list this app accepted (`known`) with a newer-looking list the server holds
/// (`server`). Both must have passed [`List::read`]; different users are an error.
pub fn compare(known: &List, server: &List) -> Result<Comparison, CompareError> {
    if known.user != server.user {
        return Err(CompareError::DifferentUsers);
    }
    if server.generation > known.generation {
        return Ok(Comparison::StartedOver);
    }
    if server.generation < known.generation {
        return Ok(Comparison::Old);
    }
    if server.number() == known.number() && server.head().hash == known.head().hash {
        return Ok(Comparison::Same);
    }
    if server.number() > known.number() && server.hash_at(known.number()) == Some(known.head().hash)
    {
        return Ok(Comparison::Longer);
    }
    if known.number() > server.number()
        && known.hash_at(server.number()) == Some(server.head().hash)
    {
        let missing = (server.number() + 1..=known.number())
            .map(|number| known.entry(number).expect("entry exists").to_vec())
            .collect();
        return Ok(Comparison::Shorter { missing });
    }
    Ok(Comparison::Fork)
}

/// A checked device list. It exists only after every entry passed the reader of 2.2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    user: UserId,
    bytes: Vec<u8>,
    entries: Vec<Checked>,
    identity: Hash,
    generation: u32,
    active: Vec<Subject>,
    ever_sign: Vec<SignKey>,
    ever_seal: Vec<SealKey>,
    ever_device: Vec<DeviceId>,
}

struct NewEntry<'a> {
    kind: Kind,
    role: Role,
    generation: u32,
    number: u32,
    previous: Hash,
    subject_sign: SignKey,
    subject_seal: SealKey,
    signer: SignKey,
    consent: Option<[u8; 64]>,
    extension: &'a [u8],
}

impl List {
    fn empty(user: UserId) -> Self {
        Self {
            user,
            bytes: Vec::new(),
            entries: Vec::new(),
            identity: Hash([0; 32]),
            generation: 0,
            active: Vec::new(),
            ever_sign: Vec::new(),
            ever_seal: Vec::new(),
            ever_device: Vec::new(),
        }
    }

    /// Read a whole list for `user`; one bad entry refuses all of it.
    pub fn read(user: UserId, bytes: &[u8]) -> Result<Self, ListError> {
        if bytes.is_empty() {
            return Err(ListError::TooFewBytes);
        }
        let mut list = Self::empty(user);
        let mut rest = bytes;
        while !rest.is_empty() {
            let used = list.push_one(rest)?;
            rest = &rest[used..];
        }
        Ok(list)
    }

    /// Start a list with its first entry (kind 1, role app, signed by its own key).
    pub fn start(
        user: UserId,
        generation: u32,
        key: &SigningKey,
        seal: &SealKey,
        extension: &[u8],
    ) -> Result<Self, ListError> {
        let public = key.public();
        let entry = NewEntry {
            kind: Kind::First,
            role: Role::App,
            generation,
            number: 1,
            previous: Hash([0; 32]),
            subject_sign: public,
            subject_seal: *seal,
            signer: public,
            consent: None,
            extension,
        };
        let raw = encode_entry(user, &entry, key)?;
        let mut list = Self::empty(user);
        list.push_exact(&raw)?;
        Ok(list)
    }

    /// Append a kind 2 entry. `consent` is the subject's consent over this list's identity.
    pub fn append_add(
        &mut self,
        signer: &SigningKey,
        subject: Subject,
        consent: [u8; 64],
        extension: &[u8],
    ) -> Result<(), ListError> {
        let entry = NewEntry {
            kind: Kind::Add,
            role: subject.role,
            generation: self.generation,
            number: self.next_number(),
            previous: self.head_hash(),
            subject_sign: subject.sign,
            subject_seal: subject.seal,
            signer: signer.public(),
            consent: Some(consent),
            extension,
        };
        let raw = encode_entry(self.user, &entry, signer)?;
        self.push_exact(&raw)
    }

    /// Append a kind 3 entry. The subject's seal key and role are written as they are now.
    pub fn append_remove(
        &mut self,
        signer: &SigningKey,
        subject: Subject,
        extension: &[u8],
    ) -> Result<(), ListError> {
        let entry = NewEntry {
            kind: Kind::Remove,
            role: subject.role,
            generation: self.generation,
            number: self.next_number(),
            previous: self.head_hash(),
            subject_sign: subject.sign,
            subject_seal: subject.seal,
            signer: signer.public(),
            consent: None,
            extension,
        };
        let raw = encode_entry(self.user, &entry, signer)?;
        self.push_exact(&raw)
    }

    /// Append a kind 4 entry, signed by the subject itself, with a new seal key.
    pub fn append_new_seal_key(
        &mut self,
        signer: &SigningKey,
        seal: SealKey,
        extension: &[u8],
    ) -> Result<(), ListError> {
        let public = signer.public();
        let entry = NewEntry {
            kind: Kind::NewSealKey,
            role: Role::App,
            generation: self.generation,
            number: self.next_number(),
            previous: self.head_hash(),
            subject_sign: public,
            subject_seal: seal,
            signer: public,
            consent: None,
            extension,
        };
        let raw = encode_entry(self.user, &entry, signer)?;
        self.push_exact(&raw)
    }

    fn push_exact(&mut self, raw: &[u8]) -> Result<(), ListError> {
        let used = self.push_one(raw)?;
        if used != raw.len() {
            return Err(ListError::EntryLength);
        }
        Ok(())
    }

    /// Check one entry at the start of `rest` in the reader steps of 2.2 and add it.
    fn push_one(&mut self, rest: &[u8]) -> Result<usize, ListError> {
        // Step 0: at most 1,024 entries, checked before the next entry is read.
        if self.entries.len() >= MAX_ENTRIES {
            return Err(ListError::TooManyEntries);
        }
        // Step 1: with at least 3 bytes the version is checked, whatever the length says. Then
        // enough bytes for an entry, the length range and what is left, kind, role, suite.
        if rest.len() < 3 {
            return Err(ListError::TooFewBytes);
        }
        let version = rest[2];
        if version != VERSION {
            return Err(ListError::UnknownVersion(version));
        }
        if rest.len() < MIN_ENTRY_BYTES {
            return Err(ListError::TooFewBytes);
        }
        let length = usize::from(u16::from_be_bytes([rest[0], rest[1]]));
        if !(MIN_ENTRY_BYTES..=MAX_ENTRY_BYTES).contains(&length) {
            return Err(ListError::BadLength);
        }
        if length > rest.len() {
            return Err(ListError::LengthPastEnd);
        }
        let raw = &rest[..length];
        let kind = Kind::from_byte(raw[3]).ok_or(ListError::UnknownKind(raw[3]))?;
        let role = Role::from_byte(raw[4]).ok_or(ListError::UnknownRole(raw[4]))?;
        let suite = raw[5];
        if suite != SUITE_DEVICE {
            return Err(ListError::UnknownSuite(suite));
        }

        // Step 2: the length fits 142 + 64 for an add + 2 + extension + 64; extension at most
        // 2,048.
        let base = ENTRY_FIELDS_LEN
            + if kind == Kind::Add {
                ADD_CONSENT_LEN
            } else {
                0
            };
        let extension_length = usize::from(u16::from_be_bytes([raw[base], raw[base + 1]]));
        if extension_length > MAX_EXTENSION {
            return Err(ListError::ExtensionTooLong(extension_length));
        }
        if base + 2 + extension_length + SIGNATURE_LEN != length {
            return Err(ListError::EntryLength);
        }

        let generation = u32::from_be_bytes(raw[6..10].try_into().expect("4 bytes"));
        let number = u32::from_be_bytes(raw[10..14].try_into().expect("4 bytes"));
        let previous = Hash(raw[14..46].try_into().expect("32 bytes"));
        let subject_sign_raw: [u8; 32] = raw[46..78].try_into().expect("32 bytes");
        let subject_seal_raw: [u8; 32] = raw[78..110].try_into().expect("32 bytes");
        let signer_raw: [u8; 32] = raw[110..142].try_into().expect("32 bytes");
        let consent: Option<[u8; 64]> = if kind == Kind::Add {
            Some(raw[142..206].try_into().expect("64 bytes"))
        } else {
            None
        };
        let signature: [u8; 64] = raw[length - SIGNATURE_LEN..].try_into().expect("64 bytes");

        // Step 3: generation at least 1 and unchanged, number one more than before from 1,
        // previous hash matches.
        if generation == 0 {
            return Err(ListError::GenerationZero);
        }
        if !self.entries.is_empty() && generation != self.generation {
            return Err(ListError::GenerationChanged);
        }
        let expected_number =
            u32::try_from(self.entries.len() + 1).map_err(|_| ListError::Number)?;
        if number != expected_number {
            return Err(ListError::Number);
        }
        let expected_previous = self.head_hash();
        if previous != expected_previous {
            return Err(ListError::PreviousHash);
        }

        // Step 4: kind 1 if and only if number 1.
        if (number == 1) != (kind == Kind::First) {
            return Err(ListError::First);
        }

        // Step 5: subject's and signer's keys pass 2.1.
        check_sign_key(&subject_sign_raw).map_err(ListError::SubjectSignKey)?;
        check_seal_key(&subject_seal_raw).map_err(ListError::SubjectSealKey)?;
        check_sign_key(&signer_raw).map_err(ListError::SignerKey)?;
        let subject_sign = SignKey::from_validated(subject_sign_raw);
        let subject_seal = SealKey::from_validated(subject_seal_raw);
        let signer = SignKey::from_validated(signer_raw);

        // Step 6: signer active before this entry, and allowed by the table.
        if number == 1 {
            if signer != subject_sign || role != Role::App {
                return Err(ListError::SignerNotAllowed);
            }
        } else {
            let signer_active = self
                .active
                .iter()
                .find(|active| active.sign == signer)
                .ok_or(ListError::SignerNotActive)?;
            match kind {
                Kind::First => {
                    if signer != subject_sign
                        || role != Role::App
                        || signer_active.role != Role::App
                    {
                        return Err(ListError::SignerNotAllowed);
                    }
                }
                Kind::Add => {
                    if role == Role::Recovery && signer_active.role != Role::App {
                        return Err(ListError::SignerNotAllowed);
                    }
                }
                Kind::Remove => {}
                Kind::NewSealKey => {
                    if signer != subject_sign
                        || role != Role::App
                        || signer_active.role != Role::App
                    {
                        return Err(ListError::SignerNotAllowed);
                    }
                }
            }
        }

        // Step 7: keys never used before, limits, active subject, new seal key.
        match kind {
            Kind::First => {}
            Kind::Add => {
                if self.ever_sign.contains(&subject_sign) {
                    return Err(ListError::SubjectKeyUsedBefore);
                }
                if self.ever_seal.contains(&subject_seal) {
                    return Err(ListError::SealKeyUsedBefore);
                }
                if self.ever_device.contains(&device_id(&subject_sign)) {
                    return Err(ListError::DeviceIdUsedBefore);
                }
                let apps = self.active.iter().filter(|a| a.role == Role::App).count()
                    + usize::from(role == Role::App);
                if apps > MAX_ACTIVE_APP_DEVICES {
                    return Err(ListError::TooManyAppDevices);
                }
                let recovery = self
                    .active
                    .iter()
                    .filter(|a| a.role == Role::Recovery)
                    .count()
                    + usize::from(role == Role::Recovery);
                if recovery > MAX_ACTIVE_RECOVERY_KEYS {
                    return Err(ListError::TooManyRecoveryKeys);
                }
            }
            Kind::Remove => {
                let active = self
                    .active
                    .iter()
                    .find(|active| active.sign == subject_sign)
                    .ok_or(ListError::SubjectNotActive)?;
                if active.seal != subject_seal || active.role != role {
                    return Err(ListError::SubjectKeysChanged);
                }
            }
            Kind::NewSealKey => {
                if !self.active.iter().any(|active| active.sign == subject_sign) {
                    return Err(ListError::SubjectNotActive);
                }
                if self.ever_seal.contains(&subject_seal) {
                    return Err(ListError::SealKeyUsedBefore);
                }
            }
        }

        // Step 8: the signature; for an add also the consent against this list's identity.
        let signed_body = [self.user.0.as_slice(), &raw[..length - SIGNATURE_LEN]].concat();
        verify(signer.as_bytes(), label::ENTRY, &signed_body, &signature)
            .map_err(ListError::Signature)?;
        if kind == Kind::Add {
            let consent = consent.ok_or(ListError::EntryLength)?;
            let consent_body = [
                self.user.0.as_slice(),
                self.identity.0.as_slice(),
                &[role as u8, suite],
                subject_sign.as_bytes().as_slice(),
                subject_seal.as_bytes().as_slice(),
            ]
            .concat();
            verify(
                subject_sign.as_bytes(),
                label::JOIN,
                &consent_body,
                &consent,
            )
            .map_err(ListError::Consent)?;
        }

        // Step 9: an add or new seal key only while there is room left to remove every active
        // device.
        if matches!(kind, Kind::Add | Kind::NewSealKey) {
            let active_after = self.active.len() + usize::from(kind == Kind::Add);
            if MAX_ENTRIES - (number as usize) < active_after {
                return Err(ListError::NoRoomToRemove);
            }
        }

        // Commit the entry only after every step passed.
        let entry_hash = hash(label::ENTRY_HASH, raw);
        if self.entries.is_empty() {
            let identity_message = [self.user.0.as_slice(), raw].concat();
            self.identity = hash(label::IDENTITY, &identity_message);
            self.generation = generation;
        }
        if !self.ever_sign.contains(&subject_sign) {
            self.ever_sign.push(subject_sign);
        }
        if !self.ever_seal.contains(&subject_seal) {
            self.ever_seal.push(subject_seal);
        }
        let device = device_id(&subject_sign);
        if !self.ever_device.contains(&device) {
            self.ever_device.push(device);
        }
        match kind {
            Kind::First | Kind::Add => self.active.push(Subject {
                sign: subject_sign,
                seal: subject_seal,
                role,
            }),
            Kind::Remove => self.active.retain(|active| active.sign != subject_sign),
            Kind::NewSealKey => {
                if let Some(active) = self
                    .active
                    .iter_mut()
                    .find(|active| active.sign == subject_sign)
                {
                    active.seal = subject_seal;
                }
            }
        }
        self.bytes.extend_from_slice(raw);
        self.entries.push(Checked {
            end: self.bytes.len(),
            hash: entry_hash,
        });
        Ok(length)
    }

    fn next_number(&self) -> u32 {
        self.entries.len() as u32 + 1
    }

    fn head_hash(&self) -> Hash {
        self.entries
            .last()
            .map_or(Hash([0; 32]), |entry| entry.hash)
    }

    pub fn user(&self) -> UserId {
        self.user
    }

    /// All entries, as they are stored and sent.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The number of the last entry.
    pub fn number(&self) -> u32 {
        self.entries.len() as u32
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn identity(&self) -> Hash {
        self.identity
    }

    pub fn head(&self) -> Head {
        Head {
            generation: self.generation,
            number: self.number(),
            hash: self.head_hash(),
        }
    }

    /// The device that signed entry `number`.
    pub fn signer(&self, number: u32) -> Option<DeviceId> {
        let raw = self.entry(number)?;
        let signer = SignKey::from_validated(raw[110..142].try_into().expect("32 bytes"));
        Some(device_id(&signer))
    }

    pub fn hash_at(&self, number: u32) -> Option<Hash> {
        let index = (number as usize).checked_sub(1)?;
        self.entries.get(index).map(|entry| entry.hash)
    }

    /// The exact bytes of entry `number`.
    pub fn entry(&self, number: u32) -> Option<&[u8]> {
        let index = (number as usize).checked_sub(1)?;
        let end = self.entries.get(index)?.end;
        let start = index.checked_sub(1).map_or(0, |i| self.entries[i].end);
        Some(&self.bytes[start..end])
    }

    pub fn active(&self) -> &[Subject] {
        &self.active
    }

    pub fn is_active(&self, sign: &SignKey) -> bool {
        self.active.iter().any(|active| active.sign == *sign)
    }

    /// The consent to join this list in the entry that added this device, whether or not the
    /// device is still active. `None` for a device no entry added: one the list never named, or
    /// the first. The reader has checked it against the list's identity.
    pub fn consent_of(&self, device: DeviceId) -> Option<[u8; 64]> {
        (1..=self.number()).find_map(|number| {
            let (kind, subject) = self.subject(number)?;
            if kind != Kind::Add || device_id(&subject.sign) != device {
                return None;
            }
            let raw = self.entry(number)?;
            raw[ENTRY_FIELDS_LEN..ENTRY_FIELDS_LEN + ADD_CONSENT_LEN]
                .try_into()
                .ok()
        })
    }

    /// Kind and subject of each of the first `number` entries, from bytes that passed the reader.
    fn subjects(&self, number: u32) -> impl Iterator<Item = (Kind, Subject)> + '_ {
        (1..=number).map_while(|number| {
            let raw = self.entry(number)?;
            let subject = Subject {
                sign: SignKey::from_validated(raw[46..78].try_into().expect("32 bytes")),
                seal: SealKey::from_validated(raw[78..110].try_into().expect("32 bytes")),
                role: Role::from_byte(raw[4]).expect("checked role"),
            };
            Some((Kind::from_byte(raw[3]).expect("checked kind"), subject))
        })
    }

    /// Kind and subject of entry `number`.
    pub(crate) fn subject(&self, number: u32) -> Option<(Kind, Subject)> {
        let at = (number as usize).checked_sub(1)?;
        self.subjects(number).nth(at)
    }

    /// The sign key of the device with this id, if any entry ever made it an app device.
    pub(crate) fn app_key(&self, device: DeviceId) -> Option<SignKey> {
        self.subjects(self.number())
            .find(|(_, subject)| subject.role == Role::App && device_id(&subject.sign) == device)
            .map(|(_, subject)| subject.sign)
    }

    /// Whether any entry ever named the device with this id, in any role.
    pub(crate) fn names(&self, device: DeviceId) -> bool {
        self.subjects(self.number())
            .any(|(_, subject)| device_id(&subject.sign) == device)
    }

    /// The add entry with this hash: who it added, and who signed it.
    pub(crate) fn add_entry(&self, hash: Hash) -> Option<(Subject, SignKey)> {
        let at = self.entries.iter().position(|entry| entry.hash == hash)?;
        let number = at as u32 + 1;
        let (kind, subject) = self.subjects(number).last()?;
        let raw = self.entry(number)?;
        let signer = SignKey::from_validated(raw[110..142].try_into().expect("32 bytes"));
        (kind == Kind::Add).then_some((subject, signer))
    }

    /// The hash of the entry that added this device.
    pub(crate) fn add_hash(&self, device: DeviceId) -> Option<Hash> {
        self.entries.iter().map(|entry| entry.hash).find(|hash| {
            self.add_entry(*hash)
                .is_some_and(|(subject, _)| device_id(&subject.sign) == device)
        })
    }

    /// The device with this id, if it was active once entry `number` had been added.
    pub(crate) fn active_at(&self, number: u32, device: DeviceId) -> Option<Subject> {
        let mut found = None;
        for (kind, subject) in self.subjects(number) {
            if device_id(&subject.sign) == device {
                found = (kind != Kind::Remove).then_some(subject);
            }
        }
        found
    }
}

/// Whether `consent` is the subject's consent to join the list with this identity.
pub(crate) fn verify_consent(
    user: UserId,
    identity: Hash,
    role: Role,
    sign: &SignKey,
    seal: &SealKey,
    consent: &[u8; 64],
) -> bool {
    verify(
        sign.as_bytes(),
        label::JOIN,
        &consent_body(user, identity, role, sign, seal),
        consent,
    )
    .is_ok()
}

fn consent_body(
    user: UserId,
    identity: Hash,
    role: Role,
    sign: &SignKey,
    seal: &SealKey,
) -> Vec<u8> {
    [
        user.0.as_slice(),
        identity.0.as_slice(),
        &[role as u8, SUITE_DEVICE],
        sign.as_bytes().as_slice(),
        seal.as_bytes().as_slice(),
    ]
    .concat()
}

impl SigningKey {
    /// The subject's consent to join a list with this identity, role and public keys.
    pub fn consent(&self, user: UserId, identity: Hash, role: Role, seal: &SealKey) -> [u8; 64] {
        let body = consent_body(user, identity, role, &self.public(), seal);
        self.sign_labeled(label::JOIN, &body)
    }
}

fn encode_entry(
    user: UserId,
    entry: &NewEntry<'_>,
    signing: &SigningKey,
) -> Result<Vec<u8>, ListError> {
    if entry.extension.len() > MAX_EXTENSION {
        return Err(ListError::ExtensionTooLong(entry.extension.len()));
    }
    let base = ENTRY_FIELDS_LEN
        + if entry.kind == Kind::Add {
            ADD_CONSENT_LEN
        } else {
            0
        };
    let length = base + 2 + entry.extension.len() + SIGNATURE_LEN;
    let mut raw = Vec::with_capacity(length);
    raw.extend_from_slice(&(length as u16).to_be_bytes());
    raw.push(VERSION);
    raw.push(entry.kind as u8);
    raw.push(entry.role as u8);
    raw.push(SUITE_DEVICE);
    raw.extend_from_slice(&entry.generation.to_be_bytes());
    raw.extend_from_slice(&entry.number.to_be_bytes());
    raw.extend_from_slice(entry.previous.as_bytes());
    raw.extend_from_slice(entry.subject_sign.as_bytes());
    raw.extend_from_slice(entry.subject_seal.as_bytes());
    raw.extend_from_slice(entry.signer.as_bytes());
    if entry.kind == Kind::Add {
        let consent = entry.consent.ok_or(ListError::EntryLength)?;
        raw.extend_from_slice(&consent);
    }
    raw.extend_from_slice(&(entry.extension.len() as u16).to_be_bytes());
    raw.extend_from_slice(entry.extension);
    let signed = [user.0.as_slice(), raw.as_slice()].concat();
    let signature = signing.sign_labeled(label::ENTRY, &signed);
    raw.extend_from_slice(&signature);
    Ok(raw)
}

#[cfg(test)]
mod tests;
