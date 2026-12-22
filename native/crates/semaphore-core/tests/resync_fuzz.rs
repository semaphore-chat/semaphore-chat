//! Random interleavings of resyncs with live events, gaps that hide edits and deletes, older
//! pages and our own sends, checked against what the server holds at the end.
//!
//! A few fixed seeds run as a normal test. `RESYNC_FUZZ_SEEDS=20000 cargo test -p semaphore-core
//! --test resync_fuzz -- --nocapture` runs more; a failure names its seed, and
//! `RESYNC_FUZZ_SEED=n` runs that one and prints what it did.

mod common;

use common::*;
use semaphore_core::model::{ListOp, MessageDraft};
use semaphore_core::platform::CoreEvent;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const SEEDS: u64 = 100;
const STEPS: usize = 24;

struct Rand(u64);

impl Rand {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// What the server holds, by the number in the id `m-{n}`, which is its order.
#[derive(Default)]
struct Server {
    held: BTreeMap<u32, (String, String)>,
    next: u32,
}

fn id(n: u32) -> String {
    format!("m-{n}")
}

fn number(id: &str) -> Option<u32> {
    id.strip_prefix("m-")?.parse().ok()
}

impl Server {
    fn add(&mut self, author: &str, text: String) -> u32 {
        let n = self.next;
        self.next += 1;
        self.held.insert(n, (author.into(), text));
        n
    }

    fn json(&self, n: u32) -> Value {
        let (author, text) = &self.held[&n];
        message_json(&id(n), author, text)
    }

    fn publish(&self, rig: &Rig) {
        rig.backend.set_messages(
            self.held
                .iter()
                .rev()
                .map(|(n, (author, text))| message(&id(*n), author, text))
                .collect(),
        );
    }

    /// One of the newer messages, mostly, so that it's likely loaded.
    fn pick(&self, rnd: &mut Rand) -> Option<u32> {
        let reach = if rnd.below(4) == 0 { 120 } else { 30 };
        let len = self.held.len() as u64;
        (len > 0)
            .then(|| rnd.below(len.min(reach)) as usize)
            .and_then(|back| self.held.keys().rev().nth(back).copied())
    }

    fn edit(&mut self, rnd: &mut Rand, step: usize) -> Option<u32> {
        let n = self.pick(rnd)?;
        self.held.get_mut(&n)?.1 = format!("edit {step} of {n}");
        Some(n)
    }

    fn delete(&mut self, rnd: &mut Rand) -> Option<u32> {
        let n = self.pick(rnd)?;
        self.held.remove(&n);
        Some(n)
    }
}

/// A send the server hasn't processed: its nonce, text and answer.
struct Unsent {
    nonce: String,
    text: String,
    ack: oneshot::Sender<Result<Vec<Value>, semaphore_core::realtime::RealtimeError>>,
}

#[derive(Default)]
struct Run {
    server: Server,
    gates: Vec<oneshot::Sender<()>>,
    tasks: Vec<JoinHandle<()>>,
    unsent: Vec<Unsent>,
    mine: HashSet<u32>,
    /// The oldest message shown since the list was last replaced.
    floor: Option<u32>,
    log: Vec<String>,
}

impl Run {
    /// Applies the list changes, and notes how far back the history has reached.
    fn sync(&mut self, rig: &mut Rig) {
        let events = rig.sync();
        let reset = events.iter().any(|event| {
            matches!(event, CoreEvent::MessagesChanged { ops, .. }
                if ops.iter().any(|op| matches!(op, ListOp::Reset { .. })))
        });
        let oldest = rig.ids().iter().filter_map(|id| number(id)).min();
        self.floor = if reset {
            oldest
        } else {
            [self.floor, oldest].into_iter().flatten().min()
        };
    }

    /// The server takes the oldest send that reached it, and answers.
    fn process_send(&mut self, rig: &Rig, echoed: bool) {
        let Some(send) = self.unsent.first() else {
            return;
        };
        if !rig.realtime.sent_nonces().contains(&send.nonce) {
            return;
        }
        let send = self.unsent.remove(0);
        let n = self.server.add(ME, send.text.clone());
        self.mine.insert(n);
        self.server.publish(rig);
        let _ = send
            .ack
            .send(Ok(vec![json!({ "ok": true, "messageId": id(n) })]));
        if echoed {
            rig.core.ingest(echo(&id(n), &send.nonce, &send.text));
        }
        self.log.push(format!("processed {n} echo={echoed}"));
    }

