//! Random runs of the rules against a fake server: several people with several devices, requests
//! that are lost, repeated, late or out of order, restarts, a server restored from a backup and
//! written to again, and a server that lies. Everything comes from one seed: a failing run prints
//! it and its last steps.
//!
//! - `E2EE_RUNS`: how many runs of each kind (default 5000).
//! - `E2EE_SEED`: run only this seed.
//!
//! Lists and records here are the facts the readers would pass; signatures are stood in for by
//! the fake server only making what a holder of the right key could make.
//!
//! What must hold:
//! - nothing is sent readable where this device saw encryption and its person did not let go;
//! - no waiting message is sent to a list started over or forked since, without "Send";
//! - no key is sealed to anything but an active entry of the lists the sender goes by, nor to a
//!   device removed from them, unless a "started over" was shown since;
//! - with an honest server, however unlucky: in the end every device can send and every key a
//!   listed device holds can reach that person's other devices.

use semaphore_e2ee::rules::{
    Action, Blocked, ChatEvent, EntryFact, Event, Gate, Head, KeyPlan, ListFact, Mode, Point,
    RecordFact, State, Status, Switching,
};
use semaphore_e2ee::{Kind, Role};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};

const USERS: [&str; 3] = ["anna", "bob", "cara"];
const CHATS: [(&str, usize, usize); 2] = [("ab", 0, 1), ("ac", 0, 2)];
const STEPS: u32 = 260;

/// Sends left blocked at the end of honest runs for a reason the rules can't remove, by reason:
/// the four functions, in this order, in `nobody_stuck`.
static GAPS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len())].clone())
    }
}

/// A record as the server holds it.
#[derive(Clone)]
struct Stored {
    hash: String,
    on: bool,
    user: usize,
    device: String,
}

#[derive(Clone)]
struct Key {
    chat: usize,
    record: Point,
    heads: Vec<(String, Head)>,
    device: String,
    seals: BTreeSet<String>,
}

/// What a backup holds.
#[derive(Clone, Default)]
struct Server {
    /// Per user, one list per generation.
    lists: [Vec<ListFact>; 3],
    records: [Vec<Stored>; 2],
    keys: BTreeMap<String, Key>,
    waiting: [BTreeSet<String>; 3],
    notes: BTreeMap<String, Event>,
}

#[derive(Clone)]
struct Device {
    user: usize,
    state: State,
    alive: bool,
}

/// What the run remembers about a device, apart from the rules.
#[derive(Clone, Default)]
struct Witness {
    /// Records this device was shown.
    seen: BTreeSet<String>,
    /// Records this device saw named by a header.
    heard: BTreeSet<String>,
    /// Per chat: it saw encryption and nobody of its person let go since.
    encrypted: [bool; 2],
    /// Per chat: the highest record a header named.
    named: [u32; 2],
    /// Per draft: written while encrypted, and the lists gone by then.
    drafts: BTreeMap<String, (bool, Vec<(usize, Head)>)>,
    /// Per user: devices removed from lists gone by since the last "started over".
    removed: [BTreeSet<String>; 3],
}

struct World {
    rng: Rng,
    lying: bool,
    server: Server,
    backup: Option<Server>,
    past: VecDeque<Server>,
    /// Every record ever signed, by hash: what handing one back gives the server.
    signed: BTreeMap<String, Stored>,
    devices: Vec<Device>,
    witness: Vec<Witness>,
    queue: Vec<(usize, Action)>,
    now: u64,
    serial: u32,
    log: VecDeque<String>,
    sent: u32,
    sealed: u32,
}

type Check = Result<(), String>;

fn entry(hash: String, kind: Kind, role: Role, device: &str) -> EntryFact {
    EntryFact {
        hash,
        kind,
        role,
        device: device.into(),
        seal: format!("s-{device}"),
    }
}

fn point(number: u32, record: &Stored) -> Point {
    Point {
        number,
        hash: record.hash.clone(),
    }
}

impl World {
    fn new(seed: u64, lying: bool) -> Self {
        let mut world = Self {
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            lying,
            server: Server::default(),
            backup: None,
            past: VecDeque::new(),
            signed: BTreeMap::new(),
            devices: Vec::new(),
            witness: Vec::new(),
            queue: Vec::new(),
            now: 1_000_000,
            serial: 0,
            log: VecDeque::new(),
            sent: 0,
            sealed: 0,
        };
        for user in 0..3 {
            world.sign_in(user);
        }
        // Most runs begin with the chats already switched on.
        if !seed.is_multiple_of(4) {
            for (c, (_, a, _)) in CHATS.into_iter().enumerate() {
                world.queue_first();
                world.chat_event(a, c, ChatEvent::TapTurnOn);
            }
            while !world.queue.is_empty() {
                let (who, action) = world.queue.remove(0);
                world.perform(who, action).expect("setting up");
            }
            for d in 0..3 {
                for (c, (_, a, b)) in CHATS.into_iter().enumerate() {
                    if [a, b].contains(&world.devices[d].user) {
                        for user in [a, b] {
                            world.give_lists(d, user, false);
                        }
                        world.give_records(d, c, false);
                    }
                }
            }
        }
        world
    }

    /// Let what waits in the queue reach the server, so that this device has its list.
    fn queue_first(&mut self) {
        while !self.queue.is_empty() {
            let (who, action) = self.queue.remove(0);
            self.perform(who, action).expect("setting up");
        }
    }

