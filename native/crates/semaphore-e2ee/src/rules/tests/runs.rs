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
    /// When it was written, or the screen of its last "Send" was drawn.
    at: u64,
    heads: Vec<(usize, Head)>,
    lines: [u64; 3],
}

#[derive(Default)]
struct Witness {
    /// The note this device took left chats out: it knows nothing of the ones it has not seen.
    unsure: bool,
    /// "Write without encryption" was tapped on "Finishing setup" here.
    let_go: [bool; 2],
    /// This device was shown that the chat is encrypted, and no tap here answered it: how.
    encrypted: [Option<&'static str>; 2],
    /// "Turn off" was tapped, with this record the last one here.
    off_tapped: [Option<Option<Point>>; 2],
    /// "Turn it on" was tapped, and neither the record, a refusal nor "Cancel" came since.
    pressed_on: [bool; 2],
    /// Lines that a person was started over, and news that says so.
    lines: [u64; 3],
    /// The first this device saw of a person had a made-up device in it.
    first: [bool; 3],
    written: BTreeMap<String, Written>,
    /// Devices the person removed here (and what those let in), with the generation and when.
    removed: BTreeMap<String, (u64, u64)>,
    /// Devices the person said no to, or removed, here.
    refused: BTreeSet<String>,
    /// Heads an honest device named that the list here does not reach.
    open: Vec<(usize, Head)>,
    /// More heads of this person's list were named here than a device can keep. What an honest
    /// one named is not forgotten for that.
    crowded: [bool; 3],
    /// Named heads that the list here contradicts.
    contradicted: HashSet<(usize, u64, u64, String)>,
    /// When a contradiction of this person's list was first shown.
    hold: [u64; 3],
    /// Devices an honest device said were removed from a list: with the time and the person, by
    /// the device and the list's generation. A list started over may take one in again.
    gone: BTreeMap<(String, u64), (u64, usize, BTreeSet<String>)>,
    /// When the button was taken for this person.
    button: [u64; 3],
    /// The head gone by at the last line about this person: a line covers that list only.
    lined: [Option<Head>; 3],
    /// Per person and generation, the list this device went by last.
    branch: BTreeMap<(usize, u64), List>,
    /// The list gone by turned to another branch and the button was not taken since: how.
    forked: [Option<&'static str>; 3],
    /// How the hold of this person came about.
    held_how: [&'static str; 3],
    /// This device tapped "That was me".
    was_me: bool,
    /// The last stop was not a start over that an honest device made.
    lied: bool,
    /// Heads of my own list that my own devices (as far as this one can tell) named.
    own_heads: Vec<Head>,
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
    UseServer(UseScreen),
}

/// What the dialog of "Use the devices the server has now" was drawn with.
#[derive(Clone)]
struct UseScreen {
    user: usize,
    gone_by: Option<Head>,
    claims: Vec<Head>,
    claims_over: bool,
    offered: Option<Head>,
    message: String,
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
    /// Counts events: what came before what.
    seq: u64,
    /// Per entry, the devices that honest taps removed on the way to it.
    removals: HashMap<String, BTreeSet<String>>,
    /// Per entry, the devices taken in on the way to it.
    taken_in: HashMap<String, BTreeSet<String>>,
    /// Who let in a made-up device.
    let_by: HashMap<String, String>,
    /// Devices a person asked to remove, per account.
    removal_asked: BTreeSet<(usize, String)>,
    /// Who let in each device, on any branch.
    adders: HashMap<String, BTreeSet<String>>,
    /// Generations an honest device started.
    honest_starts: BTreeSet<(usize, u64)>,
    /// Branches of lists that taken devices made.
    branches: Vec<(usize, List)>,
    asked: HashSet<(usize, String, String)>,
    lined: u64,
    held: HashSet<(String, String)>,
    /// `E2EE_MEASURE`: go on past a broken promise, to count what a person is asked.
    measure: bool,
    /// With `measure`, every promise broken in this run.
    broken: BTreeSet<String>,
    log: Option<Vec<String>>,
    /// What a person was asked or shown, by kind.
    counts: BTreeMap<String, u64>,
    /// The server was restored from a backup in this run.
    restored: bool,
    recording: Option<Recording>,
}

fn claims_of(person: Option<&Person>) -> Vec<Head> {
    person.map_or_else(Vec::new, |p| {
        p.claims.iter().map(|c| c.head.clone()).collect()
    })
}

fn take_vec<T>(all: &mut Vec<T>) -> Vec<T> {
    std::mem::take(all)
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
        if self.measure {
            self.broken.insert(why);
        } else {
            self.failed.get_or_insert(why);
        }
    }

    fn count(&mut self, what: impl Into<String>) {
        *self.counts.entry(what.into()).or_default() += 1;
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

    /// Remember what the entry added after `before` says of removals and of who let whom in.
    fn link(&mut self, before: Option<&Entry>, entry: &Entry, honest: bool) {
        let mut removed = before
            .and_then(|before| self.removals.get(&before.hash))
            .cloned()
            .unwrap_or_default();
        if honest && entry.kind == Kind::Remove {
            removed.insert(entry.device.clone());
        }
        self.removals.insert(entry.hash.clone(), removed);
        let mut added = before
            .and_then(|before| self.taken_in.get(&before.hash))
            .cloned()
            .unwrap_or_default();
        if entry.kind != Kind::Remove {
            added.insert(entry.device.clone());
        }
        self.taken_in.insert(entry.hash.clone(), added);
        if entry.kind == Kind::Add {
            let by = self.adders.entry(entry.device.clone()).or_default();
            by.insert(entry.by.clone());
        }
        if entry.kind == Kind::Add && made_up(&entry.device) {
            self.let_by.insert(entry.device.clone(), entry.by.clone());
        }
    }

    /// A list shown to this device, or named to it, contradicts what was named.
    fn contradiction(&mut self, i: usize, user: usize, head: &Head) {
        let seq = self.seq;
        let witness = &mut self.devices[i].witness;
        if witness
            .contradicted
            .insert((user, head.generation, head.number, head.hash.clone()))
        {
            witness.hold[user] = seq;
            witness.held_how[user] = "a head that contradicts the list";
        }
    }

    /// An honest device named this head to device `i`.
    fn named(&mut self, i: usize, user: usize, head: &Head) {
        let newest = self.gone_by(i, user).cloned();
        if newest
            .as_ref()
            .is_some_and(|list| list.contains(head) || list.generation > head.generation)
        {
            return;
        }
        let removed = self.removals.get(&head.hash).cloned().unwrap_or_default();
        let on_the_way = self.taken_in.get(&head.hash).cloned().unwrap_or_default();
        for device in removed {
            let at = (self.seq, user, on_the_way.clone());
            self.devices[i]
                .witness
                .gone
                .entry((device, head.generation))
                .or_insert(at);
        }
        if newest.is_none_or(|list| head.after(&list.head())) {
            let open = &mut self.devices[i].witness.open;
            if !open.contains(&(user, head.clone())) {
                open.push((user, head.clone()));
            }
        } else {
            self.contradiction(i, user, head);
        }
    }

    /// Named heads that the list gone by now has reached.
    fn reached(&mut self, i: usize) {
        let open = take_vec(&mut self.devices[i].witness.open);
        for (user, head) in open {
            // The device was shown a list with that head, on a branch it does not go by.
            let shown = self
                .state(i)
                .people
                .get(USERS[user])
                .is_some_and(|p| p.lists.iter().any(|l| l.contains(&head)));
            let me = self.user_of(i);
            let device = self.state(i).own.device.clone();
            match self.gone_by(i, user) {
                Some(list) if list.contains(&head) => {}
                // A new generation is somebody starting over: what was named before says
                // nothing about it. The line, or my own tap, answers for that.
                Some(list)
                    if list.generation > head.generation
                        && (user != me || list.entries[0].device == device) => {}
                Some(list)
                    if !head.after(&list.head()) || shown && head.generation == list.generation =>
                {
                    let seq = self.seq;
                    self.contradiction(i, user, &head);
                    let witness = &mut self.devices[i].witness;
                    if witness.hold[user] == seq {
                        witness.held_how[user] = "a named newer head, ended by a later list";
                    }
                }
                _ => self.devices[i].witness.open.push((user, head)),
            }
        }
    }

    /// Whether a device, or the one that let in this made-up one, was said to be removed.
    fn removed_by_word(&self, i: usize, device: &str, generation: u64) -> Option<(u64, usize)> {
        let mut at = device;
        for _ in 0..16 {
            let key = (at.to_owned(), generation);
            if let Some((seq, user, on_the_way)) = self.devices[i].witness.gone.get(&key) {
                // One let in before the removal, on the list that has it, stays until that
                // person removes it.
                return (at == device || !on_the_way.contains(device)).then_some((*seq, *user));
            }
            at = self.let_by.get(at)?;
        }
        None
    }

    fn honest(&self, device: &str) -> bool {
        !self
            .stolen
            .iter()
            .chain(&self.made_up)
            .any(|w| w.1 == device)
    }

    /// What a header shows the person of device `i`: the chat and the heads.
    fn see_header(&mut self, i: usize, header: &facts::HeaderData) {
        let me = self.user_of(i);
        let writer = USERS.iter().position(|u| *u == header.user).unwrap();
        let chat = chat_index(&header.chat);
        let Some(own) = header.heads.get(&header.user).cloned() else {
            return;
        };
        let state = &self.devices[i].state;
        let Some(person) = state.people.get(&header.user) else {
            return;
        };
        // Its signature can be checked with a key named on a list here.
        if !person.lists.iter().any(|l| l.names(&header.device)) || header.record.number == 0 {
            return;
        }
        let list = person.lists.iter().find(|l| l.contains(&own));
        let active = list.map(|l| l.active_at(own.number).contains_key(header.device.as_str()));
        if active == Some(false) {
            return;
        }
        let current = person.newest().is_some_and(|newest| {
            person.lists.iter().any(|l| {
                (l.generation > newest.generation || l == newest)
                    && l.active().contains_key(header.device.as_str())
            })
        });
        let top = person.newest().map(|l| l.generation);
        let held = state
            .chats
            .get(&header.chat)
            .is_some_and(|c| c.holds(&header.record));
        let honest = self.honest(&header.device);
        if !held {
            let how = if active.is_some() {
                "a header"
            } else {
                "a header with a head not here"
            };
            self.devices[i].witness.encrypted[chat].get_or_insert(how);
        }
        if writer == me {
            let mine = &mut self.devices[i].witness.own_heads;
            mine.extend(header.heads.get(USERS[me]).cloned());
        }
        if !honest {
            return;
        }
        if !current {
            return;
        }
        if active == Some(true) {
            for (user, head) in &header.heads {
                let u = USERS.iter().position(|name| name == user).unwrap();
                self.named(i, u, head);
            }
        } else if top.is_none_or(|top| own.generation >= top) {
            self.named(i, writer, &own);
        }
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
            witness.encrypted[chat].get_or_insert("records");
        }
        let last_on = good
            .iter()
            .rev()
            .find(|r| r.0.kind != RecordKind::Other)
            .is_some_and(|r| r.0.kind == RecordKind::On);
        if new_on || (fork && last_on) {
            witness.pressed_on[chat] = false;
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
                witness.encrypted[chat] = None;
                witness.off_tapped[chat] = None;
                // That "off" was tapped after any "on".
                witness.pressed_on[chat] = false;
            }
        }
    }

    /// Give an event to a device, and let the witness see what a person would.
    fn ev(&mut self, i: usize, event: Event) -> Answer {
        self.seq += 1;
        let me = self.user_of(i);
        let status = self.state(i).own.status;
        let my_device = self.state(i).own.device.clone();
        let next_task = self.state(i).next_task;
        let mine_before = self.gone_by(i, me).cloned();
        let lists_of = match &event {
            Event::Lists { user, lists, .. } => Some((
                USERS.iter().position(|u| u == user).unwrap(),
                lists.iter().map(|list| list.0.generation).max(),
            )),
            _ => None,
        };
        let before = lists_of.and_then(|(user, _)| self.gone_by(i, user).cloned());
        match &event {
            Event::Note(note) if self.state(i).own.awaits_note => {
                for (user, head, _) in &note.0.people {
                    let u = USERS.iter().position(|name| name == user).unwrap();
                    if u != me {
                        self.named(i, u, head);
                    } else {
                        self.devices[i].witness.own_heads.push(head.clone());
                    }
                }
            }
            Event::Header(header) => self.see_header(i, &header.0),
            Event::Records {
                chat, chain, rest, ..
            } => self.see_records(i, chat_index(chat), chain, rest.is_some()),
            Event::Refused {
                message,
                why: Refusal::Encrypted,
            } => {
                if let Some(draft) = self.state(i).outbox.get(message) {
                    let chat = chat_index(&draft.chat);
                    self.devices[i].witness.encrypted[chat]
                        .get_or_insert("the server said encrypted");
                }
            }
            Event::Failed { id, .. } => {
                let chat = self.state(i).todo.iter().find_map(|t| match &t.action {
                    Action::SignRecord { chat, .. } if t.id == *id => Some(chat_index(chat)),
                    _ => None,
                });
                if let Some(chat) = chat {
                    self.devices[i].witness.pressed_on[chat] = false;
                }
            }
            // Whether the first this device sees of a person has a made-up device in it.
            Event::Lists { user, lists, .. } => {
                let u = USERS.iter().position(|name| name == user).unwrap();
                if self.gone_by(i, u).is_none() && !lists.is_empty() {
                    self.devices[i].witness.first[u] = lists
                        .iter()
                        .any(|list| list.0.entries.iter().any(|e| made_up(&e.device)));
                }
            }
            _ => {}
        }
        let logged = self.log.is_some().then(|| format!("{event:?}"));
        let step = self
            .recording
            .as_ref()
            .is_some_and(|r| r.device == i && r.steps.len() < r.cap)
            .then(|| serde_json::to_value(&event).unwrap());
        let tap_start_over = matches!(event, Event::TapStartOver { .. });
        let canceled = matches!(event, Event::CancelStartOver);
        let was_me = matches!(event, Event::TapThatWasMe) && status == Status::Stopped;
        if let Event::TapRemove { device } | Event::TapNo { device } = &event {
            self.removal_asked.insert((me, device.clone()));
        }
        let signing_out = matches!(
            event,
            Event::TapSignOut | Event::TapSignOutDelete | Event::TapSignOutKeep
        );
        let from_note = matches!(event, Event::Note(_));
        let from_own_header = matches!(&event, Event::Header(h) if h.0.user == USERS[me]);
        let said_no = match &event {
            Event::TapNo { device } | Event::TapRemove { device } => Some(device.clone()),
            _ => None,
        };
        let said_yes = match &event {
            Event::TapYes { device, .. } => Some(device.clone()),
            _ => None,
        };
        let used_server = match &event {
            Event::TapUseServerDevices {
                user,
                claims,
                claims_over,
                ..
            } => Some((
                USERS.iter().position(|u| u == user).unwrap(),
                claims.is_empty() && !claims_over,
            )),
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

        if was_me {
            self.devices[i].witness.was_me = true;
            self.devices[i].witness.starting = None;
        }
        if canceled {
            self.devices[i].witness.starting = None;
        }
        if signing_out {
            self.devices[i].witness.starting = None;
        }
        if let Some(device) = said_no {
            self.devices[i].witness.refused.insert(device);
        }
        if let Some(device) = said_yes
            && self.state(i).own.adding.contains_key(&device)
        {
            self.devices[i].witness.refused.remove(&device);
        }
        let mut broken: Vec<&'static str> = Vec::new();
        if let Some((u, only_offered)) = used_server
            && answer != Answer::Stale
        {
            if u == me && only_offered {
                broken.push("the button for my own list with nothing claimed");
            }
            let seq = self.seq;
            let witness = &mut self.devices[i].witness;
            witness.older[u] = false;
            witness.open.retain(|(of, _)| *of != u);
            witness.button[u] = seq;
            if u == me && status == Status::Stopped {
                witness.starting = None;
            }
        }
        // The tap alone ends no doubt and no removal: it may be canceled.
        if tap_start_over && let Some(generation) = self.state(i).own.starting {
            self.devices[i].witness.starting = Some(generation);
        }
        self.reached(i);

        let new: Vec<Action> = self
            .state(i)
            .todo
            .iter()
            .filter(|task| task.id >= next_task)
            .map(|task| task.action.clone())
            .collect();
        for action in &new {
            let Action::Tell { what } = action else {
                continue;
            };
            if matches!(what, Tell::DeviceAdded { .. }) {
                continue;
            }
            self.lined += 1;
            self.count("line");
            if let Tell::StartedOver { user, .. } = what {
                let u = USERS.iter().position(|name| name == user).unwrap();
                let head = self.gone_by(i, u).map(head_of);
                let witness = &mut self.devices[i].witness;
                witness.lines[u] += 1;
                witness.lined[u] = head;
            }
        }
        // Another branch of a list: only the button answers for it.
        for u in 0..USERS.len() {
            let Some(list) = self.gone_by(i, u).cloned() else {
                continue;
            };
            let witness = &mut self.devices[i].witness;
            if let Some(old) = witness.branch.insert((u, list.generation), list.clone())
                && !list.contains(&old.head())
                && !old.contains(&list.head())
            {
                let named = witness.contradicted.iter().any(|c| {
                    c.0 == u
                        && list.contains(&Head {
                            generation: c.1,
                            number: c.2,
                            hash: c.3.clone(),
                        })
                });
                witness.forked[u] = Some(if named {
                    "that a header named before"
                } else if witness.lines[u] > 0 {
                    "after an earlier line"
                } else {
                    "with no line"
                });
            }
        }
        if let Some((u, _)) = used_server
            && answer != Answer::Stale
        {
            let head = self.gone_by(i, u).map(head_of);
            let witness = &mut self.devices[i].witness;
            witness.forked[u] = None;
            witness.lined[u] = head;
        }
        let mine = self.gone_by(i, me).cloned();
        if status != Status::Stopped && self.state(i).own.status == Status::Stopped {
            let newer = mine.as_ref().is_some_and(|list| {
                mine_before
                    .as_ref()
                    .is_some_and(|old| list.generation > old.generation)
                    && self.honest_starts.contains(&(me, list.generation))
            });
            self.devices[i].witness.lied = self.lie && !newer;
            self.count("stopped");
        }
        let state = &self.devices[i].state;
        let stopped = status == Status::Listed && state.own.status == Status::Stopped;
        if stopped {
            self.devices[i].witness.lines[me] += 1;
        }
        // Stopped by what only a friend said.
        if stopped && !from_own_header && !from_note {
            let extends = mine_before
                .as_ref()
                .zip(mine.as_ref())
                .is_some_and(|(a, b)| a.generation == b.generation && b.contains(&a.head()));
            let listed = mine
                .as_ref()
                .is_some_and(|l| l.active().contains_key(my_device.as_str()));
            // A head further on counts too, once it was shown to be on another branch.
            let shown = |h: &Head| {
                let person = self.state(i).people.get(USERS[me]);
                person.is_some_and(|p| p.lists.iter().any(|list| list.contains(h)))
            };
            let own_word = mine.as_ref().is_some_and(|list| {
                self.devices[i].witness.own_heads.iter().any(|h| {
                    h.generation == list.generation
                        && !list.contains(h)
                        && (!h.after(&list.head()) || shown(h))
                })
            });
            if lists_of.is_none_or(|_| extends && listed && !own_word) {
                broken.push("stopped on a friend's word");
            }
        }
        let state = &self.devices[i].state;
        let witness = &self.devices[i].witness;
        if new.contains(&Action::DeleteKeys)
            && !signing_out
            && mine.as_ref().is_some_and(|list| {
                list.entries.iter().rev().any(|e| {
                    e.device == my_device
                        && e.kind == Kind::Remove
                        && witness.removed.contains_key(&e.by)
                })
            })
        {
            broken.push("keys deleted on the word of a device being removed");
        }
        let fresh = state
            .todo
            .iter()
            .filter(|t| matches!(t.action, Action::StartList { proof: false, .. }))
            .count();
        if fresh > 1 {
            broken.push("two lists to start");
        }
        if fresh > 0 && lists_of.is_some_and(|(u, top)| u == me && top.is_some()) {
            broken.push("a list to start beside the one seen");
        }
        if state.own.status != Status::Removed
            && state.todo.iter().any(|t| {
                matches!(&t.action, Action::EndSession { device } if *device == state.own.device)
            })
        {
            broken.push("a sign-out left to end a later session");
        }
        for action in &new {
            if let Action::HandBackList { head, .. } = action {
                let back = state.people[USERS[me]]
                    .lists
                    .iter()
                    .find(|list| list.head() == *head);
                if !back.is_some_and(|list| list.names(&state.own.device)) {
                    broken.push("a list handed back that does not name this device");
                }
            }
        }
        let mut asked = Vec::new();
        for (id, chat) in &state.chats {
            if matches!(state.mode_of(chat), Mode::Asked { .. })
                && let Some(last) = chat.records.last()
            {
                asked.push((i, id.clone(), last.hash.clone()));
            }
        }
        for one in asked {
            if self.asked.insert(one) {
                self.count("question about an off");
            }
        }
        for why in broken {
            self.bad(why);
        }

        let device = &mut self.devices[i];
        let state = &device.state;
        let witness = &mut device.witness;
        let mine = state
            .people
            .get(USERS[me])
            .and_then(|person| person.newest());
        if let Some(generation) = witness.starting {
            let why = match state.own.status {
                Status::Listed
                    if mine.is_some_and(|list| {
                        list.generation == generation && list.entries[0].device == state.own.device
                    }) =>
                {
                    witness.starting = None;
                    // Starting over ends the doubt about the lists before it, and the removals.
                    witness.open.retain(|(of, _)| *of != me);
                    witness.removed.clear();
                    witness.forked[me] = None;
                    witness.button[me] = self.seq;
                    None
                }
                Status::Listed => Some("listed on another list after Start over"),
                Status::Waiting => Some("waiting on another list after Start over"),
                _ => None,
            };
            if let Some(why) = why {
                witness.starting = None;
                if self.measure {
                    self.broken.insert(why.into());
                } else {
                    self.failed.get_or_insert_with(|| why.into());
                }
            }
        }
        let device = &mut self.devices[i];
        let (state, witness) = (&device.state, &mut device.witness);
        let mine = state
            .people
            .get(USERS[me])
            .and_then(|person| person.newest());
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
                    && witness
                        .removed
                        .get(&entry.by)
                        .is_some_and(|(generation, _)| *generation == list.generation)
                    && active.contains_key(entry.by.as_str())
                    && live.contains_key(entry.device.as_str())
                    && entry.device != state.own.device
                {
                    let at = witness.removed[&entry.by].1;
                    witness
                        .removed
                        .insert(entry.device.clone(), (list.generation, at));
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
        if self.lie && self.rng.chance(8) {
            for now in [self.now, self.now + 1000] {
                let _ = self.ev(
                    i,
                    Event::Lists {
                        user: USERS[user].into(),
                        lists: Vec::new(),
                        now,
                        clock: now,
                    },
                );
            }
        }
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
                self.link(None, &first, false);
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
                        self.link(fork.entries.last(), &add, false);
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
        let last = self.server.lists[user][&generation].entries.last().cloned();
        self.link(last.as_ref(), &add, false);
        self.server.lists[user]
            .get_mut(&generation)
            .unwrap()
            .entries
            .push(add);
    }

    /// The server takes a remove of an honest device, signed with the keys of a taken one.
    fn taken_removes(&mut self) {
        let Some((user, by, generation)) = self.rng.pick(&self.stolen) else {
            return;
        };
        let Some(list) = self.server.lists[user].get(&generation).cloned() else {
            return;
        };
        let active = list.active();
        if !active.contains_key(by.as_str()) {
            return;
        }
        let others: Vec<String> = active
            .keys()
            .filter(|d| **d != by && !made_up(d))
            .map(|d| (*d).to_owned())
            .collect();
        let Some(device) = self.rng.pick(&others) else {
            return;
        };
        let remove = self.entry(Kind::Remove, &device, &by);
        self.link(list.entries.last(), &remove, false);
        self.server.lists[user]
            .get_mut(&generation)
            .unwrap()
            .entries
            .push(remove);
    }

    /// A taken device goes on with a list from a place where it was active, and the header that
    /// names that branch and the branch itself reach device `i`, in either order or not at all.
    fn branch(&mut self, i: usize) {
        let user = self.user_of(i);
        let chat = self.rng.pick(&chats_of(user)).unwrap();
        let who: Vec<_> = self
            .stolen
            .iter()
            .filter(|s| members(chat).contains(&s.0))
            .cloned()
            .collect();
        let Some((of, by, generation)) = self.rng.pick(&who) else {
            return;
        };
        let base = if self.rng.chance(50) {
            self.gone_by(i, of).cloned()
        } else {
            self.server.lists[of].get(&generation).cloned()
        };
        let Some(mut list) = base else {
            return;
        };
        if list.generation != generation {
            return;
        }
        let places: Vec<usize> = (1..=list.entries.len())
            .filter(|&n| list.active_at(n as u64).contains_key(by.as_str()))
            .collect();
        let Some(&last) = places.last() else {
            return;
        };
        let at = if self.rng.chance(60) {
            last
        } else {
            self.rng.pick(&places).unwrap()
        };
        list.entries.truncate(at);
        for _ in 0..1 + self.rng.below(3) {
            let device = self.fresh("evil");
            let add = self.entry(Kind::Add, &device, &by);
            self.link(list.entries.last(), &add, false);
            self.made_up.push((of, device.clone(), generation));
            self.let_in.insert(device);
            list.entries.push(add);
        }
        self.branches.push((of, list.clone()));
        let news = self.rng.chance(60);
        if news {
            self.news(i, chat, of);
        }
        if of == user && self.rng.chance(50) {
            self.friend_names(i, chat, &list);
        }
        let header = self.rng.chance(70);
        let shown = self.rng.chance(60);
        let header_first = self.rng.chance(50);
        if header && header_first {
            self.branch_header(i, chat, of, &by, &list);
        }
        if shown {
            let _ = self.ev(
                i,
                Event::Lists {
                    user: USERS[of].into(),
                    lists: vec![ListFact(list.clone())],
                    now: self.now,
                    clock: self.now,
                },
            );
        }
        if header && !header_first {
            self.branch_header(i, chat, of, &by, &list);
        }
    }

    /// An honest device that knows a longer list of `of` names it in a header to device `i`.
    fn news(&mut self, i: usize, chat: usize, of: usize) {
        let held = self.gone_by(i, of).map(head_of);
        let knowing: Vec<usize> = (0..self.devices.len())
            .filter(|&j| {
                j != i
                    && self.devices[j].alive
                    && members(chat).contains(&self.user_of(j))
                    && self.state(j).own.status == Status::Listed
                    && self
                        .gone_by(j, of)
                        .is_some_and(|l| held.as_ref().is_none_or(|h| head_of(l).after(h)))
            })
            .collect();
        let Some(j) = self.rng.pick(&knowing) else {
            return;
        };
        let writer = self.user_of(j);
        let [a, b] = members(chat);
        let (Some(first), Some(second)) = (self.gone_by(j, a), self.gone_by(j, b)) else {
            return;
        };
        let heads = BTreeMap::from([
            (USERS[a].to_owned(), head_of(first)),
            (USERS[b].to_owned(), head_of(second)),
        ]);
        let record = self
            .state(j)
            .chats
            .get(CHATS[chat].0)
            .and_then(|c| c.records.last())
            .map_or_else(|| point(1, "x"), Record::point);
        let fact = HeaderFact(facts::HeaderData {
            chat: CHATS[chat].0.into(),
            with: USERS[other(self.user_of(i), chat)].into(),
            user: USERS[writer].into(),
            device: self.state(j).own.device.clone(),
            heads,
            record,
        });
        let _ = self.ev(i, Event::Header(fact));
    }

    /// A friend who was shown that branch of my list names it, truthfully.
    fn friend_names(&mut self, i: usize, chat: usize, list: &List) {
        let user = self.user_of(i);
        let friend = other(user, chat);
        let Some(theirs) = self.gone_by(i, friend).cloned() else {
            return;
        };
        let Some(device) = theirs
            .active()
            .into_keys()
            .find(|d| self.honest(d))
            .map(str::to_owned)
        else {
            return;
        };
        let record = self
            .state(i)
            .chats
            .get(CHATS[chat].0)
            .and_then(|c| c.records.last())
            .map_or_else(|| point(1, "x"), Record::point);
        let fact = HeaderFact(facts::HeaderData {
            chat: CHATS[chat].0.into(),
            with: USERS[friend].into(),
            user: USERS[friend].into(),
            device,
            heads: BTreeMap::from([
                (USERS[user].to_owned(), head_of(list)),
                (USERS[friend].to_owned(), head_of(&theirs)),
            ]),
            record,
        });
        let _ = self.ev(i, Event::Header(fact));
    }

    fn branch_header(&mut self, i: usize, chat: usize, of: usize, by: &str, list: &List) {
        let [a, b] = members(chat);
        let other_of = if a == of { b } else { a };
        let Some(theirs) = self.gone_by(i, other_of).map(head_of) else {
            return;
        };
        let record = self
            .state(i)
            .chats
            .get(CHATS[chat].0)
            .and_then(|c| c.records.last())
            .map_or_else(|| point(1, "x"), Record::point);
        let fact = HeaderFact(facts::HeaderData {
            chat: CHATS[chat].0.into(),
            with: USERS[other(self.user_of(i), chat)].into(),
            user: USERS[of].into(),
            device: by.to_owned(),
            heads: BTreeMap::from([
                (USERS[of].to_owned(), head_of(list)),
                (USERS[other_of].to_owned(), theirs),
            ]),
            record,
        });
        let _ = self.ev(i, Event::Header(fact));
    }

    /// While device `i` starts its list over, the server shows it a made-up one of a later
    /// generation, and lets it in on that.
    fn start_over_lie(&mut self, i: usize) {
        let user = self.user_of(i);
        if self.state(i).own.status == Status::Removed {
            return;
        }
        if self.state(i).own.starting.is_none() {
            let tap = Event::TapStartOver {
                proven: true,
                sealed: true,
                now: self.now,
                clock: self.now,
            };
            let _ = self.ev(i, tap);
        }
        if self.rng.chance(70)
            && let Some(task) = self
                .state(i)
                .todo
                .iter()
                .find(|t| matches!(t.action, Action::NewKeys { .. }))
                .cloned()
        {
            self.work(i, task, false);
        }
        let Some(starting) = self.state(i).own.starting else {
            return;
        };
        let device = self.fresh("evil");
        let first = self.entry(Kind::First, &device, &device);
        self.link(None, &first, false);
        let generation = starting + 1 + self.rng.below(3) as u64;
        self.made_up.push((user, device.clone(), generation));
        self.let_in.insert(device.clone());
        let mut list = List {
            generation,
            entries: vec![first],
        };
        let mut lists: Vec<List> = self.server.lists[user].values().cloned().collect();
        lists.push(list.clone());
        let show = |world: &mut Self, lists: Vec<List>| {
            let event = Event::Lists {
                user: USERS[user].into(),
                lists: lists.into_iter().map(ListFact).collect(),
                now: world.now,
                clock: world.now,
            };
            let _ = world.ev(i, event);
        };
        show(self, lists.clone());
        if self.rng.chance(60) {
            let mine = self.state(i).own.device.clone();
            let mut add = self.entry(Kind::Add, &mine, &device);
            add.seal = self.state(i).own.seal.clone();
            self.link(list.entries.last(), &add, false);
            list.entries.push(add);
            lists.pop();
            lists.push(list);
            show(self, lists);
            let chat = self.rng.pick(&chats_of(user)).unwrap();
            let message = self.write(i, chat);
            self.send(i, &message, false);
        }
    }

    /// A removal was tapped on device `i`, or named to it by another of its person's. It taps
    /// "Start over" and cancels, and the server leads it over a made-up list back to its own old
    /// one, on which the removed device is still active.
    fn canceled_and_back(&mut self, i: usize) {
        let me = self.user_of(i);
        let mine = self.state(i).own.device.clone();
        let Some(before) = self.gone_by(i, me).cloned() else {
            return;
        };
        if self.state(i).own.status != Status::Listed || before.entries[0].device != mine {
            return;
        }
        let chat = self.rng.pick(&chats_of(me)).unwrap();
        let listed = self.listed_of(me, i);
        let by = self.rng.pick(&listed).filter(|_| self.rng.chance(50));
        let others: Vec<String> = before
            .active()
            .into_keys()
            .filter(|d| *d != mine && by.is_none_or(|j| *d != self.state(j).own.device))
            .map(str::to_owned)
            .collect();
        let Some(gone) = self.rng.pick(&others) else {
            return;
        };
        if let Some(j) = by {
            self.lists(j, me, false);
            if !self.remove(j, gone.clone()) {
                return;
            }
            self.do_all(j);
            self.lists(j, me, false);
            self.names_own(i, chat, j);
        } else if !self.remove(i, gone.clone()) {
            return;
        }
        self.stolen.push((me, gone, before.generation));
        let tap = Event::TapStartOver {
            proven: true,
            sealed: true,
            now: self.now,
            clock: self.now,
        };
        let _ = self.ev(i, tap);
        let _ = self.ev(i, Event::CancelStartOver);
        let device = self.fresh("evil");
        let first = self.entry(Kind::First, &device, &device);
        self.link(None, &first, false);
        let generation = before.generation - 1;
        self.made_up.push((me, device.clone(), generation));
        self.let_in.insert(device);
        let low = List {
            generation,
            entries: vec![first],
        };
        self.show(i, me, &low);
        self.show(i, me, &before);
        self.records(i, chat, false);
        let message = self.write(i, chat);
        self.send(i, &message, false);
    }

    /// Device `i` removes one whose keys are taken, the server holds that back and shows a
    /// made-up list; the person answers "That was me", the made-up list goes away again and the
    /// removed device lets this one in.
    fn passing_list(&mut self, i: usize) {
        let user = self.user_of(i);
        let me = self.state(i).own.device.clone();
        let Some(list) = self.server.lists[user].values().next_back().cloned() else {
            return;
        };
        let others: Vec<String> = list
            .active()
            .into_keys()
            .filter(|d| *d != me && !made_up(d))
            .map(str::to_owned)
            .collect();
        let Some(gone) = self.rng.pick(&others) else {
            return;
        };
        self.lists(i, user, false);
        if !self.remove(i, gone.clone()) {
            return;
        }
        self.stolen.push((user, gone.clone(), list.generation));
        let device = self.fresh("evil");
        let first = self.entry(Kind::First, &device, &device);
        self.link(None, &first, false);
        let generation = list.generation + 1;
        self.made_up.push((user, device, generation));
        let mut shown: Vec<List> = self.server.lists[user].values().cloned().collect();
        shown.push(List {
            generation,
            entries: vec![first],
        });
        let event = Event::Lists {
            user: USERS[user].into(),
            lists: shown.into_iter().map(ListFact).collect(),
            now: self.now,
            clock: self.now,
        };
        let _ = self.ev(i, event);
        if self.state(i).own.status != Status::Stopped {
            return;
        }
        let _ = self.ev(i, Event::TapThatWasMe);
        if let Some(task) = self
            .state(i)
            .todo
            .iter()
            .find(|t| matches!(t.action, Action::NewKeys { .. }))
            .cloned()
        {
            self.work(i, task, false);
        }
        self.lists(i, user, false);
        let Some(mut list) = self.server.lists[user].get(&list.generation).cloned() else {
            return;
        };
        if !list.active().contains_key(gone.as_str()) {
            return;
        }
        let mine = self.state(i).own.device.clone();
        let mut add = self.entry(Kind::Add, &mine, &gone);
        add.seal = self.state(i).own.seal.clone();
        self.link(list.entries.last(), &add, false);
        list.entries.push(add);
        self.show(i, user, &list);
        let chat = self.rng.pick(&chats_of(user)).unwrap();
        self.records(i, chat, false);
        let message = self.write(i, chat);
        self.send(i, &message, false);
    }

    /// A removed device goes on with its branch and removes an honest one there; a new device is
    /// shown that branch first, then the real list, and is let in.
    fn branch_removes(&mut self, i: usize) {
        let user = self.user_of(i);
        let Some((of, by, generation)) = self.rng.pick(&self.stolen) else {
            return;
        };
        if of != user {
            return;
        }
        let Some(real) = self.server.lists[user].get(&generation).cloned() else {
            return;
        };
        if real.active().contains_key(by.as_str()) {
            return;
        }
        let Some(last) = (1..=real.entries.len())
            .rev()
            .find(|&n| real.active_at(n as u64).contains_key(by.as_str()))
        else {
            return;
        };
        let mut branch = real.clone();
        branch.entries.truncate(last);
        let others: Vec<String> = branch
            .active()
            .into_keys()
            .filter(|d| *d != by && !made_up(d) && real.active().contains_key(d))
            .map(str::to_owned)
            .collect();
        let Some(gone) = self.rng.pick(&others) else {
            return;
        };
        let remove = self.entry(Kind::Remove, &gone, &by);
        self.link(branch.entries.last(), &remove, false);
        branch.entries.push(remove);
        self.sign_in(user);
        let w = self.devices.len() - 1;
        self.show(w, user, &branch);
        self.show(w, user, &real);
        self.do_all(w);
        for j in self.listed_of(user, w) {
            self.knock(j, 100);
            self.do_all(j);
        }
        self.lists(w, user, false);
        self.do_all(w);
    }

    /// The listed devices of `user` other than device `i`.
    fn listed_of(&self, user: usize, i: usize) -> Vec<usize> {
        (0..self.devices.len())
            .filter(|&j| {
                let d = &self.devices[j];
                j != i && d.alive && d.user == user && d.state.own.status == Status::Listed
            })
            .collect()
    }

    /// Device `j` of the writer names its own newest head, and the other person's as `i` has it.
    fn names_own(&mut self, i: usize, chat: usize, j: usize) {
        let of = self.user_of(j);
        let [a, b] = members(chat);
        let second = if a == of { b } else { a };
        let (Some(own), Some(theirs)) = (self.gone_by(j, of), self.gone_by(i, second)) else {
            return;
        };
        let heads = BTreeMap::from([
            (USERS[of].to_owned(), head_of(own)),
            (USERS[second].to_owned(), head_of(theirs)),
        ]);
        let record = self
            .state(i)
            .chats
            .get(CHATS[chat].0)
            .and_then(|c| c.records.last())
            .map_or_else(|| point(1, "x"), Record::point);
        let fact = HeaderFact(facts::HeaderData {
            chat: CHATS[chat].0.into(),
            with: USERS[other(self.user_of(i), chat)].into(),
            user: USERS[of].into(),
            device: self.state(j).own.device.clone(),
            heads,
            record,
        });
        let _ = self.ev(i, Event::Header(fact));
    }

    fn do_all(&mut self, j: usize) {
        for _ in 0..3 {
            for task in self.state(j).todo.clone() {
                self.work(j, task, false);
            }
        }
    }

    fn show(&mut self, i: usize, user: usize, list: &List) {
        let _ = self.ev(
            i,
            Event::Lists {
                user: USERS[user].into(),
                lists: vec![ListFact(list.clone())],
                now: self.now,
                clock: self.now,
            },
        );
    }

    fn evil_add(&mut self, user: usize, list: &mut List, by: &str) {
        let device = self.fresh("evil");
        let add = self.entry(Kind::Add, &device, by);
        self.link(list.entries.last(), &add, false);
        self.made_up.push((user, device.clone(), list.generation));
        self.let_in.insert(device);
        list.entries.push(add);
    }

    /// A taken device names more made-up heads of one list than are kept, a friend's real newer
    /// head comes after them, and then a branch that passes the made-up ones only.
    fn crowd(&mut self, i: usize) {
        let me = self.user_of(i);
        let chat = self.rng.pick(&chats_of(me)).unwrap();
        let of = other(me, chat);
        let taken: Vec<(usize, String, u64)> =
            self.stolen.iter().filter(|s| s.0 == of).cloned().collect();
        let knowing = self.listed_of(of, i);
        let (Some((_, by, _)), Some(j)) = (self.rng.pick(&taken), self.rng.pick(&knowing)) else {
            return;
        };
        self.lists(i, of, false);
        let Some(mut branch) = self.gone_by(i, of).cloned() else {
            return;
        };
        let named = head_of(&branch);
        // Two more devices are let in: a head two entries further on than `i` has.
        for _ in 0..2 {
            self.sign_in(of);
            let new = self.devices.len() - 1;
            self.do_all(new);
            self.lists(j, of, false);
            self.knock(j, 100);
            self.do_all(j);
            self.lists(j, of, false);
        }
        let Some(last) = (1..=branch.entries.len())
            .rev()
            .find(|&n| branch.active_at(n as u64).contains_key(by.as_str()))
        else {
            return;
        };
        branch.entries.truncate(last);
        while branch.entries.len() as u64 <= named.number {
            self.evil_add(of, &mut branch, &by);
        }
        let total = [16, 17, 24, 40][self.rng.below(4)];
        let real = if self.rng.chance(80) {
            total
        } else {
            self.rng.below(total)
        };
        for n in 0..=total {
            if n == real {
                self.names_own(i, chat, j);
            }
            if n == total {
                break;
            }
            let fake = Head {
                number: named.number + 1,
                hash: self.fresh("h"),
                ..named.clone()
            };
            let Some(theirs) = self.gone_by(i, me).map(head_of) else {
                return;
            };
            let heads =
                BTreeMap::from([(USERS[of].to_owned(), fake), (USERS[me].to_owned(), theirs)]);
            let record = self
                .state(i)
                .chats
                .get(CHATS[chat].0)
                .and_then(|c| c.records.last())
                .map_or_else(|| point(1, "x"), Record::point);
            let fact = HeaderFact(facts::HeaderData {
                chat: CHATS[chat].0.into(),
                with: USERS[of].into(),
                user: USERS[of].into(),
                device: by.clone(),
                heads,
                record,
            });
            let _ = self.ev(i, Event::Header(fact));
        }
        self.devices[i].witness.crowded[of] = true;
        self.show(i, of, &branch);
        let message = self.write(i, chat);
        self.send(i, &message, false);
    }

    /// While device `i` waits, another device removes one, whose keys are taken. The server shows
    /// `i` a branch from before, a real header names the newer head, and the taken device lets
    /// `i` in on its branch.
    fn early_word(&mut self, i: usize) {
        let me = self.user_of(i);
        if self.state(i).own.status != Status::Waiting {
            return;
        }
        let chat = self.rng.pick(&chats_of(me)).unwrap();
        let listed = self.listed_of(me, i);
        let Some(j) = self.rng.pick(&listed) else {
            return;
        };
        self.lists(j, me, false);
        let Some(before) = self.gone_by(j, me).cloned() else {
            return;
        };
        let (mine, theirs) = (
            self.state(i).own.device.clone(),
            self.state(j).own.device.clone(),
        );
        let others: Vec<String> = before
            .active()
            .into_keys()
            .filter(|d| *d != mine && *d != theirs && !made_up(d))
            .map(str::to_owned)
            .collect();
        let Some(gone) = self.rng.pick(&others) else {
            return;
        };
        if !self.remove(j, gone.clone()) {
            return;
        }
        self.do_all(j);
        self.lists(j, me, false);
        self.stolen.push((me, gone.clone(), before.generation));
        for of in 0..USERS.len() {
            if of != me {
                self.lists(i, of, false);
            }
        }
        let mut branch = before;
        self.evil_add(me, &mut branch, &gone);
        self.show(i, me, &branch);
        self.names_own(i, chat, j);
        let mut add = self.entry(Kind::Add, &mine, &gone);
        add.seal = self.state(i).own.seal.clone();
        self.link(branch.entries.last(), &add, false);
        branch.entries.push(add);
        self.show(i, me, &branch);
        self.records(i, chat, false);
        let message = self.write(i, chat);
        self.send(i, &message, false);
    }

    /// No honest device signs the removal of another honest one that no person of the account
    /// asked for, or that a device so removed let in.
    fn check_removal(&mut self, user: usize, device: &str) {
        if !self.honest(device) {
            return;
        }
        let mut seen = BTreeSet::new();
        let mut next = vec![device.to_owned()];
        while let Some(at) = next.pop() {
            if self.removal_asked.contains(&(user, at.clone())) {
                return;
            }
            if seen.insert(at.clone()) {
                next.extend(self.adders.get(&at).into_iter().flatten().cloned());
            }
        }
        self.bad("an honest device removed another that no person asked to remove");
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
        let Some(mut key) = self.rng.pick(&keys) else {
            return;
        };
        if self.lie && !self.honest(&key.device) && self.rng.chance(40) {
            let made: Vec<(usize, Head)> = self
                .branches
                .iter()
                .filter(|b| members(chat).contains(&b.0))
                .map(|(u, list)| (*u, head_of(list)))
                .collect();
            if let Some((of, head)) = self.rng.pick(&made) {
                key.heads.insert(USERS[of].to_owned(), head);
            }
        }
        let writer = USERS[key.user];
        let fact = HeaderFact(facts::HeaderData {
            chat: CHATS[chat].0.into(),
            with: USERS[other(self.devices[i].user, chat)].into(),
            user: writer.into(),
            device: key.device.clone(),
            heads: key.heads.clone(),
            record: key.record.clone(),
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
        self.link(list.entries.last(), &entry, true);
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
                // The password was wrong or no answer came: given up, and the server may
                // take it all the same.
                let canceled = faulty && proof && self.rng.chance(15);
                if canceled {
                    self.count("start over canceled");
                    let _ = self.ev(i, Event::CancelStartOver);
                    if self.rng.chance(50) {
                        return;
                    }
                }
                self.honest_starts.insert((user, generation));
                let lists = &self.server.lists[user];
                if lists.is_empty() || proof && lists.keys().all(|g| generation > *g) {
                    let mut entry = self.entry(Kind::First, &me, &me);
                    entry.seal = self.state(i).own.seal.clone();
                    self.link(None, &entry, true);
                    self.server.lists[user].insert(
                        generation,
                        List {
                            generation,
                            entries: vec![entry],
                        },
                    );
                }
                if canceled {
                    return;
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
                self.removal_asked.insert((user, me.clone()));
                self.append(i, Kind::Remove, &me);
                did(self);
            }
            Action::EndSession { device } => {
                // A server that lies may leave the session as it was.
                if !(self.lie && faulty && self.rng.chance(40)) {
                    self.server.waiting[user].remove(&device);
                }
                did(self);
            }
            Action::FetchNote => {
                let Some(note) = self.server.notes.get(&me).cloned() else {
                    did(self);
                    return;
                };
                let left_out = self.lie && faulty && self.rng.chance(30);
                // A note that did not fit every chat: the last ones are counted instead.
                let mut kept = note.chats.len();
                if kept > 0 && self.rng.chance(15) {
                    kept = self.rng.below(kept);
                    self.count("note cut");
                }
                let count = note.left_out + u64::try_from(note.chats.len() - kept).unwrap();
                let mut chats = Vec::new();
                for (chat, with, record) in note.chats.iter().take(kept) {
                    let unknown = left_out && self.rng.chance(60);
                    let device = &mut self.devices[i];
                    if !device
                        .state
                        .chats
                        .get(chat)
                        .is_some_and(|c| c.holds(record))
                    {
                        let how = if unknown {
                            "the note, of a chat not in the list"
                        } else {
                            "the note"
                        };
                        device.witness.encrypted[chat_index(chat)].get_or_insert(how);
                    }
                    chats.push((
                        chat.clone(),
                        (!unknown).then(|| with.clone()),
                        record.clone(),
                    ));
                }
                let device = &mut self.devices[i];
                let (state, witness) = (&device.state, &mut device.witness);
                for (of, head, _) in &note.people {
                    let u = USERS.iter().position(|name| name == of).unwrap();
                    let held = state.people.get(of).and_then(|p| p.newest());
                    witness.first[u] &= held.is_some_and(|l| l.contains(head));
                }
                let mut fact = NoteFact::from_parts(chats, note.people);
                fact.0.left_out = count;
                if self.state(i).own.awaits_note {
                    self.devices[i].witness.unsure = count > 0;
                }
                let _ = self.ev(i, Event::Note(fact));
            }
            Action::AddEntry { device } => {
                if self.devices[i].witness.forked[user].is_some() {
                    self.bad("a device let in while on another branch of my own list");
                }
                if self.devices[i].witness.refused.contains(&device) {
                    self.bad("let in after a No");
                }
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
                self.check_removal(user, &device);
                // A server that lies may hold the removal back.
                if !(self.lie && faulty && self.rng.chance(40)) {
                    self.append(i, Kind::Remove, &device);
                }
                if !lost {
                    self.lists(i, user, false);
                }
            }
            Action::WriteNote { device } => {
                if self.state(i).own.awaits_note {
                    self.bad("a note written by a device without its own");
                }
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
                let removed_here = self.devices[i].witness.removed.get(&device);
                let generation = self.gone_by(i, user).map(|list| list.generation);
                if sealed && removed_here.map(|(of, _)| *of) == generation && generation.is_some() {
                    self.bad("history sealed to a removed device");
                }
                if sealed && self.devices[i].witness.forked[user].is_some() {
                    self.bad("history sealed while on another branch of my own list");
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
            at: self.seq,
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
        let witness = &self.devices[i].witness;
        let encrypted = witness.encrypted[chat].is_some() || witness.pressed_on[chat];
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
        if let Some(how) = witness.encrypted[chat] {
            self.bad(format!("sent readable in a chat shown encrypted [{how}]"));
        } else if written.encrypted {
            self.bad("sent readable, written as encrypted");
        } else if witness.pressed_on[chat] {
            self.bad("sent readable after Turn it on");
        } else if witness.unsure
            && !witness.let_go[chat]
            && !self
                .state(i)
                .chats
                .get(CHATS[chat].0)
                .is_some_and(|c| c.was_on)
        {
            self.bad("sent readable in a chat a cut note left out");
        }
    }

    fn check_sealed(&mut self, i: usize, message: &str, chat: usize) {
        let user = self.user_of(i);
        let witness = &self.devices[i].witness;
        let written = witness.written[message].clone();
        let mut broken = Vec::new();
        for (u, head) in &written.heads {
            if !self.gone_by(i, *u).is_some_and(|l| l.contains(head)) {
                broken.push("sent to a list started over since".to_owned());
            }
        }
        for u in members(chat) {
            let whose = if u == user { "my own" } else { "a friend's" };
            if written.lines[u] != witness.lines[u] {
                broken.push(format!("sent past news of {whose} list without Send"));
            }
            if witness.older[u] {
                broken.push("sealed while the server had an older list".into());
            }
            if let Some(how) = witness.forked[u] {
                broken.push(format!(
                    "sealed to another branch of {whose} list without the button, {how}"
                ));
            }
            let Some(list) = self.gone_by(i, u) else {
                continue;
            };
            if witness.button[u] < witness.hold[u] {
                let after = if u == user && witness.was_me {
                    ", after That was me"
                } else {
                    ""
                };
                broken.push(format!(
                    "sealed on {whose} list past {}, without the button{after}",
                    witness.held_how[u]
                ));
            }
            if witness
                .open
                .iter()
                .any(|(of, h)| *of == u && h.after(&list.head()))
            {
                broken.push(
                    if witness.crowded[u] {
                        "forgot a real named head because others were named"
                    } else if witness
                        .open
                        .iter()
                        .any(|(of, h)| *of == u && h.generation > list.generation)
                    {
                        "sealed though a newer generation was named"
                    } else {
                        "sealed though a newer list was named"
                    }
                    .into(),
                );
            }
            for device in list.active().into_keys() {
                if witness
                    .removed
                    .get(device)
                    .is_some_and(|(g, at)| *g == list.generation && witness.button[user] < *at)
                {
                    broken.push("sealed to a device the person removed".into());
                }
                if let Some((at, of)) = self.removed_by_word(i, device, list.generation)
                    && witness.button[of] < at
                {
                    broken.push("sealed to a device an honest one said was removed".into());
                }
                let covered = if u == user {
                    written.lines[u] > 0
                } else {
                    witness.lined[u].as_ref().is_some_and(|h| list.contains(h))
                };
                if made_up(device) && !self.let_in.contains(device) && !witness.first[u] && !covered
                {
                    broken.push(format!(
                        "sealed to a made-up device of {whose} without a line"
                    ));
                }
            }
        }
        for why in broken {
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
            Gate::Blocked(blocked) => {
                let name = format!("{blocked:?}");
                let name = name.split([' ', '{']).next().unwrap().to_owned();
                if self.held.insert((message.to_owned(), name.clone())) {
                    self.count(format!("not sent: {name}"));
                }
                return Some(blocked);
            }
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
            if !lying && on || lying && faulty && self.rng.chance(10) {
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
            held.at = written.at;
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

    fn use_server(&mut self, i: usize, screen: UseScreen) {
        let user = screen.user;
        let person = self.state(i).people.get(USERS[user]);
        let now = (
            self.gone_by(i, user).map(head_of),
            person.and_then(|p| p.offered.as_ref().map(head_of)),
        );
        let old = now != (screen.gone_by.clone(), screen.offered.clone());
        let message = screen.message;
        let answer = self.ev(
            i,
            Event::TapUseServerDevices {
                user: USERS[user].into(),
                head: screen.gone_by.clone(),
                claims: screen.claims,
                claims_over: screen.claims_over,
                offered: screen.offered,
                message: Some(message.clone()),
            },
        );
        if answer == Answer::Stale {
            return;
        }
        if old {
            self.bad("the button taken from an old screen");
        }
        let head = self.gone_by(i, user).map(head_of);
        let seq = self.seq;
        let witness = &mut self.devices[i].witness;
        let line = witness.lines[user];
        if let Some(written) = witness.written.get_mut(&message) {
            written.at = seq;
            written.lines[user] = line;
            written.heads.retain(|(u, _)| *u != user);
            written.heads.extend(head.map(|h| (user, h)));
        }
    }

    fn use_screen(&self, i: usize, user: usize, message: &str) -> UseScreen {
        let person = self.state(i).people.get(USERS[user]);
        UseScreen {
            user,
            gone_by: self.gone_by(i, user).map(head_of),
            claims: claims_of(person),
            claims_over: person.is_some_and(|p| p.claims_over),
            offered: person.and_then(|p| p.offered.as_ref().map(head_of)),
            message: message.to_owned(),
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
            self.devices[i].witness.encrypted[chat] = None;
            self.devices[i].witness.pressed_on[chat] = false;
        }
        let _ = self.ev(
            i,
            Event::TapWriteReadable {
                chat: CHATS[chat].0.into(),
                with: USERS[with].into(),
                record: Some(record),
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
                let screen = self.use_screen(i, u, message);
                self.use_server(i, screen);
            }
            Some(Blocked::FinishingSetup) => {
                self.devices[i].witness.let_go[chat] = true;
                self.devices[i].witness.encrypted[chat] = None;
                self.devices[i].witness.pressed_on[chat] = false;
                let _ = self.ev(
                    i,
                    Event::TapWriteReadable {
                        chat: CHATS[chat].0.into(),
                        with: USERS[with].into(),
                        record: None,
                    },
                );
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
            if percent < 100 && self.rng.chance(12) {
                let device = self.state(i).own.adding.keys().next().cloned();
                if let Some(device) = device {
                    let _ = self.ev(i, Event::TapNo { device });
                }
            }
            match answer {
                // The button beside the question.
                Answer::Doubt if percent == 100 => {
                    let claims = claims_of(self.state(i).people.get(USERS[user]));
                    let claims_over = self.state(i).people[USERS[user]].claims_over;
                    let offered = self.state(i).people[USERS[user]].offered.as_ref();
                    let offered = offered.map(head_of);
                    let head = self.gone_by(i, user).map(head_of);
                    let _ = self.ev(
                        i,
                        Event::TapUseServerDevices {
                            user: USERS[user].into(),
                            head,
                            claims,
                            claims_over,
                            offered,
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

    /// The tap "No" on a device that waits, or was said yes to.
    fn say_no(&mut self, i: usize) {
        let user = self.user_of(i);
        let mut all: Vec<String> = self.server.waiting[user].iter().cloned().collect();
        all.extend(self.state(i).own.adding.keys().cloned());
        all.retain(|device| *device != self.state(i).own.device);
        if let Some(device) = self.rng.pick(&all) {
            let _ = self.ev(i, Event::TapNo { device });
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
            let at = self.seq;
            self.devices[i]
                .witness
                .removed
                .insert(device, (generation, at));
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
                if members(chat).contains(&u) && (person.claimed() || person.offered.is_some()) {
                    screens.push(Screen::UseServer(self.use_screen(i, u, message)));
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
        let dialogs: Vec<Screen> = screens
            .iter()
            .filter(|s| matches!(s, Screen::UseServer(_)))
            .cloned()
            .collect();
        if !dialogs.is_empty() && self.rng.chance(60) {
            screens = dialogs;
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
            Screen::UseServer(screen) => self.use_server(i, screen),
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
        match self.rng.below(131) {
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
                let witness = &mut self.devices[i].witness;
                // Kept in every state, in place of an "off" that waits.
                witness.off_tapped[chat] = None;
                witness.pressed_on[chat] = true;
                self.turn(i, chat, true);
            }
            24..26 => {
                let state = self.state(i);
                if state.own.status == Status::Listed
                    && !state.own.unreadable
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
                self.devices[i].witness.pressed_on[chat] = false;
            }
            27..30 => self.question(i, chat),
            30..32 => self.tap_remove_one(i),
            32 => {
                let answer = self.ev(i, Event::TapSignOut);
                if answer == Answer::LastDevice && self.rng.chance(60) {
                    let tap = if self.rng.chance(50) {
                        Event::TapSignOutDelete
                    } else {
                        Event::TapSignOutKeep
                    };
                    let _ = self.ev(i, tap);
                }
            }
            33 => {
                // A device that is signed out has no such button.
                if self.rng.chance(50) && self.state(i).own.status != Status::Removed {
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
                if self.state(i).stopped_by() == Some(StoppedBy::Forked) {
                    let screen = self.use_screen(i, user, "");
                    self.use_server(i, screen);
                } else {
                    let _ = self.ev(i, Event::TapThatWasMe);
                }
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
                    self.restored = true;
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
            111..115 => {
                if self.lie {
                    self.branch(i);
                }
            }
            115 => {
                if self.lie {
                    self.taken_removes();
                }
            }
            116..118 => self.say_no(i),
            123 if self.lie && self.rng.chance(30) => self.start_over_lie(i),
            124 if self.lie && self.rng.chance(30) => self.passing_list(i),
            125 if self.lie && self.rng.chance(30) => self.branch_removes(i),
            128 if self.lie && self.rng.chance(20) => self.early_word(i),
            129 if self.lie && self.rng.chance(20) => self.crowd(i),
            130 if self.lie && self.rng.chance(40) => self.canceled_and_back(i),
            // Also before the new keys are made, and twice.
            126..128 if self.state(i).own.starting.is_some() => {
                self.count("start over canceled");
                let _ = self.ev(i, Event::CancelStartOver);
                if self.rng.chance(20) {
                    let _ = self.ev(i, Event::CancelStartOver);
                }
            }
            118..120 => {
                let readable = self.rng.chance(65);
                let _ = self.ev(i, Event::KeysReadable { readable });
            }
            120..123 => self.tap_screen(i),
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
        let me = self.state(i).own.device.clone();
        let mut others: Vec<String> = self
            .gone_by(i, user)
            .map(|l| {
                l.active()
                    .into_keys()
                    .filter(|d| *d != me)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if self.rng.chance(15) {
            others = self.state(i).own.adding.keys().cloned().collect();
            others.extend(self.server.waiting[user].iter().cloned());
            others.retain(|device| *device != me);
        }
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
                if self.state(i).own.unreadable {
                    let _ = self.ev(i, Event::KeysReadable { readable: true });
                }
                for u in 0..USERS.len() {
                    self.lists(i, u, false);
                }
                for chat in chats_of(self.user_of(i)) {
                    self.records(i, chat, false);
                }
                if self.state(i).own.status == Status::Stopped {
                    // A stop that was a lie is answered with "Start over".
                    let tap = if self.devices[i].witness.lied {
                        Event::TapStartOver {
                            proven: true,
                            sealed: true,
                            now: self.now,
                            clock: self.now,
                        }
                    } else if self.state(i).stopped_by() == Some(StoppedBy::Forked) {
                        let screen = self.use_screen(i, self.user_of(i), "");
                        self.count("tap to come free: stopped");
                        self.use_server(i, screen);
                        self.knock(i, 100);
                        continue;
                    } else {
                        Event::TapThatWasMe
                    };
                    self.count(if self.devices[i].witness.lied {
                        "tap to come free: Start over"
                    } else {
                        "tap to come free: stopped"
                    });
                    let _ = self.ev(i, tap);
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
                        self.count("tap to come free: button beside a message");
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
    /// Questions, lines and holds.
    asked: [u64; 3],
    broken: BTreeSet<String>,
    log: Vec<String>,
    counts: BTreeMap<String, u64>,
    restored: bool,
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
        seq: 1,
        removals: HashMap::new(),
        taken_in: HashMap::new(),
        let_by: HashMap::new(),
        removal_asked: BTreeSet::new(),
        adders: HashMap::new(),
        honest_starts: BTreeSet::new(),
        branches: Vec::new(),
        asked: HashSet::new(),
        lined: 0,
        held: HashSet::new(),
        measure: std::env::var_os("E2EE_MEASURE").is_some(),
        broken: BTreeSet::new(),
        log: log.then(Vec::new),
        counts: BTreeMap::new(),
        restored: false,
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
        broken: world.broken,
        asked: [
            world.asked.len() as u64,
            world.lined,
            world.held.len() as u64,
        ],
        log: world.log.unwrap_or_default(),
        counts: world.counts,
        restored: world.restored,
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
    asked: [u64; 3],
    broken: BTreeMap<String, (u64, u64)>,
    ends: BTreeMap<String, u64>,
    failed: Vec<(u64, String)>,
    /// Without and with a restore of the server: runs, and what was counted.
    counted: [(u64, BTreeMap<String, u64>); 2],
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
                let mut asked = [0; 3];
                let mut broken = BTreeMap::new();
                let mut counted: [(u64, BTreeMap<String, u64>); 2] = Default::default();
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
                            let part = &mut counted[usize::from(outcome.restored)];
                            part.0 += 1;
                            for (what, n) in outcome.counts {
                                *part.1.entry(what).or_default() += n;
                            }
                            for why in outcome.broken {
                                let entry = broken.entry(why).or_insert((0u64, seed));
                                entry.0 += 1;
                                entry.1 = entry.1.min(seed);
                            }
                            for (sum, n) in asked.iter_mut().zip(outcome.asked) {
                                *sum += n;
                            }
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
                for (why, (n, seed)) in broken {
                    let entry = total.broken.entry(why).or_insert((0, seed));
                    entry.0 += n;
                    entry.1 = entry.1.min(seed);
                }
                for (sum, n) in total.asked.iter_mut().zip(asked) {
                    *sum += n;
                }
                total.failed.append(&mut failed);
                for (sum, part) in total.counted.iter_mut().zip(counted) {
                    sum.0 += part.0;
                    for (what, n) in part.1 {
                        *sum.1.entry(what).or_default() += n;
                    }
                }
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
    for (why, (n, seed)) in &total.broken {
        println!("  {n:>10}  BROKEN {why} (first seed {seed})");
    }
    if !lie {
        for ((runs, counts), which) in total
            .counted
            .iter()
            .zip(["without a restore", "with a restore"])
        {
            println!("  per 1,000 runs {which} ({runs} runs):");
            for (what, n) in counts {
                println!(
                    "  {:>10.2}  {what}",
                    *n as f64 * 1000.0 / (*runs).max(1) as f64
                );
            }
        }
    }
    let [questions, lines, holds] = total
        .asked
        .map(|n| n as f64 * 1000.0 / total.sent.max(1) as f64);
    println!("  per 1,000 messages: {questions:.1} questions, {lines:.1} lines, {holds:.1} holds");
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
