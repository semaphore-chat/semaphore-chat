//! What holds when a list comes on another branch, is started over, or cannot be known yet.

use super::*;
use crate::Kind::{Add, First, Remove};

fn lines(state: &State, user: &str) -> usize {
    state
        .todo()
        .iter()
        .filter(|task| {
            matches!(&task.action, Action::Tell { what: Tell::StartedOver { user: of, .. } } if of == user)
        })
        .count()
}

fn sealed_to(state: &mut State, message: &str) -> Vec<(Id, Id)> {
    match gate(state, message, 2000) {
        Gate::Send(plan) => {
            assert!(plan.sealed(), "{message} goes readable");
            plan.seal_to().to_vec()
        }
        Gate::Blocked(why) => panic!("{message} is held: {why:?}"),
    }
}

fn blocked(state: &mut State, message: &str) -> Option<Blocked> {
    match gate(state, message, 2000) {
        Gate::Send(_) => None,
        Gate::Blocked(why) => Some(why),
    }
}

fn to(seals: &[(Id, Id)], user: &str, device: &str) -> bool {
    seals.iter().any(|(u, d)| u == user && d == device)
}

fn has(state: &State, wanted: impl Fn(&Action) -> bool) -> bool {
    state.todo().iter().any(|task| wanted(&task.action))
}

/// A branch from before a removal, after a start over that had its line: held, not sealed to.
#[test]
fn another_branch_after_a_line_is_held() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    lists(
        &mut s,
        "pat",
        vec![list(19, vec![entry("o1", First, "p0", "p0")])],
    );
    // Pat really starts over: the line is written, as it should be.
    let g = list(20, vec![entry("g1", First, "p1", "p1")]);
    lists(&mut s, "pat", vec![g.clone()]);
    assert_eq!(lines(&s, "pat"), 1);
    // Weeks later: p2 is let in, taken, and removed. This device knows the removal.
    let k = plus(&g, entry("g2", Add, "p2", "p1"));
    let r = plus(&k, entry("g3", Remove, "p2", "p1"));
    lists(&mut s, "pat", vec![r.clone()]);
    records(&mut s, vec![record(1, "r1", RecordKind::On, "pat")], None);
    write(&mut s, "m0");
    let seals = sealed_to(&mut s, "m0");
    assert!(to(&seals, "pat", "p1") && !to(&seals, "pat", "p2"));
    let _ = step(
        &mut s,
        Event::Done {
            message: "m0".into(),
        },
    );
    // The server, with the keys of p2, shows the branch from before the removal.
    let b = plus(&k, entry("b3", Add, "sv", "p2"));
    lists(&mut s, "pat", vec![b.clone()]);
    assert_eq!(s.person("pat").unwrap().newest().unwrap().head(), b.head());
    assert_eq!(lines(&s, "pat"), 1, "no line for the fork");
    assert!(s.person("pat").unwrap().claims_over);
    write(&mut s, "m1");
    assert_eq!(
        blocked(&mut s, "m1"),
        Some(Blocked::Checking { user: "pat".into() })
    );
    header(
        &mut s,
        "pat",
        "p1",
        (mine().head(), r.head()),
        point(1, "r1"),
    );
    assert_eq!(lines(&s, "pat"), 1);
    write(&mut s, "m2");
    assert_eq!(
        blocked(&mut s, "m2"),
        Some(Blocked::Checking { user: "pat".into() })
    );
}