    fn fresh(&mut self, what: &str) -> String {
        self.serial += 1;
        format!("{what}{}", self.serial)
    }

    fn note(&mut self, text: String) {
        if self.log.len()
            == if std::env::var("E2EE_SEED").is_ok() {
                4000
            } else {
                25
            }
        {
            self.log.pop_front();
        }
        self.log.push_back(text);
    }

    fn name(&self, d: usize) -> String {
        self.devices[d].state.own().device.clone()
    }

    fn sign_in(&mut self, user: usize) {
        let id = self.fresh("d");
        let state = State::new(USERS[user].into(), id.clone(), format!("s-{id}"));
        self.devices.push(Device {
            user,
            state,
            alive: true,
        });
        self.witness.push(Witness::default());
        let d = self.devices.len() - 1;
        self.note(format!("{d} signs in for {}", USERS[user]));
        self.give_lists(d, user, false);
    }

    fn feed(&mut self, d: usize, event: Event) {
        let chats = self.before(d);
        let actions = self.devices[d].state.apply(event.clone());
        self.note(format!("{d} {event:?} -> {actions:?}"));
        self.after(d, chats, &actions);
        for action in actions {
            match action {
                // Local: done at once.
                Action::NewKeys { .. } => {
                    let id = self.fresh("d");
                    self.feed(
                        d,
                        Event::Keys {
                            device: id.clone(),
                            seal: format!("s-{id}"),
                        },
                    );
                }
                Action::DeleteKeys => self.devices[d].alive = false,
                other => self.queue.push((d, other)),
            }
        }
    }

    /// The lists a device goes by, to see what an event changed.
    fn before(&self, d: usize) -> Vec<Option<ListFact>> {
        USERS
            .iter()
            .map(|user| {
                self.devices[d]
                    .state
                    .person(user)
                    .and_then(|p| p.newest().cloned())
            })
            .collect()
    }

    fn after(&mut self, d: usize, before: Vec<Option<ListFact>>, actions: &[Action]) {
        let now = self.before(d);
        for user in 0..3 {
            let over = actions.iter().any(|a| {
                matches!(a, Action::StartedOver { user: u } if u == USERS[user])
                    || matches!(a, Action::SayStartedElsewhere) && user == self.devices[d].user
            });
            if over {
                self.witness[d].removed[user].clear();
            }
            if let Some(list) = &now[user]
                && before[user].as_ref() != Some(list)
            {
                for e in &list.entries {
                    if e.kind == Kind::Remove {
                        self.witness[d].removed[user].insert(e.device.clone());
                    }
                }
                // A list that replaced another is a new start.
                if let Some(old) = &before[user]
                    && !list.contains(&old.head())
                {
                    self.witness[d].removed[user] = list
                        .entries
                        .iter()
                        .filter(|e| e.kind == Kind::Remove)
                        .map(|e| e.device.clone())
                        .collect();
                }
            }
        }
    }

    // ---- what the server shows ----

    fn view(&mut self) -> Server {
        // A late answer shows the server as it was a while ago.
        if self.rng.chance(6)
            && let Some(old) = self.past.get(self.rng.below(self.past.len()))
        {
            return old.clone();
        }
        self.server.clone()
    }

    fn newest_list(server: &Server, user: usize) -> Option<&ListFact> {
        server.lists[user].iter().max_by_key(|l| l.generation)
    }

    fn give_lists(&mut self, d: usize, user: usize, faulty: bool) {
        let view = if faulty {
            self.view()
        } else {
            self.server.clone()
        };
        let mut lists = view.lists[user].clone();
        if self.lying && faulty && self.rng.chance(45) {
            lists = self.forge(lists);
        }
        self.feed(
            d,
            Event::Lists {
                user: USERS[user].into(),
                lists,
                now: self.now,
                clock: self.now,
            },
        );
    }

    /// What a server that rewrites things can show: shorter, older, started over with its own
    /// device, or forked by a device that once held a key.
    fn forge(&mut self, mut lists: Vec<ListFact>) -> Vec<ListFact> {
        let Some(mut list) = self.rng.pick(&lists) else {
            return lists;
        };
        match self.rng.below(4) {
            0 => {
                let keep = 1 + self.rng.below(list.entries.len());
                list.entries.truncate(keep);
                vec![list]
            }
            1 => vec![list],
            2 => {
                let generation = lists.iter().map(|l| l.generation).max().unwrap_or(0) + 1;
                let device = self.fresh("evil");
                let hash = self.fresh("h");
                lists.push(ListFact {
                    generation,
                    entries: vec![entry(hash, Kind::First, Role::App, &device)],
                });
                lists
            }
            _ => {
                let keep = 1 + self.rng.below(list.entries.len());
                list.entries.truncate(keep);
                let device = self.fresh("evil");
                let hash = self.fresh("h");
                list.entries
                    .push(entry(hash, Kind::Add, Role::App, &device));
                vec![list]
            }
        }
    }

