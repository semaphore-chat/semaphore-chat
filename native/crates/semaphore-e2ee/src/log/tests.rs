use super::*;
use crate::{StandingError, standing};
use ed25519_dalek::VerifyingKey;
use proptest::prelude::*;
use sha2::{Digest, Sha256};

fn scope() -> Scope {
    Scope::new("https://chat.example", "user-1").unwrap()
}

fn other_scope() -> Scope {
    Scope::new("https://chat.example", "user-2").unwrap()
}

fn key(n: u16) -> DeviceKey {
    let mut seed = [7; 32];
    seed[..2].copy_from_slice(&n.to_be_bytes());
    DeviceKey::from_seed(&seed)
}

fn first(n: u16) -> DeviceLog {
    DeviceLog::first(&scope(), &key(n), None).unwrap().0
}

/// What `new` signs to be added by `by` after `log`.
fn proven<'a>(
    log: &'a DeviceLog,
    head: &'a Hash,
    approver: &'a PublicKey,
    subject: &'a PublicKey,
) -> Proven<'a> {
    Proven {
        scope: &log.scope,
        attempt: AttemptId([9; 16]),
        identity: &log.identity,
        seen: log.number(),
        head,
        approver,
        subject,
    }
}

fn signed(new: u16, what: Proven) -> Proof {
    Proof {
        seen: what.seen,
        attempt: what.attempt,
        signature: key(new).sign(&what.message()),
    }
}

fn proof(log: &DeviceLog, by: u16, new: u16) -> Proof {
    let (head, approver, subject) = (log.head(), key(by).public(), key(new).public());
    signed(new, proven(log, &head, &approver, &subject))
}

fn add(log: &DeviceLog, by: u16, new: u16) -> DeviceLog {
    log.add(&key(by), key(new).public(), proof(log, by, new))
        .unwrap()
}

fn remove(log: &DeviceLog, by: u16, gone: u16) -> DeviceLog {
    log.remove(&key(by), key(gone).public()).unwrap().0
}

/// Devices 1, 2, 3 added, 2 removed, 4 added.
fn sample() -> DeviceLog {
    let log = add(&add(&first(1), 1, 2), 2, 3);
    add(&remove(&log, 3, 2), 3, 4)
}

fn entries(log: &DeviceLog) -> Vec<Vec<u8>> {
    (1..=log.number())
        .map(|n| log.entry(n).unwrap().to_vec())
        .collect()
}

fn check(bytes: &[u8]) -> Result<DeviceLog, LogError> {
    DeviceLog::verify(&scope(), bytes)
}

/// An entry that would come next after `log`, with any fields, correctly signed by `by`.
fn forge(log: &DeviceLog, by: u16, kind: Kind, subject: PublicKey) -> Entry {
    Entry {
        number: log.number() + 1,
        previous: log.head(),
        kind,
        subject,
        signer: key(by).public(),
        signature: [0; 64],
    }
    .sign(&log.scope, &key(by))
}

fn with(log: &DeviceLog, entry: &Entry) -> Result<(), LogError> {
    check_entry(&scope(), log.bytes(), &entry.encode())
}

#[test]
fn a_log_reads_back_and_answers() {
    let log = sample();
    let read = check(log.bytes()).unwrap();
    assert_eq!(read, log);
    assert_eq!(entries(&read).concat(), log.bytes());
    assert_eq!(read.number(), 5);
    assert_eq!(read.head(), hash(&[read.entry(5).unwrap()]));
    assert_eq!(
        read.active_devices(),
        [key(1).public(), key(3).public(), key(4).public()]
    );
    assert!(read.was_removed(&key(2).public()) && !read.was_removed(&key(1).public()));
    assert_eq!(read.entry(0), None);
    assert_eq!(read.entry(6), None);
    let code = read.identity_code();
    assert_eq!(code.len(), 35);
    assert!(
        code.split(' ')
            .all(|g| g.len() == 5 && g.parse::<u32>().is_ok())
    );
    for raw in entries(&read) {
        assert_eq!(Entry::decode(&raw).unwrap().encode(), raw);
        assert!(raw.len() <= MAX_ENTRY_BYTES);
    }
}

