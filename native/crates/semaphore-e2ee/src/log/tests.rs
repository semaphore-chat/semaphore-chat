use super::*;
use proptest::prelude::*;

const SCOPE: &[u8] = b"chat.example\0user-1";

fn key(n: u16) -> DeviceKey {
    let mut seed = [7; 32];
    seed[..2].copy_from_slice(&n.to_be_bytes());
    DeviceKey::from_seed(&seed)
}

fn add(log: &DeviceLog, by: u16, new: u16) -> DeviceLog {
    log.add(&key(by), key(new).public(), log.prove(&key(new)))
        .unwrap()
}

/// Devices 1, 2, 3 added, 2 removed, 4 added.
fn sample() -> DeviceLog {
    let log = DeviceLog::first(SCOPE, &key(1));
    let log = add(&log, 1, 2);
    let log = add(&log, 2, 3);
    let log = log.remove(&key(3), key(2).public()).unwrap();
    add(&log, 3, 4)
}

fn entries(log: &DeviceLog) -> Vec<Vec<u8>> {
    (1..=log.number())
        .map(|n| log.entry(n).unwrap().to_vec())
        .collect()
}

fn check(bytes: &[u8]) -> Result<DeviceLog, LogError> {
    DeviceLog::verify(SCOPE, bytes)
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
    .sign(SCOPE, &key(by))
}

