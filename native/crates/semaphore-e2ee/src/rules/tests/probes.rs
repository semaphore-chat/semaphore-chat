//! Orders of events, each asserting what is promised.

use super::*;
use crate::{Change, ChatId, Kind, RecordContext, SealSecret, SigningKey, UserId, write_record};
use RecordKind::{Off, On};

fn key(n: u8) -> (SigningKey, SealSecret) {
    (
        SigningKey::from_seed(&[n; 32]),
        SealSecret::from_bytes(&[n; 32]),
    )
}

fn id(user: UserId) -> String {
    facts::text(&user)
}

/// With real keys: my list is started over without this device, then an "off" by the new one.
#[test]
fn p01_own_off_by_a_device_of_another_start() {
    let (me, pat, c) = (UserId([1; 16]), UserId([2; 16]), ChatId([9; 16]));
    let (k1, s1) = key(3);
    let (kp, sp) = key(4);
    let (other, so) = key(66);
    let ml = crate::List::start(me, 10, &k1, &s1.public(), &[]).unwrap();
    let pl = crate::List::start(pat, 20, &kp, &sp.public(), &[]).unwrap();
    let fl = crate::List::start(me, 11, &other, &so.public(), &[]).unwrap();
    let fl = crate::List::read(me, fl.bytes()).unwrap();
    let f = ListFact::of(&ml);
    let first = &f.0.entries[0];
    let mut s = State::new(id(me), first.device.clone(), first.seal.clone());
    lists(&mut s, &id(me), vec![f.clone()]);
    lists(&mut s, &id(pat), vec![ListFact::of(&pl)]);
    let served = [ml.clone(), pl.clone(), fl.clone()];
    let take_records = |s: &mut State, bytes: &[&[u8]]| {
        let (chain, rest) = read_records(s, c, me, pat, bytes, &served);
        assert_eq!((chain.len(), rest), (bytes.len(), None));
        let _ = step(
            s,
            Event::Records {
                chat: facts::text(&c),
                with: id(pat),
                chain,
                rest,
            },
        );
    };
    let context = |previous| RecordContext {
        chat: c,
        people: [me, pat],
        previous,
        lists: &[],
    };
    let b1 = write_record(&kp, pat, c, None, Change::On([me, pat]), &[]).unwrap();
    let r1 = crate::Record::read(
        &b1,
        &RecordContext {
            lists: &[&pl],
            ..context(None)
        },
    )
    .unwrap();
    take_records(&mut s, &[&b1]);
    lists(&mut s, &id(me), vec![f, ListFact::of(&fl)]);
    let b2 = write_record(&other, me, c, Some(&r1), Change::Off, &[]).unwrap();
    take_records(&mut s, &[&b1, &b2]);
    let seen = s.seen(&facts::text(&c), &id(pat));
    let _ = step(
        &mut s,
        Event::Write {
            message: "m".into(),
            chat: facts::text(&c),
            with: id(pat),
            seen,
        },
    );
    assert_eq!(s.own().status, Status::Stopped);
    assert_eq!(s.mode(&facts::text(&c)), Mode::Encrypted);
    assert_eq!(gate(&mut s, "m", 2000), Gate::Blocked(Blocked::Stopped));
}

/// Another list for the other person and a note that names theirs, in both orders.
#[test]
fn p02_note_differs_from_the_list_taken() {
    let other_list = list(99, vec![entry("x1", Kind::First, "q9", "q9")]);
    let run = |note_first: bool| {
        let mut s = State::new("me".into(), "d2".into(), "s-d2".into());
        let older = list(10, vec![entry("f1", Kind::First, "d1", "d1")]);
        lists(&mut s, "me", vec![older]);
        if !note_first {
            lists(&mut s, "pat", vec![other_list.clone()]);
        }
        lists(&mut s, "me", vec![mine()]);
        let note = Note {
            chats: vec![("c".into(), "pat".into(), point(1, "r1"))],
            people: vec![("pat".into(), pats().head(), vec![])],
        };
        let _ = step(&mut s, Event::Note(NoteFact(note)));
        lists(&mut s, "pat", vec![other_list.clone()]);
        records(&mut s, vec![record(1, "r1", On, "me")], None);
        let told = s.todo().iter().any(|task| {
            matches!(
                task.action,
                Action::Tell {
                    what: Tell::StartedOver { .. }
                }
            )
        });
        (s.person("pat").unwrap().restarts, told)
    };
    assert_eq!(run(true), (1, true));
    assert_eq!(run(false), (1, true));
}