#[test]
fn standing_needs_the_id_and_the_key_and_names_the_owner() {
    let log = sample();
    let (one, two, nine) = (key(1), key(2), key(9));
    let active = Standing::Active { owner: scope() };
    let revoked = Standing::Revoked { owner: scope() };
    assert_eq!(log.standing(&one.id(), &one.public()), active);
    assert_eq!(log.standing(&two.id(), &two.public()), revoked);
    assert_eq!(log.standing(&nine.id(), &nine.public()), Standing::Unknown);
    assert_eq!(log.standing(&two.id(), &one.public()), Standing::Unknown);
    let other = DeviceLog::first(&other_scope(), &nine, None).unwrap().0;
    let (pin, other_pin) = (log.pin(), other.pin());
    let all = |k: &DeviceKey| standing([(&other, &other_pin), (&log, &pin)], &k.id(), &k.public());
    assert_eq!(
        all(&nine),
        Ok(Standing::Active {
            owner: other_scope()
        })
    );
    assert_eq!(all(&two), Ok(revoked.clone()));
    assert_eq!(all(&key(8)), Ok(Standing::Unknown));
    // An older copy of the same log does not undo a removal, in either order.
    let older = check(&entries(&log)[..3].concat()).unwrap();
    let older_pin = older.pin();
    let (older, log) = ((&older, &older_pin), (&log, &pin));
    for logs in [[older, log], [log, older]] {
        assert_eq!(
            standing(logs, &two.id(), &two.public()),
            Ok(revoked.clone())
        );
    }
}

#[test]
fn a_key_on_two_peoples_logs_is_an_error() {
    let log = sample();
    let thief = DeviceLog::first(&other_scope(), &key(50), None).unwrap().0;
    // Active here and active there, and revoked here and active there.
    for n in [1, 2] {
        let thief = add(&thief, 50, n);
        let (pin, thief_pin) = (log.pin(), thief.pin());
        let (log, thief) = ((&log, &pin), (&thief, &thief_pin));
        for logs in [[log, thief], [thief, log]] {
            assert_eq!(
                standing(logs, &key(n).id(), &key(n).public()),
                Err(StandingError::TwoOwners)
            );
        }
    }
}

#[test]
fn standing_refuses_a_log_that_is_not_the_one_pinned() {
    let log = sample();
    let again = DeviceLog::first(&scope(), &key(20), Some(&log)).unwrap().0;
    let older = check(&entries(&log)[..3].concat()).unwrap();
    let one = key(1);
    let ask = |a: &DeviceLog, pin: &Pinned| standing([(a, pin)], &one.id(), &one.public());
    // The log of the identity given up, against the pin held now.
    assert_eq!(
        ask(&log, &again.pin()),
        Err(StandingError::Pin(PinError::OtherIdentity))
    );
    assert_eq!(
        ask(&older, &log.pin()),
        Err(StandingError::Pin(PinError::Shorter))
    );
}

#[test]
fn a_saved_pin_keeps_taken_from_going_back() {
    let log = sample();
    let proposed = log.remove(&key(1), key(4).public()).unwrap();
    let after = [log.bytes(), proposed.entry()].concat();
    let (taken, pin) = proposed.taken(&after, Known::Pin(&log.pin())).unwrap();
    // The app saw a longer log since.
    let longer = add(&taken, 1, 6).pin();
    assert_eq!(
        proposed.taken(&after, Known::Pin(&longer)).err(),
        Some(OpenError::Pin(PinError::Shorter))
    );
    // Or another one of the same length: device 3 wrote first.
    let theirs = remove(&log, 3, 4).pin();
    assert_eq!(theirs.number, pin.number);
    assert_eq!(
        proposed.taken(&after, Known::Pin(&theirs)).err(),
        Some(OpenError::Pin(PinError::Different))
    );
}

