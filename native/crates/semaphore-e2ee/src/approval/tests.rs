use super::*;
use crate::{Standing, standing};

fn scope() -> Scope {
    Scope::new("https://chat.example", "user-1").unwrap()
}

fn key(n: u8) -> DeviceKey {
    DeviceKey::from_seed(&[n; 32])
}

fn random(n: u8) -> Random {
    Random([n; 32])
}

fn first(n: u8) -> DeviceLog {
    let proposed = DeviceLog::first(&scope(), &key(n), None).unwrap();
    proposed.taken(proposed.entry(), Known::First).unwrap().0
}

fn taken(log: &DeviceLog, proposed: &Proposed) -> DeviceLog {
    let sent = [log.bytes(), proposed.entry()].concat();
    proposed.taken(&sent, Known::Pin(&log.pin())).unwrap().0
}

fn remove(log: &DeviceLog, by: u8, gone: u8) -> DeviceLog {
    taken(log, &log.remove(&key(by), key(gone).public()).unwrap())
}

/// `new` added by `by`, through a whole approval.
fn add(log: &DeviceLog, by: u8, new: u8) -> DeviceLog {
    let run = run_with(log, by, new);
    let mut run = run;
    let proposed = run
        .a
        .approve(&key(by), log, &run.on_old, &run.confirmed)
        .unwrap();
    taken(log, &proposed)
}

/// A (key 1) with its log, N (key 2) and message 1.
fn begin() -> (DeviceLog, Joiner, Request) {
    let (joiner, request) = Joiner::start(&scope(), &key(2), AttemptId([3; 16]), random(4));
    (first(1), joiner, request)
}

fn approver(log: &DeviceLog, request: &Request) -> (Approver, Reply) {
    let mut a = Approver::new();
    let reply = a.start(&key(1), log, request, random(5)).unwrap();
    (a, reply)
}

struct Run {
    a: Approver,
    expected: Expected,
    confirmed: Confirmed,
    on_new: Shown,
    on_old: Shown,
    messages: [Vec<u8>; 5],
}

/// What A's screen shows for message 1, with the random numbers of [`approver`].
fn run_shown(log: &DeviceLog, request: &Request) -> Shown {
    let (mut a, reply) = approver(log, request);
    let (mut joiner, _) = Joiner::start(&scope(), &key(2), AttemptId([3; 16]), random(4));
    a.reveal(&joiner.reply(&reply).unwrap()).unwrap().1
}

/// All five messages, honestly carried, with a yes on N.
fn run_with(log: &DeviceLog, by: u8, new: u8) -> Run {
    let (mut joiner, request) = Joiner::start(&scope(), &key(new), AttemptId([3; 16]), random(4));
    let mut a = Approver::new();
    let reply = a.start(&key(by), log, &request, random(5)).unwrap();
    let reveal = joiner.reply(&reply).unwrap();
    let (opening, on_old) = a.reveal(&reveal).unwrap();
    let on_new = joiner.opening(&opening).unwrap();
    let (confirmed, expected) = joiner.confirm(&key(new), &on_new).unwrap();
    let messages = [
        request.to_bytes(),
        reply.to_bytes(),
        reveal.to_bytes(),
        opening.to_bytes(),
        confirmed.to_bytes(),
    ];
    Run {
        a,
        expected,
        confirmed,
        on_new,
        on_old,
        messages,
    }
}

fn run() -> (DeviceLog, Run) {
    let log = first(1);
    let run = run_with(&log, 1, 2);
    (log, run)
}

#[test]
fn an_honest_approval() {
    let (log, mut run) = run();
    assert_eq!(run.on_new.digits(), run.on_old.digits());
    assert_eq!(run.on_new.digits().to_string().len(), 6);
    let proposed = run
        .a
        .approve(&key(1), &log, &run.on_old, &run.confirmed)
        .unwrap();
    let next = taken(&log, &proposed);
    let (read, pin) = run.expected.accept(next.bytes(), Known::First).unwrap();
    assert_eq!(pin, next.pin());
    let n = key(2);
    assert_eq!(
        standing([(&read, &pin)], &n.id(), &n.public()),
        Ok(Standing::Active { owner: scope() })
    );
    assert_eq!(
        run.expected.accept(next.bytes(), Known::First).err(),
        Some(ApprovalError::OutOfOrder),
        "the pin is used from here on"
    );
    assert_eq!(
        run.a
            .approve(&key(1), &next, &run.on_old, &run.confirmed)
            .err(),
        Some(ApprovalError::Log(LogError::KeyUsedBefore))
    );
}