#[test]
fn p03_unchecked_tail() {
    let mut s = ready();
    let chain = vec![record(1, "r1", On, "pat"), record(2, "r2", Off, "me")];
    records(&mut s, chain, Some(Rest::Unchecked));
    write(&mut s, "m");
    assert!(!readable(&gate(&mut s, "m", 2000)));
}

#[test]
fn p04_own_removal_stays() {
    let mut s = ready();
    let _ = step(
        &mut s,
        Event::TapRemove {
            device: "d2".into(),
        },
    );
    let mut s = State::load(&serde_json::to_string(&s).unwrap()).unwrap();
    lists(&mut s, "me", vec![mine()]);
    write(&mut s, "m");
    assert_eq!(gate(&mut s, "m", 2000), Gate::Blocked(Blocked::Removing));
}

fn actions(state: &State) -> Vec<Action> {
    state
        .todo()
        .iter()
        .map(|task| task.action.clone())
        .collect()
}

fn reload(state: &State) -> State {
    State::load(&serde_json::to_string(state).unwrap()).unwrap()
}

#[test]
fn p05_removed_then_crash_still_deletes_keys() {
    let mut s = ready();
    let gone = plus(&mine(), entry("x", Kind::Remove, "d1", "d2"));
    lists(&mut s, "me", vec![gone.clone()]);
    let mut s = reload(&s);
    lists(&mut s, "me", vec![gone]);
    assert!(actions(&s).contains(&Action::DeleteKeys));
}

#[test]
fn p05b_yes_then_crash_still_writes_the_note() {
    let mut s = ready();
    let consent = ConsentFact(facts::Consent {
        device: "d3".into(),
        identity: "f1".into(),
    });
    let _ = step(
        &mut s,
        Event::TapYes {
            device: "d3".into(),
            consent_for: consent,
            history: true,
        },
    );
    let mut s = reload(&s);
    lists(
        &mut s,
        "me",
        vec![plus(&mine(), entry("a3", Kind::Add, "d3", "d1"))],
    );
    assert!(actions(&s).contains(&Action::WriteNote {
        device: "d3".into()
    }));
}

#[test]
fn p05c_started_over_line_is_kept() {
    let mut s = ready();
    let over = vec![pats(), list(21, vec![entry("n1", Kind::First, "q1", "q1")])];
    lists(&mut s, "pat", over.clone());
    let mut s = reload(&s);
    lists(&mut s, "pat", over);
    assert!(actions(&s).iter().any(|a| matches!(a, Action::Tell { .. })));
}

#[test]
fn p06_newer_own_head_holds() {
    let mut s = ready();
    header(
        &mut s,
        "me",
        "d2",
        (head(10, 3, "rm-d2"), pats().head()),
        point(1, "r1"),
    );
    write(&mut s, "m");
    assert!(matches!(
        gate(&mut s, "m", 2000),
        Gate::Blocked(Blocked::Checking { .. })
    ));
}

#[test]
fn p07_one_tap_turns_off_after_a_fork() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    lists(&mut s, "pat", vec![pats()]);
    let long = (1..=9)
        .map(|n| {
            record(
                n,
                &format!("a{n}"),
                if n % 2 == 1 { On } else { Off },
                "pat",
            )
        })
        .collect();
    records(&mut s, long, None);
    let mut chain = vec![record(1, "a1", On, "pat"), record(2, "b2", On, "pat")];
    records(&mut s, chain.clone(), None);
    let _ = step(
        &mut s,
        Event::TapTurn {
            chat: "c".into(),
            with: "pat".into(),
            on: false,
        },
    );
    let mut own = record(3, "b3", Off, "me");
    own.0.device = "d1".into();
    chain.push(own);
    records(&mut s, chain, None);
    assert_eq!(s.mode("c"), Mode::Readable);
}

#[test]
fn p08_state_stays_small() {
    let mut s = ready();
    let chain = |x: &str| -> Vec<RecordFact> {
        (1..=50)
            .map(|n| record(n, &format!("{x}{n}"), On, "pat"))
            .collect()
    };
    for _ in 0..200 {
        records(&mut s, chain("a"), None);
        records(&mut s, chain("b"), None);
    }
    assert_eq!(s.chat("c").unwrap().records.len(), 50);
    assert!(s.todo().len() < 4);
    assert!(serde_json::to_string(&s).unwrap().len() < 20_000);
}

