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

fn sealed(s: &mut State, message: &str) -> bool {
    matches!(gate(s, message, 2000), Gate::Send(plan) if plan.sealed())
}

fn lines(s: &State) -> usize {
    s.todo()
        .iter()
        .filter(|t| {
            matches!(
                t.action,
                Action::Tell {
                    what: Tell::StartedOver { .. }
                }
            )
        })
        .count()
}

/// Pat's list with `n` devices added by p2 after what the honest devices know.
fn added_by_p2(n: usize) -> ListFact {
    let mut list = pats();
    for i in 0..n {
        let (hash, device) = (format!("x{}", i + 3), format!("new{}", i + 3));
        list = plus(&list, entry(&hash, crate::Kind::Add, &device, "p2"));
    }
    list
}

/// Every named head is kept: a later, higher one does not take the place of an earlier one.
#[test]
fn p30_every_named_head_is_kept() {
    let real = |s: &mut State, by: &str, device: &str| {
        header(
            s,
            by,
            device,
            (mine().head(), head(20, 3, "g3")),
            point(1, "r1"),
        );
    };
    for (by, device) in [("pat", "p1"), ("me", "d2")] {
        for honest_first in [true, false] {
            let mut s = ready();
            if honest_first {
                real(&mut s, by, device);
            }
            write(&mut s, "m");
            header(
                &mut s,
                "pat",
                "p2",
                (mine().head(), head(20, 4, "x4")),
                point(1, "r1"),
            );
            if !honest_first {
                real(&mut s, by, device);
            }
            lists(&mut s, "pat", vec![added_by_p2(2)]);
            assert!(!sealed(&mut s, "m"), "{by} {honest_first}");
            real(&mut s, by, device);
            assert!(!sealed(&mut s, "m"), "{by} {honest_first}");
        }
    }
}

/// The same for my own list.
#[test]
fn p31_every_named_head_of_my_list_is_kept() {
    let mut s = ready();
    let three = plus(&mine(), entry("a3", crate::Kind::Add, "d3", "d1"));
    lists(&mut s, "me", vec![three.clone()]);
    let by_d2 = (head(10, 4, "rm3"), pats().head());
    header(&mut s, "me", "d2", by_d2, point(1, "r1"));
    write(&mut s, "m");
    let by_d3 = (head(10, 5, "y5"), pats().head());
    header(&mut s, "me", "d3", by_d3, point(1, "r1"));
    let other = plus(&three, entry("y4", crate::Kind::Add, "new4", "d3"));
    let other = plus(&other, entry("y5", crate::Kind::Add, "new5", "d3"));
    lists(&mut s, "me", vec![other]);
    assert!(!sealed(&mut s, "m"));
}

/// A head the list here contradicts counts, whoever names it.
#[test]
fn p32_a_contradiction_counts_whoever_names_it() {
    let mut s = ready();
    lists(&mut s, "pat", vec![added_by_p2(1)]);
    // A message that waits is held.
    write(&mut s, "m");
    let heads = (mine().head(), head(20, 3, "g3"));
    header(&mut s, "me", "d2", heads, point(1, "r1"));
    assert!(!sealed(&mut s, "m"));

    // A friend about my list: said, and the message waits, but this device does not stop.
    let mut s = ready();
    let three = plus(&mine(), entry("a3", crate::Kind::Add, "d3", "d1"));
    lists(&mut s, "me", vec![three.clone()]);
    let other = plus(&three, entry("y4", crate::Kind::Add, "new4", "d3"));
    lists(&mut s, "me", vec![other]);
    write(&mut s, "m");
    let heads = (head(10, 4, "rm3"), pats().head());
    header(&mut s, "pat", "p1", heads, point(1, "r1"));
    assert_eq!(s.own().status, Status::Listed);
    assert!(s.todo().iter().any(|t| matches!(
        &t.action,
        Action::Tell {
            what: Tell::OwnDevicesQuestioned { by }
        } if by == "pat"
    )));
}

/// The record a header names counts also when its writer's head is not known here.
#[test]
fn p33_the_named_record_counts_beside_an_unknown_head() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    lists(&mut s, "pat", vec![pats()]);
    records(&mut s, vec![], None);
    let heads = (mine().head(), head(20, 3, "g3"));
    header(&mut s, "pat", "p1", heads, point(1, "r1"));
    write(&mut s, "m");
    assert_eq!(s.mode("c"), Mode::Encrypted);
    assert!(!readable(&gate(&mut s, "m", 2000)));
}

/// "Turn it on" is kept in every state, and holds the chat.
#[test]
fn p34_turn_on_holds_in_every_state() {
    for stop in [true, false] {
        let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
        lists(&mut s, "me", vec![mine()]);
        lists(&mut s, "pat", vec![pats()]);
        if stop {
            let other = list(99, vec![entry("e", crate::Kind::First, "new", "new")]);
            lists(&mut s, "me", vec![mine(), other]);
        } else {
            let _ = step(&mut s, Event::KeysReadable { readable: false });
        }
        let _ = step(
            &mut s,
            Event::TapTurn {
                chat: "c".into(),
                with: "pat".into(),
                on: true,
            },
        );
        write(&mut s, "m");
        assert!(
            matches!(gate(&mut s, "m", 2000), Gate::Blocked(_)),
            "{stop}"
        );
    }
}

