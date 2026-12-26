use super::*;
use crate::standing;

const SCOPE: &[u8] = b"chat.example\0user-1";

fn key(n: u8) -> DeviceKey {
    DeviceKey::from_seed(&[n; 32])
}

/// A (key 1) with its log, N (key 2) and message 1.
fn begin() -> (DeviceLog, Joiner, Request) {
    let log = DeviceLog::first(SCOPE, &key(1));
    let (joiner, request) = Joiner::start(SCOPE, &key(2), [3; 16], [4; 32]);
    (log, joiner, request)
}

fn approver(log: &DeviceLog, request: &Request) -> (Approver, Reply) {
    Approver::start(&key(1), log, request, [5; 32]).unwrap()
}

/// All three messages, honestly carried.
fn run() -> (DeviceLog, Joiner, Approver, Digits, Digits) {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let (reveal, on_new) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    let on_old = a.reveal(&reveal).unwrap();
    (log, joiner, a, on_new, on_old)
}

#[test]
fn an_honest_approval() {
    let (log, joiner, mut a, on_new, on_old) = run();
    assert_eq!(on_new, on_old);
    assert_eq!(on_new.to_string().len(), 6);
    let next = a.approve(&key(1), &log).unwrap();
    let read = DeviceLog::verify(SCOPE, next.bytes()).unwrap();
    assert_eq!(joiner.accept(&read), Ok(read.pin()));
    let n = key(2);
    assert_eq!(
        standing([&read], &n.id(), &n.public()),
        crate::Standing::Active
    );
    assert_eq!(
        a.approve(&key(1), &log).err(),
        Some(ApprovalError::OutOfOrder),
        "one entry per attempt"
    );
}

#[test]
fn the_log_may_grow_between_message_two_and_approval() {
    let (log, joiner, mut a, ..) = run();
    let grown = log
        .add(&key(1), key(7).public(), log.prove(&key(7)))
        .unwrap();
    let next = a.approve(&key(1), &grown).unwrap();
    assert!(joiner.accept(&next).is_ok());
}

#[test]
fn accept_wants_this_log_with_this_device_added_by_a() {
    let (log, joiner, mut a, ..) = run();
    let ok = a.approve(&key(1), &log).unwrap();
    let not = |log: &DeviceLog| joiner.accept(log).unwrap_err();
    // Not added yet; the same log can be asked again later.
    assert_eq!(not(&log), ApprovalError::NotAdded);
    // Removed again.
    let removed = ok.remove(&key(1), key(2).public()).unwrap();
    assert_eq!(not(&removed), ApprovalError::NotAdded);
    // Added by someone else than A.
    let other = log
        .add(&key(1), key(7).public(), log.prove(&key(7)))
        .unwrap();
    let by_other = other
        .add(&key(7), key(2).public(), other.prove(&key(2)))
        .unwrap();
    assert_eq!(not(&by_other), ApprovalError::NotAdded);
    // Another identity, and another scope.
    let again = DeviceLog::first(SCOPE, &key(9));
    assert_eq!(not(&again), ApprovalError::OtherIdentity);
    let elsewhere = DeviceLog::first(b"elsewhere", &key(1));
    assert_eq!(not(&elsewhere), ApprovalError::OtherIdentity);
    assert!(joiner.accept(&ok).is_ok());
}

#[test]
fn accept_wants_the_head_it_was_shown() {
    // A's log has two entries at message 2; a fork with another second entry is refused.
    let first = DeviceLog::first(SCOPE, &key(1));
    let shown = first
        .add(&key(1), key(7).public(), first.prove(&key(7)))
        .unwrap();
    let fork = first
        .add(&key(1), key(8).public(), first.prove(&key(8)))
        .unwrap();
    let (mut joiner, request) = Joiner::start(SCOPE, &key(2), [3; 16], [4; 32]);
    let (mut a, reply) = approver(&shown, &request);
    let (reveal, _) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    a.reveal(&reveal).unwrap();
    for wrong in [&fork, &first] {
        assert_eq!(
            a.approve(&key(1), wrong).err(),
            Some(ApprovalError::NotTheSameLog)
        );
        assert_eq!(joiner.accept(wrong), Err(ApprovalError::NotTheSameLog));
    }
    let forked_and_added = fork
        .add(&key(1), key(2).public(), fork.prove(&key(2)))
        .unwrap();
    assert_eq!(
        joiner.accept(&forked_and_added),
        Err(ApprovalError::NotTheSameLog)
    );
    assert!(joiner.accept(&a.approve(&key(1), &shown).unwrap()).is_ok());
}