#[test]
fn a_new_first_entry_needs_a_key_the_old_log_never_had() {
    let log = sample();
    let first_of = |n| {
        DeviceLog::first(&scope(), &key(n), None)
            .unwrap()
            .entry()
            .to_vec()
    };
    // Keys 1 and 3 are active, 2 was removed.
    for used in [1, 2, 3] {
        assert_eq!(
            check_first(&scope(), log.bytes(), &first_of(used)),
            Err(LogError::KeyUsedBefore)
        );
    }
    assert_eq!(check_first(&scope(), log.bytes(), &first_of(20)), Ok(()));
    assert_eq!(check_first(&scope(), &[], &first_of(1)), Ok(()));
    // Only a first entry, and only over a log that reads.
    let next = log.remove(&key(1), key(4).public()).unwrap();
    assert!(check_first(&scope(), log.bytes(), next.entry()).is_err());
    assert_eq!(
        check_first(&scope(), &log.bytes()[1..], &first_of(20)),
        check(&log.bytes()[1..]).map(|_| ())
    );
}

#[test]
fn another_scope_is_refused() {
    let log = sample();
    for (server, user) in [
        ("https://chat.example", "user-2"),
        ("https://other.example", "user-1"),
        ("http://chat.example", "user-1"),
        ("https://chat.example:8443", "user-1"),
    ] {
        let scope = Scope::new(server, user).unwrap();
        assert_eq!(
            DeviceLog::verify(&scope, log.bytes()),
            Err(LogError::Signature)
        );
    }
    let same_key = DeviceLog::first(&other_scope(), &key(1), None).unwrap().0;
    assert_ne!(same_key.identity(), log.identity());
    assert_ne!(same_key.identity_code(), log.identity_code());
}

#[test]
fn a_removed_or_unknown_device_cannot_sign() {
    let log = sample();
    for by in [2, 9] {
        let removal = forge(&log, by, Kind::Remove, key(1).public());
        assert_eq!(with(&log, &removal), Err(LogError::SignerNotActive));
        let adding = forge(&log, by, Kind::Add(proof(&log, by, 5)), key(5).public());
        assert_eq!(with(&log, &adding), Err(LogError::SignerNotActive));
        assert_eq!(
            log.remove(&key(by), key(1).public()).err(),
            Some(LogError::SignerNotActive)
        );
    }
    // A device can't add itself back, or in.
    let own = forge(&log, 9, Kind::Add(proof(&log, 9, 9)), key(9).public());
    assert_eq!(with(&log, &own), Err(LogError::SignerNotActive));
}

#[test]
fn a_key_is_added_once_ever() {
    let log = sample();
    for used in [1, 2, 3] {
        let again = forge(&log, 1, Kind::Add(proof(&log, 1, used)), key(used).public());
        assert_eq!(with(&log, &again), Err(LogError::KeyUsedBefore));
    }
}

#[test]
fn only_an_active_device_can_be_removed() {
    let log = sample();
    for gone in [2, 9] {
        let removal = forge(&log, 1, Kind::Remove, key(gone).public());
        assert_eq!(with(&log, &removal), Err(LogError::NotActive));
    }
}

#[test]
fn the_last_device_can_leave_and_then_nothing_is_accepted() {
    let log = add(&first(1), 1, 2);
    let dead = remove(&remove(&log, 2, 1), 2, 2);
    assert!(dead.active_devices().is_empty());
    assert_eq!(check(dead.bytes()), Ok(dead.clone()));
    for by in [1, 2, 3] {
        for kind in [Kind::Remove, Kind::Add(proof(&dead, by, 3))] {
            let entry = forge(&dead, by, kind, key(3).public());
            assert_eq!(with(&dead, &entry), Err(LogError::SignerNotActive));
        }
    }
}

#[test]
fn the_shape_of_the_chain_is_checked() {
    let log = sample();
    let good = forge(&log, 1, Kind::Remove, key(4).public());
    assert!(with(&log, &good).is_ok());
    let changed = |f: &dyn Fn(&mut Entry)| {
        let mut entry = good.clone();
        f(&mut entry);
        with(&log, &entry.sign(&scope(), &key(1)))
    };
    assert_eq!(changed(&|e| e.number = 5), Err(LogError::Number));
    assert_eq!(changed(&|e| e.number = 7), Err(LogError::Number));
    assert_eq!(
        changed(&|e| e.previous = Hash([0; 32])),
        Err(LogError::PreviousHash)
    );
    assert_eq!(
        changed(&|e| e.kind = Kind::First),
        Err(LogError::First),
        "a second first device"
    );
}