/// The switch to the branch of a removed device is held until the button.
#[test]
fn a_branch_taken_in_place_is_held() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    let k = pats();
    let r = plus(&k, entry("g3", Remove, "p2", "p1"));
    lists(&mut s, "pat", vec![r.clone()]);
    records(&mut s, vec![record(1, "r1", RecordKind::On, "pat")], None);
    let b = plus(&k, entry("b3", Add, "sv", "p2"));
    // A header of the removed device naming the head of its branch says nothing about heads.
    header(
        &mut s,
        "pat",
        "p2",
        (mine().head(), b.head()),
        point(1, "r1"),
    );
    assert_eq!(lines(&s, "pat"), 0);
    assert!(s.person("pat").unwrap().claims.is_empty());
    lists(&mut s, "pat", vec![b.clone()]);
    assert_eq!(lines(&s, "pat"), 0);
    write(&mut s, "m1");
    assert_eq!(
        blocked(&mut s, "m1"),
        Some(Blocked::Checking { user: "pat".into() })
    );
}

/// A named newer head is not ended by a longer list on another branch.
#[test]
fn a_named_removal_outlasts_a_longer_branch() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    let k = pats();
    lists(&mut s, "pat", vec![k.clone()]);
    records(&mut s, vec![record(1, "r1", RecordKind::On, "pat")], None);
    let r = plus(&k, entry("g3", Remove, "p2", "p1"));
    header(
        &mut s,
        "pat",
        "p1",
        (mine().head(), r.head()),
        point(1, "r1"),
    );
    write(&mut s, "m1");
    assert_eq!(
        blocked(&mut s, "m1"),
        Some(Blocked::Checking { user: "pat".into() })
    );
    let b = plus(&k, entry("b3", Add, "sv", "p2"));
    lists(&mut s, "pat", vec![b]);
    assert!(s.person("pat").unwrap().claims_over);
    write(&mut s, "m2");
    // What was written before is held for the count; "Send" does not get it out.
    let seen = s.seen("c", "pat");
    let _ = step(
        &mut s,
        Event::TapSend {
            message: "m1".into(),
            seen,
        },
    );
    for message in ["m1", "m2"] {
        assert_eq!(
            blocked(&mut s, message),
            Some(Blocked::Checking { user: "pat".into() })
        );
    }
    assert_eq!(lines(&s, "pat"), 0);
}

/// Starting over is ended only by its own list.
#[test]
fn a_start_over_is_not_ended_by_another_list() {
    let mut s = ready();
    let answer = step(
        &mut s,
        Event::TapStartOver {
            proven: true,
            sealed: true,
            now: 2000,
            clock: 2000,
        },
    );
    assert_eq!(answer, Answer::None);
    assert_eq!(s.own().starting, Some(2000));
    let _ = step(
        &mut s,
        Event::Keys {
            device: "d9".into(),
            seal: "s-d9".into(),
        },
    );
    assert!(has(&s, |a| matches!(
        a,
        Action::StartList {
            generation: 2000,
            proof: true
        }
    )));
    let made_up = list(2001, vec![entry("x1", First, "sv", "sv")]);
    lists(&mut s, "me", vec![mine(), made_up.clone()]);
    assert_eq!(s.own().starting, None);
    assert_eq!(s.own().status, Status::Stopped);
    assert_eq!(s.stopped_by(), Some(StoppedBy::StartedOver));
    assert!(!has(&s, |a| matches!(
        a,
        Action::StartList { .. } | Action::Register { .. }
    )));
}

