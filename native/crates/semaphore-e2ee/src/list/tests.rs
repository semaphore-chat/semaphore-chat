use super::*;
use crate::{Hash, UserId, label};
use proptest::prelude::*;

fn user(n: u8) -> UserId {
    UserId([n; 16])
}

fn key_n(n: u16) -> SigningKey {
    let mut seed = [0x5a; 32];
    seed[..2].copy_from_slice(&n.to_be_bytes());
    SigningKey::from_seed(&seed)
}

fn seal_n(n: u16) -> SealKey {
    let mut bytes = [0x21; 32];
    bytes[..2].copy_from_slice(&n.to_be_bytes());
    SealKey::new(bytes).unwrap()
}

fn add_device(
    list: &mut List,
    signer_n: u16,
    subject_n: u16,
    seal_id: u16,
    role: Role,
    extension: &[u8],
) -> Result<(), ListError> {
    let subject = key_n(subject_n);
    let seal = seal_n(seal_id);
    let consent = subject.consent(list.user(), list.identity(), role, &seal);
    list.append_add(
        &key_n(signer_n),
        Subject {
            sign: subject.public(),
            seal,
            role,
        },
        consent,
        extension,
    )
}

fn remove_device(
    list: &mut List,
    signer_n: u16,
    subject_n: u16,
    seal_id: u16,
    role: Role,
    extension: &[u8],
) -> Result<(), ListError> {
    list.append_remove(
        &key_n(signer_n),
        Subject {
            sign: key_n(subject_n).public(),
            seal: seal_n(seal_id),
            role,
        },
        extension,
    )
}

/// Entries 1..6: first, add app (5-byte extension), add recovery, remove app by recovery, new
/// seal key for device 1, remove recovery.
fn sample() -> List {
    let mut list = List::start(user(1), 7, &key_n(1), &seal_n(1), &[]).unwrap();
    add_device(&mut list, 1, 2, 2, Role::App, &[1, 2, 3, 4, 5]).unwrap();
    add_device(&mut list, 1, 3, 3, Role::Recovery, &[]).unwrap();
    remove_device(&mut list, 3, 2, 2, Role::App, &[]).unwrap();
    list.append_new_seal_key(&key_n(1), seal_n(4), &[]).unwrap();
    remove_device(&mut list, 1, 3, 3, Role::Recovery, &[]).unwrap();
    list
}

/// 1,014 valid entries ending with 10 active app devices.
fn long_list_1014() -> List {
    let mut list = List::start(user(1), 1, &key_n(1), &seal_n(1), &[]).unwrap();
    for dev in 2..=10u16 {
        add_device(&mut list, 1, dev, dev, Role::App, &[]).unwrap();
    }
    remove_device(&mut list, 1, 10, 10, Role::App, &[]).unwrap();
    let mut filler = 100u16;
    add_device(&mut list, 1, filler, filler, Role::App, &[]).unwrap();
    for _ in 1..502 {
        let previous = filler;
        remove_device(&mut list, 1, previous, previous, Role::App, &[]).unwrap();
        filler += 1;
        add_device(&mut list, 1, filler, filler, Role::App, &[]).unwrap();
    }
    assert_eq!(list.number(), 1014);
    assert_eq!(list.active().len(), 10);
    list
}

/// 1,024 valid entries ending with no active device.
fn long_list_1024() -> List {
    let mut list = long_list_1014();
    remove_device(&mut list, 1, 601, 601, Role::App, &[]).unwrap();
    for dev in (2..=9u16).rev() {
        remove_device(&mut list, 1, dev, dev, Role::App, &[]).unwrap();
    }
    remove_device(&mut list, 1, 1, 1, Role::App, &[]).unwrap();
    assert_eq!(list.number(), 1024);
    assert!(list.active().is_empty());
    list
}

struct RawEntry<'a> {
    version: u8,
    kind: u8,
    role: u8,
    suite: u8,
    generation: u32,
    number: u32,
    previous: [u8; 32],
    subject_sign: [u8; 32],
    subject_seal: [u8; 32],
    signer: [u8; 32],
    consent: Option<[u8; 64]>,
    extension: &'a [u8],
}

fn raw_first(generation: u32) -> RawEntry<'static> {
    let key = key_n(1);
    RawEntry {
        version: 1,
        kind: 1,
        role: 1,
        suite: 1,
        generation,
        number: 1,
        previous: [0; 32],
        subject_sign: *key.public().as_bytes(),
        subject_seal: *seal_n(1).as_bytes(),
        signer: *key.public().as_bytes(),
        consent: None,
        extension: &[],
    }
}