#[test]
fn the_first_entry_is_checked() {
    let one = key(1).public();
    let empty = DeviceLog::empty(&scope());
    for kind in [Kind::Remove, Kind::Add(proof(&sample(), 1, 1))] {
        assert_eq!(
            with(&empty, &forge(&empty, 1, kind, one)),
            Err(LogError::First)
        );
    }
    // Signed by another key than its own.
    let other = forge(&empty, 2, Kind::First, one);
    assert_eq!(with(&empty, &other), Err(LogError::First));
    let mut first = forge(&empty, 1, Kind::First, one);
    assert_eq!(with(&empty, &first), Ok(()));
    first.previous = Hash([1; 32]);
    assert_eq!(
        with(&empty, &first.sign(&scope(), &key(1))),
        Err(LogError::PreviousHash)
    );
}

#[test]
fn an_added_device_must_hold_its_key_and_agree_to_this_signer() {
    let log = sample();
    let refused = |proof: Proof| with(&log, &forge(&log, 1, Kind::Add(proof), key(5).public()));
    assert_eq!(refused(proof(&log, 1, 5)), Ok(()));
    // Another key's signature.
    assert_eq!(refused(proof(&log, 1, 6)), Err(LogError::Proof));
    // Signed about something else: each thing the proof covers in turn.
    let (head, one, five) = (log.head(), key(1).public(), key(5).public());
    let scope = other_scope();
    let zero = Hash([0; 32]);
    let (three, six) = (key(3).public(), key(6).public());
    let honest = proven(&log, &head, &one, &five);
    let changes = [
        Proven {
            scope: &scope,
            ..honest
        },
        Proven {
            identity: &zero,
            ..honest
        },
        Proven {
            head: &zero,
            ..honest
        },
        Proven {
            approver: &three,
            ..honest
        },
        Proven {
            subject: &six,
            ..honest
        },
        Proven {
            seen: honest.seen - 1,
            ..honest
        },
        Proven {
            attempt: AttemptId([8; 16]),
            ..honest
        },
    ];
    for (i, what) in changes.into_iter().enumerate() {
        let mut made = signed(5, what);
        // The entry carries these two itself: keep the honest ones there.
        (made.seen, made.attempt) = (log.number(), AttemptId([9; 16]));
        assert_eq!(refused(made), Err(LogError::Proof), "change {i}");
    }
    // A head the log does not have.
    for seen in [0, log.number() + 1] {
        let mut made = proof(&log, 1, 5);
        made.seen = seen;
        assert_eq!(refused(made), Err(LogError::Proof));
    }
    // An older head is fine: the log may have grown while the person compared digits.
    let old = check(&entries(&log)[..2].concat()).unwrap();
    assert_eq!(refused(proof(&old, 1, 5)), Ok(()));
}

/// Every other spelling of a point: y is p = 2^255 - 19 more than it need be.
fn other_spellings() -> impl Iterator<Item = [u8; 32]> {
    (0..19u8).flat_map(|y| {
        [0x7f, 0xff].map(|top| {
            let mut bytes = [0xff; 32];
            (bytes[0], bytes[31]) = (0xed + y, top);
            bytes
        })
    })
}

/// A point outside the prime-order subgroup, not of small order, written the normal way.
fn mixed_order() -> [u8; 32] {
    (0..200u32)
        .map(|i| <[u8; 32]>::from(Sha256::digest(i.to_be_bytes())))
        .find(|bytes| {
            VerifyingKey::from_bytes(bytes).is_ok_and(|k| {
                let point = k.to_edwards();
                !k.is_weak() && !point.is_torsion_free() && point.compress().to_bytes() == *bytes
            })
        })
        .unwrap()
}

#[test]
fn a_bad_key_is_refused() {
    let log = sample();
    // The neutral point and a point of order two.
    let mut neutral = [0; 32];
    neutral[0] = 1;
    let mut order_two = [0xff; 32];
    order_two[0] = 0xec;
    order_two[31] = 0x7f;
    let mut bad = vec![neutral, order_two, [0; 32], mixed_order()];
    bad.extend(other_spellings());
    for bad in bad.into_iter().map(PublicKey) {
        assert!(parse_key(&bad).is_none(), "{bad:?}");
        let entry = forge(&log, 1, Kind::Add(proof(&log, 1, 5)), bad);
        assert_eq!(with(&log, &entry), Err(LogError::BadKey));
    }
}