#[test]
fn p09_try_again_keeps_started_over() {
    let mut s = ready();
    write(&mut s, "m");
    for _ in 0..3 {
        let _ = step(
            &mut s,
            Event::Refused {
                message: "m".into(),
                why: Refusal::Stale,
            },
        );
    }
    let other = list(21, vec![entry("n1", Kind::First, "q9", "q9")]);
    lists(&mut s, "pat", vec![pats(), other]);
    let _ = step(
        &mut s,
        Event::TapRetry {
            message: "m".into(),
        },
    );
    assert!(matches!(
        gate(&mut s, "m", 2000),
        Gate::Blocked(Blocked::StartedOver { .. })
    ));
}

#[test]
fn p10_old_question_is_not_answered() {
    let mut s = ready();
    let chain = vec![record(1, "r1", On, "pat"), record(2, "r2", Off, "pat")];
    records(&mut s, chain, None);
    assert!(matches!(s.mode("c"), Mode::Asked { .. }));
    header(
        &mut s,
        "pat",
        "p1",
        (mine().head(), pats().head()),
        point(3, "r3"),
    );
    let answer = step(
        &mut s,
        Event::TapWriteReadable {
            chat: "c".into(),
            with: "pat".into(),
            record: point(2, "r2"),
        },
    );
    assert_eq!(answer, Answer::Stale);
    write(&mut s, "m");
    assert!(!readable(&gate(&mut s, "m", 2000)));
}

#[test]
fn p11_head_that_contradicts_our_list() {
    let heads = || (mine().head(), head(20, 2, "removed-something"));
    let mut s = ready();
    header(&mut s, "pat", "p1", heads(), point(1, "r1"));
    let mut t = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut t, "me", vec![mine()]);
    let short = list(20, vec![entry("g1", Kind::First, "p1", "p1")]);
    lists(&mut t, "pat", vec![short]);
    header(&mut t, "pat", "p1", heads(), point(1, "r1"));
    lists(&mut t, "pat", vec![pats()]);
    assert_eq!(s.person("pat").unwrap().restarts, 1);
    assert_eq!(t.person("pat").unwrap().restarts, 1);
}

#[test]
fn p12_a_named_record_is_not_lowered() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    lists(&mut s, "pat", vec![pats()]);
    for named in [point(5, "r5"), point(2, "r2")] {
        header(&mut s, "pat", "p1", (mine().head(), pats().head()), named);
    }
    let chain = vec![record(1, "r1", On, "me"), record(2, "r2", Off, "me")];
    records(&mut s, chain, None);
    write(&mut s, "m");
    assert!(!readable(&gate(&mut s, "m", 1)));
}

#[test]
fn p13_turn_on_then_write() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    lists(&mut s, "pat", vec![pats()]);
    let _ = step(
        &mut s,
        Event::TapTurn {
            chat: "c".into(),
            with: "pat".into(),
            on: true,
        },
    );
    write(&mut s, "m");
    assert_eq!(gate(&mut s, "m", 2000), Gate::Blocked(Blocked::TurningOn));
}

#[test]
fn p14_hint_with_a_fast_clock() {
    let mut s = ready();
    let gone = plus(&mine(), entry("x", Kind::Remove, "d2", "d1"));
    let _ = step(
        &mut s,
        Event::Lists {
            user: "me".into(),
            lists: vec![gone],
            now: 10_000,
            clock: 10_000 + 86_400,
        },
    );
    let fact = HeaderFact(facts::HeaderData {
        chat: "c".into(),
        with: "pat".into(),
        user: "pat".into(),
        device: "p1".into(),
        heads: [
            ("me".to_owned(), head(10, 2, "a2")),
            ("pat".to_owned(), pats().head()),
        ]
        .into(),
        record: point(1, "r1"),
        newest: true,
        at: 10_000 + 3600,
    });
    let _ = step(&mut s, Event::Header(fact));
    assert!(actions(&s).iter().any(|a| matches!(
        a,
        Action::Tell {
            what: Tell::RemovedHint { .. }
        }
    )));
}