fn encode_raw(user: UserId, entry: &RawEntry<'_>, signing: &SigningKey) -> Vec<u8> {
    let is_add = entry.kind == 2;
    let base = 142 + if is_add { 64 } else { 0 };
    let length = base + 2 + entry.extension.len() + 64;
    let mut raw = Vec::with_capacity(length);
    raw.extend_from_slice(&(length as u16).to_be_bytes());
    raw.push(entry.version);
    raw.push(entry.kind);
    raw.push(entry.role);
    raw.push(entry.suite);
    raw.extend_from_slice(&entry.generation.to_be_bytes());
    raw.extend_from_slice(&entry.number.to_be_bytes());
    raw.extend_from_slice(&entry.previous);
    raw.extend_from_slice(&entry.subject_sign);
    raw.extend_from_slice(&entry.subject_seal);
    raw.extend_from_slice(&entry.signer);
    if is_add {
        raw.extend_from_slice(&entry.consent.unwrap_or([0; 64]));
    }
    raw.extend_from_slice(&(entry.extension.len() as u16).to_be_bytes());
    raw.extend_from_slice(entry.extension);
    let signed = [user.0.as_slice(), raw.as_slice()].concat();
    let signature = signing.sign_labeled(label::ENTRY, &signed);
    raw.extend_from_slice(&signature);
    raw
}

fn read_after(list: &List, extra: &[u8]) -> Result<List, ListError> {
    List::read(list.user(), &[list.bytes(), extra].concat())
}

fn add_with_consent(
    list: &List,
    signer_n: u16,
    subject_n: u16,
    seal_id: u16,
    role: Role,
    consent: [u8; 64],
    extension: &[u8],
) -> Vec<u8> {
    let signer = key_n(signer_n);
    let subject = key_n(subject_n);
    let seal = seal_n(seal_id);
    let entry = RawEntry {
        version: 1,
        kind: 2,
        role: role as u8,
        suite: 1,
        generation: list.generation(),
        number: list.number() + 1,
        previous: list.head().hash.0,
        subject_sign: *subject.public().as_bytes(),
        subject_seal: *seal.as_bytes(),
        signer: *signer.public().as_bytes(),
        consent: Some(consent),
        extension,
    };
    encode_raw(list.user(), &entry, &signer)
}

fn add_bytes(
    list: &List,
    signer_n: u16,
    subject_n: u16,
    seal_id: u16,
    role: Role,
    extension: &[u8],
) -> Vec<u8> {
    let subject = key_n(subject_n);
    let seal = seal_n(seal_id);
    let consent = subject.consent(list.user(), list.identity(), role, &seal);
    add_with_consent(list, signer_n, subject_n, seal_id, role, consent, extension)
}

fn remove_bytes(
    list: &List,
    signer_n: u16,
    subject_n: u16,
    seal_id: u16,
    role: Role,
    extension: &[u8],
) -> Vec<u8> {
    let signer = key_n(signer_n);
    let subject = key_n(subject_n);
    let seal = seal_n(seal_id);
    let entry = RawEntry {
        version: 1,
        kind: 3,
        role: role as u8,
        suite: 1,
        generation: list.generation(),
        number: list.number() + 1,
        previous: list.head().hash.0,
        subject_sign: *subject.public().as_bytes(),
        subject_seal: *seal.as_bytes(),
        signer: *signer.public().as_bytes(),
        consent: None,
        extension,
    };
    encode_raw(list.user(), &entry, &signer)
}

fn new_seal_bytes(list: &List, signer_n: u16, seal_id: u16, extension: &[u8]) -> Vec<u8> {
    let signer = key_n(signer_n);
    let seal = seal_n(seal_id);
    let entry = RawEntry {
        version: 1,
        kind: 4,
        role: 1,
        suite: 1,
        generation: list.generation(),
        number: list.number() + 1,
        previous: list.head().hash.0,
        subject_sign: *signer.public().as_bytes(),
        subject_seal: *seal.as_bytes(),
        signer: *signer.public().as_bytes(),
        consent: None,
        extension,
    };
    encode_raw(list.user(), &entry, &signer)
}

#[test]
fn a_list_reads_back() {
    let list = sample();
    let read = List::read(list.user(), list.bytes()).unwrap();
    assert_eq!(read, list);
    assert_eq!(read.number(), 6);
    assert_eq!(read.generation(), 7);
    assert_eq!(read.head().to_bytes().len(), 40);
    assert_eq!(Head::from_bytes(&read.head().to_bytes()), read.head());
    assert_eq!(
        read.hash_at(1),
        Some(hash(label::ENTRY_HASH, read.entry(1).unwrap()))
    );
    assert_eq!(read.hash_at(0), None);
    assert_eq!(read.hash_at(7), None);
    assert_eq!(read.entry(0), None);
    assert_eq!(read.entry(7), None);
    assert_eq!(
        read.active(),
        [Subject {
            sign: key_n(1).public(),
            seal: seal_n(4),
            role: Role::App,
        }]
    );
    assert!(read.is_active(&key_n(1).public()));
    assert!(!read.is_active(&key_n(2).public()));
    assert_eq!(
        read.identity(),
        hash(
            label::IDENTITY,
            &[user(1).0.as_slice(), read.entry(1).unwrap()].concat()
        )
    );
}