fn with(log: &DeviceLog, entry: &Entry) -> Result<DeviceLog, LogError> {
    check(&[log.bytes(), &entry.encode()].concat())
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
fn standing_needs_the_id_and_the_key() {
    let log = sample();
    let (one, two, nine) = (key(1), key(2), key(9));
    assert_eq!(log.standing(&one.id(), &one.public()), Standing::Active);
    assert_eq!(log.standing(&two.id(), &two.public()), Standing::Revoked);
    assert_eq!(log.standing(&nine.id(), &nine.public()), Standing::Unknown);
    assert_eq!(log.standing(&two.id(), &one.public()), Standing::Unknown);
    let other = DeviceLog::first(b"someone else", &nine);
    let all = |k: &DeviceKey| crate::standing([&other, &log], &k.id(), &k.public());
    assert_eq!(all(&nine), Standing::Active);
    assert_eq!(all(&two), Standing::Revoked);
    assert_eq!(all(&key(8)), Standing::Unknown);
}

#[test]
fn another_scope_is_refused() {
    let log = sample();
    for scope in [
        &b"chat.example\0user-2"[..],
        b"other.example\0user-1",
        b"",
        b"chat.example\0user-1\0",
    ] {
        assert_eq!(
            DeviceLog::verify(scope, log.bytes()),
            Err(LogError::Signature)
        );
    }
    let same_key = DeviceLog::first(b"other", &key(1));
    assert_ne!(same_key.identity(), log.identity());
    assert_ne!(same_key.identity_code(), log.identity_code());
}

#[test]
fn a_removed_or_unknown_device_cannot_sign() {
    let log = sample();
    for by in [2, 9] {
        let removal = forge(&log, by, Kind::Remove, key(1).public());
        assert_eq!(with(&log, &removal), Err(LogError::SignerNotActive));
        let adding = forge(&log, by, Kind::Add(log.prove(&key(5))), key(5).public());
        assert_eq!(with(&log, &adding), Err(LogError::SignerNotActive));
        assert_eq!(
            log.remove(&key(by), key(1).public()),
            Err(LogError::SignerNotActive)
        );
    }
    // A device can't add itself back, or in.
    let own = forge(&log, 9, Kind::Add(log.prove(&key(9))), key(9).public());
    assert_eq!(with(&log, &own), Err(LogError::SignerNotActive));
}

#[test]
fn a_key_is_added_once_ever() {
    let log = sample();
    for used in [1, 2, 3] {
        let again = forge(
            &log,
            1,
            Kind::Add(log.prove(&key(used))),
            key(used).public(),
        );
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
    let log = DeviceLog::first(SCOPE, &key(1));
    let log = add(&log, 1, 2);
    let log = log.remove(&key(2), key(1).public()).unwrap();
    let dead = log.remove(&key(2), key(2).public()).unwrap();
    assert!(dead.active_devices().is_empty());
    assert_eq!(check(dead.bytes()), Ok(dead.clone()));
    for by in [1, 2, 3] {
        for kind in [Kind::Remove, Kind::Add(dead.prove(&key(3)))] {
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
        with(&log, &entry.sign(SCOPE, &key(1)))
    };
    assert_eq!(changed(&|e| e.number = 5), Err(LogError::Number));
    assert_eq!(changed(&|e| e.number = 7), Err(LogError::Number));
    assert_eq!(
        changed(&|e| e.previous = [0; 32]),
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
    let empty = DeviceLog::empty(SCOPE);
    for kind in [Kind::Remove, Kind::Add(sample().prove(&key(1)))] {
        assert_eq!(
            with(&empty, &forge(&empty, 1, kind, one)),
            Err(LogError::First)
        );
    }
    // Signed by another key than its own.
    let other = forge(&empty, 2, Kind::First, one);
    assert_eq!(with(&empty, &other), Err(LogError::First));
    let mut first = forge(&empty, 1, Kind::First, one);
    first.previous = [1; 32];
    assert_eq!(
        with(&empty, &first.sign(SCOPE, &key(1))),
        Err(LogError::PreviousHash)
    );
}

#[test]
fn an_added_device_must_hold_its_key() {
    let log = sample();
    let five = key(5).public();
    let refused = |proof: Proof| with(&log, &forge(&log, 1, Kind::Add(proof), five));
    assert!(refused(log.prove(&key(5))).is_ok());
    // Another key's signature.
    assert_eq!(refused(log.prove(&key(6))), Err(LogError::Proof));
    // For another scope, identity, head or number.
    let n = log.number();
    for proof in [
        Proof::sign(&key(5), b"other", &log.identity(), n, &log.head()),
        Proof::sign(&key(5), SCOPE, &[0; 32], n, &log.head()),
        Proof::sign(&key(5), SCOPE, &log.identity(), n, &[0; 32]),
        Proof::sign(&key(5), SCOPE, &log.identity(), n - 1, &log.head()),
        Proof::sign(&key(5), SCOPE, &log.identity(), n + 1, &log.head()),
        Proof::sign(&key(5), SCOPE, &log.identity(), 0, &[0; 32]),
    ] {
        assert_eq!(refused(proof), Err(LogError::Proof));
    }
    // An older head is fine: the log may have grown while the person compared digits.
    let old = check(&entries(&log)[..2].concat()).unwrap();
    assert!(refused(old.prove(&key(5))).is_ok());
}

#[test]
fn a_bad_key_is_refused() {
    let log = sample();
    // The neutral point, a point of order two, and y = p (another spelling of y = 0).
    let mut neutral = [0; 32];
    neutral[0] = 1;
    let mut order_two = [0xff; 32];
    order_two[0] = 0xec;
    order_two[31] = 0x7f;
    let mut unreduced = order_two;
    unreduced[0] = 0xed;
    for bad in [neutral, order_two, unreduced, [0; 32]] {
        assert!(parse_key(&bad).is_none());
        let entry = forge(&log, 1, Kind::Add(log.prove(&key(5))), bad);
        assert_eq!(with(&log, &entry), Err(LogError::BadKey));
    }
}

#[test]
fn caps_are_checked_before_the_work() {
    assert_eq!(check(&[]), Err(LogError::Empty));
    assert_eq!(check(&vec![0; MAX_LOG_BYTES + 1]), Err(LogError::TooLong));
    // 1025 empty frames: refused for their number, not for what is in them.
    assert_eq!(check(&[0; 2 * (MAX_ENTRIES + 1)]), Err(LogError::TooLong));
    assert_eq!(check(&[0; 2 * MAX_ENTRIES]), Err(LogError::Encoding));
    assert_eq!(check(&[0xff, 0xff, 0]), Err(LogError::Encoding));
}

#[test]
fn a_full_log_takes_nothing_more() {
    let mut log = DeviceLog::first(SCOPE, &key(1));
    for n in 0..(MAX_ENTRIES as u16 - 1) / 2 {
        log = add(&log, 1, n + 2);
        log = log.remove(&key(1), key(n + 2).public()).unwrap();
    }
    log = add(&log, 1, 5000);
    assert_eq!(log.number() as usize, MAX_ENTRIES);
    assert_eq!(check(log.bytes()), Ok(log.clone()));
    assert_eq!(
        log.remove(&key(1), key(5000).public()),
        Err(LogError::TooLong)
    );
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
    assert_eq!(log.check(&log.pin()), Ok(Seen::Same));
    assert_eq!(log.check(&older.pin()), Ok(Seen::Longer(log.pin())));
    assert_eq!(older.check(&log.pin()), Err(PinError::Shorter));
    // Two versions: the same start, another fourth entry, as long or longer.
    let fork = older.remove(&key(1), key(3).public()).unwrap();
    let four = check(&all[..4].concat()).unwrap();
    assert_eq!(fork.check(&four.pin()), Err(PinError::Different));
    let longer_fork = add(&add(&fork, 1, 6), 1, 7);
    assert_eq!(longer_fork.check(&log.pin()), Err(PinError::Different));
    assert_eq!(longer_fork.check(&four.pin()), Err(PinError::Different));
    // Starting again is another identity, however long.
    let again = add(&DeviceLog::first(SCOPE, &key(9)), 9, 10);
    assert_eq!(again.check(&log.pin()), Err(PinError::OtherIdentity));
    assert_eq!(again.check(&older.pin()), Err(PinError::OtherIdentity));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Random histories agree with a plain model, read back the same, and keep their pins.
    #[test]
    fn random_logs(steps in prop::collection::vec((any::<bool>(), any::<prop::sample::Index>(), any::<prop::sample::Index>()), 0..30)) {
        let mut log = DeviceLog::first(SCOPE, &key(0));
        let mut active = vec![0u16];
        let mut removed = Vec::new();
        let mut next = 1u16;
        let mut pins = vec![log.pin()];
        for (adding, who, whom) in steps {
            if active.is_empty() {
                break;
            }
            let by = active[who.index(active.len())];
            if adding {
                log = add(&log, by, next);
                active.push(next);
                next += 1;
            } else {
                let gone = active.remove(whom.index(active.len()));
                log = log.remove(&key(by), key(gone).public()).unwrap();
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