    fn give_records(&mut self, d: usize, c: usize, faulty: bool) {
        let view = if faulty {
            self.view()
        } else {
            self.server.clone()
        };
        let mut records = view.records[c].clone();
        let mut sound = true;
        if self.lying && faulty && self.rng.chance(45) {
            match self.rng.below(3) {
                0 => records.truncate(self.rng.below(records.len() + 1)),
                1 => sound = false,
                _ => {
                    // A branch of its own, signed by a device that once held a key.
                    let keep = self.rng.below(records.len() + 1);
                    if let Some(mut one) = self.rng.pick(&records) {
                        records.truncate(keep);
                        one.hash = self.fresh("r");
                        one.on = self.rng.chance(50);
                        records.push(one);
                    }
                }
            }
        }
        let me = self.devices[d].user;
        let state = &self.devices[d].state;
        let mut chain = Vec::new();
        for (record, number) in records.iter().zip(1u32..) {
            let person = state.person(USERS[record.user]);
            // A record signed by a device no accepted list names waits for one.
            if !person.is_some_and(|p| p.lists.iter().any(|l| l.names(&record.device))) {
                sound = false;
                break;
            }
            let active = person
                .and_then(|p| p.newest())
                .is_some_and(|l| l.find_active(&record.device).is_some());
            chain.push(RecordFact {
                number,
                hash: record.hash.clone(),
                kind: if record.on {
                    Switching::On
                } else {
                    Switching::Off
                },
                mine: record.user == me,
                counts: record.on || active,
                bytes: record.hash.clone(),
            });
        }
        // The witness: what this shows the device that it had not seen.
        let witness = &mut self.witness[d];
        for record in &chain {
            if witness.seen.insert(record.hash.clone()) && record.counts {
                if record.kind == Switching::On {
                    witness.encrypted[c] = true;
                } else if record.mine && record.number >= witness.named[c] {
                    witness.encrypted[c] = false;
                }
            }
        }
        self.chat_event(d, c, ChatEvent::Records { chain, sound });
    }

    fn chat_event(&mut self, d: usize, c: usize, event: ChatEvent) {
        let (chat, a, b) = CHATS[c];
        let with = if self.devices[d].user == a { b } else { a };
        self.feed(
            d,
            Event::Chat {
                chat: chat.into(),
                with: USERS[with].into(),
                event,
            },
        );
    }

    /// The header of some message, maybe an old one.
    fn give_header(&mut self, d: usize, c: usize) {
        let view = self.view();
        let keys: Vec<Key> = view
            .keys
            .values()
            .filter(|k| k.chat == c)
            .cloned()
            .collect();
        let Some(key) = self.rng.pick(&keys) else {
            return;
        };
        let me = self.devices[d].user;
        for (user, head) in &key.heads {
            let u = USERS.iter().position(|n| n == user).expect("a user");
            if u == me {
                let newest = self.rng.chance(50);
                let at = self.now.saturating_sub(self.rng.below(1000) as u64);
                self.feed(
                    d,
                    Event::NamedMyHead {
                        chat: CHATS[c].0.into(),
                        head: head.clone(),
                        newest,
                        at,
                    },
                );
                continue;
            }
            let person = self.devices[d].state.person(user);
            let known = person.is_some_and(|p| p.lists.iter().any(|l| l.contains(head)));
            // Signed by a device this one knows.
            let signed = person.is_some_and(|p| p.lists.iter().any(|l| l.names(&key.device)));
            if !known && signed {
                self.feed(
                    d,
                    Event::NamedHead {
                        user: user.clone(),
                        head: head.clone(),
                    },
                );
            }
        }
        // Only a header whose writer's head is known passes its reader.
        let writer = key.heads.iter().find(|(user, head)| {
            self.devices[d].state.person(user).is_some_and(|p| {
                p.lists.iter().any(|l| {
                    l.contains(head)
                        && l.active_at(head.number)
                            .iter()
                            .any(|e| e.device == key.device)
                })
            })
        });
        if writer.is_some() {
            let witness = &mut self.witness[d];
            // A header of a record already taken says nothing new.
            if !witness.seen.contains(&key.record.hash)
                && witness.heard.insert(key.record.hash.clone())
            {
                witness.encrypted[c] = true;
                witness.named[c] = witness.named[c].max(key.record.number);
            }
            self.chat_event(d, c, ChatEvent::Header { record: key.record });
        }
    }

    // ---- what the app does when the rules say so ----

    /// Put `list` on the server if it continues what is there.
    fn upload(&mut self, user: usize, list: ListFact) {
        let stored = &mut self.server.lists[user];
        match stored.iter_mut().find(|l| l.generation == list.generation) {
            Some(old) => {
                if list.contains(&old.head()) {
                    *old = list;
                }
            }
            None => {
                if stored.iter().all(|l| l.generation < list.generation) {
                    stored.push(list);
                }
            }
        }
    }

    /// Append an entry signed by this device, to the server's newest list if it may.
    fn append(&mut self, d: usize, kind: Kind, role: Role, device: &str) -> bool {
        let user = self.devices[d].user;
        let me = self.name(d);
        let Some(mut list) = Self::newest_list(&self.server, user).cloned() else {
            return false;
        };
        let known = list.names(device);
        let active = list.find_active(device).cloned();
        let role = active.as_ref().map_or(role, |e| e.role);
        let apps = list.active().iter().filter(|e| e.role == Role::App).count();
        let allowed = list.find_active(&me).is_some()
            && match kind {
                Kind::Add => !known && (role != Role::App || apps < 10),
                _ => active.is_some(),
            };
        if allowed {
            let hash = self.fresh("h");
            list.entries.push(entry(hash, kind, role, device));
            self.upload(user, list);
        }
        allowed
    }