#[test]
fn an_entry_has_one_encoding() {
    let log = sample();
    let good = forge(&log, 1, Kind::Remove, key(4).public()).encode();
    assert_eq!(check_entry(&scope(), log.bytes(), &good), Ok(()));
    // One more byte, counted in the length.
    let mut longer = [&good[..], &[0]].concat();
    longer[1] += 1;
    assert_eq!(
        check_entry(&scope(), log.bytes(), &longer),
        Err(LogError::Encoding)
    );
    assert_eq!(
        check(&[log.bytes(), &longer].concat()),
        Err(LogError::Encoding)
    );
}

#[test]
fn a_newer_version_is_named() {
    let log = sample();
    let mut entry = forge(&log, 1, Kind::Remove, key(4).public()).encode();
    entry[2] = 2;
    assert_eq!(
        check_entry(&scope(), log.bytes(), &entry),
        Err(LogError::UnknownVersion)
    );
    assert_eq!(
        check(&[log.bytes(), &entry].concat()),
        Err(LogError::UnknownVersion)
    );
    // Also when its entries are longer than any of this version.
    let mut long = vec![0; 2 + 400];
    long[..3].copy_from_slice(&[1, 144, 2]);
    assert_eq!(check(&long), Err(LogError::UnknownVersion));
}

#[test]
fn ten_devices_and_no_more() {
    let mut log = first(1);
    for n in 2..=MAX_ACTIVE_DEVICES as u16 {
        log = add(&log, 1, n);
    }
    assert_eq!(check(log.bytes()), Ok(log.clone()));
    let eleventh = forge(&log, 1, Kind::Add(proof(&log, 1, 11)), key(11).public());
    assert_eq!(with(&log, &eleventh), Err(LogError::TooManyDevices));
    let log = remove(&log, 1, 2);
    add(&log, 1, 11);
}

/// Device 1 alone, after adding and removing `pairs` others.
fn worn(pairs: u16) -> DeviceLog {
    let mut log = first(1);
    for n in 0..pairs {
        log = remove(&add(&log, 1, n + 2), 1, n + 2);
    }
    log
}

#[test]
fn there_is_always_room_to_remove_every_device() {
    let log = worn(510);
    let log = add(&log, 1, 5000);
    let dead = remove(&remove(&log, 1, 5000), 1, 1);
    assert_eq!(dead.number() as usize, MAX_ENTRIES);
    assert_eq!(check(dead.bytes()), Ok(dead.clone()));
    // Two entries later there is room for the new device, but not for both removals.
    let log = worn(511);
    let entry = forge(&log, 1, Kind::Add(proof(&log, 1, 5000)), key(5000).public());
    assert_eq!(with(&log, &entry), Err(LogError::TooLong));
    remove(&log, 1, 1);
}

#[test]
fn only_a_log_the_server_took_counts() {
    let log = sample();
    let proposed = log.remove(&key(1), key(4).public()).unwrap();
    let sent = [log.bytes(), proposed.entry()].concat();
    let (taken, pin) = proposed.taken(&sent, Known::First).unwrap();
    assert_eq!(pin, taken.pin());
    assert!(taken.was_removed(&key(4).public()));
    // The log has grown since.
    let grown = add(&taken, 1, 6);
    assert_eq!(
        proposed.taken(grown.bytes(), Known::First).unwrap().1,
        grown.pin()
    );
    // Not there, or another device wrote that number first.
    let raced = add(&log, 1, 6);
    for server in [log.bytes(), raced.bytes()] {
        assert_eq!(
            proposed.taken(server, Known::First).err(),
            Some(OpenError::NotTaken)
        );
    }
    assert_eq!(
        proposed.taken(&[], Known::First).err(),
        Some(OpenError::Log(LogError::Empty))
    );
    // A new identity is taken the same way.
    let new = DeviceLog::first(&scope(), &key(20), None).unwrap();
    assert_eq!(new.taken(new.entry(), Known::First).unwrap().0.number(), 1);
    assert_eq!(
        new.taken(log.bytes(), Known::First).err(),
        Some(OpenError::NotTaken)
    );
}