/// After a fork, "That was me" alone neither sends nor vouches.
#[test]
fn a_fork_holds_past_that_was_me() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    let k = plus(&mine(), entry("a3", Add, "d3", "d1"));
    lists(&mut s, "me", vec![k.clone()]);
    lists(&mut s, "pat", vec![pats()]);
    records(&mut s, vec![record(1, "r1", RecordKind::On, "pat")], None);
    // The person removes the taken d2 on d3: the real list. This device is not shown it.
    let r = plus(&k, entry("r4", Remove, "d2", "d3"));
    // It is shown the branch of d2 instead.
    let b = plus(&k, entry("b4", Add, "sv", "d2"));
    lists(&mut s, "me", vec![b.clone()]);
    assert_eq!(s.own().status, Status::Listed);
    // The person's own d3 names the real head.
    header(
        &mut s,
        "me",
        "d3",
        (r.head(), pats().head()),
        point(1, "r1"),
    );
    assert_eq!(s.own().status, Status::Stopped);
    assert_eq!(s.stopped_by(), Some(StoppedBy::Forked));
    let _ = step(&mut s, Event::TapThatWasMe);
    let _ = step(
        &mut s,
        Event::Keys {
            device: "d1b".into(),
            seal: "s-d1b".into(),
        },
    );
    lists(&mut s, "me", vec![b.clone()]);
    assert_eq!(s.own().status, Status::Waiting);
    lists(&mut s, "me", vec![plus(&b, entry("b5", Add, "d1b", "d2"))]);
    assert_eq!(s.own().status, Status::Listed);
    // The same word again changes nothing now.
    header(
        &mut s,
        "me",
        "d3",
        (r.head(), pats().head()),
        point(1, "r1"),
    );
    assert_eq!(s.own().status, Status::Listed);
    write(&mut s, "m1");
    assert_eq!(
        blocked(&mut s, "m1"),
        Some(Blocked::Checking { user: "me".into() })
    );
    assert!(!s.may_hand_over(&b.head(), "sv"));
}

/// A tapped removal stays while a list of another generation passes by.
#[test]
fn a_tapped_removal_outlasts_another_generation() {
    let mut s = ready();
    assert_eq!(
        step(
            &mut s,
            Event::TapRemove {
                device: "d2".into()
            }
        ),
        Answer::None
    );
    let d2 = Removing {
        device: "d2".into(),
        generation: 10,
    };
    assert_eq!(s.own().removing, vec![d2.clone()]);
    write(&mut s, "m1");
    assert_eq!(blocked(&mut s, "m1"), Some(Blocked::Removing));
    lists(
        &mut s,
        "me",
        vec![mine(), list(11, vec![entry("x1", First, "sv", "sv")])],
    );
    assert_eq!(s.own().status, Status::Stopped);
    assert_eq!(s.own().removing, vec![d2.clone()]);
    let _ = step(&mut s, Event::TapThatWasMe);
    let _ = step(
        &mut s,
        Event::Keys {
            device: "d1b".into(),
            seal: "s-d1b".into(),
        },
    );
    // The made-up list is gone again; the device follows the server down.
    lists(&mut s, "me", vec![mine()]);
    assert_eq!(s.own().status, Status::Waiting);
    lists(
        &mut s,
        "me",
        vec![plus(&mine(), entry("a3", Add, "d1b", "d2"))],
    );
    assert_eq!(s.own().status, Status::Listed);
    assert_eq!(s.own().removing, vec![d2]);
    assert!(has(&s, |a| *a
        == Action::RemoveEntry {
            device: "d2".into()
        }));
    let seen = s.seen("c", "pat");
    let _ = step(
        &mut s,
        Event::TapSend {
            message: "m1".into(),
            seen,
        },
    );
    assert_eq!(blocked(&mut s, "m1"), Some(Blocked::Removing));
}

/// A clock more than a day slow starts nothing.
#[test]
fn a_slow_clock_starts_nothing() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    let now = 1_800_000_000;
    let real = list(now - 1000, vec![entry("f1", First, "d1", "d1")]);
    lists(&mut s, "me", vec![real.clone()]);
    assert_eq!(s.own().status, Status::Listed);
    let clock = now - 30 * 24 * 60 * 60;
    let answer = step(
        &mut s,
        Event::TapStartOver {
            proven: true,
            sealed: true,
            now,
            clock,
        },
    );
    assert_eq!(answer, Answer::ClockWrong);
    assert_eq!(s.own().starting, None);
    assert_eq!(s.own().status, Status::Listed);
}