    fn perform(&mut self, d: usize, action: Action) -> Check {
        let user = self.devices[d].user;
        let me = self.name(d);
        match action {
            Action::Register | Action::Consent { .. } => {
                self.server.waiting[user].insert(me);
            }
            Action::StartList { generation } => {
                let higher = self.server.lists[user]
                    .iter()
                    .all(|l| l.generation < generation);
                // Without a list, or with proof and a higher one.
                if higher {
                    let hash = self.fresh("h");
                    self.server.lists[user].push(ListFact {
                        generation,
                        entries: vec![entry(hash, Kind::First, Role::App, &me)],
                    });
                }
                self.give_lists(d, user, false);
            }
            Action::FetchLists { user } => {
                let u = USERS.iter().position(|n| *n == user).expect("a user");
                self.give_lists(d, u, true);
            }
            Action::FetchRecords { chat } => {
                let c = CHATS.iter().position(|x| x.0 == chat).expect("a chat");
                self.give_records(d, c, true);
            }
            Action::FetchNote => {
                if let Some(note) = self.server.notes.get(&me).cloned() {
                    self.feed(d, note);
                }
            }
            Action::HandBackEntries {
                user, generation, ..
            } => {
                let u = USERS.iter().position(|n| *n == user).expect("a user");
                let list = self.devices[d]
                    .state
                    .person(&user)
                    .and_then(|p| p.lists.iter().find(|l| l.generation == generation))
                    .cloned();
                let there = self.server.lists[u]
                    .iter()
                    .any(|l| l.generation == generation);
                if let Some(list) = list
                    && there
                {
                    self.upload(u, list);
                }
            }
            Action::HandBackList { .. } => {
                if let Some(list) = self.devices[d]
                    .state
                    .person(USERS[user])
                    .and_then(|p| p.newest().cloned())
                {
                    self.upload(user, list);
                }
            }
            Action::HandBackRecords { chat, .. } => {
                let c = CHATS.iter().position(|x| x.0 == chat).expect("a chat");
                let Some(mine) = self.devices[d].state.chat(&chat) else {
                    return Ok(());
                };
                let server = &self.server.records[c];
                let have = server.len();
                if mine.records.len() > have
                    && server
                        .iter()
                        .zip(&mine.records)
                        .all(|(s, m)| s.hash == m.hash)
                {
                    // A record's bytes say what it is; here they are its hash. The server checks
                    // one handed back as it checks any: the signer must be on a list it has.
                    for record in &mine.records[have..] {
                        let Some(known) = self.signed.get(&record.bytes).filter(|known| {
                            self.server.lists[known.user]
                                .iter()
                                .any(|l| l.names(&known.device))
                        }) else {
                            break;
                        };
                        self.server.records[c].push(known.clone());
                    }
                }
            }
            Action::SignRecord { chat, on, after } => {
                let c = CHATS.iter().position(|x| x.0 == chat).expect("a chat");
                let active = Self::newest_list(&self.server, user)
                    .is_some_and(|l| l.find_active(&me).is_some());
                let newest = self.server.records[c]
                    .last()
                    .map(|r| point(self.server.records[c].len() as u32, r));
                if active && newest == after {
                    let hash = self.fresh("r");
                    let record = Stored {
                        hash: hash.clone(),
                        on,
                        user,
                        device: me,
                    };
                    self.signed.insert(hash, record.clone());
                    self.server.records[c].push(record);
                }
                self.give_records(d, c, false);
            }
            Action::AskNewDevice { device } => {
                if self.rng.chance(85) {
                    let history = self.rng.chance(60);
                    self.feed(
                        d,
                        Event::TapYes {
                            device,
                            consent_ok: true,
                            history,
                        },
                    );
                }
            }
            Action::AddEntry { device } => {
                if self.append(d, Kind::Add, Role::App, &device) {
                    self.server.waiting[user].remove(&device);
                    self.give_lists(d, user, false);
                }
            }
            Action::AddRecovery { device } => {
                if self.append(d, Kind::Add, Role::Recovery, &device) {
                    self.give_lists(d, user, false);
                }
            }
            Action::RemoveEntry { device } => {
                if self.append(d, Kind::Remove, Role::App, &device) {
                    for key in self.server.keys.values_mut() {
                        key.seals.remove(&device);
                    }
                    self.server.waiting[user].remove(&device);
                    self.give_lists(d, user, false);
                }
            }
            Action::WriteNote { device } => {
                let state = &self.devices[d].state;
                let chats = CHATS
                    .iter()
                    .filter_map(|(chat, a, b)| {
                        let with = if user == *a { *b } else { *a };
                        let known = state.chat(chat)?;
                        let record = known.records.last()?;
                        Some((
                            (*chat).to_owned(),
                            USERS[with].to_owned(),
                            Point {
                                number: record.number,
                                hash: record.hash.clone(),
                            },
                        ))
                    })
                    .collect();
                let people = USERS
                    .iter()
                    .filter_map(|u| Some(((*u).to_owned(), state.person(u)?.newest()?.head())))
                    .collect();
                self.server
                    .notes
                    .entry(device)
                    .or_insert(Event::Note { chats, people });
            }
            Action::SealHistory { device, from } => {
                let done = self.hand_over(d, &device)?;
                self.feed(
                    d,
                    Event::HistorySent {
                        device,
                        done: from + done,
                        rest: false,
                    },
                );
            }
            Action::DeleteOwnSeal { key } => {
                if let Some(key) = self.server.keys.get_mut(&key) {
                    key.seals.remove(&me);
                }
            }
            Action::EndSession { device } => {
                self.server.waiting[user].remove(&device);
            }
            Action::WarnLastDevice => {
                let tap = if self.rng.chance(70) {
                    Event::TapSignOutKeep
                } else {
                    Event::TapSignOutDelete
                };
                self.feed(d, tap);
            }
            Action::AskProof { .. } => {}
            _ => {}
        }
        Ok(())
    }

