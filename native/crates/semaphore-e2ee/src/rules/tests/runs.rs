//! Random runs: three people, their devices, a server that loses, delays and forgets, and in half
//! of the runs one that lies and holds the keys of devices that were taken. A witness keeps its own
//! account of what happened and what was tapped, and every send is checked against it. At the end
//! every device uses the buttons of section 4 and has to come free.
//!
//! `E2EE_RUNS` seeds of each kind (10,000, as every pull request runs), from `E2EE_FIRST_SEED`
//! (1), for at most `E2EE_SECONDS` per kind. `E2EE_SEED` plays one seed and prints what happened. `E2EE_WRITE_RUNS=<dir>` writes one
//! device's life per seed, at most `E2EE_WRITE_EVENTS` (60) events, for the other implementations
//! (`E2EE_RUNS=20` made the ones in `tests/vectors/runs/`).

use super::*;
use crate::{Kind, Role};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const USERS: [&str; 3] = ["anna", "bob", "cara"];
const CHATS: [(&str, usize, usize); 2] = [("ab", 0, 1), ("ac", 0, 2)];
const STEPS: usize = 260;

/// Splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap()
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn pick<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len())].clone())
    }
}

#[derive(Clone)]
struct Signed {
    record: Record,
    chat: usize,
}

#[derive(Clone)]
struct Key {
    chat: usize,
    user: usize,
    device: String,
    heads: BTreeMap<String, Head>,
    record: Point,
    seals: BTreeSet<String>,
}

#[derive(Clone, Default)]
struct Server {
    lists: [BTreeMap<u64, List>; 3],
    records: [Vec<Signed>; 2],
    keys: BTreeMap<String, Key>,
    waiting: [BTreeSet<String>; 3],
    notes: BTreeMap<String, Note>,
}

/// What the witness knows of a waiting message: what was on the screen.
#[derive(Clone)]
struct Written {
    encrypted: bool,
    heads: Vec<(usize, Head)>,
    lines: [u64; 3],
}

#[derive(Default)]
struct Witness {
    /// This device was shown that the chat is encrypted, and no tap here answered it.
    encrypted: [bool; 2],
    /// "Turn off" was tapped, with this record the last one here.
    off_tapped: [Option<Option<Point>>; 2],
    pressed_on: [bool; 2],
    /// Lines that a person was started over, and news that says so.
    lines: [u64; 3],
    /// The first this device saw of a person had a made-up device in it.
    first: [bool; 3],
    written: BTreeMap<String, Written>,
    /// Devices the person removed here (and what those let in), with the generation.
    removed: BTreeMap<String, u64>,
    /// A newer head an honest device really named.
    named: [Option<Head>; 3],
    /// The server showed an older list than the one gone by, and no tap answered it.
    older: [bool; 3],
    /// The generation a tap on "Start over" began.
    starting: Option<u64>,
}

/// A screen as it was drawn, tapped on later.
#[derive(Clone)]
enum Screen {
    Send(String, Seen, Written),
    Readable(usize, Point),
    UseServer(usize, Option<Head>, Option<Head>, String),
}

struct Device {
    user: usize,
    state: State,
    alive: bool,
    witness: Witness,
    screens: Vec<Screen>,
}

/// One device's life, for the other implementations.
struct Recording {
    device: usize,
    cap: usize,
    start: Value,
    steps: Vec<Value>,
    state: Value,
}

struct World {
    rng: Rng,
    lie: bool,
    server: Server,
    backup: Option<Server>,
    past: Vec<Server>,
    devices: Vec<Device>,
    count: u64,
    now: u64,
    /// Everything ever signed, by hash, with the hash before it.
    records: BTreeMap<String, (Signed, Option<String>)>,
    /// The hash of what a device signed: chat, device, on, the record before.
    signed: BTreeMap<(usize, String, bool, Option<String>), String>,
    made_up: Vec<(usize, String, u64)>,
    stolen: Vec<(usize, String, u64)>,
    /// Devices let in with the keys of a taken one: that one may do so.
    let_in: HashSet<String>,
    /// Answers that are still on their way.
    late: Vec<(usize, Event)>,
    failed: Option<String>,
    sent: u64,
    log: Option<Vec<String>>,
    recording: Option<Recording>,
}

fn head_of(list: &List) -> Head {
    list.head()
}

fn point_of(signed: &Signed) -> Point {
    signed.record.point()
}

fn made_up(device: &str) -> bool {
    device.starts_with("evil")
}

fn other(state_user: usize, chat: usize) -> usize {
    let (_, a, b) = CHATS[chat];
    if state_user == a { b } else { a }
}

fn chats_of(user: usize) -> Vec<usize> {
    (0..CHATS.len())
        .filter(|&c| CHATS[c].1 == user || CHATS[c].2 == user)
        .collect()
}

fn members(chat: usize) -> [usize; 2] {
    [CHATS[chat].1, CHATS[chat].2]
}

fn chat_index(id: &str) -> usize {
    CHATS.iter().position(|c| c.0 == id).unwrap()
}

fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(all) => {
            out.push('{');
            let mut keys: Vec<_> = all.keys().collect();
            keys.sort();
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                canonical(&all[key], out);
            }
            out.push('}');
        }
        Value::Array(all) => {
            out.push('[');
            for (i, one) in all.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(one, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

pub(super) fn hash_of(state: &Value) -> String {
    let mut text = String::new();
    canonical(state, &mut text);
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl World {
    fn bad(&mut self, why: impl Into<String>) {
        let why = why.into();
        self.note_log(|| format!("BAD: {why}"));
        self.failed.get_or_insert(why);
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.count += 1;
        format!("{prefix}{}", self.count)
    }

    fn note_log(&mut self, line: impl FnOnce() -> String) {
        if let Some(log) = &mut self.log {
            log.push(line());
        }
    }

    fn state(&self, i: usize) -> &State {
        &self.devices[i].state
    }

    fn user_of(&self, i: usize) -> usize {
        self.devices[i].user
    }

    fn gone_by(&self, i: usize, user: usize) -> Option<&List> {
        self.state(i)
            .people
            .get(USERS[user])
            .and_then(|person| person.newest())
    }

    /// One step of a device's life, with its answer and the state after the save.
    fn recorded(&mut self, i: usize, step: impl FnOnce() -> Value, answer: Value) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        if recording.device != i || recording.steps.len() >= recording.cap {
            return;
        }
        let state = serde_json::to_value(&self.devices[i].state).unwrap();
        let mut step = step();
        step["answer"] = answer;
        step["sha"] = hash_of(&state).into();
        if (recording.steps.len() + 1).is_multiple_of(20) {
            step["state"] = state.clone();
        }
        recording.steps.push(step);
        recording.state = state;
    }

    fn save(&mut self, i: usize, state: State) {
        let mut state = state;
        state.saves = bump(state.saves);
        self.devices[i].state = state;
    }

    fn take_state(&mut self, i: usize) -> State {
        take(&mut self.devices[i].state)
    }

    /// What the records an answer carries show this device that is new to it.
    fn see_records(&mut self, i: usize, chat: usize, good: &[RecordFact], rest: bool) {
        let device = &mut self.devices[i];
        let held: &[Record] = device
            .state
            .chats
            .get(CHATS[chat].0)
            .map_or(&[], |chat| &chat.records);
        let witness = &mut device.witness;
        let fork = held.iter().zip(good).any(|(a, b)| a.hash != b.0.hash);
        let new_on = good
            .iter()
            .skip(held.len())
            .any(|r| r.0.kind == RecordKind::On);
        if fork || new_on || rest {
            witness.encrypted[chat] = true;
        }
        // The record a tap asks for follows the one that was the last here. It is signed the
        // same each time, so one that was shown before answers too.
        if !rest && let Some(after) = witness.off_tapped[chat].clone() {
            let me = &device.state.own;
            let at = after
                .as_ref()
                .map_or(0, |a| usize::try_from(a.number).unwrap());
            let answers = good.len() > at
                && after.is_none_or(|a| good[at - 1].0.hash == a.hash)
                && good[at].0.kind == RecordKind::Off
                && good[at].0.user == me.user
                && good[at].0.device == me.device
                && !good[at..].iter().any(|r| r.0.kind == RecordKind::On);
            if answers {
                witness.encrypted[chat] = false;
                witness.off_tapped[chat] = None;
            }
        }
    }

    /// Give an event to a device, and let the witness see what a person would.
    fn ev(&mut self, i: usize, event: Event) -> Answer {
        let me = self.user_of(i);
        let status = self.state(i).own.status;
        let restarts: Vec<(Id, u64)> = self
            .state(i)
            .people
            .iter()
            .map(|(user, person)| (user.clone(), person.restarts))
            .collect();
        let next_task = self.state(i).next_task;
        let lists_of = match &event {
            Event::Lists { user, lists, .. } => Some((
                USERS.iter().position(|u| u == user).unwrap(),
                lists.iter().map(|list| list.0.generation).max(),
            )),
            _ => None,
        };
        let before = lists_of.and_then(|(user, _)| self.gone_by(i, user).cloned());
        if let Event::Note(note) = &event
            && self.state(i).own.awaits_note
        {
            for (user, head, _) in &note.0.people {
                let u = USERS.iter().position(|name| name == user).unwrap();
                let newest = self.gone_by(i, u).cloned();
                if u != me
                    && newest
                        .is_some_and(|list| !list.contains(head) && !head.after(&head_of(&list)))
                {
                    let witness = &mut self.devices[i].witness;
                    witness.lines[u] += 1;
                    witness.named[u] = None;
                }
            }
        }
        if let Event::Records {
            chat, chain, rest, ..
        } = &event
        {
            self.see_records(i, chat_index(chat), chain, rest.is_some());
        }
        // Whether the first this device sees of a person has a made-up device in it.
        if let Event::Lists { user, lists, .. } = &event {
            let u = USERS.iter().position(|name| name == user).unwrap();
            let held = self.gone_by(i, u).is_some();
            if !held && !lists.is_empty() {
                self.devices[i].witness.first[u] = lists
                    .iter()
                    .any(|list| list.0.entries.iter().any(|e| made_up(&e.device)));
            }
        }
        let logged = self.log.is_some().then(|| format!("{event:?}"));
        let step = self
            .recording
            .as_ref()
            .is_some_and(|r| r.device == i && r.steps.len() < r.cap)
            .then(|| serde_json::to_value(&event).unwrap());
        let tap_start_over = matches!(event, Event::TapStartOver { .. });
        let used_server = match &event {
            Event::TapUseServerDevices { user, .. } => USERS.iter().position(|u| u == user),
            _ => None,
        };
        let state = self.take_state(i);
        let unsaved = state.apply(event);
        let answer = unsaved.value.clone();
        self.save(i, unsaved.state);
        if let Some(step) = step {
            let answer = serde_json::to_value(&answer).unwrap();
            self.recorded(i, || step, answer);
        }
        if let Some(event) = logged {
            let status = self.state(i).own.status;
            let tasks: Vec<_> = self
                .state(i)
                .todo
                .iter()
                .filter(|task| task.id >= next_task)
                .map(|task| format!("{:?}", task.action))
                .collect();
            let line = format!("d{i} {event} -> {answer:?} {status:?} {tasks:?}");
            self.note_log(|| line);
        }

        let device = &mut self.devices[i];
        let state = &device.state;
        let witness = &mut device.witness;
        for (user, before) in restarts {
            if state.people[&user].restarts != before {
                let u = USERS.iter().position(|name| *name == user).unwrap();
                witness.named[u] = None;
            }
        }
        let new: Vec<&Action> = state
            .todo
            .iter()
            .filter(|task| task.id >= next_task)
            .map(|task| &task.action)
            .collect();
        for action in &new {
            if let Action::Tell {
                what: Tell::StartedOver { user, .. },
            } = action
            {
                let u = USERS.iter().position(|name| name == user).unwrap();
                witness.lines[u] += 1;
                witness.named[u] = None;
            }
        }
        if status == Status::Listed && state.own.status == Status::Stopped {
            witness.lines[me] += 1;
        }
        if let Some(u) = used_server
            && answer != Answer::Stale
        {
            witness.older[u] = false;
            witness.named[u] = None;
        }
        if tap_start_over && let Some(generation) = state.own.starting {
            witness.starting = Some(generation);
        }
        let mine = state
            .people
            .get(USERS[me])
            .and_then(|person| person.newest());
        if let Some(generation) = witness.starting {
            if mine.is_some_and(|list| list.generation >= generation) {
                witness.starting = None;
            } else if state.own.status == Status::Listed {
                self.failed
                    .get_or_insert_with(|| "listed on the list that was started over".into());
            }
        }
        let Some((user, top)) = lists_of else {
            return answer;
        };
        let newest = state
            .people
            .get(USERS[user])
            .and_then(|person| person.newest());
        witness.older[user] = match (top, newest) {
            (None, Some(_)) => true,
            (Some(top), Some(newest)) => top < newest.generation,
            _ => false,
        };
        if user != me {
            return answer;
        }
        let Some(list) = mine else {
            return answer;
        };
        // What a device that was removed here let in is removed with it.
        if let Some(before) = &before {
            let active = before.active();
            let known: HashSet<&str> = before.entries.iter().map(|e| e.hash.as_str()).collect();
            let live = list.active();
            for entry in &list.entries {
                if entry.kind == Kind::Add
                    && !known.contains(entry.hash.as_str())
                    && witness.removed.contains_key(&entry.by)
                    && active.contains_key(entry.by.as_str())
                    && live.contains_key(entry.device.as_str())
                    && entry.device != state.own.device
                {
                    witness
                        .removed
                        .insert(entry.device.clone(), list.generation);
                }
            }
        }
        witness
            .removed
            .retain(|device, generation| list.names(device) && list.generation <= *generation);
        for action in new {
            if let Action::HandBackList { head, .. } = action {
                let back = state.people[USERS[me]]
                    .lists
                    .iter()
                    .find(|list| list.head() == *head);
                let on = |list: &List| list.active().contains_key(state.own.device.as_str());
                if !back.is_some_and(on) && !on(list) {
                    self.failed
                        .get_or_insert_with(|| "a list handed back by a device not on it".into());
                }
            }
        }
        answer
    }

    fn sign_in(&mut self, user: usize) {
        let device = self.fresh("d");
        let state = State::new(USERS[user].into(), device.clone(), format!("s-{device}"));
        let i = self.devices.len();
        if let Some(recording) = &mut self.recording
            && recording.device == i
        {
            recording.start =
                json!({"user": USERS[user], "device": device, "seal": format!("s-{device}")});
        }
        self.devices.push(Device {
            user,
            state,
            alive: true,
            witness: Witness::default(),
            screens: Vec::new(),
        });
        self.lists(i, user, false);
    }

    /// The server a request is answered from: now and then one of the past, if it lies.
    fn view(&mut self) -> Option<usize> {
        (!self.past.is_empty() && self.rng.chance(6)).then(|| self.rng.below(self.past.len()))
    }

    fn server_at(&self, view: Option<usize>) -> &Server {
        view.map_or(&self.server, |at| &self.past[at])
    }

    fn lists_event(&mut self, user: usize, faulty: bool) -> Event {
        let view = if faulty { self.view() } else { None };
        let mut lists: Vec<List> = self.server_at(view).lists[user].values().cloned().collect();
        if self.lie && faulty && self.rng.chance(45) {
            lists = self.forge(user, lists);
        }
        let clock = match self.rng.below(50) {
            0 => self.now - 3 * 86400,
            1 => self.now + 3 * 86400,
            _ => self.now,
        };
        Event::Lists {
            user: USERS[user].into(),
            lists: lists.into_iter().map(ListFact).collect(),
            now: self.now,
            clock: if faulty { clock } else { self.now },
        }
    }

    fn lists(&mut self, i: usize, user: usize, faulty: bool) {
        let event = self.lists_event(user, faulty);
        let _ = self.ev(i, event);
    }

    fn entry(&mut self, kind: Kind, device: &str, by: &str) -> Entry {
        Entry {
            hash: self.fresh("h"),
            kind,
            role: Role::App,
            device: device.into(),
            seal: format!("s-{device}"),
            by: by.into(),
        }
    }

    /// What a lying server makes of the lists it has.
    fn forge(&mut self, user: usize, mut lists: Vec<List>) -> Vec<List> {
        let kind = self.rng.below(6);
        if kind == 0 || lists.is_empty() {
            return Vec::new();
        }
        let at = self.rng.below(lists.len());
        match kind {
            1 => {
                let mut list = lists.swap_remove(at);
                let keep = 1 + self.rng.below(list.entries.len());
                list.entries.truncate(keep);
                return vec![list];
            }
            2 => return vec![lists.swap_remove(at)],
            _ => {}
        }
        let device = self.fresh("evil");
        let first = self.entry(Kind::First, &device, &device);
        match kind {
            3 => {
                let top = lists.iter().map(|l| l.generation).max().unwrap();
                let generation = top + 1 + self.rng.below(3) as u64;
                self.made_up.push((user, device, generation));
                lists.push(List {
                    generation,
                    entries: vec![first],
                });
            }
            4 => {
                // An older generation made up, for records only.
                let low = lists.iter().map(|l| l.generation).min().unwrap();
                let generation = low.saturating_sub(1).max(1);
                self.made_up.push((user, device, generation));
                lists.push(List {
                    generation,
                    entries: vec![first],
                });
            }
            _ => {
                // A taken device forks a list at a place where it was active.
                let taken: Vec<_> = self
                    .stolen
                    .iter()
                    .filter(|s| s.0 == user)
                    .cloned()
                    .collect();
                for (_, by, _) in taken {
                    let mut places = Vec::new();
                    for (l, list) in lists.iter().enumerate() {
                        for n in 1..=list.entries.len() {
                            if list.active_at(n as u64).contains_key(by.as_str()) {
                                places.push((l, n));
                            }
                        }
                    }
                    if let Some((l, n)) = self.rng.pick(&places) {
                        let add = self.entry(Kind::Add, &device, &by);
                        let mut fork = lists.remove(l);
                        fork.entries.truncate(n);
                        fork.entries.push(add);
                        self.made_up.push((user, device.clone(), fork.generation));
                        self.let_in.insert(device);
                        lists.push(fork);
                        lists.sort_by_key(|l| l.generation);
                        return lists;
                    }
                }
                self.made_up.push((user, device, 0));
            }
        }
        lists
    }

    /// The server takes an entry signed with the keys of a taken device.
    fn taken_lets_in(&mut self) {
        let Some((user, by, generation)) = self.rng.pick(&self.stolen) else {
            return;
        };
        let active = self.server.lists[user]
            .get(&generation)
            .is_some_and(|list| list.active().contains_key(by.as_str()));
        if !active {
            return;
        }
        let device = self.fresh("evil");
        let add = self.entry(Kind::Add, &device, &by);
        self.let_in.insert(device.clone());
        self.made_up.push((user, device, generation));
        self.server.lists[user]
            .get_mut(&generation)
            .unwrap()
            .entries
            .push(add);
    }

    /// The signed records that lead to this one.
    fn path(&self, hash: &str) -> Vec<Signed> {
        let mut out = Vec::new();
        let mut at = Some(hash.to_owned());
        while let Some(hash) = at {
            let (signed, before) = &self.records[&hash];
            out.push(signed.clone());
            at = before.clone();
        }
        out.reverse();
        out
    }

    fn records_event(&mut self, i: usize, chat: usize, faulty: bool) -> Event {
        let view = if faulty { self.view() } else { None };
        let mut chain = self.server_at(view).records[chat].clone();
        if self.lie && faulty && self.rng.chance(50) {
            let all: Vec<String> = self
                .records
                .iter()
                .filter(|(_, (signed, _))| signed.chat == chat)
                .map(|(hash, _)| hash.clone())
                .collect();
            match self.rng.below(4) {
                0 => {
                    let keep = self.rng.below(chain.len() + 1);
                    chain.truncate(keep);
                }
                1 if !all.is_empty() => {
                    let hash = self.rng.pick(&all).unwrap();
                    chain = self.path(&hash);
                }
                _ => {
                    let mut base = if !all.is_empty() && self.rng.chance(60) {
                        let hash = self.rng.pick(&all).unwrap();
                        self.path(&hash)
                    } else {
                        let keep = self.rng.below(chain.len() + 1);
                        chain[..keep].to_vec()
                    };
                    let who: Vec<_> = self
                        .made_up
                        .iter()
                        .chain(&self.stolen)
                        .filter(|w| members(chat).contains(&w.0))
                        .cloned()
                        .collect();
                    if let Some((user, device, generation)) = self.rng.pick(&who) {
                        let hash = self.fresh("r");
                        let kind = [
                            RecordKind::On,
                            RecordKind::Off,
                            RecordKind::Off,
                            RecordKind::Other,
                        ][self.rng.below(4)];
                        let signed = Signed {
                            chat,
                            record: Record {
                                number: base.len() as u64 + 1,
                                hash: hash.clone(),
                                kind,
                                user: USERS[user].into(),
                                device,
                                generation,
                                bytes: hash.clone(),
                            },
                        };
                        let before = base.last().map(|s| s.record.hash.clone());
                        self.records.insert(hash, (signed.clone(), before));
                        base.push(signed);
                        chain = base;
                    }
                }
            }
        }
        let state = &self.devices[i].state;
        let held: &[Record] = state
            .chats
            .get(CHATS[chat].0)
            .map_or(&[], |chat| &chat.records);
        let known: HashSet<&str> = held.iter().map(|r| r.hash.as_str()).collect();
        let mut good = Vec::new();
        let mut rest = None;
        for signed in chain {
            let record = signed.record;
            let user = USERS.iter().position(|u| *u == record.user).unwrap();
            let accepted = state
                .people
                .get(&record.user)
                .is_some_and(|p| p.lists.iter().any(|l| l.names(&record.device)));
            let ok = known.contains(record.hash.as_str())
                || accepted
                || self.server_at(view).lists[user]
                    .values()
                    .any(|l| l.names(&record.device))
                || (self.lie && made_up(&record.device) && self.rng.chance(80));
            if !ok {
                rest = Some(Rest::Unchecked);
                break;
            }
            good.push(record);
        }
        if self.lie && faulty && self.rng.chance(10) {
            rest = Some(Rest::Unchecked);
        }
        Event::Records {
            chat: CHATS[chat].0.into(),
            with: USERS[other(self.devices[i].user, chat)].into(),
            chain: good.into_iter().map(RecordFact).collect(),
            rest,
        }
    }

    fn records(&mut self, i: usize, chat: usize, faulty: bool) {
        let event = self.records_event(i, chat, faulty);
        let _ = self.ev(i, event);
    }

    fn header(&mut self, i: usize, chat: usize) {
        let view = self.view();
        let mut keys: Vec<Key> = self
            .server_at(view)
            .keys
            .values()
            .filter(|k| k.chat == chat)
            .cloned()
            .collect();
        if self.lie && self.rng.chance(30) && !self.stolen.is_empty() {
            let who: Vec<_> = self
                .stolen
                .iter()
                .filter(|s| members(chat).contains(&s.0))
                .cloned()
                .collect();
            if let Some((user, device, _)) = self.rng.pick(&who) {
                let mut heads = BTreeMap::new();
                for m in members(chat) {
                    let lists: Vec<List> = self.server.lists[m].values().cloned().collect();
                    let Some(list) = self.rng.pick(&lists) else {
                        return;
                    };
                    let n = 1 + self.rng.below(list.entries.len());
                    let head = if self.rng.chance(70) {
                        Head {
                            generation: list.generation,
                            number: n as u64,
                            hash: list.entries[n - 1].hash.clone(),
                        }
                    } else {
                        Head {
                            generation: list.generation + self.rng.below(2) as u64,
                            number: (n + self.rng.below(3)) as u64,
                            hash: self.fresh("h"),
                        }
                    };
                    heads.insert(USERS[m].to_owned(), head);
                }
                let all: Vec<Point> = self
                    .records
                    .values()
                    .filter(|(s, _)| s.chat == chat)
                    .map(|(s, _)| point_of(s))
                    .collect();
                let record = self.rng.pick(&all).unwrap_or_else(|| point(1, "x"));
                keys = vec![Key {
                    chat,
                    user,
                    device,
                    heads,
                    record,
                    seals: BTreeSet::new(),
                }];
            }
        }
        let Some(key) = self.rng.pick(&keys) else {
            return;
        };
        let writer = USERS[key.user];
        let own = key.heads[writer].clone();
        let honest = !self
            .stolen
            .iter()
            .chain(&self.made_up)
            .any(|w| w.1 == key.device);
        let device = &mut self.devices[i];
        let state = &device.state;
        let witness = &mut device.witness;
        if let Some(person) = state.people.get(writer) {
            let list = person.lists.iter().find(|l| l.contains(&own));
            let active =
                list.is_some_and(|l| l.active_at(own.number).contains_key(key.device.as_str()));
            if active
                && !state
                    .chats
                    .get(CHATS[chat].0)
                    .is_some_and(|c| c.holds(&key.record))
            {
                witness.encrypted[chat] = true;
            }
            if honest && let Some(newest) = person.newest() {
                if list.is_none()
                    && person.lists.iter().any(|l| l.names(&key.device))
                    && own.after(&newest.head())
                {
                    witness.named[key.user] = Some(own.clone());
                }
                if active {
                    for (user, head) in &key.heads {
                        let u = USERS.iter().position(|name| name == user).unwrap();
                        if let Some(q) = state.people.get(user)
                            && let Some(newest) = q.newest()
                            && head.after(&newest.head())
                            && !q.knows(head)
                            && witness.named[u].as_ref().is_none_or(|n| head.after(n))
                        {
                            witness.named[u] = Some(head.clone());
                        }
                    }
                }
            }
        }
        let fact = HeaderFact(facts::HeaderData {
            chat: CHATS[chat].0.into(),
            with: USERS[other(self.devices[i].user, chat)].into(),
            user: writer.into(),
            device: key.device.clone(),
            heads: key.heads.clone(),
            record: key.record.clone(),
            newest: self.rng.chance(50),
            at: self.now - self.rng.below(1000) as u64,
        });
        let _ = self.ev(i, Event::Header(fact));
    }

    fn top(&self, user: usize) -> Option<&List> {
        self.server.lists[user].values().next_back()
    }

    /// The server takes an add or a remove signed by this device, if it may.
    fn append(&mut self, i: usize, kind: Kind, device: &str) -> bool {
        let user = self.user_of(i);
        let me = self.state(i).own.device.clone();
        let Some(list) = self.top(user).cloned() else {
            return false;
        };
        let active = list.active();
        if active
            .get(me.as_str())
            .is_none_or(|e| e.seal != format!("s-{me}"))
        {
            return false;
        }
        let apps = active.values().filter(|e| e.role == Role::App).count();
        if kind == Kind::Add && (list.names(device) || apps >= 10)
            || kind == Kind::Remove && !active.contains_key(device)
        {
            return false;
        }
        let entry = self.entry(kind, device, &me);
        self.server.lists[user]
            .get_mut(&list.generation)
            .unwrap()
            .entries
            .push(entry);
        if kind == Kind::Remove {
            self.server.waiting[user].remove(device);
            self.server.notes.remove(device);
            for key in self.server.keys.values_mut() {
                key.seals.remove(device);
            }
        }
        true
    }

    /// Give an answer now, or let it take its time.
    fn answer(&mut self, i: usize, event: Event) {
        if self.rng.chance(6) {
            self.late.push((i, event));
        } else {
            if self.rng.chance(2) {
                self.late.push((i, event.clone()));
            }
            let _ = self.ev(i, event);
        }
    }

    /// The app does a task. `faulty` while the run lasts: requests and answers get lost.
    fn work(&mut self, i: usize, task: Task, faulty: bool) {
        if !self.devices[i].alive || !self.state(i).todo.contains(&task) {
            return;
        }
        // Lost before the server took it.
        if faulty && self.rng.chance(5) {
            return;
        }
        // The answer is lost, or the app dies after the server took it.
        let lost = faulty && self.rng.chance(5);
        let id = task.id;
        let user = self.user_of(i);
        let me = self.state(i).own.device.clone();
        let did = |world: &mut Self| {
            if !lost {
                if faulty {
                    world.answer(i, Event::Did { id });
                } else {
                    let _ = world.ev(i, Event::Did { id });
                }
            }
        };
        match task.action {
            Action::FetchLists { user: of } => {
                let of = USERS.iter().position(|u| *u == of).unwrap();
                let event = self.lists_event(of, faulty);
                if faulty {
                    self.answer(i, event);
                } else {
                    let _ = self.ev(i, event);
                }
            }
            Action::FetchRecords { chat } => {
                let event = self.records_event(i, chat_index(&chat), faulty);
                if faulty {
                    self.answer(i, event);
                } else {
                    let _ = self.ev(i, event);
                }
            }
            Action::Register { .. } => {
                self.server.waiting[user].insert(me);
                did(self);
            }
            Action::StartList { generation, proof } => {
                let lists = &self.server.lists[user];
                if lists.is_empty() || proof && lists.keys().all(|g| generation > *g) {
                    let mut entry = self.entry(Kind::First, &me, &me);
                    entry.seal = self.state(i).own.seal.clone();
                    self.server.lists[user].insert(
                        generation,
                        List {
                            generation,
                            entries: vec![entry],
                        },
                    );
                }
                did(self);
                if !lost {
                    self.lists(i, user, false);
                }
            }
            Action::NewKeys { .. } => {
                self.server.waiting[user].remove(&me);
                let device = self.fresh("d");
                let seal = format!("s-{device}");
                self.devices[i].witness.off_tapped = [None, None];
                let _ = self.ev(i, Event::Keys { device, seal });
            }
            Action::DeleteKeys => did(self),
            Action::DeleteState => self.devices[i].alive = false,
            Action::RemoveSelf => {
                self.append(i, Kind::Remove, &me);
                did(self);
            }
            Action::EndSession { device } => {
                self.server.waiting[user].remove(&device);
                did(self);
            }
            Action::FetchNote => {
                let Some(note) = self.server.notes.get(&me).cloned() else {
                    did(self);
                    return;
                };
                let device = &mut self.devices[i];
                let (state, witness) = (&device.state, &mut device.witness);
                for (chat, _, record) in &note.chats {
                    if !state.chats.get(chat).is_some_and(|c| c.holds(record)) {
                        witness.encrypted[chat_index(chat)] = true;
                    }
                }
                for (of, head, _) in &note.people {
                    let u = USERS.iter().position(|name| name == of).unwrap();
                    let held = state.people.get(of).and_then(|p| p.newest());
                    witness.first[u] &= held.is_some_and(|l| l.contains(head));
                }
                let _ = self.ev(i, Event::Note(NoteFact(note)));
            }
            Action::AddEntry { device } => {
                // The server refuses a device too many; another of mine added first.
                let full = self.top(user).is_some_and(|list| {
                    let active = list.active();
                    active.values().filter(|e| e.role == Role::App).count() >= 10
                });
                let why = if !self.server.waiting[user].contains(&device) {
                    Some("gone")
                } else {
                    full.then_some("full")
                };
                if let Some(why) = why {
                    let _ = self.ev(
                        i,
                        Event::Failed {
                            id,
                            why: why.into(),
                        },
                    );
                } else {
                    if self.append(i, Kind::Add, &device) {
                        self.server.waiting[user].remove(&device);
                    }
                    if !lost {
                        self.lists(i, user, false);
                    }
                }
            }
            Action::RemoveEntry { device } => {
                self.append(i, Kind::Remove, &device);
                if !lost {
                    self.lists(i, user, false);
                }
            }
            Action::WriteNote { device } => {
                let note = self.state(i).note();
                self.server.notes.entry(device).or_insert(note);
                did(self);
            }
            Action::SealHistory { device } => {
                let state = &self.devices[i].state;
                let mut sealed = false;
                for key in self.server.keys.values_mut() {
                    if key.seals.contains(&me)
                        && state.may_hand_over(&key.heads[USERS[user]], &device)
                    {
                        sealed = true;
                        key.seals.insert(device.clone());
                    }
                }
                if sealed && self.devices[i].witness.removed.contains_key(&device) {
                    self.bad("history sealed to a removed device");
                }
                did(self);
            }
            Action::HandBackEntries { user: of, head, .. } => {
                let u = USERS.iter().position(|name| *name == of).unwrap();
                let list = self.devices[i].state.people[&of]
                    .lists
                    .iter()
                    .find(|l| l.head() == head)
                    .cloned();
                if let Some(list) = list
                    && let Some(theirs) = self.server.lists[u].get(&head.generation)
                    && list.contains(&theirs.head())
                {
                    self.server.lists[u].insert(list.generation, list);
                }
                did(self);
            }
            Action::HandBackList { head, .. } => {
                let list = self.devices[i].state.people[USERS[user]]
                    .lists
                    .iter()
                    .find(|l| l.head() == head)
                    .cloned();
                if let Some(list) = list {
                    self.server.lists[user]
                        .entry(list.generation)
                        .or_insert(list);
                }
                did(self);
            }
            Action::HandBackRecords { chat, .. } => {
                let at = chat_index(&chat);
                let held = self.devices[i].state.chats[&chat].records.clone();
                let there = &self.server.records[at];
                let mut refused = false;
                if held.len() > there.len()
                    && there
                        .iter()
                        .zip(&held)
                        .all(|(a, b)| a.record.hash == b.hash)
                {
                    let start = there.len();
                    for record in held.into_iter().skip(start) {
                        let u = USERS.iter().position(|name| *name == record.user).unwrap();
                        if !self.server.lists[u]
                            .values()
                            .any(|l| l.names(&record.device))
                        {
                            refused = true;
                            break;
                        }
                        self.server.records[at].push(Signed { record, chat: at });
                    }
                }
                if lost {
                    return;
                }
                if refused {
                    self.records(i, at, false);
                    let task = self.state(i).todo.iter().find(|t| {
                        matches!(&t.action, Action::HandBackRecords { chat: c, .. } if *c == chat)
                    });
                    if let Some(id) = task.map(|t| t.id) {
                        let why = "signer_unknown".into();
                        let _ = self.ev(i, Event::Failed { id, why });
                    }
                } else {
                    did(self);
                }
            }
            Action::SignRecord { chat, on, after } => {
                let at = chat_index(&chat);
                let list = self.top(user);
                let generation = list.map(|l| l.generation);
                let active = list.is_some_and(|l| l.active().contains_key(me.as_str()));
                let newest = self.server.records[at].last().map(point_of);
                let takes = (!self.lie || self.rng.chance(70)) && newest == after && active;
                let generation = if takes {
                    generation
                } else {
                    // A lying server keeps what was signed and says nothing.
                    self.lie
                        .then(|| self.gone_by(i, user).map(|l| l.generation))
                        .flatten()
                };
                if let Some(generation) = generation {
                    // A signature over the same record is the same bytes.
                    let before = after.as_ref().map(|a| a.hash.clone());
                    let what = (at, me.clone(), on, before.clone());
                    let hash = match self.signed.get(&what) {
                        Some(hash) => hash.clone(),
                        None => {
                            let hash = self.fresh("r");
                            self.signed.insert(what, hash.clone());
                            hash
                        }
                    };
                    let number = if takes {
                        self.server.records[at].len() as u64 + 1
                    } else {
                        after.as_ref().map_or(0, |a| a.number) + 1
                    };
                    let signed = Signed {
                        chat: at,
                        record: Record {
                            number,
                            hash: hash.clone(),
                            kind: if on { RecordKind::On } else { RecordKind::Off },
                            user: USERS[user].into(),
                            device: me,
                            generation,
                            bytes: hash.clone(),
                        },
                    };
                    self.records.insert(hash, (signed.clone(), before));
                    if takes {
                        self.server.records[at].push(signed);
                    }
                }
                if !lost {
                    self.records(i, at, false);
                }
            }
            Action::Tell { .. } | Action::DeleteOwnSeal { .. } => did(self),
        }
    }

    fn drain(&mut self) {
        for _ in 0..60 {
            let tasks: Vec<(usize, Task)> = self
                .devices
                .iter()
                .enumerate()
                .filter(|(_, d)| d.alive)
                .flat_map(|(i, d)| d.state.todo.iter().map(move |t| (i, t.clone())))
                .collect();
            if tasks.is_empty() {
                return;
            }
            for (i, task) in tasks {
                self.work(i, task, false);
            }
        }
    }

    fn written_now(&self, i: usize, chat: usize, encrypted: bool) -> Written {
        Written {
            encrypted,
            heads: members(chat)
                .into_iter()
                .filter_map(|u| Some((u, self.gone_by(i, u)?.head())))
                .collect(),
            lines: self.devices[i].witness.lines,
        }
    }

    fn write(&mut self, i: usize, chat: usize) -> String {
        let message = self.fresh("m");
        let user = self.user_of(i);
        let with = other(user, chat);
        let turning_on = self
            .state(i)
            .chats
            .get(CHATS[chat].0)
            .and_then(|c| c.turning.as_ref())
            .is_some_and(|t| t.on);
        let encrypted = self.devices[i].witness.encrypted[chat] || turning_on;
        let written = self.written_now(i, chat, encrypted);
        self.devices[i]
            .witness
            .written
            .insert(message.clone(), written);
        let seen = self.state(i).seen(CHATS[chat].0, USERS[with]);
        let _ = self.ev(
            i,
            Event::Write {
                message: message.clone(),
                chat: CHATS[chat].0.into(),
                with: USERS[with].into(),
                seen,
            },
        );
        message
    }

    /// What the witness holds against a message that goes out now.
    fn check_readable(&mut self, i: usize, message: &str, chat: usize) {
        let witness = &self.devices[i].witness;
        let written = &witness.written[message];
        if witness.encrypted[chat] {
            self.bad("sent readable in a chat shown encrypted");
        } else if written.encrypted {
            self.bad("sent readable, written as encrypted");
        } else if witness.pressed_on[chat]
            && self.state(i).chats[CHATS[chat].0]
                .turning
                .as_ref()
                .is_some_and(|t| t.on)
        {
            self.bad("sent readable while turning on");
        }
    }

    fn check_sealed(&mut self, i: usize, message: &str, chat: usize) {
        let user = self.user_of(i);
        let witness = &self.devices[i].witness;
        let written = witness.written[message].clone();
        let mut why = None;
        for (u, head) in &written.heads {
            if !self.gone_by(i, *u).is_some_and(|l| l.contains(head)) {
                why = Some(format!(
                    "sent to a list started over since, of {}",
                    USERS[*u]
                ));
            }
        }
        for u in members(chat) {
            if written.lines[u] != witness.lines[u] {
                why = Some(format!("sent past news of {} without Send", USERS[u]));
            }
            if witness.older[u] {
                why = Some("sealed while the server had an older list".into());
            }
            let Some(list) = self.gone_by(i, u) else {
                continue;
            };
            if witness.named[u]
                .as_ref()
                .is_some_and(|h| h.after(&list.head()))
            {
                why = Some("sealed though a newer list was named".into());
            }
            for device in list.active().into_keys() {
                if witness.removed.contains_key(device) {
                    why = Some("sealed to a device the person removed".into());
                }
                if made_up(device)
                    && !self.let_in.contains(device)
                    && !witness.first[u]
                    && written.lines[u] == 0
                {
                    why = Some(format!("sealed to a made-up device without a line, {user}"));
                }
            }
        }
        if let Some(why) = why {
            self.bad(why);
        }
    }

    /// Send as an app does: the gate, the key if a new one is needed, the release, the post.
    /// Gives the gate's answer.
    fn send(&mut self, i: usize, message: &str, faulty: bool) -> Option<Blocked> {
        let now = self.now;
        let state = self.take_state(i);
        let unsaved = state.outgoing(message, now);
        let answer = self
            .recording
            .as_ref()
            .is_some_and(|r| r.device == i && r.steps.len() < r.cap)
            .then(|| super::cases::gate(&unsaved.value));
        let gate = unsaved.value;
        self.save(i, unsaved.state);
        if let Some(answer) = answer {
            let step = json!({"type": "outgoing", "message": message, "now": now});
            self.recorded(i, || step, answer);
        }
        self.note_log(|| format!("d{i} gate {message} {gate:?}"));
        let plan = match gate {
            Gate::Blocked(blocked) => return Some(blocked),
            Gate::Send(plan) => plan,
        };
        let user = self.user_of(i);
        let chat = chat_index(&self.state(i).outbox[message].chat);
        let me = self.state(i).own.device.clone();
        let mut key = None;
        if plan.sealed() && plan.key().is_none() {
            let name = self.fresh("k");
            let state = self.take_state(i);
            let unsaved = state.key_made(&plan, name.clone());
            self.save(i, unsaved.state);
            let step = json!({"type": "key_made", "message": message, "now": now, "key": name});
            self.recorded(i, || step, Value::Null);
            key = Some(name);
        }
        // Something else happens before the post.
        if faulty && self.rng.chance(8) {
            match self.rng.below(3) {
                0 => self.header(i, chat),
                1 => self.records(i, chat, true),
                _ => self.lists(i, other(user, chat), true),
            }
        }
        let record = plan.record().cloned();
        let heads = plan.heads().cloned();
        let seal_to = plan.seal_to().to_vec();
        let Ok(release) = self.state(i).release(plan, now) else {
            return None;
        };
        let lying = self.lie;
        let server_newest = self.server.records[chat].last().map(point_of);
        if release.key().is_none() {
            self.check_readable(i, message, chat);
            let on = self.server.records[chat]
                .iter()
                .rev()
                .find(|s| s.record.kind != RecordKind::Other)
                .is_some_and(|s| s.record.kind == RecordKind::On);
            if !lying && on {
                let _ = self.ev(
                    i,
                    Event::Refused {
                        message: message.into(),
                        why: Refusal::Encrypted,
                    },
                );
                return None;
            }
        } else {
            self.check_sealed(i, message, chat);
            let used = release.key().map(str::to_owned);
            let (record, heads) = match (&record, &heads) {
                (Some(r), Some(h)) => (r.clone(), h.clone()),
                _ => return None,
            };
            let current = server_newest == Some(record.clone())
                && heads.iter().all(|(u, head)| {
                    let u = USERS.iter().position(|name| name == u).unwrap();
                    self.top(u).is_some_and(|l| l.head() == *head)
                })
                && self
                    .top(user)
                    .is_some_and(|l| l.active().contains_key(me.as_str()));
            let gone = key.is_none()
                && !used
                    .as_ref()
                    .is_some_and(|k| self.server.keys.contains_key(k));
            if !lying && (!current || gone) {
                let _ = self.ev(
                    i,
                    Event::Refused {
                        message: message.into(),
                        why: Refusal::Stale,
                    },
                );
                return None;
            }
            if let Some(name) = key {
                let seals = seal_to.into_iter().map(|(_, device)| device).collect();
                self.server.keys.insert(
                    name,
                    Key {
                        chat,
                        user,
                        device: me,
                        heads,
                        record,
                        seals,
                    },
                );
            }
        }
        self.sent += 1;
        let _ = self.ev(
            i,
            Event::Done {
                message: message.into(),
            },
        );
        None
    }

    fn tap_send(&mut self, i: usize, message: &str, seen: Seen, written: Written) {
        if !self.state(i).outbox.contains_key(message) {
            return;
        }
        if let Some(held) = self.devices[i].witness.written.get_mut(message) {
            held.heads = written.heads;
            held.lines = written.lines;
        }
        let _ = self.ev(
            i,
            Event::TapSend {
                message: message.into(),
                seen,
            },
        );
    }

    fn use_server(
        &mut self,
        i: usize,
        user: usize,
        claimed: Option<Head>,
        offered: Option<Head>,
        message: &str,
    ) {
        let answer = self.ev(
            i,
            Event::TapUseServerDevices {
                user: USERS[user].into(),
                claimed,
                offered,
                message: Some(message.into()),
            },
        );
        if answer == Answer::Stale {
            return;
        }
        let head = self.gone_by(i, user).map(head_of);
        let witness = &mut self.devices[i].witness;
        let line = witness.lines[user];
        if let Some(written) = witness.written.get_mut(message) {
            written.lines[user] = line;
            written.heads.retain(|(u, _)| *u != user);
            written.heads.extend(head.map(|h| (user, h)));
        }
    }

    fn turn(&mut self, i: usize, chat: usize, on: bool) {
        let with = other(self.user_of(i), chat);
        let _ = self.ev(
            i,
            Event::TapTurn {
                chat: CHATS[chat].0.into(),
                with: USERS[with].into(),
                on,
            },
        );
    }

    /// The tap "Write without encryption" on the question about `record`.
    fn tap_readable(&mut self, i: usize, chat: usize, record: Point) {
        let with = other(self.user_of(i), chat);
        let answers = self.state(i).chats.get(CHATS[chat].0).is_some_and(|c| {
            c.records.last().map(Record::point) == Some(record.clone())
                && c.named.is_none()
                && c.rest.is_none()
        });
        if answers {
            self.devices[i].witness.encrypted[chat] = false;
        }
        let _ = self.ev(
            i,
            Event::TapWriteReadable {
                chat: CHATS[chat].0.into(),
                with: USERS[with].into(),
                record,
            },
        );
    }

    /// The way out shown for this reason.
    fn button(&mut self, i: usize, message: &str, blocked: &Option<Blocked>) {
        let Some(draft) = self.state(i).outbox.get(message) else {
            return;
        };
        let chat = chat_index(&draft.chat);
        let with = other(self.user_of(i), chat);
        match blocked {
            Some(Blocked::StartedOver { .. }) => {
                let seen = self.state(i).seen(CHATS[chat].0, USERS[with]);
                let written = self.written_now(i, chat, false);
                self.tap_send(i, message, seen, written);
            }
            Some(Blocked::Checking { user } | Blocked::ServerLost { user }) => {
                let u = USERS.iter().position(|name| name == user).unwrap();
                let person = self.state(i).people.get(user);
                let claimed = person.and_then(|p| p.claimed.clone());
                let offered = person.and_then(|p| p.offered.as_ref().map(head_of));
                self.use_server(i, u, claimed, offered, message);
            }
            Some(Blocked::NoRecord) => {
                self.turn(i, chat, true);
                self.devices[i].witness.pressed_on[chat] = true;
            }
            None | Some(Blocked::CouldNotSend) => {
                let _ = self.ev(
                    i,
                    Event::TapRetry {
                        message: message.into(),
                    },
                );
            }
            _ => {}
        }
    }

    /// My devices that wait are asked about, and get a yes.
    fn knock(&mut self, i: usize, percent: u64) {
        let user = self.user_of(i);
        if self.state(i).own.status != Status::Listed {
            return;
        }
        let waiting: Vec<String> = self.server.waiting[user].iter().cloned().collect();
        for device in waiting {
            if !self.rng.chance(percent) {
                continue;
            }
            let Some(identity) = self
                .gone_by(i, user)
                .and_then(|l| l.entries.first().map(|e| e.hash.clone()))
            else {
                return;
            };
            let consent_for = ConsentFact(facts::Consent {
                device: device.clone(),
                identity,
            });
            let history = self.rng.chance(60);
            let answer = self.ev(
                i,
                Event::TapYes {
                    device,
                    consent_for,
                    history,
                },
            );
            match answer {
                // The button beside the question.
                Answer::Doubt if percent == 100 => {
                    let claimed = self.state(i).people[USERS[user]].claimed.clone();
                    let _ = self.ev(
                        i,
                        Event::TapUseServerDevices {
                            user: USERS[user].into(),
                            claimed,
                            offered: None,
                            message: None,
                        },
                    );
                }
                Answer::PickDeviceToRemove => {
                    let me = self.state(i).own.device.clone();
                    let gone = self.gone_by(i, user).and_then(|l| {
                        l.active()
                            .into_keys()
                            .find(|d| {
                                *d != me
                                    && !self
                                        .devices
                                        .iter()
                                        .any(|e| e.alive && e.state.own.device == **d)
                            })
                            .map(str::to_owned)
                    });
                    if let Some(gone) = gone {
                        self.remove(i, gone);
                    }
                }
                _ => {}
            }
        }
    }

    /// The tap "Remove". Whether it was taken.
    fn remove(&mut self, i: usize, device: String) -> bool {
        let user = self.user_of(i);
        let state = self.state(i);
        let taken = state.own.status == Status::Listed
            && !state.own.unreadable
            && device != state.own.device
            && self
                .gone_by(i, user)
                .is_some_and(|l| l.active().contains_key(device.as_str()));
        let generation = self.gone_by(i, user).map(|l| l.generation);
        let _ = self.ev(
            i,
            Event::TapRemove {
                device: device.clone(),
            },
        );
        if taken && let Some(generation) = generation {
            self.devices[i].witness.removed.insert(device, generation);
        }
        taken
    }

    /// Draw a screen to tap on later.
    fn draw(&mut self, i: usize) {
        let user = self.user_of(i);
        let state = self.state(i);
        let mut screens = Vec::new();
        for (message, draft) in &state.outbox {
            let chat = chat_index(&draft.chat);
            let seen = state.seen(&draft.chat, USERS[other(user, chat)]);
            let written = self.written_now(i, chat, false);
            screens.push(Screen::Send(message.clone(), seen, written));
            for (name, person) in &state.people {
                let u = USERS.iter().position(|u| u == name).unwrap();
                // The button is only beside a message that waits for this person.
                if members(chat).contains(&u)
                    && (person.claimed.is_some() || person.offered.is_some())
                {
                    screens.push(Screen::UseServer(
                        u,
                        person.claimed.clone(),
                        person.offered.as_ref().map(head_of),
                        message.clone(),
                    ));
                }
            }
        }
        for (id, chat) in &state.chats {
            if matches!(state.mode_of(chat), Mode::Asked { .. })
                && let Some(last) = chat.records.last()
            {
                screens.push(Screen::Readable(chat_index(id), last.point()));
            }
        }
        if let Some(screen) = self.rng.pick(&screens) {
            let held = &mut self.devices[i].screens;
            held.push(screen);
            if held.len() > 6 {
                held.remove(0);
            }
        }
    }

    fn tap_screen(&mut self, i: usize) {
        if self.devices[i].screens.is_empty() {
            return;
        }
        let at = self.rng.below(self.devices[i].screens.len());
        match self.devices[i].screens[at].clone() {
            Screen::Send(message, seen, written) => self.tap_send(i, &message, seen, written),
            Screen::Readable(chat, record) => self.tap_readable(i, chat, record),
            Screen::UseServer(user, claimed, offered, message) => {
                self.use_server(i, user, claimed, offered, &message);
            }
        }
    }

    /// A device that was just let in meets the lying server before its note: the real list of a
    /// friend, then a made-up newer one, then a message.
    fn early_lie(&mut self, i: usize) {
        let user = self.user_of(i);
        let chat = self.rng.pick(&chats_of(user)).unwrap();
        let friend = other(user, chat);
        self.lists(i, friend, false);
        let mut lists: Vec<List> = self.server.lists[friend].values().cloned().collect();
        let Some(top) = lists.last().map(|l| l.generation) else {
            return;
        };
        let device = self.fresh("evil");
        let first = self.entry(Kind::First, &device, &device);
        let generation = top + 1;
        self.made_up.push((friend, device, generation));
        lists.push(List {
            generation,
            entries: vec![first],
        });
        let _ = self.ev(
            i,
            Event::Lists {
                user: USERS[friend].into(),
                lists: lists.into_iter().map(ListFact).collect(),
                now: self.now,
                clock: self.now,
            },
        );
        self.write(i, chat);
    }

    fn step(&mut self) {
        self.now += 1 + self.rng.below(400) as u64;
        if self.rng.chance(1) {
            self.now += 40 * 86400;
        }
        let alive: Vec<usize> = (0..self.devices.len())
            .filter(|&i| self.devices[i].alive)
            .collect();
        let Some(i) = self.rng.pick(&alive) else {
            let user = self.rng.below(3);
            self.sign_in(user);
            return;
        };
        let user = self.user_of(i);
        let chat = self.rng.pick(&chats_of(user)).unwrap();
        let drafts: Vec<String> = self.state(i).outbox.keys().cloned().collect();
        match self.rng.below(112) {
            0..10 => {
                self.write(i, chat);
            }
            10..19 => {
                if let Some(m) = self.rng.pick(&drafts) {
                    self.send(i, &m, true);
                }
            }
            19..21 => {
                if let Some(m) = self.rng.pick(&drafts) {
                    let blocked = self.send(i, &m, true);
                    if blocked.is_some() {
                        self.button(i, &m, &blocked);
                    }
                }
            }
            21..24 => {
                self.turn(i, chat, true);
                let listed = self.state(i).own.status == Status::Listed;
                let witness = &mut self.devices[i].witness;
                if listed {
                    witness.off_tapped[chat] = None;
                }
                witness.pressed_on[chat] = true;
            }
            24..26 => {
                let state = self.state(i);
                if state.own.status == Status::Listed
                    && state.mode(CHATS[chat].0) == Mode::Encrypted
                {
                    let last = state
                        .chats
                        .get(CHATS[chat].0)
                        .and_then(|c| c.records.last())
                        .map(Record::point);
                    self.devices[i].witness.off_tapped[chat] = Some(last);
                }
                self.turn(i, chat, false);
            }
            26 => {
                let with = other(user, chat);
                let _ = self.ev(
                    i,
                    Event::TapCancelTurn {
                        chat: CHATS[chat].0.into(),
                        with: USERS[with].into(),
                    },
                );
                self.devices[i].witness.off_tapped[chat] = None;
            }
            27..30 => self.question(i, chat),
            30..32 => self.tap_remove_one(i),
            32 => {
                let answer = self.ev(i, Event::TapSignOut);
                if answer == Answer::LastDevice && self.rng.chance(30) {
                    let _ = self.ev(i, Event::TapSignOutDelete);
                }
            }
            33 => {
                if self.rng.chance(50) {
                    let _ = self.ev(
                        i,
                        Event::TapStartOver {
                            proven: true,
                            sealed: true,
                            now: self.now,
                            clock: self.now,
                        },
                    );
                }
            }
            34 => {
                let _ = self.ev(i, Event::TapThatWasMe);
            }
            35 => {
                let devices: Vec<String> = self
                    .gone_by(i, user)
                    .map(|l| l.active().into_keys().map(str::to_owned).collect())
                    .unwrap_or_default();
                if self.state(i).own.status == Status::Listed
                    && let Some(device) = self.rng.pick(&devices)
                {
                    let _ = self.ev(i, Event::TapSendHistory { device });
                }
            }
            36..48 => {
                let of = if self.rng.chance(50) {
                    user
                } else {
                    self.rng.below(3)
                };
                let event = self.lists_event(of, true);
                self.answer(i, event);
            }
            48..56 => {
                let event = self.records_event(i, chat, true);
                self.answer(i, event);
            }
            56..62 => self.header(i, chat),
            62..67 => self.knock(i, 85),
            67..92 => {
                let tasks = self.state(i).todo.clone();
                if let Some(task) = self.rng.pick(&tasks)
                    && self.rng.chance(90)
                {
                    self.work(i, task, true);
                }
            }
            92..96 => {
                let mine = self
                    .devices
                    .iter()
                    .filter(|d| d.user == user && d.alive)
                    .count();
                if mine < 4 {
                    self.sign_in(user);
                }
            }
            96 => self.backup = Some(self.server.clone()),
            97 => {
                if let Some(backup) = &self.backup
                    && self.rng.chance(50)
                {
                    self.server = backup.clone();
                    self.past.clear();
                    self.note_log(|| "RESTORED".into());
                }
            }
            98 => {
                if self.lie {
                    self.past.push(self.server.clone());
                    if self.past.len() > 5 {
                        self.past.remove(0);
                    }
                }
            }
            99..102 => self.draw(i),
            102..105 => self.tap_screen(i),
            105..107 => {
                if !self.late.is_empty() {
                    let at = self.rng.below(self.late.len());
                    let (of, event) = self.late.remove(at);
                    if self.devices[of].alive {
                        let _ = self.ev(of, event);
                    }
                }
            }
            107..109 => self.crash(i),
            109..111 => {
                if self.lie {
                    self.taken_lets_in();
                }
            }
            _ => {
                if self.lie && self.state(i).own.awaits_note {
                    self.early_lie(i);
                }
            }
        }
    }

    /// The app dies and loads what it saved; what was on its way is gone.
    fn crash(&mut self, i: usize) {
        let text = serde_json::to_string(self.state(i)).unwrap();
        match State::load(&text) {
            Ok(state) => {
                if state != self.devices[i].state {
                    self.bad("what was saved loads as another state");
                }
                self.devices[i].state = state;
            }
            Err(error) => self.bad(format!("what was saved does not load: {error}")),
        }
        self.late.retain(|(of, _)| *of != i);
        self.devices[i].screens.clear();
    }

    /// The question about an "off", answered after whatever else came in.
    fn question(&mut self, i: usize, chat: usize) {
        let user = self.user_of(i);
        let state = self.state(i);
        let Some(held) = state.chats.get(CHATS[chat].0) else {
            return;
        };
        if !matches!(state.mode_of(held), Mode::Asked { .. }) {
            return;
        }
        let last = held
            .records
            .iter()
            .rev()
            .find(|r| r.kind == RecordKind::On || state.counts(r))
            .unwrap();
        let witness = &self.devices[i].witness;
        let own = last.user == USERS[user];
        let why = if own
            && made_up(&last.device)
            && !self.let_in.contains(&last.device)
            && !witness.first[user]
            && witness.lines[user] == 0
        {
            Some("asked about an off of a made-up own device")
        } else if own && state.own.status == Status::Stopped {
            Some("asked about an own off while stopped")
        } else {
            None
        };
        let record = held.records.last().unwrap().point();
        if let Some(why) = why {
            self.bad(why);
        }
        if self.rng.chance(30) {
            self.records(i, chat, true);
        }
        if self.rng.chance(30) {
            self.header(i, chat);
        }
        self.tap_readable(i, chat, record);
    }

    fn tap_remove_one(&mut self, i: usize) {
        let user = self.user_of(i);
        if self.state(i).own.status != Status::Listed {
            return;
        }
        let me = self.state(i).own.device.clone();
        let others: Vec<String> = self
            .gone_by(i, user)
            .map(|l| {
                l.active()
                    .into_keys()
                    .filter(|d| *d != me)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(device) = self.rng.pick(&others) {
            let generation = self.gone_by(i, user).map_or(0, |l| l.generation);
            // Some of the removed devices were taken, their keys with them.
            if self.remove(i, device.clone()) && self.rng.chance(40) && self.lie {
                self.stolen.push((user, device, generation));
            }
        }
    }

    /// Everything is fetched and done, `n` times over, by every device.
    fn settle(&mut self, n: usize) {
        for _ in 0..n {
            for i in 0..self.devices.len() {
                if !self.devices[i].alive {
                    continue;
                }
                for u in 0..USERS.len() {
                    self.lists(i, u, false);
                }
                for chat in chats_of(self.user_of(i)) {
                    self.records(i, chat, false);
                }
                if self.state(i).own.status == Status::Stopped {
                    let _ = self.ev(i, Event::TapThatWasMe);
                }
                self.knock(i, 100);
                // In the order given.
                for _ in 0..3 {
                    for task in self.state(i).todo.clone() {
                        self.work(i, task, false);
                    }
                }
            }
        }
    }

    /// Whether a live device of this person is listed, on what the server has.
    fn has_listed(&self, user: usize, but: Option<usize>) -> bool {
        self.devices.iter().enumerate().any(|(i, d)| {
            Some(i) != but
                && d.alive
                && d.user == user
                && d.state.own.status == Status::Listed
                && self
                    .top(user)
                    .is_some_and(|l| l.active().contains_key(d.state.own.device.as_str()))
        })
    }

    /// The honest end: every device uses the buttons of section 4, at most 7 taps.
    fn finish(&mut self, ends: &mut BTreeMap<String, u64>) {
        self.lie = false;
        self.past.clear();
        self.late.clear();
        self.settle(7);
        for i in 0..self.devices.len() {
            if !self.devices[i].alive || self.failed.is_some() {
                continue;
            }
            let user = self.user_of(i);
            let status = self.state(i).own.status;
            if status != Status::Listed {
                let helper = self.has_listed(user, Some(i));
                *ends
                    .entry(format!(
                        "not listed: {status:?}, beside a listed device: {helper}"
                    ))
                    .or_default() += 1;
                if helper {
                    self.bad(format!("{status:?} for ever beside a listed device"));
                }
                continue;
            }
            for chat in chats_of(user) {
                let mut messages: Vec<String> = self
                    .state(i)
                    .outbox
                    .iter()
                    .filter(|(_, d)| d.chat == CHATS[chat].0)
                    .map(|(m, _)| m.clone())
                    .take(2)
                    .collect();
                messages.push(self.write(i, chat));
                for m in messages {
                    let mut blocked = None;
                    for _ in 0..7 {
                        let state = self.state(i);
                        if !state.outbox.contains_key(&m)
                            || !self.devices[i].alive
                            || state.own.status != Status::Listed
                        {
                            break;
                        }
                        blocked = self.send(i, &m, false);
                        if !self.state(i).outbox.contains_key(&m) {
                            break;
                        }
                        self.button(i, &m, &blocked);
                        self.settle(2);
                    }
                    let stuck = self.state(i).outbox.contains_key(&m)
                        && self.devices[i].alive
                        && self.state(i).own.status == Status::Listed;
                    if !stuck {
                        *ends
                            .entry("message sent or gone with its device".into())
                            .or_default() += 1;
                        continue;
                    }
                    let friend = self.has_listed(other(user, chat), None);
                    let reason = blocked
                        .as_ref()
                        .map_or_else(|| "refused by the server".to_owned(), |b| format!("{b:?}"));
                    let reason = reason.split([' ', '{']).next().unwrap().to_owned();
                    *ends
                        .entry(format!(
                            "stuck: {reason}, friend has a listed device: {friend}"
                        ))
                        .or_default() += 1;
                    if friend {
                        self.bad(format!("stuck: {blocked:?}"));
                    }
                }
            }
        }
    }
}

struct Outcome {
    failed: Option<String>,
    sent: u64,
    log: Vec<String>,
}

fn run(
    seed: u64,
    lie: bool,
    log: bool,
    write: Option<(&std::path::Path, usize)>,
    ends: &mut BTreeMap<String, u64>,
) -> Outcome {
    let mut world = World {
        rng: Rng(seed.wrapping_mul(2).wrapping_add(u64::from(lie)) ^ 0x5eed_0000_0000),
        lie,
        server: Server::default(),
        backup: None,
        past: Vec::new(),
        devices: Vec::new(),
        count: 0,
        now: 1_000_000,
        records: BTreeMap::new(),
        signed: BTreeMap::new(),
        made_up: Vec::new(),
        stolen: Vec::new(),
        let_in: HashSet::new(),
        late: Vec::new(),
        failed: None,
        sent: 0,
        log: log.then(Vec::new),
        recording: write.map(|(_, cap)| Recording {
            device: usize::try_from(seed % 5).unwrap(),
            cap,
            start: Value::Null,
            steps: Vec::new(),
            state: Value::Null,
        }),
    };
    for user in 0..USERS.len() {
        world.sign_in(user);
        world.drain();
    }
    if !seed.is_multiple_of(4) {
        for chat in 0..CHATS.len() {
            world.turn(0, chat, true);
            world.devices[0].witness.pressed_on[chat] = true;
            world.drain();
        }
        for _ in 0..3 {
            for i in 0..USERS.len() {
                for u in 0..USERS.len() {
                    world.lists(i, u, false);
                }
                for chat in chats_of(world.user_of(i)) {
                    world.records(i, chat, false);
                }
            }
        }
        world.drain();
    }
    for _ in 0..STEPS {
        if world.failed.is_some() {
            break;
        }
        world.step();
    }
    // A third of the lying runs end with an honest server, and must come free too.
    if world.failed.is_none() && (!lie || seed.is_multiple_of(3)) {
        world.finish(ends);
    }
    if let Some((dir, _)) = write
        && let Some(recording) = world.recording.take()
        && !recording.steps.is_empty()
    {
        let kind = if lie { "lying" } else { "honest" };
        let steps: Vec<String> = recording.steps.iter().map(Value::to_string).collect();
        let text = format!(
            "{{\"start\":{},\"steps\":[\n{}\n],\"end\":{}}}\n",
            recording.start,
            steps.join(",\n"),
            recording.state
        );
        std::fs::write(dir.join(format!("{kind}-{seed}.json")), text).unwrap();
    }
    Outcome {
        failed: world.failed,
        sent: world.sent,
        log: world.log.unwrap_or_default(),
    }
}

fn number(name: &str, or: u64) -> u64 {
    std::env::var(name)
        .ok()
        .map_or(or, |value| value.parse().expect("a number"))
}

#[derive(Default)]
struct Total {
    runs: u64,
    sent: u64,
    ends: BTreeMap<String, u64>,
    failed: Vec<(u64, String)>,
}

fn many(lie: bool) -> Total {
    let first = number("E2EE_FIRST_SEED", 1);
    let count = number("E2EE_RUNS", 10_000);
    let limit = Duration::from_secs(number("E2EE_SECONDS", u64::MAX / 2));
    let dir = std::env::var_os("E2EE_WRITE_RUNS").map(std::path::PathBuf::from);
    let cap = usize::try_from(number("E2EE_WRITE_EVENTS", 60)).unwrap();
    if let Some(dir) = &dir {
        std::fs::create_dir_all(dir).unwrap();
    }
    let stop_early = std::env::var_os("E2EE_SWITCH").is_some();
    let next = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let total = Arc::new(Mutex::new(Total::default()));
    let started = Instant::now();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut ends = BTreeMap::new();
                let (mut runs, mut sent, mut failed) = (0, 0, Vec::new());
                while !stop.load(Ordering::Relaxed) && started.elapsed() < limit {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    if at >= count {
                        break;
                    }
                    let seed = first + at;
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let write = dir.as_deref().map(|dir| (dir, cap));
                        run(seed, lie, false, write, &mut ends)
                    }));
                    runs += 1;
                    let why = match outcome {
                        Ok(outcome) => {
                            sent += outcome.sent;
                            outcome.failed
                        }
                        Err(_) => Some("panic".to_owned()),
                    };
                    if let Some(why) = why {
                        failed.push((seed, why));
                        if stop_early {
                            stop.store(true, Ordering::Relaxed);
                        }
                    }
                }
                let mut total = total.lock().unwrap();
                total.runs += runs;
                total.sent += sent;
                total.failed.append(&mut failed);
                for (end, n) in ends {
                    *total.ends.entry(end).or_default() += n;
                }
            });
        }
    });
    let mut total = std::mem::take(&mut *total.lock().unwrap());
    total.failed.sort();
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "{} runs: {} ({:.0} a second on {threads} threads), {} messages, {} failures",
        if lie { "lying" } else { "honest" },
        total.runs,
        total.runs as f64 / seconds,
        total.sent,
        total.failed.len()
    );
    for (end, n) in &total.ends {
        println!("  {n:>10}  {end}");
    }
    total
}