/// A removal signed by a removed device, on its branch, is not taken over.
#[test]
fn a_removed_devices_removal_is_not_taken_over() {
    let k = plus(&mine(), entry("a3", Add, "d4", "d1"));
    // The real list: d1 removed the taken d2.
    let r = plus(&k, entry("r4", Remove, "d2", "d1"));
    // The branch of d2, signed with its keys after that: it removes the honest d4.
    let x = plus(&k, entry("x4", Remove, "d4", "d2"));
    // A new device of mine signs in. The server shows it the branch first, then the real list.
    let mut w = State::new("me".into(), "w1".into(), "s-w1".into());
    lists(&mut w, "me", vec![x]);
    assert_eq!(w.own().status, Status::Waiting);
    lists(&mut w, "me", vec![r.clone()]);
    assert!(w.own().removing.is_empty());
    // The person taps Yes on d1.
    lists(&mut w, "me", vec![plus(&r, entry("r5", Add, "w1", "d1"))]);
    assert_eq!(w.own().status, Status::Listed);
    assert!(!has(&w, |a| matches!(a, Action::RemoveEntry { .. })));
}

/// A device that is still to be let in takes over no removal from another branch.
#[test]
fn a_waiting_device_takes_over_no_removal() {
    let k = plus(&mine(), entry("a3", Add, "d4", "d1"));
    let x = plus(&k, entry("x4", Remove, "d4", "d2"));
    let mut w = State::new("me".into(), "w1".into(), "s-w1".into());
    lists(&mut w, "me", vec![x]);
    // d2 is still active on the longer list.
    let r = plus(&k, entry("r4", Add, "d5", "d1"));
    let r = plus(&r, entry("r5", Add, "d6", "d1"));
    lists(&mut w, "me", vec![r.clone()]);
    assert_eq!(w.own().status, Status::Waiting);
    assert!(w.own().removing.is_empty());
    let r = plus(&r, entry("r6", Remove, "d2", "d1"));
    lists(&mut w, "me", vec![plus(&r, entry("r7", Add, "w1", "d1"))]);
    assert_eq!(w.own().status, Status::Listed);
    assert!(!has(&w, |a| matches!(a, Action::RemoveEntry { .. })));
}

/// What was shown before this device was let in is not judged again after.
#[test]
fn a_branch_shown_while_waiting_stays_judged() {
    let k = plus(&mine(), entry("a3", Add, "d4", "d1"));
    let x = plus(&k, entry("x4", Remove, "d4", "d2"));
    let mut w = State::new("me".into(), "w1".into(), "s-w1".into());
    lists(&mut w, "me", vec![x]);
    let r = plus(&k, entry("r4", Add, "w1", "d1"));
    let r = plus(&r, entry("r5", Add, "d5", "d1"));
    lists(&mut w, "me", vec![r.clone()]);
    assert_eq!(w.own().status, Status::Listed);
    // d2 is still active here.
    lists(&mut w, "me", vec![plus(&r, entry("r6", Add, "d6", "d1"))]);
    assert!(w.own().removing.is_empty());
    assert!(!has(&w, |a| matches!(a, Action::RemoveEntry { .. })));
}

/// Nothing goes readable unasked while the note is awaited.
#[test]
fn an_awaited_note_holds_an_unknown_chat() {
    let mut w = State::new("me".into(), "w1".into(), "s-w1".into());
    lists(&mut w, "me", vec![mine()]);
    lists(
        &mut w,
        "me",
        vec![plus(&mine(), entry("a3", Add, "w1", "d1"))],
    );
    assert_eq!(w.own().status, Status::Listed);
    assert!(w.own().awaits_note);
    // "The server has none."
    let fetch = w
        .todo()
        .iter()
        .find(|task| task.action == Action::FetchNote)
        .map(|task| task.id)
        .unwrap();
    let _ = step(&mut w, Event::Did { id: fetch });
    assert!(w.own().awaits_note);
    write(&mut w, "m1");
    assert_eq!(blocked(&mut w, "m1"), Some(Blocked::FinishingSetup));
    let answer = step(
        &mut w,
        Event::TapWriteReadable {
            chat: "c".into(),
            with: "pat".into(),
            record: None,
        },
    );
    assert_eq!(answer, Answer::None);
    assert!(readable(&gate(&mut w, "m1", 2000)));
}