    /// "Send older messages": every key this device can open, to `target`.
    fn hand_over(&mut self, d: usize, target: &str) -> Result<u32, String> {
        let me = self.name(d);
        let keys: Vec<String> = self
            .server
            .keys
            .iter()
            .filter(|(_, key)| key.seals.contains(&me))
            .map(|(name, _)| name.clone())
            .collect();
        let mut done = 0;
        for name in keys {
            let heads = self.server.keys[&name].heads.clone();
            if self.devices[d].state.may_hand_over(&heads, target) {
                self.check_target(d, self.devices[d].user, target)?;
                if let Some(key) = self.server.keys.get_mut(&name) {
                    key.seals.insert(target.into());
                    done += 1;
                }
            }
        }
        Ok(done)
    }

    /// A seal goes only to an active entry of the list gone by, never to a removed device.
    fn check_target(&self, d: usize, user: usize, target: &str) -> Check {
        let list = self.devices[d]
            .state
            .person(USERS[user])
            .and_then(|p| p.newest());
        if list.is_none_or(|l| l.find_active(target).is_none()) {
            return Err(format!(
                "device {d} sealed to {target}, not active on the list it goes by for {}",
                USERS[user]
            ));
        }
        if self.witness[d].removed[user].contains(target) {
            return Err(format!("device {d} sealed to the removed device {target}"));
        }
        Ok(())
    }

    // ---- sending ----

    fn write(&mut self, d: usize, c: usize) -> String {
        let message = self.fresh("m");
        let (chat, a, b) = CHATS[c];
        let user = self.devices[d].user;
        let with = if user == a { b } else { a };
        let heads = [a, b]
            .iter()
            .filter_map(|u| {
                let list = self.devices[d].state.person(USERS[*u])?.newest()?;
                Some((*u, list.head()))
            })
            .collect();
        let witness = &mut self.witness[d];
        let written = (witness.encrypted[c], heads);
        witness.drafts.insert(message.clone(), written);
        self.feed(
            d,
            Event::Write {
                message: message.clone(),
                chat: chat.into(),
                with: USERS[with].into(),
            },
        );
        message
    }

    /// Ask the gate and do what it says. Returns the answer.
    fn send(&mut self, d: usize, message: &str) -> Result<Gate, String> {
        let Some(chat) = self.devices[d].state.draft(message).map(|x| x.chat.clone()) else {
            return Ok(Gate::Blocked(Blocked::NoDraft));
        };
        let c = CHATS.iter().position(|x| x.0 == chat).expect("a chat");
        let now = self.now;
        let gate = self.devices[d].state.outgoing(message, now);
        self.note(format!("{d} gate {message} {gate:?}"));
        let (written_encrypted, heads) = self.witness[d].drafts[message].clone();
        match &gate {
            Gate::Blocked(_) => return Ok(gate),
            Gate::Readable => {
                if written_encrypted || self.witness[d].encrypted[c] {
                    return Err(format!("device {d} sent {message} readable"));
                }
                self.sent += 1;
            }
            Gate::Sealed(plan) => {
                for (user, then) in &heads {
                    let list = self.devices[d]
                        .state
                        .person(USERS[*user])
                        .and_then(|p| p.newest());
                    if list.is_none_or(|l| !l.contains(then)) {
                        return Err(format!(
                            "device {d} sent {message} to a list of {} started over since",
                            USERS[*user]
                        ));
                    }
                }
                let me = self.name(d);
                let server = &self.server;
                let newest = |user: usize| Self::newest_list(server, user);
                let current = |record: &Point, key_heads: &[(String, Head)]| {
                    server.records[c]
                        .last()
                        .map(|r| point(server.records[c].len() as u32, r))
                        .as_ref()
                        == Some(record)
                        && key_heads.iter().all(|(user, head)| {
                            let u = USERS.iter().position(|n| n == user).expect("a user");
                            newest(u).map(|l| l.head()).as_ref() == Some(head)
                        })
                };
                match plan {
                    KeyPlan::Use { reference } => {
                        let stale = !self.lying
                            && self
                                .server
                                .keys
                                .get(reference)
                                .is_none_or(|k| !current(&k.record, &k.heads));
                        if stale {
                            self.feed(
                                d,
                                Event::KeyStale {
                                    message: message.into(),
                                },
                            );
                            return Ok(gate);
                        }
                    }
                    KeyPlan::Make {
                        record,
                        heads,
                        seal_to,
                    } => {
                        for (user, device) in seal_to {
                            let u = USERS.iter().position(|n| n == user).expect("a user");
                            let (_, a, b) = CHATS[c];
                            if u != a && u != b {
                                return Err(format!("sealed to {user}, not of this chat"));
                            }
                            self.check_target(d, u, device)?;
                        }
                        let accepted = self.lying || current(record, heads);
                        if !accepted {
                            self.feed(
                                d,
                                Event::KeyStale {
                                    message: message.into(),
                                },
                            );
                            return Ok(gate);
                        }
                        let name = self.fresh("k");
                        self.server.keys.insert(
                            name.clone(),
                            Key {
                                chat: c,
                                record: record.clone(),
                                heads: heads.clone(),
                                device: me,
                                seals: seal_to.iter().map(|(_, x)| x.clone()).collect(),
                            },
                        );
                        self.feed(
                            d,
                            Event::KeyMade {
                                chat: chat.clone(),
                                key: name,
                                record: record.clone(),
                                heads: heads.clone(),
                                now,
                            },
                        );
                    }
                }
                self.sent += 1;
                self.sealed += 1;
            }
        }
        self.feed(
            d,
            Event::Done {
                message: message.into(),
            },
        );
        Ok(gate)
    }