#[test]
fn approval_is_repeated_when_another_device_wrote_first() {
    let (log, mut run) = run();
    let lost = run
        .a
        .approve(&key(1), &log, &run.on_old, &run.confirmed)
        .unwrap();
    let grown = add(&log, 1, 7);
    assert!(lost.taken(grown.bytes(), Known::First).is_err());
    let again = run
        .a
        .approve(&key(1), &grown, &run.on_old, &run.confirmed)
        .unwrap();
    let next = taken(&grown, &again);
    assert!(run.expected.accept(next.bytes(), Known::First).is_ok());
}

#[test]
fn what_is_waited_for_survives_a_restart() {
    let (log, mut run) = run();
    let saved = run.expected.to_bytes();
    let next = taken(
        &log,
        &run.a
            .approve(&key(1), &log, &run.on_old, &run.confirmed)
            .unwrap(),
    );
    let mut back = Expected::from_bytes(&scope(), &saved).unwrap();
    assert_eq!(back.to_bytes(), saved);
    assert!(back.accept(next.bytes(), Known::First).is_ok());
    for bad in [&saved[..saved.len() - 1], &run.messages[0]] {
        assert_eq!(
            Expected::from_bytes(&scope(), bad).err(),
            Some(ApprovalError::Encoding)
        );
    }
}

#[test]
fn accept_wants_this_log_with_this_device_added_by_a() {
    let (log, mut run) = run();
    let ok = taken(
        &log,
        &run.a
            .approve(&key(1), &log, &run.on_old, &run.confirmed)
            .unwrap(),
    );
    let mut not = |log: &DeviceLog| run.expected.accept(log.bytes(), Known::First).unwrap_err();
    // Not added yet; the same attempt can be asked again later.
    assert_eq!(not(&log), ApprovalError::NotAdded);
    // Removed again.
    assert_eq!(not(&remove(&ok, 1, 2)), ApprovalError::NotAdded);
    // Added by someone else than A.
    let other = add(&log, 1, 7);
    assert_eq!(not(&add(&other, 7, 2)), ApprovalError::NotAdded);
    // Another identity.
    assert_eq!(not(&first(9)), ApprovalError::OtherIdentity);
    // Another scope.
    let elsewhere = Scope::new("https://elsewhere.example", "user-1").unwrap();
    let elsewhere = DeviceLog::first(&elsewhere, &key(1), None).unwrap();
    assert_eq!(
        run.expected
            .accept(elsewhere.entry(), Known::First)
            .unwrap_err(),
        ApprovalError::Log(LogError::Signature)
    );
    assert!(run.expected.accept(ok.bytes(), Known::First).is_ok());
}

#[test]
fn accept_wants_an_entry_after_the_head_it_was_shown() {
    let (log, mut run) = run();
    let added = taken(
        &log,
        &run.a
            .approve(&key(1), &log, &run.on_old, &run.confirmed)
            .unwrap(),
    );
    // A head that already had this device.
    let later = add(&added, 1, 7);
    let mut expected = run.expected;
    (expected.number, expected.head) = (later.number(), later.head());
    assert_eq!(
        expected.accept(later.bytes(), Known::First).err(),
        Some(ApprovalError::NotAdded)
    );
}

#[test]
fn another_log_with_the_same_identity_is_refused() {
    // A's log has two entries at message 2; a fork has another second entry.
    let one = first(1);
    let shown = add(&one, 1, 7);
    let fork = add(&one, 1, 8);
    let mut run = run_with(&shown, 1, 2);
    for wrong in [&fork, &one] {
        assert_eq!(
            run.a
                .approve(&key(1), wrong, &run.on_old, &run.confirmed)
                .err(),
            Some(ApprovalError::NotTheSameLog)
        );
        assert_eq!(
            run.expected.accept(wrong.bytes(), Known::First).err(),
            Some(ApprovalError::NotTheSameLog)
        );
    }
    let forked_and_added = add(&fork, 1, 2);
    assert_eq!(
        run.expected
            .accept(forked_and_added.bytes(), Known::First)
            .err(),
        Some(ApprovalError::NotTheSameLog)
    );
    let next = run
        .a
        .approve(&key(1), &shown, &run.on_old, &run.confirmed)
        .unwrap();
    assert!(
        run.expected
            .accept(taken(&shown, &next).bytes(), Known::First)
            .is_ok()
    );
}