    async fn step(&mut self, rig: &mut Rig, rnd: &mut Rand, step: usize) {
        let op = rnd.below(16);
        match op {
            0 => {
                let n = self.server.add("someone", format!("new {step}"));
                self.server.publish(rig);
                rig.core.ingest(event(
                    "newMessage",
                    json!({ "message": self.server.json(n) }),
                ));
                self.log.push(format!("new {n}"));
            }
            1 => {
                if let Some(n) = self.server.edit(rnd, step) {
                    self.server.publish(rig);
                    rig.core.ingest(event(
                        "updateMessage",
                        json!({ "message": self.server.json(n) }),
                    ));
                    self.log.push(format!("edit {n}"));
                }
            }
            2 => {
                if let Some(n) = self.server.delete(rnd) {
                    self.server.publish(rig);
                    rig.core.ingest(event(
                        "deleteMessage",
                        json!({ "messageId": id(n), "channelId": CHANNEL, "directMessageGroupId": null }),
                    ));
                    self.log.push(format!("delete {n}"));
                }
            }
            3 | 4 => {
                rig.core.ingest(dropped());
                let mut what = String::from("gap:");
                for _ in 0..rnd.below(4) {
                    match rnd.below(3) {
                        0 => {
                            let many = if rnd.below(8) == 0 { 40 } else { 1 };
                            for _ in 0..many {
                                self.server.add("someone", format!("missed {step}"));
                            }
                            what += &format!(" +{many}");
                        }
                        1 => what += &format!(" edit {:?}", self.server.edit(rnd, step)),
                        _ => what += &format!(" delete {:?}", self.server.delete(rnd)),
                    }
                }
                self.server.publish(rig);
                rig.core.ingest(connected());
                self.log.push(what);
            }
            5 | 6 => {
                let core = rig.core.clone();
                self.tasks.push(tokio::spawn(async move {
                    let _ = core.load_older(channel()).await;
                }));
                self.log.push("older".into());
            }
            7 => {
                let (ack, later) = oneshot::channel();
                rig.realtime.ack(Ack::Later(later));
                let text = format!("mine {step}");
                let draft = MessageDraft {
                    text: text.clone(),
                    ..MessageDraft::default()
                };
                match rig.core.send_message(channel(), draft).await {
                    Ok(nonce) => self.unsent.push(Unsent { nonce, text, ack }),
                    Err(error) => panic!("send: {error}"),
                }
                self.log.push("send".into());
            }
            8 => {
                let echoed = rnd.below(2) == 0;
                self.process_send(rig, echoed);
            }
            9 | 10 => {
                if !self.gates.is_empty() {
                    let at = rnd.below(self.gates.len() as u64) as usize;
                    let _ = self.gates.swap_remove(at).send(());
                    self.log.push(format!("release {at}"));
                }
            }
            11 | 12 => {
                let mut held = rig.backend.gate.lock().unwrap();
                if held.is_none() {
                    let (release, gate) = oneshot::channel();
                    *held = Some(gate);
                    self.gates.push(release);
                    self.log.push("hold".into());
                }
            }
            13 => {
                self.sync(rig);
                rig.core.close_conversation(channel());
                self.log.push("close".into());
            }
            _ => {
                let core = rig.core.clone();
                self.tasks.push(tokio::spawn(async move {
                    let _ = core.open_conversation(channel()).await;
                }));
                self.log.push("open".into());
            }
        }
        let core = rig.core.clone();
        self.tasks
            .push(tokio::spawn(async move { core.run_until_idle().await }));
        for _ in 0..rnd.below(40) {
            tokio::task::yield_now().await;
        }
        self.sync(rig);
        self.log.push(format!(
            "  rows {:?}",
            rig.ids().join(" ").replace("m-", "")
        ));
    }