    // ---- one step ----

    fn alive(&self) -> Vec<usize> {
        (0..self.devices.len())
            .filter(|d| self.devices[*d].alive)
            .collect()
    }

    fn drafts(&self, d: usize) -> Vec<String> {
        self.witness[d]
            .drafts
            .keys()
            .filter(|m| self.devices[d].state.draft(m).is_some())
            .cloned()
            .collect()
    }

    fn tap(&mut self, d: usize) -> Check {
        let user = self.devices[d].user;
        let c = self.my_chat(d);
        let list = Self::newest_list(&self.server, user).cloned();
        let others: Vec<String> = list
            .iter()
            .flat_map(|l| l.active())
            .map(|e| e.device.clone())
            .filter(|x| *x != self.name(d))
            .collect();
        match self.rng.below(100) {
            0..30 => {
                self.write(d, c);
            }
            30..58 => {
                if let Some(message) = self.rng.pick(&self.drafts(d)) {
                    self.send(d, &message)?;
                }
            }
            58..64 => {
                if let Some(message) = self.rng.pick(&self.drafts(d)) {
                    let heads = self.witness[d].drafts.get_mut(&message).expect("a draft");
                    heads.1.clear();
                    self.feed(d, Event::TapSend { message });
                }
            }
            64..72 => self.chat_event(d, c, ChatEvent::TapTurnOn),
            72..78 => self.chat_event(d, c, ChatEvent::TapTurnOff),
            78..84 => {
                let asked = self.devices[d]
                    .state
                    .chat(CHATS[c].0)
                    .is_some_and(|x| x.mode == Mode::Asked);
                if asked {
                    self.witness[d].encrypted[c] = false;
                    self.chat_event(d, c, ChatEvent::TapWriteReadable);
                }
            }
            84..87 => {
                if let Some(device) = self.rng.pick(&others) {
                    self.feed(d, Event::TapRemove { device });
                }
            }
            87..89 => self.feed(d, Event::TapSignOut),
            89..91 => {
                let (proven, now) = (self.rng.chance(70), self.now);
                if self.rng.chance(40) {
                    self.feed(
                        d,
                        Event::TapStartOver {
                            proven,
                            anything_sealed: true,
                            now,
                            clock: now,
                        },
                    );
                }
            }
            91..93 => {
                let device = self.fresh("rec");
                self.feed(
                    d,
                    Event::TapMakeRecovery {
                        device,
                        native: true,
                    },
                );
            }
            93..97 => {
                if let Some(device) = self.rng.pick(&others) {
                    self.feed(d, Event::TapSendHistory { device });
                }
            }
            _ => self.feed(d, Event::TapThatWasMe),
        }
        Ok(())
    }

    fn my_chat(&mut self, d: usize) -> usize {
        match self.devices[d].user {
            0 => self.rng.below(2),
            1 => 0,
            _ => 1,
        }
    }

    /// The server tells a device about another that waits.
    fn knock(&mut self, d: usize) {
        let user = self.devices[d].user;
        let waiting: Vec<String> = self.server.waiting[user].iter().cloned().collect();
        if let Some(device) = self.rng.pick(&waiting) {
            self.feed(
                d,
                Event::DeviceWaiting {
                    device,
                    consent_ok: true,
                },
            );
        }
    }

    fn step(&mut self) -> Check {
        self.now += 1 + self.rng.below(400) as u64;
        if self.rng.chance(1) {
            self.now += 40 * 24 * 60 * 60;
        }
        let Some(d) = self.rng.pick(&self.alive()) else {
            let user = self.rng.below(3);
            self.sign_in(user);
            return Ok(());
        };
        match self.rng.below(100) {
            0..30 => self.tap(d)?,
            30..48 => {
                let user = if self.rng.chance(50) {
                    self.devices[d].user
                } else {
                    self.rng.below(3)
                };
                self.give_lists(d, user, true);
            }
            48..58 => {
                let c = self.my_chat(d);
                self.give_records(d, c, true);
            }
            58..64 => {
                let c = self.my_chat(d);
                self.give_header(d, c);
            }
            64..68 => self.knock(d),
            68..92 => {
                if !self.queue.is_empty() {
                    // Out of order; some lost, some done twice.
                    let at = self.rng.below(self.queue.len());
                    let (who, action) = self.queue[at].clone();
                    let fate = self.rng.below(100);
                    if fate >= 10 {
                        self.queue.remove(at);
                    }
                    if fate >= 5 && self.devices[who].alive {
                        self.perform(who, action)?;
                    }
                }
            }
            92..95 => {
                let state = &self.devices[d].state;
                let again = State::load(&state.save()).map_err(|e| e.to_string())?;
                if again != *state {
                    return Err("a restart changed the state".into());
                }
                self.devices[d].state = again;
            }
            95..97 => {
                let user = self.devices[d].user;
                let mine = self.alive();
                if mine
                    .iter()
                    .filter(|x| self.devices[**x].user == user)
                    .count()
                    < 4
                {
                    self.sign_in(user);
                }
            }
            97 => self.backup = Some(self.server.clone()),
            98 => {
                if let Some(backup) = self.backup.clone()
                    && self.rng.chance(50)
                {
                    self.note("the server is restored".into());
                    self.server = backup;
                    self.past.clear();
                }
            }
            _ => {
                self.past.push_back(self.server.clone());
                if self.past.len() > 6 {
                    self.past.pop_front();
                }
            }
        }
        Ok(())
    }