/// The server puts its own key in N's place in message 1.
#[test]
fn swapping_the_new_devices_key() {
    let (log, mut joiner, request) = begin();
    // Keeping N's commitment: it does not open for another key.
    let swapped = Request {
        key: key(9).public(),
        ..request.clone()
    };
    let (mut a, reply) = approver(&log, &swapped);
    let (reveal, _) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    assert_eq!(a.reveal(&reveal), Err(ApprovalError::Commitment));
    // With a commitment of its own: the digits differ.
    let (mut server, own) = Joiner::start(SCOPE, &key(9), [3; 16], [8; 32]);
    let (mut a, reply_to_server) = approver(&log, &own);
    let (server_reveal, _) = server.reply(&key(9), &reply_to_server).unwrap();
    let on_old = a.reveal(&server_reveal).unwrap();
    let (mut joiner, _) = Joiner::start(SCOPE, &key(2), [3; 16], [4; 32]);
    let (_, on_new) = joiner.reply(&key(2), &reply_to_server).unwrap();
    joiner.confirm().unwrap();
    assert_ne!(on_old, on_new);
}

/// The server changes message 2: A's key, the identity, the head, rA.
#[test]
fn changing_what_a_says() {
    let (log, _, request) = begin();
    let (_, honest) = approver(&log, &request);
    let changes: [&dyn Fn(&mut Reply); 5] = [
        &|r| r.key = key(9).public(),
        &|r| r.identity = [9; 32],
        &|r| r.number = 2,
        &|r| r.head = [9; 32],
        &|r| r.random = [9; 32],
    ];
    for change in changes {
        let mut reply = honest.clone();
        change(&mut reply);
        let (mut joiner, _) = Joiner::start(SCOPE, &key(2), [3; 16], [4; 32]);
        let (mut a, _) = approver(&log, &request);
        let (reveal, on_new) = joiner.reply(&key(2), &reply).unwrap();
        joiner.confirm().unwrap();
        match a.reveal(&reveal) {
            // The proof names identity and head, so A sees those itself.
            Err(e) => assert_eq!(e, ApprovalError::Proof),
            Ok(on_old) => assert_ne!(on_old, on_new),
        }
    }
}

/// The server talks to N first, learns N's digits, and only then starts with A.
#[test]
fn server_goes_to_the_new_device_first() {
    let (log, mut joiner, request) = begin();
    let fake = DeviceLog::first(SCOPE, &key(9));
    let (mut server_a, reply) = Approver::start(&key(9), &fake, &request, [6; 32]).unwrap();
    let (reveal, on_new) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    assert_eq!(server_a.reveal(&reveal), Ok(on_new));
    // Now it must commit to something before A draws.
    let (mut server_n, own) = Joiner::start(SCOPE, &key(8), [3; 16], [8; 32]);
    let (mut a, to_server) = approver(&log, &own);
    let (own_reveal, _) = server_n.reply(&key(8), &to_server).unwrap();
    assert_ne!(a.reveal(&own_reveal), Ok(on_new));
}

/// The server talks to A first, learns A's digits, and then answers N.
#[test]
fn server_goes_to_the_approving_device_first() {
    let (log, mut joiner, _) = begin();
    let (mut server_n, own) = Joiner::start(SCOPE, &key(8), [3; 16], [8; 32]);
    let (mut a, to_server) = approver(&log, &own);
    let (own_reveal, _) = server_n.reply(&key(8), &to_server).unwrap();
    let on_old = a.reveal(&own_reveal).unwrap();
    // N's number is unknown to the server, whatever it picks now.
    let fake = DeviceLog::first(SCOPE, &key(9));
    for pick in [5, 6, 7] {
        let (mut joiner2, request) = Joiner::start(SCOPE, &key(2), [3; 16], [4; 32]);
        let (_, reply) = Approver::start(&key(9), &fake, &request, [pick; 32]).unwrap();
        assert_ne!(joiner2.reply(&key(2), &reply).unwrap().1, on_old);
    }
    assert!(joiner.reply(&key(2), &to_server).is_ok());
}