/// A device of a generation left behind names no heads.
#[test]
fn a_device_left_behind_holds_nothing() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    let old = list(19, vec![entry("o1", First, "p0", "p0")]);
    lists(&mut s, "pat", vec![old.clone()]);
    lists(&mut s, "pat", vec![pats()]);
    records(&mut s, vec![record(1, "r1", RecordKind::On, "pat")], None);
    header(
        &mut s,
        "pat",
        "p0",
        (head(10, 9, "zz"), old.head()),
        point(1, "r1"),
    );
    write(&mut s, "m1");
    assert_eq!(blocked(&mut s, "m1"), None);
}

/// A second "Start over" while the first list is on its way changes nothing.
#[test]
fn a_second_start_over_changes_nothing() {
    let mut s = ready();
    let tap = || Event::TapStartOver {
        proven: true,
        sealed: true,
        now: 2000,
        clock: 2000,
    };
    let _ = step(&mut s, tap());
    let _ = step(
        &mut s,
        Event::Keys {
            device: "d9".into(),
            seal: "s-d9".into(),
        },
    );
    // The list is posted; the answer is lost. The person taps again.
    assert_eq!(step(&mut s, tap()), Answer::None);
    assert!(!has(&s, |a| matches!(a, Action::NewKeys { .. })));
    assert_eq!(s.own().starting, Some(2000));
    let first = list(2000, vec![entry("n1", First, "d9", "d9")]);
    lists(&mut s, "me", vec![mine(), first.clone()]);
    assert_eq!(s.own().status, Status::Listed);
    assert!(!has(&s, |a| matches!(a, Action::NewKeys { .. })));
}

/// The devices a device let in, for the dialog that removes it.
#[test]
fn what_a_device_let_in_is_named() {
    let mut s = ready();
    lists(
        &mut s,
        "me",
        vec![plus(&mine(), entry("a3", Add, "d3", "d2"))],
    );
    assert_eq!(s.added_by("d2"), vec!["d3".to_owned()]);
    assert_eq!(s.added_by("d3"), Vec::<Id>::new());
    assert_eq!(s.stopped_by(), None);
}

/// A list is accepted as long as it was taken, and as every shorter form of that.
#[test]
fn which_lists_are_accepted() {
    use crate::{Role, SealSecret, SigningKey, Subject, UserId};
    let user = UserId::new([7; 16]);
    let first = SigningKey::from_seed(&[1; 32]);
    let second = SigningKey::from_seed(&[2; 32]);
    let seal = SealSecret::from_bytes(&[3; 32]).public();
    let seal2 = SealSecret::from_bytes(&[4; 32]).public();
    let short = crate::List::start(user, 20, &first, &seal, &[]).unwrap();
    let mut long = short.clone();
    let subject = Subject {
        sign: second.public(),
        seal: seal2,
        role: Role::App,
    };
    let consent = second.consent(user, long.identity(), Role::App, &seal2);
    long.append_add(&first, subject, consent, &[]).unwrap();
    let older = crate::List::start(user, 10, &first, &seal, &[]).unwrap();

    let mut s = ready();
    let id = crate::rules::facts::text(&user);
    assert!(!s.accepts(&short));
    lists(&mut s, &id, vec![ListFact::of(&short)]);
    assert!(s.accepts(&short));
    assert!(!s.accepts(&long), "an entry that was not taken");
    assert!(!s.accepts(&older), "another generation");
    lists(&mut s, &id, vec![ListFact::of(&long)]);
    assert!(s.accepts(&long) && s.accepts(&short));

    // The same entries as somebody else's list say nothing.
    let other = UserId::new([8; 16]);
    let theirs = crate::List::start(other, 20, &first, &seal, &[]).unwrap();
    assert!(!s.accepts(&theirs));
}