    // ---- at the end of an honest run ----

    /// Everything arrives: all devices fetch, hand back and answer until nothing changes.
    fn settle(&mut self) -> Check {
        for _round in 0..6 {
            for d in self.alive() {
                for user in 0..3 {
                    self.give_lists(d, user, false);
                }
                for (c, (_, a, b)) in CHATS.into_iter().enumerate() {
                    if [a, b].contains(&self.devices[d].user) {
                        self.give_records(d, c, false);
                    }
                }
                if self.devices[d].state.own().status == Status::Stopped {
                    self.feed(d, Event::TapThatWasMe);
                }
                let user = self.devices[d].user;
                for device in self.server.waiting[user].clone() {
                    self.feed(
                        d,
                        Event::TapYes {
                            device,
                            consent_ok: true,
                            history: true,
                        },
                    );
                }
                let mut left = 200;
                while !self.queue.is_empty() && left > 0 {
                    let (who, action) = self.queue.remove(0);
                    if self.devices[who].alive {
                        self.perform(who, action)?;
                    }
                    left -= 1;
                }
            }
        }
        Ok(())
    }

    fn lost_for_good(&self, d: usize, user: usize) -> bool {
        let Some(mine) = self.devices[d]
            .state
            .person(USERS[user])
            .and_then(|p| p.newest())
        else {
            return self.server.lists[user].is_empty()
                && !self.alive().iter().any(|x| {
                    self.devices[*x].user == user
                        && self.devices[*x].state.own().status == Status::Listed
                });
        };
        let there = self.server.lists[user]
            .iter()
            .any(|l| l.contains(&mine.head()));
        !there
            && !self.alive().iter().any(|x| {
                self.devices[*x].user == user
                    && self.devices[*x]
                        .state
                        .person(USERS[user])
                        .is_some_and(|p| p.lists.iter().any(|l| l.contains(&mine.head())))
            })
    }

    /// The server lost a record together with the list that names its signer, and only that
    /// list's generation was not given back: it can't take the record again. A gap in the plan,
    /// not something the rules decide.
    fn unprovable(&self, d: usize, c: usize) -> bool {
        let Some(chat) = self.devices[d].state.chat(CHATS[c].0) else {
            return false;
        };
        chat.records
            .get(self.server.records[c].len())
            .and_then(|next| self.signed.get(&next.hash))
            .is_some_and(|known| {
                !self.server.lists[known.user]
                    .iter()
                    .any(|l| l.names(&known.device))
            })
    }

    /// A head or record this device was told of (by a header or the note) that no device left
    /// can give back to the server: "couldn't check" until it turns up, by the plan.
    fn named_and_gone(&self, d: usize, c: usize) -> bool {
        let state = &self.devices[d].state;
        let (_, a, b) = CHATS[c];
        let head = [a, b].into_iter().any(|u| {
            state
                .person(USERS[u])
                .and_then(|p| p.claimed.clone())
                .is_some_and(|claim| {
                    // Anyone can hand back the entries of a generation the server has; a whole
                    // generation only its owner.
                    let there = self.server.lists[u]
                        .iter()
                        .any(|l| l.generation == claim.generation);
                    !self.alive().iter().any(|x| {
                        (there || self.devices[*x].user == u)
                            && self.devices[*x]
                                .state
                                .person(USERS[u])
                                .is_some_and(|p| p.lists.iter().any(|l| l.contains(&claim)))
                    })
                })
        });
        let floor = state
            .chat(CHATS[c].0)
            .filter(|chat| chat.unchecked())
            .and_then(|chat| chat.floor.clone())
            .is_some_and(|floor| {
                // Handed back one by one: every record up to it must be one the server can check.
                let provable = |record: &RecordFact| {
                    self.signed.get(&record.hash).is_some_and(|known| {
                        self.server.lists[known.user]
                            .iter()
                            .any(|l| l.names(&known.device))
                    })
                };
                let at = floor.number as usize;
                !self.alive().iter().any(|x| {
                    self.devices[*x]
                        .state
                        .chat(CHATS[c].0)
                        .and_then(|chat| chat.records.get(..at))
                        .is_some_and(|chain| {
                            chain.iter().all(provable) && chain[at - 1].hash == floor.hash
                        })
                })
            });
        head || floor
    }

    /// The server holds a record signed by a device of a generation this one did not take when
    /// it first saw that person, and by the plan never takes later: it can't check the record
    /// and can't write after it. A gap in the plan, kept on the safe side.
    fn cannot_check(&self, d: usize, c: usize) -> bool {
        self.server.records[c].iter().any(|record| {
            self.devices[d]
                .state
                .person(USERS[record.user])
                .is_some_and(|p| !p.lists.iter().any(|l| l.names(&record.device)))
        })
    }

