//! Saving (3.2), plans (3.3) and the fact constructors (3.1).

use super::*;
use crate::{
    Change, ChatId, Handover, Kind, NoteChat, NoteList, NotePerson, RecordContext, Role,
    SealSecret, SigningKey, Subject, UserId, write_record,
};

#[test]
fn every_save_has_the_next_number() {
    let state = State::new("me".into(), "d1".into(), "s-d1".into());
    let mut seen = Vec::new();
    let (state, _) = state
        .apply(Event::TapThatWasMe)
        .save(|text, number, stored| {
            seen.push((number, stored, State::load(text).unwrap().saves));
            Ok::<_, ()>(())
        })
        .unwrap();
    let (state, _) = state
        .apply(Event::TapThatWasMe)
        .save(|_, number, stored| {
            seen.push((number, stored, number));
            Ok::<_, ()>(())
        })
        .unwrap();
    assert_eq!(seen, [(1, 0, 1), (2, 1, 2)]);
    assert_eq!(state.saves, 2);
}

#[test]
fn a_save_that_failed_can_be_tried_again() {
    let state = State::new("me".into(), "d1".into(), "s-d1".into());
    let unsaved = state.apply(Event::KeysReadable { readable: false });
    let Err((unsaved, why)) = unsaved.save(|_, _, _| Err("disk full")) else {
        panic!("saved")
    };
    assert_eq!(why, "disk full");
    let (state, _) = unsaved
        .save(|_, number, stored| {
            assert_eq!((number, stored), (1, 0));
            Ok::<_, ()>(())
        })
        .unwrap();
    assert!(state.own().unreadable);
}

fn sealed_plan(state: &mut State, message: &str) -> Plan {
    let Gate::Send(plan) = gate(state, message, 2000) else {
        panic!("a plan")
    };
    assert!(plan.sealed());
    plan
}

fn made(state: State, plan: &Plan, key: &str) -> State {
    state.key_made(plan, key.into()).save(keep).unwrap().0
}

#[test]
fn a_new_key_is_released_after_it_is_recorded() {
    let mut s = ready();
    write(&mut s, "m");
    let plan = sealed_plan(&mut s, "m");
    assert_eq!(plan.key(), None);
    assert_eq!(plan.seal_to().len(), 4);
    assert!(s.still_good(&plan, 2000));
    let plan = s.release(plan, 2000).expect_err("no key recorded yet");
    let s = made(s, &plan, "k1");
    let release = s.release(plan, 2000).unwrap();
    assert_eq!((release.message(), release.key()), ("m", Some("k1")));
}

#[test]
fn unrelated_events_keep_a_plan() {
    let mut s = ready();
    write(&mut s, "m");
    let plan = sealed_plan(&mut s, "m");
    let mut s = made(s, &plan, "k1");
    write(&mut s, "other");
    let _ = step(
        &mut s,
        Event::TapNo {
            device: "d9".into(),
        },
    );
    assert!(s.release(plan, 2000).is_ok());
}

#[test]
fn a_key_used_up_by_this_plan_is_still_released() {
    let mut s = ready();
    write(&mut s, "m");
    let plan = sealed_plan(&mut s, "m");
    let mut s = made(s, &plan, "k1");
    s.keys.get_mut("c").unwrap().uses = KEY_USES - 1;
    let last = sealed_plan(&mut s, "m");
    assert_eq!(last.key(), Some("k1"));
    assert!(s.release(last, 2000).is_ok());
}

#[test]
fn a_stale_key_or_a_changed_draft_is_not_released() {
    let mut s = ready();
    write(&mut s, "m");
    let plan = sealed_plan(&mut s, "m");
    let mut s = made(s, &plan, "k1");
    let again = sealed_plan(&mut s, "m");
    let _ = step(
        &mut s,
        Event::Refused {
            message: "m".into(),
            why: Refusal::Stale,
        },
    );
    assert!(!s.still_good(&again, 2000));
    let _ = step(
        &mut s,
        Event::Done {
            message: "m".into(),
        },
    );
    assert!(s.release(plan, 2000).is_err());
}

#[test]
fn a_readable_plan_does_not_pass_once_the_chat_is_encrypted() {
    let mut s = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut s, "me", vec![mine()]);
    lists(&mut s, "pat", vec![pats()]);
    write(&mut s, "m");
    let Gate::Send(plan) = gate(&mut s, "m", 2000) else {
        panic!("a plan")
    };
    assert!(!plan.sealed() && s.still_good(&plan, 2000));
    records(&mut s, vec![record(1, "r1", RecordKind::On, "pat")], None);
    assert!(s.release(plan, 2000).is_err());
}