#[test]
fn reader_step_1() {
    let valid = List::start(user(1), 1, &key_n(1), &seal_n(1), &[])
        .unwrap()
        .bytes()
        .to_vec();
    assert_eq!(List::read(user(1), &[]), Err(ListError::TooFewBytes));
    assert_eq!(
        List::read(user(1), &valid[..100]),
        Err(ListError::TooFewBytes)
    );
    let with_length = |length: u16| {
        let mut bytes = valid.clone();
        bytes[..2].copy_from_slice(&length.to_be_bytes());
        bytes
    };
    assert_eq!(
        List::read(user(1), &with_length(207)),
        Err(ListError::BadLength)
    );
    assert_eq!(
        List::read(user(1), &with_length(2321)),
        Err(ListError::BadLength)
    );
    assert_eq!(
        List::read(user(1), &with_length(209)),
        Err(ListError::LengthPastEnd)
    );

    let mut version = raw_first(1);
    version.version = 2;
    let error = List::read(user(1), &encode_raw(user(1), &version, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::UnknownVersion(2));
    assert_eq!(error.step(), 1);
    assert_eq!(error.outcome(), Outcome::TooNew);

    // The version is checked before the length rules, whatever the length says.
    let mut version_and_length = encode_raw(user(1), &version, &key_n(1));
    version_and_length[..2].copy_from_slice(&3000u16.to_be_bytes());
    let error = List::read(user(1), &version_and_length).unwrap_err();
    assert_eq!(error, ListError::UnknownVersion(2));
    assert_eq!(error.outcome(), Outcome::TooNew);

    let mut kind = raw_first(1);
    kind.kind = 5;
    let error = List::read(user(1), &encode_raw(user(1), &kind, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::UnknownKind(5));
    assert_eq!(error.step(), 1);
    assert_eq!(error.outcome(), Outcome::TooNew);

    let mut role = raw_first(1);
    role.role = 3;
    let error = List::read(user(1), &encode_raw(user(1), &role, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::UnknownRole(3));
    assert_eq!(error.step(), 1);
    assert_eq!(error.outcome(), Outcome::Damaged);
    role.role = 0;
    let error = List::read(user(1), &encode_raw(user(1), &role, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::UnknownRole(0));

    let mut suite = raw_first(1);
    suite.suite = 2;
    let error = List::read(user(1), &encode_raw(user(1), &suite, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::UnknownSuite(2));
    assert_eq!(error.step(), 1);
    assert_eq!(error.outcome(), Outcome::TooNew);
    for error in [
        ListError::TooFewBytes,
        ListError::BadLength,
        ListError::LengthPastEnd,
        ListError::UnknownVersion(2),
        ListError::UnknownKind(5),
        ListError::UnknownRole(3),
        ListError::UnknownSuite(2),
    ] {
        assert_eq!(error.step(), 1);
    }
}

#[test]
fn reader_step_2() {
    // The length must match the fields, and the extension may be at most 2,048 bytes.
    let valid = List::start(user(1), 1, &key_n(1), &seal_n(1), &[]).unwrap();
    let mut bytes = valid.bytes().to_vec();
    bytes[142..144].copy_from_slice(&1u16.to_be_bytes());
    assert_eq!(List::read(user(1), &bytes), Err(ListError::EntryLength));

    let mut too_long = raw_first(1);
    let extension = vec![0x55; 2049];
    too_long.extension = &extension;
    let encoded = encode_raw(user(1), &too_long, &key_n(1));
    let error = List::read(user(1), &encoded).unwrap_err();
    assert_eq!(error, ListError::ExtensionTooLong(2049));
    assert_eq!(error.step(), 2);

    // A 2,048-byte extension is allowed; an add with one is the largest entry, 2,320 bytes.
    let mut max_first = raw_first(1);
    let extension = vec![0x55; 2048];
    max_first.extension = &extension;
    let encoded = encode_raw(user(1), &max_first, &key_n(1));
    assert_eq!(encoded.len(), 2256);
    assert_eq!(List::read(user(1), &encoded).unwrap().number(), 1);
    let mut list = List::start(user(1), 1, &key_n(1), &seal_n(1), &extension).unwrap();
    assert_eq!(list.entry(1).unwrap().len(), 2256);
    add_device(&mut list, 1, 2, 2, Role::App, &extension).unwrap();
    assert_eq!(list.entry(2).unwrap().len(), 2320);
    assert_eq!(List::read(user(1), list.bytes()).unwrap(), list);

    // Five bytes of signed extension are skipped.
    let mut list = List::start(user(1), 1, &key_n(1), &seal_n(1), &[1, 2, 3, 4, 5]).unwrap();
    assert_eq!(list.number(), 1);
    assert_eq!(list.entry(1).unwrap().len(), 213);
    assert_eq!(List::read(user(1), list.bytes()).unwrap(), list);
    add_device(&mut list, 1, 2, 2, Role::App, &[9; 5]).unwrap();
    assert_eq!(list.entry(2).unwrap().len(), 277);
    assert_eq!(List::read(user(1), list.bytes()).unwrap(), list);
}

#[test]
fn reader_step_3() {
    let zero_gen = raw_first(0);
    let error = List::read(user(1), &encode_raw(user(1), &zero_gen, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::GenerationZero);
    assert_eq!(error.step(), 3);

    let list = List::start(user(1), 5, &key_n(1), &seal_n(1), &[]).unwrap();
    let mut changed = raw_first(6);
    changed.kind = 3;
    changed.number = 2;
    changed.previous = list.head().hash.0;
    let error = read_after(&list, &encode_raw(user(1), &changed, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::GenerationChanged);

    let mut number = raw_first(5);
    number.kind = 3;
    number.number = 3;
    number.previous = list.head().hash.0;
    let error = read_after(&list, &encode_raw(user(1), &number, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::Number);

    let mut previous = raw_first(5);
    previous.kind = 3;
    previous.number = 2;
    let error = read_after(&list, &encode_raw(user(1), &previous, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::PreviousHash);
    for error in [
        ListError::GenerationZero,
        ListError::GenerationChanged,
        ListError::Number,
        ListError::PreviousHash,
    ] {
        assert_eq!(error.step(), 3);
    }
}

#[test]
fn reader_step_4() {
    // An add with number 1.
    let first_add = RawEntry {
        version: 1,
        kind: 2,
        role: 1,
        suite: 1,
        generation: 1,
        number: 1,
        previous: [0; 32],
        subject_sign: *key_n(1).public().as_bytes(),
        subject_seal: *seal_n(1).as_bytes(),
        signer: *key_n(1).public().as_bytes(),
        consent: Some(key_n(1).consent(user(1), Hash([0; 32]), Role::App, &seal_n(1))),
        extension: &[],
    };
    let error = List::read(user(1), &encode_raw(user(1), &first_add, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::First);
    assert_eq!(error.step(), 4);

    // A first entry with number 2.
    let list = List::start(user(1), 1, &key_n(1), &seal_n(1), &[]).unwrap();
    let mut second_first = raw_first(1);
    second_first.number = 2;
    second_first.previous = list.head().hash.0;
    let error = read_after(&list, &encode_raw(user(1), &second_first, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::First);
}

#[test]
fn reader_step_5() {
    let mut bad_sign_key = raw_first(1);
    bad_sign_key.subject_sign = [0; 32];
    let error = List::read(user(1), &encode_raw(user(1), &bad_sign_key, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::SubjectSignKey(KeyError::SignKeyRefused));
    assert_eq!(error.step(), 5);

    let mut bad_seal_key = raw_first(1);
    bad_seal_key.subject_seal = [0; 32];
    let error = List::read(user(1), &encode_raw(user(1), &bad_seal_key, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::SubjectSealKey(KeyError::SealKeyRefused));

    let mut bad_signer = raw_first(1);
    bad_signer.signer = [0; 32];
    let error = List::read(user(1), &encode_raw(user(1), &bad_signer, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::SignerKey(KeyError::SignKeyRefused));
}

#[test]
fn reader_step_6() {
    // First entry not signed by the subject.
    let mut not_subject = raw_first(1);
    not_subject.signer = *key_n(2).public().as_bytes();
    let error = List::read(user(1), &encode_raw(user(1), &not_subject, &key_n(2))).unwrap_err();
    assert_eq!(error, ListError::SignerNotAllowed);
    assert_eq!(error.step(), 6);

    // First entry with role recovery.
    let mut recovery_first = raw_first(1);
    recovery_first.role = 2;
    let error = List::read(user(1), &encode_raw(user(1), &recovery_first, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::SignerNotAllowed);

    // Signed by a device that is not active.
    let list = List::start(user(1), 1, &key_n(1), &seal_n(1), &[]).unwrap();
    let mut inactive = raw_first(1);
    inactive.kind = 3;
    inactive.number = 2;
    inactive.previous = list.head().hash.0;
    inactive.signer = *key_n(9).public().as_bytes();
    let error = read_after(&list, &encode_raw(user(1), &inactive, &key_n(9))).unwrap_err();
    assert_eq!(error, ListError::SignerNotActive);

    // A new seal key must be signed by the subject itself.
    let mut two = list.clone();
    add_device(&mut two, 1, 2, 2, Role::App, &[]).unwrap();
    let wrong_signer = RawEntry {
        version: 1,
        kind: 4,
        role: 1,
        suite: 1,
        generation: two.generation(),
        number: 3,
        previous: two.head().hash.0,
        subject_sign: *key_n(1).public().as_bytes(),
        subject_seal: *seal_n(4).as_bytes(),
        signer: *key_n(2).public().as_bytes(),
        consent: None,
        extension: &[],
    };
    let error = read_after(&two, &encode_raw(user(1), &wrong_signer, &key_n(2))).unwrap_err();
    assert_eq!(error, ListError::SignerNotAllowed);

    // A recovery key cannot add another recovery key.
    let mut with_recovery = list.clone();
    add_device(&mut with_recovery, 1, 2, 2, Role::Recovery, &[]).unwrap();
    let error = read_after(
        &with_recovery,
        &add_bytes(&with_recovery, 2, 3, 3, Role::Recovery, &[]),
    )
    .unwrap_err();
    assert_eq!(error, ListError::SignerNotAllowed);

    // A new seal key with role recovery.
    let role_recovery = RawEntry {
        version: 1,
        kind: 4,
        role: 2,
        suite: 1,
        generation: list.generation(),
        number: 2,
        previous: list.head().hash.0,
        subject_sign: *key_n(1).public().as_bytes(),
        subject_seal: *seal_n(4).as_bytes(),
        signer: *key_n(1).public().as_bytes(),
        consent: None,
        extension: &[],
    };
    let error = read_after(&list, &encode_raw(user(1), &role_recovery, &key_n(1))).unwrap_err();
    assert_eq!(error, ListError::SignerNotAllowed);
}

#[test]
fn reader_step_7() {
    let list = List::start(user(1), 1, &key_n(1), &seal_n(1), &[]).unwrap();

    // The subject's sign key was on the list before.
    let error = read_after(&list, &add_bytes(&list, 1, 1, 2, Role::App, &[])).unwrap_err();
    assert_eq!(error, ListError::SubjectKeyUsedBefore);

    // The seal key was on the list before.
    let error = read_after(&list, &add_bytes(&list, 1, 2, 1, Role::App, &[])).unwrap_err();
    assert_eq!(error, ListError::SealKeyUsedBefore);

    // An eleventh active app device.
    let mut full = list.clone();
    for dev in 2..=10u16 {
        add_device(&mut full, 1, dev, dev, Role::App, &[]).unwrap();
    }
    assert_eq!(full.active().len(), 10);
    let error = read_after(&full, &add_bytes(&full, 1, 11, 11, Role::App, &[])).unwrap_err();
    assert_eq!(error, ListError::TooManyAppDevices);

    // A second active recovery key.
    let mut with_recovery = list.clone();
    add_device(&mut with_recovery, 1, 2, 2, Role::Recovery, &[]).unwrap();
    let error = read_after(
        &with_recovery,
        &add_bytes(&with_recovery, 1, 3, 3, Role::Recovery, &[]),
    )
    .unwrap_err();
    assert_eq!(error, ListError::TooManyRecoveryKeys);

    // Removing a device that is not active.
    let error = read_after(&list, &remove_bytes(&list, 1, 9, 9, Role::App, &[])).unwrap_err();
    assert_eq!(error, ListError::SubjectNotActive);

    // Removing an active device with other keys written.
    let error = read_after(&list, &remove_bytes(&list, 1, 1, 9, Role::App, &[])).unwrap_err();
    assert_eq!(error, ListError::SubjectKeysChanged);

    // Removing an active device with the wrong role.
    let error = read_after(&list, &remove_bytes(&list, 1, 1, 1, Role::Recovery, &[])).unwrap_err();
    assert_eq!(error, ListError::SubjectKeysChanged);

    // A new seal key that was on the list before.
    let error = read_after(&list, &new_seal_bytes(&list, 1, 1, &[])).unwrap_err();
    assert_eq!(error, ListError::SealKeyUsedBefore);
    for error in [
        ListError::SubjectKeyUsedBefore,
        ListError::SealKeyUsedBefore,
        ListError::TooManyAppDevices,
        ListError::TooManyRecoveryKeys,
        ListError::SubjectNotActive,
        ListError::SubjectKeysChanged,
    ] {
        assert_eq!(error.step(), 7);
    }
}

#[test]
fn reader_step_8() {
    let list = List::start(user(1), 1, &key_n(1), &seal_n(1), &[]).unwrap();
    // Signed by device 2 while the entry names device 1 as signer.
    let entry = RawEntry {
        version: 1,
        kind: 3,
        role: 1,
        suite: 1,
        generation: list.generation(),
        number: 2,
        previous: list.head().hash.0,
        subject_sign: *key_n(1).public().as_bytes(),
        subject_seal: *seal_n(1).as_bytes(),
        signer: *key_n(1).public().as_bytes(),
        consent: None,
        extension: &[],
    };
    let error = read_after(&list, &encode_raw(user(1), &entry, &key_n(2))).unwrap_err();
    assert_eq!(error, ListError::Signature(SignatureError::Verify));
    assert_eq!(error.step(), 8);

    // An add with an all-zero consent.
    let error = read_after(
        &list,
        &add_with_consent(&list, 1, 2, 2, Role::App, [0; 64], &[]),
    )
    .unwrap_err();
    assert!(matches!(error, ListError::Consent(_)));
    assert_eq!(error.step(), 8);
}

#[test]
fn consent_is_bound_to_list_role_and_user() {
    let list_a = List::start(user(1), 1, &key_n(1), &seal_n(1), &[]).unwrap();
    let list_b = List::start(user(1), 2, &key_n(1), &seal_n(1), &[]).unwrap();
    assert_ne!(list_a.identity(), list_b.identity());

    // Consent given for list A used on list B.
    let subject = key_n(2);
    let consent_a = subject.consent(user(1), list_a.identity(), Role::App, &seal_n(2));
    let error = read_after(
        &list_b,
        &add_with_consent(&list_b, 1, 2, 2, Role::App, consent_a, &[]),
    )
    .unwrap_err();
    assert!(matches!(error, ListError::Consent(_)));
    assert_eq!(error.step(), 8);
    // The same consent works on list A.
    assert!(
        read_after(
            &list_a,
            &add_with_consent(&list_a, 1, 2, 2, Role::App, consent_a, &[])
        )
        .is_ok()
    );

    // Consent for the app role used on a recovery-key entry.
    let consent_app = subject.consent(user(1), list_a.identity(), Role::App, &seal_n(2));
    let error = read_after(
        &list_a,
        &add_with_consent(&list_a, 1, 2, 2, Role::Recovery, consent_app, &[]),
    )
    .unwrap_err();
    assert!(matches!(error, ListError::Consent(_)));

    // Consent given for another user.
    let consent_other_user = subject.consent(user(2), list_a.identity(), Role::App, &seal_n(2));
    let error = read_after(
        &list_a,
        &add_with_consent(&list_a, 1, 2, 2, Role::App, consent_other_user, &[]),
    )
    .unwrap_err();
    assert!(matches!(error, ListError::Consent(_)));
}

#[test]
fn refused_appends_leave_the_list_unchanged() {
    let mut list = sample();
    let before = list.bytes().to_vec();
    let head_before = list.head();

    let subject = key_n(20);
    let seal = seal_n(20);
    let consent = subject.consent(list.user(), list.identity(), Role::App, &seal);
    // An add by a signer that is not active.
    assert!(
        list.append_add(
            &key_n(19),
            Subject {
                sign: subject.public(),
                seal,
                role: Role::App,
            },
            consent,
            &[],
        )
        .is_err()
    );
    assert_eq!(list.bytes(), before);
    assert_eq!(list.head(), head_before);

    // An add with a seal key already on the list.
    let seal_used = seal_n(4);
    let consent = subject.consent(list.user(), list.identity(), Role::App, &seal_used);
    assert!(
        list.append_add(
            &key_n(1),
            Subject {
                sign: subject.public(),
                seal: seal_used,
                role: Role::App,
            },
            consent,
            &[],
        )
        .is_err()
    );
    assert_eq!(list.bytes(), before);
    assert_eq!(list.head(), head_before);

    // A remove with the wrong role, and one for a device that is not active.
    assert!(
        list.append_remove(
            &key_n(1),
            Subject {
                sign: key_n(1).public(),
                seal: seal_n(4),
                role: Role::Recovery,
            },
            &[],
        )
        .is_err()
    );
    assert!(
        list.append_remove(
            &key_n(1),
            Subject {
                sign: key_n(9).public(),
                seal: seal_n(9),
                role: Role::App,
            },
            &[],
        )
        .is_err()
    );
    assert_eq!(list.bytes(), before);
    assert_eq!(list.head(), head_before);

    // A new seal key that was used before, and one by a signer that is not active.
    assert!(list.append_new_seal_key(&key_n(1), seal_n(4), &[]).is_err());
    assert!(
        list.append_new_seal_key(&key_n(9), seal_n(21), &[])
            .is_err()
    );
    assert_eq!(list.bytes(), before);
    assert_eq!(list.head(), head_before);

    // The same list still accepts a valid append.
    list.append_new_seal_key(&key_n(1), seal_n(21), &[])
        .unwrap();
    assert!(list.bytes().starts_with(&before));
    assert_eq!(list.number(), 7);
}

#[test]
fn reader_step_9() {
    let full = long_list_1024();
    let extra = encode_raw(user(1), &raw_first(1), &key_n(999));
    let error = read_after(&full, &extra).unwrap_err();
    assert_eq!(error, ListError::TooManyEntries);
    assert_eq!(error.step(), 0);

    let mut almost = long_list_1014();
    let error = almost
        .append_new_seal_key(&key_n(1), seal_n(999), &[])
        .unwrap_err();
    assert_eq!(error, ListError::NoRoomToRemove);
    assert_eq!(error.step(), 9);
}

#[test]
fn changing_any_byte_is_refused() {
    let list = sample();
    let bytes = list.bytes();
    for at in 0..bytes.len() {
        let mut changed = bytes.to_vec();
        changed[at] ^= 0x01;
        assert!(
            List::read(list.user(), &changed).is_err(),
            "byte {at} changed"
        );
    }
}

#[test]
fn changed_length_field_is_refused() {
    let list = sample();
    let bytes = list.bytes();

    // First entry: 208 bytes.
    let mut longer = bytes.to_vec();
    longer[0..2].copy_from_slice(&209u16.to_be_bytes());
    assert_eq!(
        List::read(list.user(), &longer),
        Err(ListError::EntryLength)
    );
    let mut out_of_range = bytes.to_vec();
    out_of_range[0..2].copy_from_slice(&207u16.to_be_bytes());
    assert_eq!(
        List::read(list.user(), &out_of_range),
        Err(ListError::BadLength)
    );
    let mut past_end = bytes.to_vec();
    past_end[0..2].copy_from_slice(&(bytes.len() as u16 + 1).to_be_bytes());
    assert!(List::read(list.user(), &past_end).is_err());
}

#[test]
fn compare_follows_the_table() {
    let owner = user(1);
    let mut base = List::start(owner, 100, &key_n(1), &seal_n(1), &[]).unwrap();
    add_device(&mut base, 1, 2, 2, Role::App, &[]).unwrap();
    assert_eq!(compare(&base, &base), Ok(Comparison::Same));

    let mut longer = base.clone();
    add_device(&mut longer, 1, 3, 3, Role::App, &[]).unwrap();
    assert_eq!(compare(&base, &longer), Ok(Comparison::Longer));
    assert_eq!(
        compare(&longer, &base),
        Ok(Comparison::Shorter {
            missing: vec![longer.entry(3).unwrap().to_vec()],
        })
    );

    let mut fork = List::start(owner, 100, &key_n(1), &seal_n(1), &[]).unwrap();
    add_device(&mut fork, 1, 4, 4, Role::App, &[]).unwrap();
    assert_eq!(compare(&base, &fork), Ok(Comparison::Fork));
    let mut fork3 = fork.clone();
    add_device(&mut fork3, 1, 5, 5, Role::App, &[]).unwrap();
    assert_eq!(compare(&base, &fork3), Ok(Comparison::Fork));
    assert_eq!(compare(&fork3, &base), Ok(Comparison::Fork));

    let started_over = List::start(owner, 101, &key_n(9), &seal_n(9), &[]).unwrap();
    assert_eq!(compare(&base, &started_over), Ok(Comparison::StartedOver));
    let old = List::start(owner, 99, &key_n(1), &seal_n(1), &[]).unwrap();
    assert_eq!(compare(&base, &old), Ok(Comparison::Old));
    let other_first = List::start(owner, 100, &key_n(9), &seal_n(9), &[]).unwrap();
    assert_eq!(compare(&base, &other_first), Ok(Comparison::Fork));

    let other_user = List::start(user(2), 100, &key_n(1), &seal_n(1), &[]).unwrap();
    assert_eq!(
        compare(&base, &other_user),
        Err(CompareError::DifferentUsers)
    );
}

#[test]
fn generation_after_a_restore() {
    assert_eq!(next_generation(0, 0), Some(1));
    assert_eq!(next_generation(0, 1), Some(1));
    assert_eq!(next_generation(4, 100), Some(100));
    assert_eq!(next_generation(500, 400), Some(501));
    assert_eq!(next_generation(u32::MAX, 0), None);
    assert_eq!(next_generation(u32::MAX, u32::MAX), None);

    let old = List::start(user(1), 2, &key_n(1), &seal_n(1), &[]).unwrap();
    let restored = List::start(
        user(1),
        next_generation(0, 1_700_000_000).unwrap(),
        &key_n(9),
        &seal_n(9),
        &[],
    )
    .unwrap();
    assert_eq!(restored.generation(), 1_700_000_000);
    assert_eq!(compare(&old, &restored), Ok(Comparison::StartedOver));
    assert_eq!(next_generation(old.generation(), 0), Some(3));
}

#[derive(Clone, Copy)]
struct TestActive {
    dev: u16,
    seal: u16,
    role: Role,
}

fn random_list(user: UserId, generation: u32, steps: &[[u8; 32]]) -> List {
    let mut list = List::start(user, generation, &key_n(1), &seal_n(1), &[]).unwrap();
    let mut active = vec![TestActive {
        dev: 1,
        seal: 1,
        role: Role::App,
    }];
    let mut next_dev = 2u16;
    let mut next_seal_key = 1000u16;
    for step in steps {
        if active.is_empty() {
            break;
        }
        let extension_len = usize::from(step[2] % 8);
        let extension = &step[3..3 + extension_len];
        match step[0] % 4 {
            0 => {
                let apps = active.iter().filter(|a| a.role == Role::App).count();
                if apps >= 10 {
                    continue;
                }
                let signer = active[usize::from(step[1]) % active.len()].dev;
                let dev = next_dev;
                next_dev += 1;
                let subject = key_n(dev);
                let seal = seal_n(dev);
                let consent = subject.consent(list.user(), list.identity(), Role::App, &seal);
                list.append_add(
                    &key_n(signer),
                    Subject {
                        sign: subject.public(),
                        seal,
                        role: Role::App,
                    },
                    consent,
                    extension,
                )
                .unwrap();
                active.push(TestActive {
                    dev,
                    seal: dev,
                    role: Role::App,
                });
            }
            1 => {
                let recovery = active.iter().any(|a| a.role == Role::Recovery);
                let app_signers: Vec<usize> = active
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.role == Role::App)
                    .map(|(i, _)| i)
                    .collect();
                if recovery || app_signers.is_empty() {
                    continue;
                }
                let signer = active[app_signers[usize::from(step[1]) % app_signers.len()]].dev;
                let dev = next_dev;
                next_dev += 1;
                let subject = key_n(dev);
                let seal = seal_n(dev);
                let consent = subject.consent(list.user(), list.identity(), Role::Recovery, &seal);
                list.append_add(
                    &key_n(signer),
                    Subject {
                        sign: subject.public(),
                        seal,
                        role: Role::Recovery,
                    },
                    consent,
                    extension,
                )
                .unwrap();
                active.push(TestActive {
                    dev,
                    seal: dev,
                    role: Role::Recovery,
                });
            }
            2 => {
                let subject_index = usize::from(step[1]) % active.len();
                let signer_index = usize::from(step[2]) % active.len();
                let subject = active[subject_index];
                list.append_remove(
                    &key_n(active[signer_index].dev),
                    Subject {
                        sign: key_n(subject.dev).public(),
                        seal: seal_n(subject.seal),
                        role: subject.role,
                    },
                    extension,
                )
                .unwrap();
                active.remove(subject_index);
            }
            _ => {
                let app_indices: Vec<usize> = active
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.role == Role::App)
                    .map(|(i, _)| i)
                    .collect();
                if app_indices.is_empty() {
                    continue;
                }
                let index = app_indices[usize::from(step[1]) % app_indices.len()];
                let seal = seal_n(next_seal_key);
                next_seal_key += 1;
                list.append_new_seal_key(&key_n(active[index].dev), seal, extension)
                    .unwrap();
                active[index].seal = next_seal_key - 1;
            }
        }
    }
    List::read(user, list.bytes()).unwrap()
}

fn entry_boundaries(list: &List) -> Vec<usize> {
    let mut offset = 0;
    let mut ends = Vec::new();
    for number in 1..=list.number() {
        offset += list.entry(number).unwrap().len();
        ends.push(offset);
    }
    ends
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn random_lists_cuts_swaps_and_joins(
        base in proptest::array::uniform32(any::<u8>()),
        steps in prop::collection::vec(proptest::array::uniform32(any::<u8>()), 0..10),
        other_base in proptest::array::uniform32(any::<u8>()),
        other_steps in prop::collection::vec(proptest::array::uniform32(any::<u8>()), 0..6),
        positions in proptest::array::uniform4(any::<u32>()),
    ) {
        let user = UserId([base[0]; 16]);
        let generation =
            u32::from_be_bytes([base[1], base[2], base[3], base[4]]).max(1);
        let list = random_list(user, generation, &steps);
        let bytes = list.bytes().to_vec();
        let len = bytes.len();
        let bounds = entry_boundaries(&list);
        prop_assert_eq!(List::read(user, &bytes).unwrap(), list.clone());

        // A cut (truncation) is accepted only at an entry boundary, and then equals the prefix.
        let cut = positions[0] as usize % (len + 1);
        match List::read(user, &bytes[..cut]) {
            Ok(prefix) => {
                prop_assert!(cut > 0 && bounds.contains(&cut), "cut at {}", cut);
                prop_assert_eq!(prefix.bytes(), &bytes[..cut]);
                prop_assert_eq!(prefix.identity(), list.identity());
                let count = bounds.iter().position(|&b| b == cut).unwrap() + 1;
                prop_assert_eq!(prefix.number() as usize, count);
            }
            Err(_) => prop_assert!(cut == 0 || !bounds.contains(&cut)),
        }

        // Cutting out a slice: only removing a suffix at an entry boundary keeps a prefix.
        let a = positions[1] as usize % (len + 1);
        let b = positions[2] as usize % (len + 1);
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let mut cut_out = bytes.clone();
        cut_out.drain(start..end);
        if start == end {
            prop_assert_eq!(List::read(user, &cut_out).unwrap(), list.clone());
        } else if end == len && start > 0 && bounds.contains(&start) {
            let prefix = List::read(user, &cut_out).unwrap();
            prop_assert_eq!(prefix.bytes(), &bytes[..start]);
            prop_assert_eq!(prefix.identity(), list.identity());
        } else {
            prop_assert!(List::read(user, &cut_out).is_err(), "cut out {}..{}", start, end);
        }

        // Swapping two bytes is refused unless nothing changed.
        let left = positions[3] as usize % len;
        let right = cut % len;
        let mut swapped = bytes.clone();
        swapped.swap(left, right);
        if swapped == bytes {
            prop_assert_eq!(List::read(user, &swapped).unwrap(), list.clone());
        } else {
            prop_assert!(List::read(user, &swapped).is_err(), "swap {} {}", left, right);
        }

        // Joining two valid lists is refused.
        let other_user = UserId([other_base[0]; 16]);
        let other_generation =
            u32::from_be_bytes([other_base[1], other_base[2], other_base[3], other_base[4]])
                .max(1);
        let other = random_list(other_user, other_generation, &other_steps);
        let joined = [list.bytes(), other.bytes()].concat();
        prop_assert!(List::read(user, &joined).is_err());
        let doubled = [list.bytes(), list.bytes()].concat();
        prop_assert!(List::read(user, &doubled).is_err());
    }
}

#[test]
fn consent_of_gives_the_consent_of_the_entry_that_added_a_device() {
    let list = sample();
    let added: Vec<(DeviceId, [u8; 64])> = (2..=list.number())
        .filter_map(|number| {
            let raw = list.entry(number).unwrap();
            let (kind, subject) = list.subject(number).unwrap();
            (kind == Kind::Add).then(|| {
                let consent = raw[142..206].try_into().unwrap();
                (device_id(&subject.sign), consent)
            })
        })
        .collect();
    assert!(!added.is_empty());
    for (device, consent) in &added {
        assert_eq!(list.consent_of(*device), Some(*consent));
    }

    // The first device joined by no add entry, and a device the list never named has none.
    let (_, first) = list.subject(1).unwrap();
    assert_eq!(list.consent_of(device_id(&first.sign)), None);
    assert_eq!(list.consent_of(device_id(&key_n(900).public())), None);

    // A recovery key's consent is there too, also after it was removed.
    let signer = key_n(1);
    let mut list = List::start(user(1), 5, &signer, &seal_n(1), &[]).unwrap();
    let recovery = key_n(901);
    let consent = recovery.consent(list.user(), list.identity(), Role::Recovery, &seal_n(901));
    let subject = Subject {
        sign: recovery.public(),
        seal: seal_n(901),
        role: Role::Recovery,
    };
    list.append_add(&signer, subject, consent, &[]).unwrap();
    assert_eq!(list.consent_of(device_id(&subject.sign)), Some(consent));
    list.append_remove(&signer, subject, &[]).unwrap();
    assert_eq!(list.consent_of(device_id(&subject.sign)), Some(consent));
}