#[test]
fn p15_large_numbers() {
    let mut s = ready();
    let m = u64::MAX;
    header(
        &mut s,
        "pat",
        "p1",
        (head(m, m, "z"), pats().head()),
        point(m, "z"),
    );
    header(
        &mut s,
        "pat",
        "p1",
        (mine().head(), head(m, m, "z")),
        point(0, "z"),
    );
    let _ = step(
        &mut s,
        Event::Lists {
            user: "me".into(),
            lists: vec![mine()],
            now: m,
            clock: m,
        },
    );
    let _ = step(
        &mut s,
        Event::TapStartOver {
            proven: true,
            sealed: true,
            now: m,
            clock: m,
        },
    );
    write(&mut s, "m");
    let _ = gate(&mut s, "m", m);
    // A full counter in a loaded state.
    let mut v: serde_json::Value = serde_json::to_value(ready()).unwrap();
    v["people"]["pat"]["restarts"] = MAX_NUMBER.into();
    let mut u = State::load(&v.to_string()).unwrap();
    let other = list(21, vec![entry("n", Kind::First, "q", "q")]);
    lists(&mut u, "pat", vec![other]);
    assert_eq!(u.person("pat").unwrap().restarts, MAX_NUMBER);
    assert!(State::load(&serde_json::to_string(&u).unwrap()).is_ok());
}

#[test]
fn p16_old_plan_is_not_released() {
    let mut s = ready();
    write(&mut s, "m");
    let Gate::Send(plan) = gate(&mut s, "m", 2000) else {
        panic!("a plan")
    };
    let (mut s, ()) = s.key_made(&plan, "k".into()).save(keep).unwrap();
    assert!(s.still_good(&plan, 2000));
    lists(
        &mut s,
        "pat",
        vec![plus(&pats(), entry("x", Kind::Remove, "p2", "p1"))],
    );
    assert!(!s.still_good(&plan, 2000));
    assert!(s.release(plan, 2000).is_err());
}

#[test]
fn p17_order_of_header_and_records() {
    let chain = || {
        vec![
            record(1, "r1", On, "pat"),
            record(2, "r2", Off, "me"),
            record(3, "r3", Off, "pat"),
        ]
    };
    let mut a = ready();
    records(&mut a, chain(), None);
    let mut b = ready();
    header(
        &mut b,
        "pat",
        "p1",
        (mine().head(), pats().head()),
        point(3, "r3"),
    );
    records(&mut b, chain(), None);
    assert_eq!(a.mode("c"), b.mode("c"));
}

#[test]
fn p18_list_gone_back_is_said() {
    let mut s = ready();
    let newer = list(30, vec![entry("n1", Kind::First, "q1", "q1")]);
    lists(&mut s, "pat", vec![pats(), newer]);
    lists(&mut s, "pat", vec![pats()]);
    write(&mut s, "m");
    assert!(matches!(
        gate(&mut s, "m", 2000),
        Gate::Blocked(Blocked::ServerLost { .. })
    ));
}

#[test]
fn p19_own_off_asks() {
    let mut s = ready();
    let chain = vec![record(1, "r1", On, "pat"), record(2, "r2", Off, "me")];
    records(&mut s, chain, None);
    assert!(matches!(s.mode("c"), Mode::Asked { ref user, .. } if user == "me"));
}

/// Two real branches: one ends with an own "off" this device never saw. Seen at once or in two
/// steps, after records or after a header naming the branch known.
#[test]
fn p20_old_branch_in_two_steps() {
    let b3 = || {
        vec![
            record(1, "r1", On, "pat"),
            record(2, "b2", On, "pat"),
            record(3, "b3", On, "pat"),
        ]
    };
    let b4 = || {
        let mut chain = b3();
        chain.push(record(4, "b4", Off, "me"));
        chain
    };
    let a = || {
        vec![
            record(1, "r1", On, "pat"),
            record(2, "a2", On, "pat"),
            record(3, "a3", On, "me"),
        ]
    };
    for two_steps in [false, true] {
        for named in [false, true] {
            let mut s = ready();
            if named {
                header(
                    &mut s,
                    "pat",
                    "p1",
                    (mine().head(), pats().head()),
                    point(3, "a3"),
                );
            } else {
                records(&mut s, a(), None);
            }
            if two_steps {
                records(&mut s, b3(), None);
            }
            records(&mut s, b4(), None);
            write(&mut s, "m");
            assert!(!readable(&gate(&mut s, "m", 2000)), "{two_steps} {named}");
        }
    }
}