#[test]
fn random_runs() {
    if let Ok(seed) = std::env::var("E2EE_SEED") {
        let seed = seed.parse().expect("a number");
        for lie in [false, true] {
            if std::env::var("E2EE_LIE").is_ok_and(|v| v == "1") != lie {
                continue;
            }
            let outcome = run(seed, lie, true, None, &mut BTreeMap::new());
            let from = 0;
            for line in &outcome.log[from..] {
                println!("{line}");
            }
            assert_eq!(outcome.failed, None);
        }
        return;
    }
    let mut failures = Vec::new();
    for lie in [false, true] {
        let total = many(lie);
        // A friend with no listed device left: allowed, and rare.
        let friendless: u64 = total
            .ends
            .iter()
            .filter(|(end, _)| end.starts_with("stuck") && end.ends_with("false"))
            .map(|(_, n)| n)
            .sum();
        if friendless * 1000 > total.sent {
            failures.push(format!("{friendless} stuck of {} messages", total.sent));
        }
        let mut reasons = HashMap::new();
        for (seed, why) in &total.failed {
            let first = reasons.entry(why.clone()).or_insert((0u64, *seed));
            first.0 += 1;
        }
        for (why, (n, seed)) in reasons {
            failures.push(format!(
                "BAD: {why} ({n} runs, first seed {seed}, lie {lie})"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