/// The attempt that was open when A showed its digits is replaced, with the same attempt id,
/// before the yes reaches `approve`.
#[test]
fn a_yes_on_a_belongs_to_the_attempt_shown() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let (_, shown) = a.reveal(&joiner.reply(&reply).unwrap()).unwrap();

    let (mut other, second) = Joiner::start(&scope(), &key(6), request.attempt, random(7));
    let reply = a.start(&key(1), &log, &second, random(8)).unwrap();
    let (opening, on_old) = a.reveal(&other.reply(&reply).unwrap()).unwrap();
    let on_new = other.opening(&opening).unwrap();
    let (confirmed, _) = other.confirm(&key(6), &on_new).unwrap();
    assert_eq!(
        a.approve(&key(1), &log, &shown, &confirmed).err(),
        Some(ApprovalError::WrongAttempt)
    );
    assert!(a.approve(&key(1), &log, &on_old, &confirmed).is_ok());
}

#[test]
fn a_yes_on_n_belongs_to_the_attempt_shown() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let (opening, _) = a.reveal(&joiner.reply(&reply).unwrap()).unwrap();
    let earlier = joiner.opening(&opening).unwrap();

    // N starts again, with the same attempt id and the same random number.
    let (mut again, request) = Joiner::start(&scope(), &key(2), request.attempt, random(4));
    let reply = a.start(&key(1), &log, &request, random(8)).unwrap();
    let (opening, _) = a.reveal(&again.reply(&reply).unwrap()).unwrap();
    let shown = again.opening(&opening).unwrap();
    assert_eq!(
        again.confirm(&key(2), &earlier).err(),
        Some(ApprovalError::WrongAttempt)
    );
    assert!(again.confirm(&key(2), &shown).is_ok());
}

/// Opens one attempt, with message 1 number `n`.
fn open(a: &mut Approver, log: &DeviceLog, n: u8) -> Result<Reply, ApprovalError> {
    let (_, request) = Joiner::start(&scope(), &key(2), AttemptId([n; 16]), random(n));
    a.start(&key(1), log, &request, random(n))
}

#[test]
fn five_attempts_without_a_yes_and_no_more() {
    let log = first(1);
    let mut a = Approver::new();
    for n in 0..5 {
        open(&mut a, &log, n).unwrap();
        a.cancel();
    }
    let refused = Some(ApprovalError::TooManyAttempts);
    assert_eq!(open(&mut a, &log, 5).err(), refused);
    assert_eq!(open(&mut a, &log, 6).err(), refused);
    // A person asked to go on: five more.
    a.allow_more();
    for n in 0..5 {
        open(&mut a, &log, n).unwrap();
    }
    assert_eq!(open(&mut a, &log, 5).err(), refused);
}

#[test]
fn a_refused_request_is_not_an_attempt_and_a_yes_starts_the_count_again() {
    let (log, mut joiner, request) = begin();
    let mut a = Approver::new();
    for _ in 0..9 {
        assert!(a.start(&key(9), &log, &request, random(5)).is_err());
    }
    for n in 0..4 {
        open(&mut a, &log, n).unwrap();
    }
    let reply = a.start(&key(1), &log, &request, random(5)).unwrap();
    let (opening, on_old) = a.reveal(&joiner.reply(&reply).unwrap()).unwrap();
    let on_new = joiner.opening(&opening).unwrap();
    let (confirmed, _) = joiner.confirm(&key(2), &on_new).unwrap();
    a.approve(&key(1), &log, &on_old, &confirmed).unwrap();
    for n in 0..5 {
        open(&mut a, &log, n).unwrap();
    }
    assert!(open(&mut a, &log, 5).is_err());
}