/// After No, or Remove of a device that is not on the list yet, nothing lets it in.
#[test]
fn p35_no_takes_back_a_yes() {
    for remove in [false, true] {
        let mut s = ready();
        let consent = ConsentFact(facts::Consent {
            device: "d9".into(),
            identity: "f1".into(),
        });
        let _ = step(
            &mut s,
            Event::TapYes {
                device: "d9".into(),
                consent_for: consent,
                history: true,
            },
        );
        let device = "d9".to_owned();
        let _ = step(
            &mut s,
            if remove {
                Event::TapRemove { device }
            } else {
                Event::TapNo { device }
            },
        );
        assert!(
            !s.todo()
                .iter()
                .any(|t| matches!(t.action, Action::AddEntry { .. }))
        );
    }
}

/// A removal signed by a device I am removing does not take my keys.
#[test]
fn p36_keys_stay_when_the_removed_one_removes() {
    let mut s = ready();
    let _ = step(
        &mut s,
        Event::TapRemove {
            device: "d2".into(),
        },
    );
    let by_d2 = plus(&mine(), entry("z3", crate::Kind::Remove, "d1", "d2"));
    lists(&mut s, "me", vec![by_d2]);
    assert_eq!(s.own().status, Status::Stopped);
    assert!(!s.todo().iter().any(|t| t.action == Action::DeleteKeys));
}

/// A head of a later generation is claimed also when it is known here.
#[test]
fn p37_a_later_generation_named_after_the_button() {
    let mut s = ready();
    let newer = list(21, vec![entry("n1", crate::Kind::First, "p7", "p7")]);
    lists(&mut s, "pat", vec![pats(), newer.clone()]);
    lists(&mut s, "pat", vec![pats()]);
    let offered = s.person("pat").unwrap().offered.as_ref().map(|l| l.head());
    let shown = s.person("pat").unwrap().lists.last().map(|l| l.head());
    let _ = step(
        &mut s,
        Event::TapUseServerDevices {
            user: "pat".into(),
            head: shown,
            claims: vec![],
            claims_over: false,
            offered,
            message: None,
        },
    );
    let heads = (mine().head(), newer.head());
    header(&mut s, "pat", "p7", heads, point(1, "r1"));
    write(&mut s, "m");
    assert!(!sealed(&mut s, "m"));
}

/// Never two tasks to start a list, and none once a list of mine was seen.
#[test]
fn p38_one_start_of_a_list() {
    let mut s = State::new("me".into(), "d5".into(), "s-d5".into());
    let starts = |s: &State| {
        s.todo()
            .iter()
            .filter(|t| matches!(t.action, Action::StartList { .. }))
            .count()
    };
    for now in [1000, 2000] {
        let _ = step(
            &mut s,
            Event::Lists {
                user: "me".into(),
                lists: vec![],
                now,
                clock: now,
            },
        );
        assert_eq!(starts(&s), 1);
    }
    lists(&mut s, "me", vec![mine()]);
    assert_eq!(starts(&s), 0);
}

/// Past the limit of bad keys, another one shows as damaged.
#[test]
fn p39_bad_keys_past_the_limit() {
    let mut s = ready();
    for n in 0..1001 {
        let _ = step(
            &mut s,
            Event::BadSeal {
                key: format!("k{n}"),
            },
        );
    }
    let found = Seals {
        author_known: true,
        sealed: true,
        too_new: false,
        damaged: false,
    };
    assert_eq!(s.opening("k1000", found), Opening::Damaged);
}

/// One line for one list gone by, however often its head was named.
#[test]
fn p40_one_line_for_one_list() {
    let mut s = ready();
    let real = list(20, vec![entry("g1", crate::Kind::First, "p1", "p1")]);
    let real = plus(&real, entry("g2b", crate::Kind::Add, "p3", "p1"));
    for _ in 0..3 {
        let heads = (mine().head(), real.head());
        header(&mut s, "pat", "p1", heads, point(1, "r1"));
    }
    lists(&mut s, "pat", vec![real]);
    assert_eq!(lines(&s), 1);
}

/// After the server says a chat is encrypted, nothing in it is sent readable.
#[test]
fn p41_refused_as_encrypted() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    lists(&mut s, "pat", vec![pats()]);
    write(&mut s, "m");
    let _ = gate(&mut s, "m", 2000);
    let _ = step(
        &mut s,
        Event::Refused {
            message: "m".into(),
            why: Refusal::Encrypted,
        },
    );
    write(&mut s, "m2");
    assert!(!readable(&gate(&mut s, "m2", 2000)));
}

/// Only a list that names this device is handed back.
#[test]
fn p42_hand_back_only_what_names_this_device() {
    let mut s = State::new("me".into(), "d2".into(), "s-d2".into());
    let one = list(10, vec![entry("f1", crate::Kind::First, "d1", "d1")]);
    let other = list(5, vec![entry("e", crate::Kind::First, "new", "new")]);
    lists(&mut s, "me", vec![other, one]);
    lists(&mut s, "me", vec![mine()]);
    lists(&mut s, "me", vec![mine()]);
    assert!(
        !s.todo()
            .iter()
            .any(|t| matches!(t.action, Action::HandBackList { .. }))
    );
}

/// The button counts only for what was on the screen when it was tapped.
#[test]
fn p43_button_from_an_older_screen() {
    let mut s = ready();
    write(&mut s, "m");
    let claim = head(4_294_967_295, 1, "z");
    let heads = (mine().head(), claim.clone());
    header(&mut s, "pat", "p2", heads, point(1, "r1"));
    let shown = Some(pats().head());
    let other = list(99, vec![entry("e", crate::Kind::First, "new", "new")]);
    lists(&mut s, "pat", vec![pats(), other]);
    let answer = step(
        &mut s,
        Event::TapUseServerDevices {
            user: "pat".into(),
            head: shown,
            claims: vec![claim],
            claims_over: false,
            offered: None,
            message: Some("m".into()),
        },
    );
    assert_eq!(answer, Answer::Stale);
    assert!(!sealed(&mut s, "m"));
}