    async fn finish(&mut self, rig: &mut Rig) -> Vec<&'static str> {
        rig.backend.gate.lock().unwrap().take();
        for gate in self.gates.drain(..) {
            let _ = gate.send(());
        }
        // `run_until_idle` doesn't end while a send waits for its answer: answer them beside it.
        let core = rig.core.clone();
        self.tasks
            .push(tokio::spawn(async move { core.run_until_idle().await }));
        for _ in 0..STEPS {
            for _ in 0..100 {
                tokio::task::yield_now().await;
            }
            self.process_send(rig, false);
        }
        if !self.unsent.is_empty() {
            return vec!["send never went"];
        }
        for task in self.tasks.drain(..) {
            if tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .is_err()
            {
                return vec!["hang"];
            }
        }
        rig.core.open_conversation(channel()).await.unwrap();
        rig.core.run_until_idle().await;
        self.sync(rig);

        let mut wrong = Vec::new();
        let mut shown = Vec::new();
        for row in &rig.rows {
            let Some(n) = row.id.as_deref().and_then(number) else {
                wrong.push("unsettled row");
                continue;
            };
            match self.server.held.get(&n) {
                None => wrong.push("deleted message shown"),
                Some((_, text)) => {
                    let drawn = &row.display;
                    if drawn != text {
                        wrong.push("old text");
                    }
                }
            }
            shown.push(n);
        }
        // Our own rows sit where they were typed, which need not be the server's order.
        let others: Vec<u32> = shown
            .iter()
            .copied()
            .filter(|n| !self.mine.contains(n))
            .collect();
        if !others.is_sorted() {
            wrong.push("out of order");
        }
        let mut sorted = shown.clone();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            wrong.push("duplicate");
        }
        if let Some(&oldest) = sorted.first() {
            if self
                .server
                .held
                .range(oldest..)
                .any(|(n, _)| !sorted.contains(n))
            {
                wrong.push("missing");
            }
            if let Some(floor) = self.floor
                && self.server.held.range(floor..oldest).next().is_some()
            {
                wrong.push("history cut");
            }
        } else if !self.server.held.is_empty() {
            wrong.push("blank");
        }
        wrong.sort_unstable();
        wrong.dedup();
        if !wrong.is_empty() {
            self.log
                .push(format!("shown {shown:?} floor={:?}", self.floor));
        }
        wrong
    }
}

async fn run(seed: u64) -> (Vec<&'static str>, Vec<String>) {
    let mut rnd = Rand(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut run = Run::default();
    for _ in 0..60 + rnd.below(60) {
        let n = run.server.next;
        run.server.add("someone", format!("m {n}"));
    }
    let mut rig = Rig::new().signed_in().await;
    run.server.publish(&rig);
    rig.core.open_conversation(channel()).await.unwrap();
    rig.core.run_until_idle().await;
    run.sync(&mut rig);
    for step in 0..STEPS {
        run.step(&mut rig, &mut rnd, step).await;
    }
    let wrong = run.finish(&mut rig).await;
    (wrong, run.log)
}

#[tokio::test]
async fn interleaved_resyncs_end_with_what_the_server_holds() {
    let number = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
    };
    let seeds = match number("RESYNC_FUZZ_SEED") {
        Some(seed) => seed..=seed,
        None => 1..=number("RESYNC_FUZZ_SEEDS").unwrap_or(SEEDS),
    };
    let one = seeds.start() == seeds.end();
    let total = seeds.end() - seeds.start() + 1;
    let mut failures = BTreeMap::<Vec<&str>, Vec<u64>>::new();
    for seed in seeds {
        let (wrong, log) = run(seed).await;
        if one {
            println!("{}", log.join("\n"));
        }
        if !wrong.is_empty() {
            failures.entry(wrong).or_default().push(seed);
        }
    }
    for (wrong, seeds) in &failures {
        println!(
            "{wrong:?}: {} e.g. {:?}",
            seeds.len(),
            &seeds[..seeds.len().min(8)]
        );
    }
    println!("resync fuzz: {total} sequences");
    assert!(failures.is_empty(), "{failures:?}");
}
