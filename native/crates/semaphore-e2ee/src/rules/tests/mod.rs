//! Tests of the rules that need the facts built by hand: the shared cases, orders of events, and
//! saving, plans and the fact constructors.

mod cases;
mod every_order;
mod probes;
mod runs;
mod saving;

use super::*;

/// Apply an event and save.
fn step(state: &mut State, event: Event) -> Answer {
    let (saved, answer) = take(state).apply(event).save(keep).unwrap();
    *state = saved;
    answer
}

fn keep(_: &str, _: u64, _: u64) -> Result<(), ()> {
    Ok(())
}

fn take(state: &mut State) -> State {
    std::mem::replace(
        state,
        State::new(String::new(), String::new(), String::new()),
    )
}

fn gate(state: &mut State, message: &str, now: u64) -> Gate {
    let (saved, gate) = take(state).outgoing(message, now).save(keep).unwrap();
    *state = saved;
    gate
}

fn entry(hash: &str, kind: crate::Kind, device: &str, by: &str) -> Entry {
    Entry {
        hash: hash.into(),
        kind,
        role: crate::Role::App,
        device: device.into(),
        seal: format!("s-{device}"),
        by: by.into(),
    }
}

fn list(generation: u64, entries: Vec<Entry>) -> ListFact {
    ListFact(List {
        generation,
        entries,
    })
}

fn mine() -> ListFact {
    use crate::Kind::{Add, First};
    list(
        10,
        vec![entry("f1", First, "d1", "d1"), entry("a2", Add, "d2", "d1")],
    )
}

fn pats() -> ListFact {
    use crate::Kind::{Add, First};
    list(
        20,
        vec![entry("g1", First, "p1", "p1"), entry("g2", Add, "p2", "p1")],
    )
}

fn plus(list: &ListFact, entry: Entry) -> ListFact {
    let mut list = list.clone();
    list.0.entries.push(entry);
    list
}

fn head(generation: u64, number: u64, hash: &str) -> Head {
    Head {
        generation,
        number,
        hash: hash.into(),
    }
}

fn point(number: u64, hash: &str) -> Point {
    Point {
        number,
        hash: hash.into(),
    }
}

fn record(number: u64, hash: &str, kind: RecordKind, user: &str) -> RecordFact {
    let (device, generation) = if user == "me" { ("d2", 10) } else { ("p1", 20) };
    RecordFact(Record {
        number,
        hash: hash.into(),
        kind,
        user: user.into(),
        device: device.into(),
        generation,
        bytes: hash.into(),
    })
}

fn lists(state: &mut State, user: &str, lists: Vec<ListFact>) {
    let _ = step(
        state,
        Event::Lists {
            user: user.into(),
            lists,
            now: 1000,
            clock: 1000,
        },
    );
}

fn records(state: &mut State, chain: Vec<RecordFact>, rest: Option<Rest>) {
    let _ = step(
        state,
        Event::Records {
            chat: "c".into(),
            with: "pat".into(),
            chain,
            rest,
        },
    );
}

fn header(state: &mut State, user: &str, device: &str, heads: (Head, Head), record: Point) {
    let fact = HeaderFact(facts::HeaderData {
        chat: "c".into(),
        with: "pat".into(),
        user: user.into(),
        device: device.into(),
        heads: [("me".to_owned(), heads.0), ("pat".to_owned(), heads.1)].into(),
        record,
        newest: true,
        at: 5000,
    });
    let _ = step(state, Event::Header(fact));
}

fn write(state: &mut State, message: &str) {
    let seen = state.seen("c", "pat");
    let _ = step(
        state,
        Event::Write {
            message: message.into(),
            chat: "c".into(),
            with: "pat".into(),
            seen,
        },
    );
}

fn ready() -> State {
    let mut state = State::new("me".into(), "d1".into(), "s-d1".into());
    lists(&mut state, "me", vec![mine()]);
    lists(&mut state, "pat", vec![pats()]);
    records(
        &mut state,
        vec![record(1, "r1", RecordKind::On, "pat")],
        None,
    );
    assert_eq!(state.mode("c"), Mode::Encrypted);
    state
}

fn readable(gate: &Gate) -> bool {
    matches!(gate, Gate::Send(plan) if !plan.sealed())
}
