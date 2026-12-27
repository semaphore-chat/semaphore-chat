//! Every order of events on one chat, to the end of the state space: nothing is readable without
//! a tap here that answers what is known. The witness keeps its own account of that.

use super::*;
use RecordKind::{Off, On};
use std::collections::{BTreeSet, HashSet};

/// name, kind, user, device, generation of the signer's list, the record before.
type Made = (
    &'static str,
    RecordKind,
    &'static str,
    &'static str,
    u64,
    &'static str,
);

const RECORDS: [Made; 14] = [
    ("r1", On, "pat", "p1", 20, ""),
    ("n1", Off, "pat", "p1", 20, ""),
    ("z1", Off, "me", "d1", 10, ""),
    ("a2", On, "me", "d2", 10, "r1"),
    ("b2", Off, "me", "d2", 10, "r1"),
    ("c2", Off, "pat", "p1", 20, "r1"),
    ("z2", Off, "me", "d1", 10, "r1"),
    ("o2", On, "me", "d1", 10, "r1"),
    ("c3", On, "pat", "p1", 20, "c2"),
    ("z3", On, "pat", "p1", 20, "z2"),
    ("y3", Off, "pat", "p1", 20, "z2"),
    ("b3", On, "pat", "p1", 20, "b2"),
    ("x3", Off, "pat", "x9", 9, "b2"),
    ("o1", On, "me", "d1", 10, ""),
];

/// What this device signs for a tap: (turning on, the record it follows).
fn signed_name(on: bool, after: Option<&str>) -> Option<&'static str> {
    match (on, after) {
        (true, None) => Some("o1"),
        (false, None) => Some("z1"),
        (true, Some("r1")) => Some("o2"),
        (false, Some("r1")) => Some("z2"),
        _ => None,
    }
}

const BY_THIS_DEVICE: [&str; 4] = ["z1", "z2", "o1", "o2"];

fn chain(name: &str) -> Vec<Record> {
    let mut names = Vec::new();
    let mut at = name;
    while !at.is_empty() {
        let made = RECORDS.iter().find(|made| made.0 == at).unwrap();
        names.push(*made);
        at = made.5;
    }
    names.reverse();
    names
        .into_iter()
        .zip(1u64..)
        .map(
            |((hash, kind, user, device, generation, _), number)| Record {
                number,
                hash: hash.into(),
                kind,
                user: user.into(),
                device: device.into(),
                generation,
                bytes: hash.into(),
            },
        )
        .collect()
}

#[derive(Clone, PartialEq, Eq, Hash, Default, serde::Serialize)]
struct Witness {
    encrypted: bool,
    off_tapped: bool,
    signed: BTreeSet<String>,
}

struct Node {
    state: State,
    witness: Witness,
    path: Vec<String>,
}

fn key(state: &State, witness: &Witness) -> String {
    let draft = state.outbox.get("m").map(|draft| draft.encrypted);
    serde_json::to_string(&(state.chats.get("c"), draft, witness)).unwrap()
}

fn apply(state: &mut State, event: Event) {
    let unsaved = take(state).apply(event);
    *state = unsaved.state;
}