/// A saved copy read back after the newer pin was saved, with an older log from the server.
#[test]
fn accept_does_not_take_the_pin_back() {
    let (log, run) = run();
    let saved = run.expected.to_bytes();
    let mut a = run.a;
    let proposed = a.approve(&key(1), &log, &run.on_old, &run.confirmed);
    let added = taken(&log, &proposed.unwrap());
    let older = add(&added, 2, 5);
    let newer = remove(&older, 2, 5);
    let mut expected = run.expected;
    let (_, pin) = expected.accept(newer.bytes(), Known::First).unwrap();
    let mut back = Expected::from_bytes(&scope(), &saved).unwrap();
    assert_eq!(
        back.accept(older.bytes(), Known::Pin(&pin)).err(),
        Some(ApprovalError::Pin(PinError::Shorter))
    );
    // The refusal used nothing up.
    assert_eq!(back.accept(newer.bytes(), Known::Pin(&pin)).unwrap().1, pin);
}

/// The server puts its own key in N's place in message 1.
#[test]
fn swapping_the_new_devices_key() {
    let (log, mut joiner, request) = begin();
    // Keeping N's commitment: it does not open for another key.
    let swapped = Request {
        key: key(9).public(),
        ..request
    };
    let (mut a, reply) = approver(&log, &swapped);
    let reveal = joiner.reply(&reply).unwrap();
    assert_eq!(a.reveal(&reveal).err(), Some(ApprovalError::Commitment));
    // With a commitment of its own: N refuses what A committed to.
    let (mut server, own) = Joiner::start(&scope(), &key(9), AttemptId([3; 16]), random(8));
    let (mut a, to_server) = approver(&log, &own);
    let server_reveal = server.reply(&to_server).unwrap();
    let (opening, _) = a.reveal(&server_reveal).unwrap();
    let (mut joiner, _) = Joiner::start(&scope(), &key(2), AttemptId([3; 16]), random(4));
    joiner.reply(&to_server).unwrap();
    assert_eq!(
        joiner.opening(&opening).err(),
        Some(ApprovalError::Commitment)
    );
}

/// The server changes message 2: N refuses what A sends to open it.
#[test]
fn changing_what_a_says() {
    let (log, _, request) = begin();
    let (mut a, honest) = approver(&log, &request);
    let (mut joiner, _) = Joiner::start(&scope(), &key(2), AttemptId([3; 16]), random(4));
    let (opening, _) = a.reveal(&joiner.reply(&honest).unwrap()).unwrap();
    let honest_shown = run_shown(&log, &request);
    let changes: [&dyn Fn(&mut Reply); 5] = [
        &|r| r.key = key(9).public(),
        &|r| r.identity = Hash([9; 32]),
        &|r| r.number = 2,
        &|r| r.head = Hash([9; 32]),
        &|r| r.commitment = Hash([9; 32]),
    ];
    for change in changes {
        let mut reply = honest.clone();
        change(&mut reply);
        let (mut joiner, _) = Joiner::start(&scope(), &key(2), AttemptId([3; 16]), random(4));
        joiner.reply(&reply).unwrap();
        assert_eq!(
            joiner.opening(&opening).err(),
            Some(ApprovalError::Commitment)
        );
        assert_eq!(
            joiner.confirm(&key(2), &honest_shown).err(),
            Some(ApprovalError::OutOfOrder)
        );
    }
}

/// The server answers N itself before it starts with A, and the other way round.
#[test]
fn neither_order_gives_the_server_matching_digits() {
    let (log, mut joiner, request) = begin();
    let fake = first(9);
    let mut server_a = Approver::new();
    let reply = server_a.start(&key(9), &fake, &request, random(6)).unwrap();
    let reveal = joiner.reply(&reply).unwrap();
    let (opening, _) = server_a.reveal(&reveal).unwrap();
    let on_new = joiner.opening(&opening).unwrap();

    let (mut server_n, own) = Joiner::start(&scope(), &key(8), AttemptId([3; 16]), random(8));
    let (mut a, to_server) = approver(&log, &own);
    let own_reveal = server_n.reply(&to_server).unwrap();
    let (_, on_old) = a.reveal(&own_reveal).unwrap();
    assert_ne!(on_old.digits(), on_new.digits());
}

#[test]
fn a_replayed_message_one_draws_other_digits() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let reveal = joiner.reply(&reply).unwrap();
    let shown = a.reveal(&reveal).unwrap().1.digits();
    let mut again = Approver::new();
    again.start(&key(1), &log, &request, random(6)).unwrap();
    assert_ne!(again.reveal(&reveal).unwrap().1.digits(), shown);
    // Message 1 of an old attempt with message 3 of a new one does not open.
    let (mut later, new_request) = Joiner::start(&scope(), &key(2), AttemptId([3; 16]), random(7));
    let (_, reply) = approver(&log, &new_request);
    let new_reveal = later.reply(&reply).unwrap();
    let (mut a, _) = approver(&log, &request);
    assert_eq!(a.reveal(&new_reveal).err(), Some(ApprovalError::Commitment));
}