    fn nobody_stuck(&mut self) -> Check {
        self.settle()?;
        for d in self.alive() {
            let status = self.devices[d].state.own().status;
            let user = self.devices[d].user;
            let listed = Self::newest_list(&self.server, user)
                .is_some_and(|l| l.find_active(&self.name(d)).is_some());
            // Signed out keeping its keys, or waiting with nobody left to say yes.
            if status != Status::Listed {
                if listed && status != Status::Removed {
                    return Err(format!("device {d} is on the list and {status:?}"));
                }
                continue;
            }
            if !listed {
                return Err(format!("device {d} thinks it is listed and is not"));
            }
            for (c, (_, a, b)) in CHATS.into_iter().enumerate() {
                if user != a && user != b {
                    continue;
                }
                let message = self.write(d, c);
                let mut answer = self.send(d, &message)?;
                for _ in 0..3 {
                    if self.devices[d].state.draft(&message).is_none() {
                        break;
                    }
                    if matches!(answer, Gate::Blocked(Blocked::StartedOver { .. })) {
                        self.witness[d]
                            .drafts
                            .get_mut(&message)
                            .expect("draft")
                            .1
                            .clear();
                        self.feed(
                            d,
                            Event::TapSend {
                                message: message.clone(),
                            },
                        );
                    }
                    self.settle()?;
                    if !self.devices[d].alive {
                        break;
                    }
                    answer = self.send(d, &message)?;
                }
                // The server lost a list this device goes by, and nobody is left who has it
                // to give back: the plan's "the server lost some data" until its owner is here.
                // Counted only where the send did not go through.
                if self.devices[d].state.draft(&message).is_some() {
                    let gaps = [
                        [a, b].iter().any(|u| self.lost_for_good(d, *u)),
                        self.unprovable(d, c),
                        self.named_and_gone(d, c),
                        self.cannot_check(d, c),
                    ];
                    if let Some(gap) = gaps.iter().position(|hit| *hit) {
                        GAPS[gap].fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                }
                if self.devices[d].alive && self.devices[d].state.draft(&message).is_some() {
                    let server: Vec<_> = (0..3)
                        .map(|u| Self::newest_list(&self.server, u).map(ListFact::head))
                        .collect();
                    return Err(format!(
                        "device {d} is stuck in chat {c}: {answer:?}; the server has {server:?} and record {:?}",
                        self.server.records[c].last().map(|r| &r.hash)
                    ));
                }
            }
        }
        // What one device of a person can open reaches the others.
        for d in self.alive() {
            if self.devices[d].state.own().status != Status::Listed {
                continue;
            }
            let me = self.name(d);
            let user = self.devices[d].user;
            for other in self.alive() {
                let target = self.name(other);
                if other == d
                    || self.devices[other].user != user
                    || self.devices[other].state.own().status != Status::Listed
                {
                    continue;
                }
                for key in self.server.keys.values().filter(|k| k.seals.contains(&me)) {
                    if !self.devices[d].state.may_hand_over(&key.heads, &target) {
                        return Err(format!(
                            "device {d} can't pass a key on to device {other}: {:?}",
                            key.heads
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

fn run(seed: u64, lying: bool) -> Result<(u32, u32), String> {
    let mut world = World::new(seed, lying);
    let mut result = Ok(());
    for step in 0..STEPS {
        result = world.step().map_err(|e| format!("step {step}: {e}"));
        if result.is_err() {
            break;
        }
    }
    if result.is_ok() && !lying {
        result = world.nobody_stuck().map_err(|e| format!("at the end: {e}"));
    }
    result.map(|()| (world.sent, world.sealed)).map_err(|e| {
        let log: Vec<&str> = world.log.iter().map(String::as_str).collect();
        format!(
            "seed {seed} ({}): {e}\nE2EE_SEED={seed} runs it again. The last steps:\n{}",
            if lying { "lying" } else { "honest" },
            log.join("\n")
        )
    })
}

fn runs(lying: bool) {
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let seeds: Vec<u64> = match number("E2EE_SEED") {
        Some(seed) => vec![seed],
        None => (1..=number("E2EE_RUNS").unwrap_or(5000)).collect(),
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let (sent, sealed) = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                let seeds = &seeds;
                scope.spawn(move || {
                    let (mut sent, mut sealed) = (0u64, 0u64);
                    for seed in seeds.iter().skip(t).step_by(threads) {
                        let counts = run(*seed, lying).unwrap_or_else(|e| panic!("{e}"));
                        sent += u64::from(counts.0);
                        sealed += u64::from(counts.1);
                    }
                    (sent, sealed)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().expect("a run failed"))
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    });
    println!(
        "{} runs, {sent} messages sent, {sealed} sealed",
        seeds.len()
    );
    if !lying {
        let gaps: Vec<usize> = GAPS.iter().map(|g| g.load(Ordering::Relaxed)).collect();
        println!(
            "blocked for good (list lost, record unprovable, head or floor gone, signer never \
             taken): {gaps:?}"
        );
    }
    // The runs must reach what they are about.
    assert!(seeds.len() == 1 || sealed > seeds.len() as u64);
}

#[test]
fn honest_unlucky_server() {
    runs(false);
}

#[test]
fn lying_server() {
    runs(true);
}