fn key(n: u8) -> (SigningKey, SealSecret) {
    (
        SigningKey::from_seed(&[n; 32]),
        SealSecret::from_bytes(&[n; 32]),
    )
}

#[test]
fn a_list_and_records_as_the_rules_see_them() {
    let (me, other) = (UserId([1; 16]), UserId([2; 16]));
    let (first, first_seal) = key(3);
    let (second, second_seal) = key(4);
    let mut checked = crate::List::start(me, 7, &first, &first_seal.public(), &[]).unwrap();
    let before = ListFact::of(&checked);
    let subject = Subject {
        sign: second.public(),
        seal: second_seal.public(),
        role: Role::App,
    };
    let consent = second.consent(me, checked.identity(), Role::App, &second_seal.public());
    checked.append_add(&first, subject, consent, &[]).unwrap();
    let added = ListFact::of(&checked);
    assert_eq!(added.0.generation, 7);
    assert_eq!(
        added.0.entries.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Kind::First, Kind::Add]
    );
    assert!(added.0.contains(&before.head()));
    assert_eq!(added.head(), checked.head().into());
    assert_eq!(added.0.entries[1].by, added.0.entries[0].device);
    assert_eq!(checked.signer(1), Some(first.id()));
    assert_eq!(checked.signer(2), Some(first.id()));
    assert_eq!(checked.signer(3), None);

    // A consent only with the signature that fits.
    let fact = |consent: &[u8; 64]| {
        ConsentFact::of(
            &checked,
            Role::App,
            &second.public(),
            &second_seal.public(),
            consent,
        )
    };
    let made = fact(&consent).unwrap();
    assert_eq!(made.0.device, facts::text(&second.id()));
    assert_eq!(made.0.identity, facts::text(&checked.hash_at(1).unwrap()));
    assert!(fact(&[0; 64]).is_none());

    let chat = ChatId([9; 16]);
    let on = write_record(&second, me, chat, None, Change::On([me, other]), &[]).unwrap();
    let context = RecordContext {
        chat,
        people: [me, other],
        previous: None,
        lists: &[&checked],
    };
    let first_record = crate::Record::read(&on, &context).unwrap();
    let off = write_record(&first, me, chat, Some(&first_record), Change::Off, &[]).unwrap();
    let records: [&[u8]; 2] = [&on, &off];
    let mut state = State::new(facts::text(&me), "d".into(), "s".into());
    let served = [checked.clone()];
    let (chain, rest) = read_records(&state, chat, me, other, &records, &served);
    assert_eq!((chain.len(), rest), (2, None));
    assert_eq!(
        (chain[0].0.number, chain[0].0.kind, chain[0].0.generation),
        (1, RecordKind::On, 7)
    );
    assert_eq!(chain[1].0.kind, RecordKind::Off);

    // An unknown signer stops the chain.
    let (chain, rest) = read_records(&state, chat, me, other, &records, &[]);
    assert_eq!((chain.len(), rest), (0, Some(Rest::Unchecked)));

    // What the state holds is taken as stored, without its signer's list.
    let (stored, _) = read_records(&state, chat, me, other, &records, &served);
    let _ = step(
        &mut state,
        Event::Records {
            chat: facts::text(&chat),
            with: facts::text(&other),
            chain: stored.clone(),
            rest: None,
        },
    );
    let (again, rest) = read_records(&state, chat, me, other, &records, &[]);
    assert_eq!((again, rest), (stored, None));
}

#[test]
fn a_consent_is_made_from_the_list() {
    let user = UserId([5; 16]);
    let (first, first_seal) = key(7);
    let (second, second_seal) = key(8);
    let list = crate::List::start(user, 2, &first, &first_seal.public(), &[]).unwrap();
    let other = crate::List::start(user, 3, &first, &first_seal.public(), &[]).unwrap();
    let second_device = facts::text(&second.id());
    let consent = second.consent(user, list.identity(), Role::App, &second_seal.public());
    let fact = ConsentFact::of(
        &list,
        Role::App,
        &second.public(),
        &second_seal.public(),
        &consent,
    )
    .unwrap();
    let mut state = State::new(
        facts::text(&user),
        facts::text(&first.id()),
        facts::text(&crate::Hash(*first_seal.public().as_bytes())),
    );
    lists(&mut state, &facts::text(&user), vec![ListFact::of(&list)]);
    assert_eq!(state.own().status, Status::Listed);
    let _ = step(
        &mut state,
        Event::TapYes {
            device: second_device.clone(),
            consent_for: fact,
            history: false,
        },
    );
    assert!(state.todo().iter().any(|task| {
        task.action
            == Action::AddEntry {
                device: second_device.clone(),
            }
    }));

    // A consent for another list is refused for this one and does not add the device.
    let elsewhere = second.consent(user, other.identity(), Role::App, &second_seal.public());
    assert!(
        ConsentFact::of(
            &list,
            Role::App,
            &second.public(),
            &second_seal.public(),
            &elsewhere,
        )
        .is_none()
    );
    let other_fact = ConsentFact::of(
        &other,
        Role::App,
        &second.public(),
        &second_seal.public(),
        &elsewhere,
    )
    .unwrap();
    let mut state = State::new(
        facts::text(&user),
        facts::text(&first.id()),
        facts::text(&crate::Hash(*first_seal.public().as_bytes())),
    );
    lists(&mut state, &facts::text(&user), vec![ListFact::of(&list)]);
    let _ = step(
        &mut state,
        Event::TapYes {
            device: second_device,
            consent_for: other_fact,
            history: false,
        },
    );
    assert!(
        !state
            .todo()
            .iter()
            .any(|task| matches!(task.action, Action::AddEntry { .. }))
    );
}