#[test]
fn a_replayed_commitment_draws_other_digits() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let (reveal, on_new) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    assert_eq!(a.reveal(&reveal), Ok(on_new));
    let (mut again, _) = Approver::start(&key(1), &log, &request, [6; 32]).unwrap();
    assert_ne!(again.reveal(&reveal).unwrap(), on_new);
    // Message 1 of an old attempt with message 3 of a new one does not open.
    let (mut later, new_request) = Joiner::start(SCOPE, &key(2), [3; 16], [7; 32]);
    let (_, reply) = approver(&log, &new_request);
    let (new_reveal, _) = later.reply(&key(2), &reply).unwrap();
    let (mut a, _) = approver(&log, &request);
    assert_eq!(a.reveal(&new_reveal), Err(ApprovalError::Commitment));
}

#[test]
fn answering_twice_is_refused() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    assert_eq!(joiner.accept(&log), Err(ApprovalError::OutOfOrder));
    assert_eq!(
        a.approve(&key(1), &log).err(),
        Some(ApprovalError::OutOfOrder)
    );
    let (reveal, _) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    let second = Reply {
        random: [6; 32],
        ..reply.clone()
    };
    for message in [&reply, &second] {
        assert_eq!(
            joiner.reply(&key(2), message).err(),
            Some(ApprovalError::OutOfOrder)
        );
    }
    a.reveal(&reveal).unwrap();
    assert_eq!(a.reveal(&reveal), Err(ApprovalError::OutOfOrder));
    // The refusals changed nothing.
    let next = a.approve(&key(1), &log).unwrap();
    assert!(joiner.accept(&next).is_ok());
}

#[test]
fn a_failed_check_ends_the_attempt() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let (reveal, _) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    for (bad, error) in [
        (
            Reveal {
                random: [0; 32],
                ..reveal.clone()
            },
            ApprovalError::Commitment,
        ),
        (
            Reveal {
                proof: [0; 64],
                ..reveal.clone()
            },
            ApprovalError::Proof,
        ),
    ] {
        let (mut a, _) = approver(&log, &request);
        assert_eq!(a.reveal(&bad), Err(error));
        assert_eq!(a.reveal(&reveal), Err(ApprovalError::OutOfOrder));
        assert!(a.approve(&key(1), &log).is_err());
    }
    let bad = Reply {
        key: [0; 32],
        ..reply.clone()
    };
    let (mut joiner, _) = Joiner::start(SCOPE, &key(2), [3; 16], [4; 32]);
    assert_eq!(
        joiner.reply(&key(2), &bad).err(),
        Some(ApprovalError::BadKey)
    );
    assert_eq!(
        joiner.reply(&key(2), &reply).err(),
        Some(ApprovalError::OutOfOrder)
    );
    assert!(a.reveal(&reveal).is_ok());
}

#[test]
fn other_refusals() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let start =
        |k: u8, log: &DeviceLog, r: &Request| Approver::start(&key(k), log, r, [5; 32]).err();
    assert_eq!(start(9, &log, &request), Some(ApprovalError::NotActive));
    for bad in [key(1).public(), [0; 32]] {
        let request = Request {
            key: bad,
            ..request.clone()
        };
        assert_eq!(start(1, &log, &request), Some(ApprovalError::BadKey));
    }
    let wrong = Reply {
        attempt: [0; 16],
        ..reply.clone()
    };
    assert_eq!(
        joiner.reply(&key(2), &wrong).err(),
        Some(ApprovalError::WrongAttempt)
    );
    assert_eq!(
        joiner.reply(&key(9), &reply).err(),
        Some(ApprovalError::WrongKey)
    );
    for number in [0, MAX_ENTRIES as u32, u32::MAX] {
        let (mut joiner, _) = Joiner::start(SCOPE, &key(2), [3; 16], [4; 32]);
        let reply = Reply {
            number,
            ..reply.clone()
        };
        assert_eq!(
            joiner.reply(&key(2), &reply).err(),
            Some(ApprovalError::Head)
        );
    }
    let (reveal, _) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    let wrong = Reveal {
        attempt: [0; 16],
        ..reveal.clone()
    };
    assert_eq!(a.reveal(&wrong), Err(ApprovalError::WrongAttempt));
    a.reveal(&reveal).unwrap();
    assert_eq!(
        a.approve(&key(9), &log).err(),
        Some(ApprovalError::WrongKey)
    );
    assert_eq!(
        a.approve(&key(1), &DeviceLog::first(SCOPE, &key(9))).err(),
        Some(ApprovalError::OtherIdentity)
    );
    // A was removed while the person looked.
    let other = log
        .add(&key(1), key(7).public(), log.prove(&key(7)))
        .unwrap();
    let gone = other.remove(&key(7), key(1).public()).unwrap();
    assert_eq!(
        a.approve(&key(1), &gone).err(),
        Some(ApprovalError::Log(LogError::SignerNotActive))
    );
}