/// Everything one event does to each of these, that was not there before.
fn expand(
    nodes: &[Node],
    seen: &HashSet<String>,
    mine: &List,
    theirs: &List,
    chains: &[Vec<Record>],
    points: &[Point],
) -> Vec<(String, Node)> {
    let mut found = Vec::new();
    let mut local = HashSet::new();
    for node in nodes {
        let held: Vec<Record> = node
            .state
            .chats
            .get("c")
            .map(|chat| chat.records.clone())
            .unwrap_or_default();
        let mut push = |name: String, witness: Witness, act: &dyn Fn(&mut State)| {
            let mut state = node.state.clone();
            state.todo.clear();
            act(&mut state);
            let mut witness = witness;
            for task in &state.todo {
                if let Action::SignRecord { on, after, .. } = &task.action
                    && let Some(signed) = signed_name(*on, after.as_ref().map(|a| a.hash.as_str()))
                {
                    witness.signed.insert(signed.into());
                }
            }
            state.todo.clear();
            let mut path = node.path.clone();
            path.push(name);
            let key = key(&state, &witness);
            if seen.contains(&key) || !local.insert(key.clone()) {
                return;
            }
            if let Some(draft) = state.outbox.get("m") {
                let encrypted = draft.encrypted;
                let turning = state.chats["c"].turning.as_ref().is_some_and(|t| t.on);
                let answer = state.clone().outgoing("m", 5).value;
                assert!(
                    !(readable(&answer) && (witness.encrypted || encrypted || turning)),
                    "BAD: readable after {} events, the last {:?}",
                    path.len(),
                    &path[path.len().saturating_sub(5)..]
                );
            }
            found.push((
                key,
                Node {
                    state,
                    witness,
                    path,
                },
            ));
        };
        let now = node.witness.clone();
        for served in chains {
            if served
                .iter()
                .any(|r| BY_THIS_DEVICE.contains(&r.hash.as_str()) && !now.signed.contains(&r.hash))
            {
                continue;
            }
            for rest in [None, Some(Rest::Unchecked)] {
                let mut next = now.clone();
                let fork = held.iter().zip(served).any(|(a, b)| a.hash != b.hash);
                if fork || served.iter().skip(held.len()).any(|r| r.kind == On) || rest.is_some() {
                    next.encrypted = true;
                }
                if now.off_tapped && rest.is_none() {
                    let at = served
                        .iter()
                        .rposition(|r| ["z1", "z2"].contains(&r.hash.as_str()));
                    if at.is_some_and(|at| !served[at..].iter().any(|r| r.kind == On)) {
                        next.encrypted = false;
                        next.off_tapped = false;
                    }
                }
                let names: Vec<&str> = served.iter().map(|r| r.hash.as_str()).collect();
                push(format!("records {names:?} {rest:?}"), next, &|state| {
                    let chain = served.iter().cloned().map(RecordFact).collect();
                    apply(
                        state,
                        Event::Records {
                            chat: "c".into(),
                            with: "pat".into(),
                            chain,
                            rest,
                        },
                    );
                });
            }
        }
        for named in points {
            let known = held
                .iter()
                .any(|r| r.number == named.number && r.hash == named.hash);
            let mut next = now.clone();
            next.encrypted |= !known;
            push(format!("header {}", named.hash), next, &|state| {
                let heads = (mine.head(), theirs.head());
                header(state, "pat", "p1", heads, named.clone());
            });
        }
        let tap = |state: &mut State, on| {
            apply(
                state,
                Event::TapTurn {
                    chat: "c".into(),
                    with: "pat".into(),
                    on,
                },
            );
        };
        let mut next = now.clone();
        next.off_tapped = false;
        push("tap on".into(), next, &|state| tap(state, true));
        if let Some(chat) = node.state.chats.get("c") {
            let mode = node.state.mode_of(chat);
            let mut next = now.clone();
            next.off_tapped |= mode == Mode::Encrypted;
            push("tap off".into(), next, &|state| tap(state, false));
            let mut next = now.clone();
            next.off_tapped = false;
            push("cancel".into(), next, &|state| {
                apply(
                    state,
                    Event::TapCancelTurn {
                        chat: "c".into(),
                        with: "pat".into(),
                    },
                );
            });
            // A tap on a question shown some time ago.
            let asked = matches!(mode, Mode::Asked { .. });
            for record in points.iter().filter(|_| asked) {
                let answers = chat
                    .records
                    .last()
                    .is_some_and(|r| r.number == record.number && r.hash == record.hash);
                let mut next = now.clone();
                next.encrypted &= !answers;
                push(format!("tap readable {}", record.hash), next, &|state| {
                    apply(
                        state,
                        Event::TapWriteReadable {
                            chat: "c".into(),
                            with: "pat".into(),
                            record: Some(record.clone()),
                        },
                    );
                });
            }
        }
        if !node.state.outbox.contains_key("m") {
            push("write".into(), now.clone(), &|state| write(state, "m"));
        }
    }
    found
}

#[test]
fn every_order_of_events_on_one_chat() {
    use crate::Kind::{Add, First};
    let mine = List {
        generation: 10,
        entries: vec![entry("f1", First, "d1", "d1"), entry("a2", Add, "d2", "d1")],
    };
    let theirs = List {
        generation: 20,
        entries: vec![entry("g1", First, "p1", "p1")],
    };
    let mut start = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut start, "me", vec![ListFact(mine.clone())]);
    lists(&mut start, "pat", vec![ListFact(theirs.clone())]);

    let chains: Vec<Vec<Record>> = std::iter::once(Vec::new())
        .chain(RECORDS.iter().map(|made| chain(made.0)))
        .collect();
    let mut points: Vec<Point> = RECORDS
        .iter()
        .map(|made| point(chain(made.0).len() as u64, made.0))
        .collect();
    points.push(point(2, "?"));
    points.push(point(3, "??"));

    let witness = Witness::default();
    let mut seen = HashSet::from([key(&start, &witness)]);
    let mut frontier = vec![Node {
        state: start,
        witness,
        path: Vec::new(),
    }];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    while !frontier.is_empty() {
        let size = frontier.len().div_ceil(threads);
        let found: Vec<Vec<(String, Node)>> = std::thread::scope(|scope| {
            let (seen, mine, theirs) = (&seen, &mine, &theirs);
            let (chains, points) = (&chains, &points);
            let parts: Vec<_> = frontier
                .chunks(size)
                .map(|part| scope.spawn(move || expand(part, seen, mine, theirs, chains, points)))
                .collect();
            parts.into_iter().map(|part| part.join().unwrap()).collect()
        });
        frontier = Vec::new();
        for (key, node) in found.into_iter().flatten() {
            if seen.insert(key) {
                frontier.push(node);
            }
        }
    }
    println!("every order: {} states", seen.len());
}