#[test]
fn each_step_comes_once_and_in_order() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let early = Opening {
        attempt: request.attempt,
        random: random(5),
    };
    // What an attempt with the same messages showed elsewhere.
    let seen = run_shown(&log, &request);
    let yes = Confirmed {
        attempt: request.attempt,
        proof: [0; 64],
    };
    let out = Some(ApprovalError::OutOfOrder);
    assert_eq!(joiner.opening(&early).err(), out);
    assert_eq!(joiner.confirm(&key(2), &seen).err(), out);
    assert_eq!(a.approve(&key(1), &log, &seen, &yes).err(), out);
    assert_eq!(
        Approver::new().approve(&key(1), &log, &seen, &yes).err(),
        out
    );
    let reveal = joiner.reply(&reply).unwrap();
    assert_eq!(Approver::new().reveal(&reveal).err(), out);
    assert_eq!(joiner.reply(&reply).err(), out);
    assert_eq!(
        joiner.confirm(&key(2), &seen).err(),
        out,
        "nothing shown yet"
    );
    let (opening, on_old) = a.reveal(&reveal).unwrap();
    assert_eq!(a.reveal(&reveal).err(), out);
    let on_new = joiner.opening(&opening).unwrap();
    assert_eq!(joiner.opening(&opening).err(), out);
    assert_eq!(joiner.reply(&reply).err(), out);
    assert_eq!(
        joiner.confirm(&key(9), &on_new).err(),
        Some(ApprovalError::WrongKey)
    );
    let (confirmed, _) = joiner.confirm(&key(2), &on_new).unwrap();
    assert_eq!(joiner.confirm(&key(2), &on_new).err(), out);
    // The refusals changed nothing.
    assert!(a.approve(&key(1), &log, &on_old, &confirmed).is_ok());
    a.cancel();
    assert_eq!(a.approve(&key(1), &log, &on_old, &confirmed).err(), out);
}

#[test]
fn one_attempt_is_open_at_a_time() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let reveal = joiner.reply(&reply).unwrap();
    let (mut other, second) = Joiner::start(&scope(), &key(6), AttemptId([7; 16]), random(7));
    let reply = a.start(&key(1), &log, &second, random(5)).unwrap();
    assert_eq!(a.reveal(&reveal).err(), Some(ApprovalError::WrongAttempt));
    let second_reveal = other.reply(&reply).unwrap();
    assert!(
        a.reveal(&second_reveal).is_ok(),
        "a stray message ends nothing"
    );
    // A request that is refused ends the open attempt too.
    let (mut a, _) = approver(&log, &request);
    assert!(a.start(&key(9), &log, &request, random(5)).is_err());
    assert_eq!(a.reveal(&reveal).err(), Some(ApprovalError::OutOfOrder));
}

#[test]
fn a_failed_check_ends_the_attempt() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let reveal = joiner.reply(&reply).unwrap();
    let bad = Reveal {
        random: random(0),
        ..reveal.clone()
    };
    assert_eq!(a.reveal(&bad).err(), Some(ApprovalError::Commitment));
    assert_eq!(a.reveal(&reveal).err(), Some(ApprovalError::OutOfOrder));

    let (mut a, _) = approver(&log, &request);
    let (opening, _) = a.reveal(&reveal).unwrap();
    let bad = Opening {
        random: random(0),
        ..opening.clone()
    };
    assert_eq!(joiner.opening(&bad).err(), Some(ApprovalError::Commitment));
    assert_eq!(
        joiner.opening(&opening).err(),
        Some(ApprovalError::OutOfOrder)
    );
}