/// The limit of the protocol as it stands: nothing here needs A or a person. The app has to ask
/// the person on the new device before it calls `accept`.
#[test]
fn a_server_alone_cannot_get_a_device_to_accept() {
    let (_, mut joiner, request) = begin();
    let fake = DeviceLog::first(SCOPE, &key(9));
    let (mut server, reply) = Approver::start(&key(9), &fake, &request, [6; 32]).unwrap();
    let (reveal, _) = joiner.reply(&key(2), &reply).unwrap();
    server.reveal(&reveal).unwrap();
    let fake = server.approve(&key(9), &fake).unwrap();
    // The log is in order in itself: only the person's answer on this device is missing.
    assert_eq!(joiner.accept(&fake), Err(ApprovalError::OutOfOrder));
    joiner.confirm().unwrap();
    assert!(joiner.accept(&fake).is_ok());
    assert_eq!(joiner.confirm(), Err(ApprovalError::OutOfOrder));
}

#[test]
fn messages_have_one_encoding() {
    let (log, mut joiner, request) = begin();
    let (_, reply) = approver(&log, &request);
    let (reveal, _) = joiner.reply(&key(2), &reply).unwrap();
    joiner.confirm().unwrap();
    assert_eq!(
        Request::from_bytes(&request.to_bytes()),
        Ok(request.clone())
    );
    assert_eq!(Reply::from_bytes(&reply.to_bytes()), Ok(reply.clone()));
    assert_eq!(Reveal::from_bytes(&reveal.to_bytes()), Ok(reveal.clone()));
    let all = [request.to_bytes(), reply.to_bytes(), reveal.to_bytes()];
    let read = |i: usize, b: &[u8]| match i {
        0 => Request::from_bytes(b).map(|m| m.to_bytes()),
        1 => Reply::from_bytes(b).map(|m| m.to_bytes()),
        _ => Reveal::from_bytes(b).map(|m| m.to_bytes()),
    };
    for (i, bytes) in all.iter().enumerate() {
        for end in 0..bytes.len() {
            assert_eq!(read(i, &bytes[..end]), Err(ApprovalError::Encoding));
        }
        assert_eq!(
            read(i, &[&bytes[..], &[0]].concat()),
            Err(ApprovalError::Encoding)
        );
        for other in (0..3).filter(|o| *o != i) {
            assert_eq!(read(other, bytes), Err(ApprovalError::Encoding));
        }
        for at in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[at] ^= 0x40;
            match read(i, &changed) {
                // A changed field reads as exactly what was sent.
                Ok(again) => assert_eq!(again, changed),
                Err(e) => assert!(at < 2, "{e} at {at}"),
            }
        }
    }
}

#[test]
fn digits_have_no_bias() {
    let words = |w: [u32; 8]| {
        let mut seed = [0; 32];
        for (chunk, word) in seed.chunks_mut(4).zip(w) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        seed
    };
    assert_eq!(six_digits(words([1_234_567; 8])).to_string(), "234567");
    assert_eq!(six_digits(words([42; 8])).to_string(), "000042");
    assert_eq!(six_digits(words([4_293_999_999; 8])).0, 999_999);
    // Words above the last whole million are skipped.
    let mut skipped = [u32::MAX; 8];
    skipped[0] = 4_294_000_000;
    skipped[2] = 7;
    assert_eq!(six_digits(words(skipped)).0, 7);
    // All skipped: it hashes on and still ends.
    assert!(six_digits([0xff; 32]).0 < 1_000_000);
}