#[test]
fn starting_again_wants_a_new_key() {
    let log = sample();
    // Active and removed keys of the old log.
    for used in [1, 2] {
        assert_eq!(
            DeviceLog::first(&scope(), &key(used), Some(&log)).err(),
            Some(LogError::KeyUsedBefore)
        );
    }
    let new = DeviceLog::first(&scope(), &key(20), Some(&log)).unwrap();
    assert_eq!(
        DeviceLog::open(&scope(), new.entry(), Known::Pin(&log.pin())).err(),
        Some(OpenError::Pin(PinError::OtherIdentity))
    );
}

#[test]
fn the_servers_check_takes_one_entry_at_a_time() {
    let log = sample();
    let all = entries(&log);
    for i in 0..all.len() {
        let before = all[..i].concat();
        assert_eq!(check_entry(&scope(), &before, &all[i]), Ok(()));
    }
    let two = all[..2].concat();
    assert_eq!(
        check_entry(&scope(), &all[..1].concat(), &two),
        Err(LogError::Encoding)
    );
    assert_eq!(
        check_entry(&scope(), &[0, 1, 1], &all[0]),
        Err(LogError::Encoding)
    );
}

#[test]
fn caps_are_checked_before_the_work() {
    assert_eq!(check(&[]), Err(LogError::Empty));
    // Refused for its size, not for what its first bytes say.
    assert_eq!(
        check(&vec![0xff; MAX_LOG_BYTES + 1]),
        Err(LogError::TooLong)
    );
    // 1025 empty frames: refused for their number, not for what is in them.
    assert_eq!(check(&[0; 2 * (MAX_ENTRIES + 1)]), Err(LogError::TooLong));
    assert_eq!(check(&[0; 2 * MAX_ENTRIES]), Err(LogError::Encoding));
    assert_eq!(check(&[0xff, 0xff, 0]), Err(LogError::Encoding));
}

#[test]
fn every_changed_byte_is_refused() {
    let log = sample();
    for at in 0..log.bytes().len() {
        for bit in 0..8 {
            let mut bytes = log.bytes().to_vec();
            bytes[at] ^= 1 << bit;
            assert!(check(&bytes).is_err(), "byte {at} bit {bit}");
        }
    }
}

#[test]
fn every_lost_added_or_repeated_byte_is_refused_or_seen_by_the_pin() {
    let log = sample();
    let bytes = log.bytes();
    let pin = log.pin();
    for at in 0..=bytes.len() {
        for extra in [0, 1, 0xff] {
            let mut longer = bytes.to_vec();
            longer.insert(at, extra);
            assert!(check(&longer).is_err(), "inserted at {at}");
        }
        if at < bytes.len() {
            let mut shorter = bytes.to_vec();
            shorter.remove(at);
            assert!(check(&shorter).is_err(), "removed at {at}");
        }
        // Cut off: only whole entries read, and the pin sees those.
        if at < bytes.len() {
            match check(&bytes[..at]) {
                Ok(cut) => {
                    assert_eq!(
                        &bytes[..at],
                        entries(&log)[..cut.number() as usize].concat()
                    );
                    assert_eq!(cut.check(&pin), Err(PinError::Shorter));
                }
                Err(e) => assert!(matches!(e, LogError::Empty | LogError::Encoding)),
            }
        }
    }
}

#[test]
fn every_missing_moved_or_repeated_entry_is_refused() {
    let log = sample();
    let all = entries(&log);
    for i in 0..all.len() {
        let mut missing = all.clone();
        missing.remove(i);
        if i + 1 < all.len() {
            assert!(check(&missing.concat()).is_err(), "without {i}");
        }
        for j in 0..=all.len() {
            let mut repeated = all.clone();
            repeated.insert(j, all[i].clone());
            assert!(check(&repeated.concat()).is_err(), "{i} again at {j}");
        }
        for j in i + 1..all.len() {
            let mut swapped = all.clone();
            swapped.swap(i, j);
            assert!(check(&swapped.concat()).is_err(), "{i} and {j}");
        }
    }
}