#[test]
fn message_two_is_checked() {
    let (log, _, request) = begin();
    let (_, reply) = approver(&log, &request);
    let refused = |change: &dyn Fn(&mut Reply)| {
        let (mut joiner, _) = Joiner::start(&scope(), &key(2), AttemptId([3; 16]), random(4));
        let mut bad = reply.clone();
        change(&mut bad);
        let error = joiner.reply(&bad).unwrap_err();
        assert_eq!(joiner.reply(&reply).err(), Some(ApprovalError::OutOfOrder));
        error
    };
    // N's own key as A's, and no key at all.
    assert_eq!(refused(&|r| r.key = key(2).public()), ApprovalError::BadKey);
    assert_eq!(
        refused(&|r| r.key = PublicKey([0; 32])),
        ApprovalError::BadKey
    );
    for number in [0, MAX_ENTRIES as u32, u32::MAX] {
        assert_eq!(refused(&|r| r.number = number), ApprovalError::Head);
    }
}

#[test]
fn messages_of_another_attempt_are_refused() {
    let (log, mut joiner, request) = begin();
    let (mut a, reply) = approver(&log, &request);
    let other = AttemptId([0; 16]);
    let wrong = Reply {
        attempt: other,
        ..reply.clone()
    };
    let error = Some(ApprovalError::WrongAttempt);
    assert_eq!(joiner.reply(&wrong).err(), error);
    let reveal = joiner.reply(&reply).unwrap();
    let wrong = Reveal {
        attempt: other,
        ..reveal.clone()
    };
    assert_eq!(a.reveal(&wrong).err(), error);
    let (opening, on_old) = a.reveal(&reveal).unwrap();
    let wrong = Opening {
        attempt: other,
        ..opening.clone()
    };
    assert_eq!(joiner.opening(&wrong).err(), error);
    let on_new = joiner.opening(&opening).unwrap();
    let (confirmed, _) = joiner.confirm(&key(2), &on_new).unwrap();
    let wrong = Confirmed {
        attempt: other,
        ..confirmed
    };
    assert_eq!(a.approve(&key(1), &log, &on_old, &wrong).err(), error);
}

#[test]
fn what_the_approving_device_refuses() {
    let (log, _, request) = begin();
    let start = |k: u8, log: &DeviceLog, r: &Request| {
        Approver::new().start(&key(k), log, r, random(5)).err()
    };
    assert_eq!(start(9, &log, &request), Some(ApprovalError::NotActive));
    for bad in [key(1).public(), PublicKey([0; 32])] {
        let request = Request {
            key: bad,
            ..request.clone()
        };
        assert_eq!(start(1, &log, &request), Some(ApprovalError::BadKey));
    }
    let mut full = log.clone();
    for n in 10..19 {
        full = add(&full, 1, n);
    }
    assert_eq!(
        start(1, &full, &request),
        Some(ApprovalError::Log(LogError::TooManyDevices))
    );

    let mut run = run_with(&log, 1, 2);
    assert_eq!(
        run.a
            .approve(&key(9), &log, &run.on_old, &run.confirmed)
            .err(),
        Some(ApprovalError::WrongKey)
    );
    assert_eq!(
        run.a
            .approve(&key(1), &first(9), &run.on_old, &run.confirmed)
            .err(),
        Some(ApprovalError::OtherIdentity)
    );
    let forged = Confirmed {
        proof: [0; 64],
        ..run.confirmed.clone()
    };
    assert_eq!(
        run.a.approve(&key(1), &log, &run.on_old, &forged).err(),
        Some(ApprovalError::Log(LogError::Proof))
    );
    // A was removed while the person looked.
    let gone = remove(&add(&log, 1, 7), 7, 1);
    assert_eq!(
        run.a
            .approve(&key(1), &gone, &run.on_old, &run.confirmed)
            .err(),
        Some(ApprovalError::Log(LogError::SignerNotActive))
    );
    run.a.cancel();
}

/// The limit of the protocol: a server can play A. Then only the person on N, who sees no other
/// screen with these digits, stands in the way.
#[test]
fn a_server_alone_cannot_get_a_device_to_accept() {
    let (_, mut joiner, request) = begin();
    let fake = first(9);
    let mut server = Approver::new();
    let reply = server.start(&key(9), &fake, &request, random(6)).unwrap();
    let (opening, on_server) = server.reveal(&joiner.reply(&reply).unwrap()).unwrap();
    let on_new = joiner.opening(&opening).unwrap();
    // Without a yes there is no message 5, so nothing to add N with, and nothing to accept a
    // log with: both come only from `confirm`.
    let (confirmed, mut expected) = joiner.confirm(&key(2), &on_new).unwrap();
    let proposed = server.approve(&key(9), &fake, &on_server, &confirmed);
    let added = taken(&fake, &proposed.unwrap());
    assert!(expected.accept(added.bytes(), Known::First).is_ok());
}