#[test]
fn the_note_as_the_rules_see_it() {
    let (me, pat, chat) = (UserId([1; 16]), UserId([2; 16]), ChatId([9; 16]));
    let list = |generation| NoteList {
        generation,
        number: 2,
        hash: crate::Hash([2; 32]),
    };
    let note = Handover {
        left_out: 4,
        chats: vec![NoteChat {
            chat,
            number: 3,
            hash: crate::Hash([3; 32]),
        }],
        people: vec![NotePerson {
            user: pat,
            lists: vec![list(5), list(6)],
        }],
    };
    let fact = NoteFact::of(&note, me, |_| Some(pat));
    assert_eq!(fact.0.left_out, 4);
    assert_eq!(fact.0.chats[0].1, facts::text(&pat));
    assert_eq!(fact.0.chats[0].2.number, 3);
    let (_, newest, older) = &fact.0.people[0];
    assert_eq!((newest.generation, older[0].generation), (6, 5));
    // A chat the app does not know yet is kept, with no other person named.
    let unknown = NoteFact::of(&note, me, |_| None);
    assert_eq!(unknown.0.chats[0].1, "");
}

#[test]
fn a_header_with_a_head_not_known_yet() {
    let (me, pat, chat) = (UserId([1; 16]), UserId([2; 16]), ChatId([9; 16]));
    let (mine, my_seal) = key(3);
    let (theirs, their_seal) = key(4);
    let (second, second_seal) = key(5);
    let my_list = crate::List::start(me, 7, &mine, &my_seal.public(), &[]).unwrap();
    let known = crate::List::start(pat, 8, &theirs, &their_seal.public(), &[]).unwrap();
    let mut longer = known.clone();
    let subject = Subject {
        sign: second.public(),
        seal: second_seal.public(),
        role: Role::App,
    };
    let consent = second.consent(pat, longer.identity(), Role::App, &second_seal.public());
    longer.append_add(&theirs, subject, consent, &[]).unwrap();
    let write = |writer: &SigningKey| {
        let members = [
            crate::Member {
                user: me,
                head: my_list.head(),
            },
            crate::Member {
                user: pat,
                head: longer.head(),
            },
        ];
        let mut random = |out: &mut [u8]| out.fill(6);
        let record = (1, crate::Hash([4; 32]));
        crate::Header::create(&mut random, writer, pat, chat, record, members, &[])
            .unwrap()
            .1
    };
    let lists = [&my_list, &known];
    let read = |bytes: &[u8], unknown: bool| {
        let context = crate::HeaderContext {
            key_ref: crate::key_ref(bytes),
            chat,
            people: [me, pat],
            me,
            lists: &lists,
        };
        if unknown {
            crate::Header::read_with_unknown_head(bytes, &context)
        } else {
            crate::Header::read(bytes, &context)
        }
    };
    let bytes = write(&theirs);
    assert_eq!(
        read(&bytes, false).unwrap_err().outcome(),
        crate::Outcome::Waiting
    );
    let header = read(&bytes, true).unwrap();
    assert!(header.head_unknown());
    let fact = HeaderFact::of(&header, pat);
    assert_eq!(fact.0.user, facts::text(&pat));
    assert_eq!(fact.0.record.number, 1);
    assert_eq!(fact.0.heads[&facts::text(&pat)], longer.head().into());

    // A signer no accepted list names stays refused, and so does a signature that does not fit.
    assert!(read(&write(&second), true).is_err());
    let mut broken = bytes.clone();
    *broken.last_mut().unwrap() ^= 1;
    assert!(read(&broken, true).is_err());
}