#[test]
fn a_pin_refuses_older_different_and_other_logs() {
    let log = sample();
    let all = entries(&log);
    let older = check(&all[..3].concat()).unwrap();
    let open =
        |bytes: &[u8], known: Known| DeviceLog::open(&scope(), bytes, known).map(|(_, pin)| pin);
    let against = |new: &DeviceLog, old: &DeviceLog| open(new.bytes(), Known::Pin(&old.pin()));
    assert_eq!(open(log.bytes(), Known::First), Ok(log.pin()));
    assert_eq!(against(&log, &log), Ok(log.pin()));
    assert_eq!(against(&log, &older), Ok(log.pin()));
    let refused = |e| Err(OpenError::Pin(e));
    assert_eq!(against(&older, &log), refused(PinError::Shorter));
    // Two versions: the same start, another fourth entry, as long or longer.
    let fork = remove(&older, 1, 3);
    let four = check(&all[..4].concat()).unwrap();
    assert_eq!(against(&fork, &four), refused(PinError::Different));
    let longer_fork = add(&add(&fork, 1, 6), 1, 7);
    assert_eq!(against(&longer_fork, &log), refused(PinError::Different));
    assert_eq!(against(&longer_fork, &four), refused(PinError::Different));
    // Starting again is another identity, however long.
    let again = add(&first(9), 9, 10);
    assert_eq!(against(&again, &log), refused(PinError::OtherIdentity));
    assert_eq!(against(&again, &older), refused(PinError::OtherIdentity));
}

/// The limit of a pin: a removed device can continue the log from before its removal, and only
/// someone who saw the removal notices.
#[test]
fn a_fork_by_a_removed_device_passes_an_older_pin() {
    let two = add(&first(1), 1, 2);
    let truth = remove(&two, 1, 2);
    let fork = add(&remove(&two, 2, 1), 2, 66);
    let (seen, _) = DeviceLog::open(&scope(), fork.bytes(), Known::Pin(&two.pin())).unwrap();
    assert_eq!(seen.identity_code(), truth.identity_code());
    assert_ne!(seen.head(), truth.head());
    assert_eq!(
        DeviceLog::open(&scope(), fork.bytes(), Known::Pin(&truth.pin())).err(),
        Some(OpenError::Pin(PinError::Different))
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Random histories agree with a plain model, read back the same, and keep their pins.
    #[test]
    fn random_logs(steps in prop::collection::vec((any::<bool>(), any::<prop::sample::Index>(), any::<prop::sample::Index>()), 0..30)) {
        let mut log = first(0);
        let mut active = vec![0u16];
        let mut removed = Vec::new();
        let mut next = 1u16;
        let mut pins = vec![log.pin()];
        for (adding, who, whom) in steps {
            if active.is_empty() {
                break;
            }
            let by = active[who.index(active.len())];
            if adding && active.len() < MAX_ACTIVE_DEVICES {
                log = add(&log, by, next);
                active.push(next);
                next += 1;
            } else {
                let gone = active.remove(whom.index(active.len()));
                log = remove(&log, by, gone);
                removed.push(gone);
            }
            pins.push(log.pin());
        }
        let read = check(log.bytes()).unwrap();
        prop_assert_eq!(&read, &log);
        let expected: Vec<_> = active.iter().map(|n| key(*n).public()).collect();
        prop_assert_eq!(read.active_devices(), &expected[..]);
        prop_assert!(removed.iter().all(|n| read.was_removed(&key(*n).public())));
        for pin in pins {
            prop_assert!(read.check(&pin).is_ok());
        }
    }

    #[test]
    fn random_bytes_are_refused_without_panic(bytes in prop::collection::vec(any::<u8>(), 0..600)) {
        prop_assert!(check(&bytes).is_err());
    }

    #[test]
    fn random_damage_is_refused(at in any::<prop::sample::Index>(), patch in prop::collection::vec(any::<u8>(), 1..80)) {
        let log = sample();
        let mut bytes = log.bytes().to_vec();
        let at = at.index(bytes.len());
        let end = (at + patch.len()).min(bytes.len());
        bytes[at..end].copy_from_slice(&patch[..end - at]);
        prop_assert!(bytes == log.bytes() || check(&bytes).is_err());
    }
}