#[test]
fn messages_have_one_encoding() {
    let (_, run) = run();
    let read = |i: usize, b: &[u8]| match i {
        0 => Request::from_bytes(b).map(|m| m.to_bytes()),
        1 => Reply::from_bytes(b).map(|m| m.to_bytes()),
        2 => Reveal::from_bytes(b).map(|m| m.to_bytes()),
        3 => Opening::from_bytes(b).map(|m| m.to_bytes()),
        _ => Confirmed::from_bytes(b).map(|m| m.to_bytes()),
    };
    for (i, bytes) in run.messages.iter().enumerate() {
        assert_eq!(read(i, bytes).as_ref(), Ok(bytes));
        for end in 0..bytes.len() {
            assert_eq!(read(i, &bytes[..end]), Err(ApprovalError::Encoding));
        }
        assert_eq!(
            read(i, &[&bytes[..], &[0]].concat()),
            Err(ApprovalError::Encoding)
        );
        for other in (0..5).filter(|o| *o != i) {
            assert_eq!(read(other, bytes), Err(ApprovalError::Encoding));
        }
        let mut newer = bytes.clone();
        newer[0] = 2;
        assert_eq!(read(i, &newer), Err(ApprovalError::UnknownVersion));
        for at in 1..bytes.len() {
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

/// Each thing that goes into the digits and into the two commitments changes them.
#[test]
fn everything_shown_is_bound() {
    let (log, _, request) = begin();
    let (_, reply) = approver(&log, &request);
    let other = Scope::new("https://chat.example", "user-2").unwrap();
    let here = scope();
    let (new_key, new_random, old_random) = (key(2).public(), random(4), random(5));
    let base = digits(&here, &new_key, &reply, &new_random, &old_random);
    for (i, changed) in [
        digits(&other, &new_key, &reply, &new_random, &old_random),
        digits(&here, &key(9).public(), &reply, &new_random, &old_random),
        digits(&here, &new_key, &reply, &random(9), &old_random),
        digits(&here, &new_key, &reply, &new_random, &random(9)),
    ]
    .into_iter()
    .enumerate()
    {
        assert_ne!(changed, base, "input {i}");
    }
    let replies: [&dyn Fn(&mut Reply); 5] = [
        &|r| r.attempt = AttemptId([9; 16]),
        &|r| r.key = key(9).public(),
        &|r| r.identity = Hash([9; 32]),
        &|r| r.number = 2,
        &|r| r.head = Hash([9; 32]),
    ];
    let committed = old_commitment(&here, &request, &reply, &old_random);
    for change in replies {
        let mut changed = reply.clone();
        change(&mut changed);
        assert_ne!(
            digits(&here, &new_key, &changed, &new_random, &old_random),
            base
        );
        assert_ne!(
            old_commitment(&here, &request, &changed, &old_random),
            committed
        );
    }
    assert_ne!(
        old_commitment(&other, &request, &reply, &old_random),
        committed
    );
    assert_ne!(
        old_commitment(&here, &request, &reply, &random(9)),
        committed
    );
    let requests: [&dyn Fn(&mut Request); 3] = [
        &|r| r.attempt = AttemptId([9; 16]),
        &|r| r.key = key(9).public(),
        &|r| r.commitment = Hash([9; 32]),
    ];
    for change in requests {
        let mut changed = request.clone();
        change(&mut changed);
        assert_ne!(
            old_commitment(&here, &changed, &reply, &old_random),
            committed
        );
    }
    let attempt = request.attempt;
    let committed = new_commitment(&here, attempt, &new_key, &new_random);
    for changed in [
        new_commitment(&other, attempt, &new_key, &new_random),
        new_commitment(&here, AttemptId([9; 16]), &new_key, &new_random),
        new_commitment(&here, attempt, &key(9).public(), &new_random),
        new_commitment(&here, attempt, &new_key, &random(9)),
    ] {
        assert_ne!(changed, committed);
    }
}

#[test]
fn digits_have_no_bias() {
    let words = |w: [u32; 8]| {
        let mut seed = [0; 32];
        for (chunk, word) in seed.chunks_mut(4).zip(w) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        Hash(seed)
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
    assert!(six_digits(Hash([0xff; 32])).0 < 1_000_000);
}
