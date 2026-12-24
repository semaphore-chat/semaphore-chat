//! Random interleavings of resyncs with live events, gaps that hide edits and deletes, older and
//! newer pages, jumps, failing reads, read marks lost with the socket, and our own sends with a file
//! whose acks and echoes get lost, retried by the timer, or whose attach fails and is retried. Checked after every step, and against what the server holds at the end.
//!
//! A few fixed seeds run as a normal test. `RESYNC_FUZZ_SEEDS=20000 cargo test -p semaphore-core
//! --test resync_fuzz -- --nocapture` runs more, from `RESYNC_FUZZ_FIRST` when set; a failure names
//! its seed, and `RESYNC_FUZZ_SEED=n` runs that one and prints what it did.

mod common;

use common::*;
use semaphore_core::backend::BackendError;
use semaphore_core::model::{
    FileBody, Landing, ListOp, MessageDraft, MessageRow, OutgoingFile, SendState,
};
use semaphore_core::platform::{Clock, CoreEvent};
use semaphore_core::realtime::RealtimeError;
use semaphore_core::store::MAX_ROWS;
use semaphore_wire::enums::ErrorCode;
use semaphore_wire::types::MessageDto;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const SEEDS: u64 = 100;
const STEPS: usize = 40;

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
    /// The nonce each message was sent with.
    nonces: BTreeMap<u32, String>,
    /// Deleted messages, which a jump may still ask for.
    gone: Vec<u32>,
    /// The newest message this user marked as read.
    read: u32,
}

/// A gap this long can always be joined up: a catch-up reads at least five pages of 25.
const FEW: usize = 75;
/// The messages of others a screen shows. Fewer missed than this move nobody.
const SCREEN: usize = 25;
/// The row cap of some runs, so that they get near it.
const LOW_CAP: usize = 150;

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
        let mut json = message_json(&id(n), author, text);
        // Two messages to a time: the id breaks the tie, as on the server.
        json["sentAt"] = json!(sent_at(n / 2));
        if let Some(nonce) = self.nonces.get(&n) {
            json["clientNonce"] = json!(nonce);
        }
        json
    }

    fn dto(&self, n: u32) -> MessageDto {
        serde_json::from_value(self.json(n)).unwrap()
    }

    /// The server's unique key: its message with my nonce, deleted or not.
    fn mine_with(&self, nonce: &str) -> Option<u32> {
        self.nonces
            .iter()
            .find(|(n, held)| *held == nonce && self.held.get(n).is_none_or(|(a, _)| a == ME))
            .map(|(n, _)| *n)
    }

    fn publish(&self, rig: &Rig) {
        rig.backend
            .set_messages(self.held.keys().rev().map(|n| self.dto(*n)).collect());
        *rig.backend.unread.lock().unwrap() = vec![json!({
            "channelId": CHANNEL,
            "unreadCount": self.unread().count(),
            "mentionCount": 0,
            "lastReadMessageId": id(self.read),
        })];
    }

    /// What others wrote after the message last read, oldest first.
    fn unread(&self) -> impl Iterator<Item = u32> {
        self.held
            .range(self.read + 1..)
            .filter(|(_, (author, _))| author != ME)
            .map(|(n, _)| *n)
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
        self.gone.push(n);
        Some(n)
    }
}

/// A send attempt the server hasn't answered.
struct Unsent {
    nonce: String,
    text: String,
    ack: oneshot::Sender<Result<Vec<Value>, RealtimeError>>,
    /// The message the server holds for it.
    stored: Option<u32>,
    /// Its socket has closed since it was sent: an ack can't outlive that.
    cut_off: bool,
}

/// When a send's own broadcast comes.
#[derive(Debug, Clone, Copy)]
enum Echo {
    Now,
    Later,
    Lost,
}

#[derive(Default)]
struct Run {
    server: Server,
    gates: Vec<oneshot::Sender<()>>,
    tasks: Vec<JoinHandle<()>>,
    unsent: Vec<Unsent>,
    mine: HashSet<u32>,
    nonces: Vec<(String, String)>,
    /// The oldest message shown since the list was last replaced.
    floor: Option<u32>,
    /// Opens and jumps still running.
    opening: Arc<AtomicUsize>,
    /// The user opened, jumped or closed, so the rows may be replaced for that.
    moved: bool,
    /// The first message the latest gap could hide.
    gap_from: u32,
    /// A gap opened in history, or while a jump was loading: only a reset recovers from it.
    reset_due: bool,
    /// A message of mine settled while the reader was up in the history: they are on their way
    /// to the newest, and what is there when they arrive counts as read.
    posted_from_history: bool,
    /// Reads around a message that had failed by the last landing.
    around_failures: u64,
    /// The list ended at the newest when last looked at.
    attached: bool,
    /// Rows waiting for their message, by seq, and my own that settled where they were typed at
    /// the live edge, which need not be the server's order. A row that is placed again, by a page
    /// or a reset, gets another seq.
    waiting: HashSet<i64>,
    typed_here: HashSet<i64>,
    /// Every message that has been on screen, not merely in the list.
    seen: HashSet<u32>,
    /// Where a list that doesn't follow its newest row stands: the seq of its first row on screen.
    top: i64,
    /// What came over the socket.
    live: HashSet<u32>,
    /// What the client last said of which landing.
    reported: Option<(u64, bool)>,
    /// A visit that couldn't read around its first unread, or whose message last read is gone,
    /// opened at the newest: core marks nothing, and the reader has to ask for the newest.
    passed: bool,
    cap: usize,
    marks: usize,
    /// The reader passed over what was unread up to here: by a jump, by writing from history,
    /// which takes them to the newest, or by a visit that had nowhere else to open.
    skipped_to: u32,
    /// Mine that settled at the live edge with their waiting row not on screen (closed, or its
    /// rows on their way).
    typed_unseen: HashSet<u32>,
    closed: bool,
    /// Broadcasts of my messages still on their way: the ack may come first. The next event
    /// comes after them, and they are lost with the socket.
    echoes: Vec<u32>,
    /// The last landing, and whether the reader is at the newest.
    landing: Option<u64>,
    at_newest: bool,
    /// Broken after some step.
    broken: Vec<&'static str>,
    faults: u32,
    attach_faults: usize,
    /// The step of the last read mark the server got, and what it had before.
    mark_sent: Option<(usize, u32)>,
    step: usize,
    asked: u32,
    log: Vec<String>,
}

fn file() -> OutgoingFile {
    OutgoingFile {
        name: "a.txt".into(),
        mime_type: "text/plain".into(),
        body: FileBody::Bytes(vec![7; 4]),
    }
}

fn ack_ok(n: u32) -> Vec<Value> {
    vec![json!({ "ok": true, "messageId": id(n) })]
}

impl Run {
    /// Applies the list changes, and notes how far back the history has reached.
    fn sync(&mut self, rig: &mut Rig) {
        let before: HashSet<u32> = rig
            .rows
            .iter()
            .filter_map(|row| row.id.as_deref().and_then(number))
            .collect();
        let events = rig.sync();
        let anchor_held = self.server.held.contains_key(&self.server.read);
        let mut reset = false;
        let mut inserted = HashSet::new();
        let mut kept = false;
        let mut around_failed = false;
        for event in &events {
            match event {
                CoreEvent::MessagesChanged { ops, .. } => {
                    for op in ops {
                        let rows = match op {
                            ListOp::Reset { rows } => {
                                reset = true;
                                &rows[..]
                            }
                            ListOp::Insert { rows, .. } => &rows[..],
                            ListOp::Replace { rows, .. } => &rows[..],
                            _ => &[],
                        };
                        inserted.extend(rows.iter().filter_map(|row| number(row.id.as_deref()?)));
                    }
                }
                CoreEvent::Landed { id, at, .. } => {
                    self.landing = Some(*id);
                    // A new visit opens at the newest when the message last read is deleted, as
                    // nothing says where the unread begin, or can't be read just now: better the
                    // newest than a blank screen. A reset ends there too, but marks nothing.
                    let failures = rig.backend.around_failures.load(Ordering::SeqCst);
                    let failed = failures > self.around_failures;
                    self.around_failures = failures;
                    around_failed |= failed;
                    let visit = self.moved || before.is_empty();
                    if *at == Landing::Newest && visit && (!anchor_held || failed) {
                        self.skipped_to = self.server.next.saturating_sub(1);
                    }
                    if *at == Landing::Newest && self.posted_from_history {
                        self.skipped_to = self.server.next.saturating_sub(1);
                    }
                    if *at != Landing::Kept {
                        self.posted_from_history = false;
                        self.passed = *at == Landing::Newest && self.server.unread().count() > 0;
                    }
                    // Nor does anything say it when no loaded row before the first missed is left.
                    let missed = self.server.unread().find(|n| !before.contains(n));
                    let follows = |n: &u32| {
                        self.server.held.contains_key(n) && missed.is_none_or(|first| *n < first)
                    };
                    if !anchor_held && !before.iter().any(follows) {
                        self.skipped_to = self.server.next.saturating_sub(1);
                    }
                    self.log.push(format!(
                        "  landed {at:?} read={} unread={}",
                        self.server.read,
                        self.server.unread().count()
                    ));
                    match at {
                        Landing::Kept => kept = true,
                        Landing::Newest => self.at_newest = true,
                        Landing::Unread { after_seq } => {
                            self.at_newest = false;
                            self.top = *after_seq;
                        }
                        Landing::Message { message_id } => {
                            self.at_newest = false;
                            let row = rig
                                .rows
                                .iter()
                                .find(|row| row.id.as_ref() == Some(message_id));
                            self.top = row.map_or(self.top, |row| row.seq);
                        }
                    }
                }
                _ => {}
            }
        }
        if reset
            && !self.moved
            && !std::mem::take(&mut self.reset_due)
            && self.attached
            && let Some(oldest) = before.iter().filter(|n| !self.mine.contains(n)).min()
        {
            // Not only past the newest: one that came live after the gap lies past the hole, and
            // may be all that was held.
            let missed = self
                .server
                .held
                .iter()
                .filter(|(n, _)| (*n >= oldest || **n > self.server.read) && !before.contains(n))
                .count();
            self.log.push(format!("  reset, {missed} missed"));
            // With every row from before the gap deleted there is no list to stay at.
            let survived = before
                .iter()
                .any(|n| self.server.held.contains_key(n) && *n < self.gap_from);
            if missed <= FEW && survived {
                self.broken.push("replaced after a short gap");
            } else if let Some(first) = self.server.unread().next()
                && anchor_held
                && !around_failed
                && !rig.ids().contains(&id(first))
            {
                self.broken.push("first unread not loaded");
            }
        }
        self.paint(rig, &inserted, kept);
        self.read_marks(rig);
        let attached = rig.core.at_live_edge(channel());
        for row in &rig.rows {
            let n = row.id.as_deref().and_then(number);
            if n.is_some_and(|n| self.typed_unseen.remove(&n)) {
                self.typed_here.insert(row.seq);
            }
            if row.id.is_none() {
                self.waiting.insert(row.seq);
            } else if self.waiting.remove(&row.seq) && (self.attached || attached) {
                self.typed_here.insert(row.seq);
            }
        }
        self.attached = attached;
        if self.opening.load(Ordering::SeqCst) == 0 {
            self.moved = false;
        }
        // My own rows may keep the place where they were typed, so they say nothing of how far
        // back the history goes.
        let oldest = rig
            .ids()
            .iter()
            .filter_map(|id| number(id))
            .filter(|n| !self.mine.contains(n))
            .min();
        // At the cap, the oldest rows make way for new ones (and a send that settles takes one
        // row less).
        self.floor = if reset || rig.rows.len() + 10 >= self.cap {
            oldest
        } else {
            [self.floor, oldest].into_iter().flatten().min()
        };
    }

    /// Draws the list where it stands: what is on screen now has been seen. Then the client says
    /// whether the newest row is.
    fn paint(&mut self, rig: &Rig, inserted: &HashSet<u32>, kept: bool) {
        let attached = rig.core.at_live_edge(channel());
        let others = |row: &&MessageRow| !row.mine && row.id.is_some();
        let last = rig.rows.iter().rev().filter(others).take(SCREEN).last();
        let last = last.map_or(i64::MIN, |row| row.seq);
        // Too little below it to fill the screen: the list is at its end.
        if self.top >= last && attached {
            self.at_newest = true;
        }
        // Away from the newest the list stays where it is.
        if self.at_newest {
            self.top = last;
        }
        self.at_newest &= attached;
        let screen = rig.rows.iter().filter(|row| row.seq >= self.top);
        let shown = screen.filter(others).take(SCREEN + 1);
        self.seen
            .extend(shown.filter_map(|row| number(row.id.as_deref()?)));
        // A short gap's messages go in above what came live since: they move nobody. Rows older
        // than the gap, which come with them, weren't missed.
        let missed =
            |n: &&u32| **n > self.server.read && !self.mine.contains(n) && !self.live.contains(n);
        let few = inserted.iter().filter(missed).count();
        if self.at_newest && kept && few < SCREEN {
            self.seen.extend(inserted);
        }
        self.report(rig);
    }

    fn report(&mut self, rig: &Rig) {
        if let Some(landing) = self.landing
            && !self.closed
            && self.reported != Some((landing, self.at_newest))
        {
            self.reported = Some((landing, self.at_newest));
            self.log.push(format!("  says {}", self.at_newest));
            rig.core.set_at_newest(channel(), landing, self.at_newest);
        }
    }

    /// The reader scrolls up to the first row, as a client asks for older ones only near it.
    fn scroll_up(&mut self, rig: &Rig) {
        if rig.rows.iter().filter(|row| !row.mine).count() <= SCREEN {
            return;
        }
        let passed = rig.rows.iter().filter(|row| row.seq <= self.top);
        self.seen
            .extend(passed.filter_map(|row| number(row.id.as_deref()?)));
        self.top = rig.rows[0].seq;
        self.at_newest = false;
        self.paint(rig, &HashSet::new(), false);
    }

    /// The reader scrolls down through what is loaded.
    fn scroll_down(&mut self, rig: &Rig) {
        let passed = rig.rows.iter().filter(|row| row.seq >= self.top);
        self.seen
            .extend(passed.filter_map(|row| number(row.id.as_deref()?)));
        // Newer pages go in above my rows that were typed here.
        let last = rig.rows.iter().rev().find(|row| !row.mine);
        self.top = last.map_or(self.top, |row| row.seq);
        self.at_newest = rig.core.at_live_edge(channel());
        self.paint(rig, &HashSet::new(), false);
    }

    /// What was marked as read must have been on screen, unless the reader passed over it.
    fn read_marks(&mut self, rig: &Rig) {
        let marks: Vec<u32> = rig
            .realtime
            .emitted
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == "markAsRead")
            .filter_map(|(_, payload)| number(payload["lastReadMessageId"].as_str()?))
            .collect();
        for &mark in &marks[self.marks..] {
            let unseen = self
                .server
                .unread()
                .find(|n| *n <= mark && *n > self.skipped_to && !self.seen.contains(n));
            if let Some(n) = unseen {
                self.log.push(format!("  marked {mark} with {n} unseen"));
                self.broken.push("marked read unseen");
            }
            self.mark_sent = Some((self.step, self.server.read));
            self.server.read = self.server.read.max(mark);
        }
        if marks.len() > self.marks {
            self.marks = marks.len();
            self.server.publish(rig);
        }
    }

    /// The socket closes. What was on its way over it is lost.
    fn gap(&mut self, rig: &Rig) {
        self.echoes.clear();
        self.gap_from = self.server.next;
        let sent = rig.realtime.sent_nonces();
        for send in &mut self.unsent {
            send.cut_off |= sent.contains(&send.nonce);
        }
        self.reset_due |=
            !rig.core.at_live_edge(channel()) || self.opening.load(Ordering::SeqCst) > 0;
    }

    /// The server joins the rooms at once, late, or only after the client stopped waiting and
    /// read without it. What is sent before that is missed. (Only new messages: an edit in
    /// history that loaded since the connect stays unheard.)
    async fn join_rooms(&mut self, rig: &mut Rig, rnd: &mut Rand, step: usize) {
        for limit in match rnd.below(4) {
            0 | 1 => &[][..],
            2 => &[false][..],
            _ => &[false, true][..],
        } {
            if *limit {
                rig.core.ingest(subscribed());
            }
            self.drive(rig);
            for _ in 0..rnd.below(60) {
                tokio::task::yield_now().await;
            }
            let many = rnd.below(3);
            for _ in 0..many {
                self.server
                    .add("someone", format!("before the join {step}"));
            }
            self.server.publish(rig);
            self.log.push(format!("  joining limit={limit} +{many}"));
            // Seconds pass here: the client has drawn what the last read brought.
            self.sync(rig);
        }
        rig.core.ingest(subscribed());
    }

    /// My message `n` is about to settle.
    fn settling(&mut self, rig: &Rig, n: u32) {
        let nonce = self.server.nonces.get(&n);
        let on_screen = rig
            .rows
            .iter()
            .any(|row| row.id.is_none() && row.client_nonce.as_ref() == nonce);
        // A page to the newest on its way takes the waiting row with it, and then what came live
        // since: the row is where it was typed there too.
        self.posted_from_history |= !rig.core.at_live_edge(channel());
        let coming = self.reset_due || self.opening.load(Ordering::SeqCst) > 0;
        if coming || (!on_screen && rig.core.at_live_edge(channel())) {
            self.typed_unseen.insert(n);
        }
    }

    /// The server saves the oldest send that reached it, with or without its echo.
    fn store_send(&mut self, rig: &Rig, echo: Echo) {
        let sent = rig.realtime.sent_nonces();
        let Some(send) = self
            .unsent
            .iter_mut()
            .find(|send| send.stored.is_none() && sent.contains(&send.nonce))
        else {
            return;
        };
        let n = self.server.add(ME, send.text.clone());
        self.server.nonces.insert(n, send.nonce.clone());
        send.stored = Some(n);
        self.mine.insert(n);
        self.server.publish(rig);
        self.echoes.push(n);
        match echo {
            Echo::Now => self.flush_echoes(rig),
            Echo::Later => {}
            // A broadcast is only missed with its socket.
            Echo::Lost => {
                self.gap(rig);
                rig.core.ingest(dropped());
                rig.core.ingest(connected());
                rig.core.ingest(subscribed());
            }
        }
        self.log.push(format!("stored {n} echo={echo:?}"));
    }

    fn flush_echoes(&mut self, rig: &Rig) {
        for n in std::mem::take(&mut self.echoes) {
            if !self.server.held.contains_key(&n) {
                continue;
            }
            self.settling(rig, n);
            if !rig.core.at_live_edge(channel()) {
                self.skipped_to = n;
                self.reset_due = true;
            }
            rig.core.ingest(event(
                "newMessage",
                json!({ "message": self.server.json(n) }),
            ));
        }
    }

    /// Something the server broadcasts now, after what it sent before.
    fn broadcast(&mut self, rig: &Rig, name: &str, payload: Value) {
        self.flush_echoes(rig);
        if name == "newMessage" {
            self.live
                .extend(payload["message"]["id"].as_str().and_then(number));
        }
        rig.core.ingest(event(name, payload));
    }

    /// The oldest unanswered send hears back, or gives up waiting. One the server never saved
    /// gives up.
    fn answer_send(&mut self, rig: &Rig, lost: bool) {
        let sent = rig.realtime.sent_nonces();
        let Some(at) = self
            .unsent
            .iter()
            .position(|send| sent.contains(&send.nonce))
        else {
            return;
        };
        let send = self.unsent.remove(at);
        let answer = match send.stored {
            Some(n) if !lost && !send.cut_off => {
                if self.server.held.contains_key(&n) {
                    self.settling(rig, n);
                    Ok(ack_ok(n))
                } else {
                    Ok(vec![json!({ "ok": false, "error": {
                        "errorCode": "MESSAGE_DELETED", "message": "deleted", "retryable": false,
                    } })])
                }
            }
            _ => Err(RealtimeError::AckTimedOut),
        };
        self.log
            .push(format!("answer {:?} lost={lost}", send.stored));
        let _ = send.ack.send(answer);
    }

    /// Presses Retry on a failed send.
    async fn retry(&mut self, rig: &mut Rig, rnd: &mut Rand) {
        let failed: Vec<(String, String)> = self
            .nonces
            .iter()
            .filter(|(nonce, _)| {
                matches!(rig.core.send_state(nonce), Some(SendState::Failed { .. }))
                    && !self.unsent.iter().any(|send| &send.nonce == nonce)
            })
            .cloned()
            .collect();
        if failed.is_empty() {
            return;
        }
        let (nonce, text) = failed[rnd.below(failed.len() as u64) as usize].clone();
        let (ack, later) = oneshot::channel();
        rig.realtime.ack(Ack::Later(later));
        let before = rig.realtime.sent.lock().unwrap().len();
        rig.core.retry_send(nonce.clone()).await.unwrap();
        self.drive(rig);
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        if rig.realtime.sent.lock().unwrap().len() == before {
            // Settled before it could go.
            rig.realtime.acks.lock().unwrap().pop_back();
            self.log.push("retry of a settled send".into());
            return;
        }
        let stored = self.server.mine_with(&nonce);
        self.unsent.push(Unsent {
            nonce,
            text,
            ack,
            stored,
            cut_off: false,
        });
        self.log.push(format!("retry {stored:?}"));
    }

    /// Presses Retry on every failed file shown.
    async fn retry_uploads(&mut self, rig: &Rig) {
        for row in &rig.rows {
            let Some(nonce) = &row.client_nonce else {
                continue;
            };
            for upload in row.uploads.iter().filter(|upload| upload.failed.is_some()) {
                rig.core
                    .retry_upload(nonce.clone(), upload.id)
                    .await
                    .unwrap();
                self.log.push(format!("retry file of {:?}", row.id));
            }
        }
    }

    fn drive(&mut self, rig: &Rig) {
        let core = rig.core.clone();
        self.tasks
            .push(tokio::spawn(async move { core.run_until_idle().await }));
    }

    fn fault(&mut self, rig: &Rig, rnd: &mut Rand) {
        let (status, retry_after_ms) = match rnd.below(4) {
            0 => (503, None),
            1 => (429, Some(5_000)),
            2 => (400, None),
            _ => (0, None),
        };
        let around = rnd.below(2) == 0;
        let read = if around {
            &rig.backend.around_error
        } else {
            &rig.backend.page_error
        };
        *read.lock().unwrap() = Some(BackendError {
            status,
            code: ErrorCode::Unknown("FAULT".into()),
            message: "fault".into(),
            retryable: status != 400,
            retry_after_ms,
        });
        self.faults += 1;
        self.log.push(format!("fault {status} around={around}"));
    }

    /// What must hold whenever the rows are on screen.
    fn check(&mut self, rig: &Rig) {
        let ids: Vec<&str> = rig
            .rows
            .iter()
            .filter_map(|row| row.id.as_deref())
            .collect();
        if ids.len() != ids.iter().collect::<HashSet<_>>().len() {
            self.broken.push("id twice");
        }
        let nonces: Vec<&str> = rig
            .rows
            .iter()
            .filter(|row| row.mine)
            .filter_map(|row| row.client_nonce.as_deref())
            .collect();
        if nonces.len() != nonces.iter().collect::<HashSet<_>>().len() {
            self.broken.push("nonce twice");
        }
        if rig.core.orphaned_placeholders() > 0 {
            self.broken.push("placeholder without a send");
        }
    }

    /// Opens the conversation, at a message or as it was.
    fn open(&mut self, rig: &Rig, at: Option<u32>) {
        self.asked += 1;
        self.moved = true;
        // As the apps do: a new visit opens at the first unread.
        let visit = std::mem::take(&mut self.closed);
        if at.is_some() {
            self.skipped_to = self.server.next.saturating_sub(1);
        }
        self.opening.fetch_add(1, Ordering::SeqCst);
        let core = rig.core.clone();
        let opening = self.opening.clone();
        self.tasks.push(tokio::spawn(async move {
            let _ = match at {
                Some(n) => core.open_conversation_at(channel(), id(n)).await,
                None if visit => core.open_conversation_unread(channel()).await,
                None => core.open_conversation(channel()).await,
            };
            opening.fetch_sub(1, Ordering::SeqCst);
        }));
    }

    async fn step(&mut self, rig: &mut Rig, rnd: &mut Rand, step: usize) {
        self.step = step;
        let op = rnd.below(31);
        match op {
            0 => {
                let n = self.server.add("someone", format!("new {step}"));
                self.server.publish(rig);
                self.broadcast(rig, "newMessage", json!({ "message": self.server.json(n) }));
                self.log.push(format!("new {n}"));
            }
            1 => {
                if let Some(n) = self.server.edit(rnd, step) {
                    self.server.publish(rig);
                    self.broadcast(
                        rig,
                        "updateMessage",
                        json!({ "message": self.server.json(n) }),
                    );
                    self.log.push(format!("edit {n}"));
                }
            }
            2 => {
                if let Some(n) = self.server.delete(rnd) {
                    self.server.publish(rig);
                    self.broadcast(
                        rig,
                        "deleteMessage",
                        json!({ "messageId": id(n), "channelId": CHANNEL, "directMessageGroupId": null }),
                    );
                    self.log.push(format!("delete {n}"));
                }
            }
            3 | 4 => {
                // A mark sent just before may have gone into a socket that was already dead.
                if let Some((at, before)) = self.mark_sent.take()
                    && at + 1 == step
                    && rnd.below(2) == 0
                {
                    self.server.read = before;
                    self.log.push(format!("mark lost, read={before}"));
                }
                self.gap(rig);
                rig.core.ingest(dropped());
                let mut what = String::from("gap:");
                for _ in 0..rnd.below(4) {
                    match rnd.below(4) {
                        0 => {
                            let many = match rnd.below(8) {
                                0 => 40,
                                1 => 150,
                                2 => 15 + rnd.below(15) as usize,
                                _ => 1,
                            };
                            for _ in 0..many {
                                self.server.add("someone", format!("missed {step}"));
                            }
                            what += &format!(" +{many}");
                        }
                        1 => what += &format!(" edit {:?}", self.server.edit(rnd, step)),
                        2 => what += &format!(" delete {:?}", self.server.delete(rnd)),
                        _ => {
                            // The oldest row loaded, which a catch-up reads back to.
                            let oldest = rig.ids().iter().find_map(|id| number(id));
                            if let Some(n) = oldest.filter(|n| self.server.held.remove(n).is_some())
                            {
                                self.server.gone.push(n);
                                what += &format!(" delete oldest {n}");
                            }
                        }
                    }
                }
                self.server.publish(rig);
                rig.core.ingest(connected());
                self.log.push(what);
                self.join_rooms(rig, rnd, step).await;
            }
            5 | 6 => {
                self.sync(rig);
                self.scroll_up(rig);
                self.asked += 1;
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
                    files: vec![file()],
                    ..MessageDraft::default()
                };
                match rig.core.send_message(channel(), draft).await {
                    Ok(nonce) => {
                        self.nonces.push((nonce.clone(), text.clone()));
                        self.unsent.push(Unsent {
                            nonce,
                            text,
                            ack,
                            stored: None,
                            cut_off: false,
                        });
                    }
                    Err(error) => panic!("send: {error}"),
                }
                self.log.push("send".into());
            }
            8 => {
                let echo = [Echo::Now, Echo::Later, Echo::Lost][rnd.below(3) as usize];
                self.store_send(rig, echo);
            }
            15 | 16 => self.answer_send(rig, rnd.below(3) == 0),
            17 => self.fault(rig, rnd),
            18 | 19 => {
                let by = [500, 1_500, 5_000, 70_000][rnd.below(4) as usize];
                // What was asked before the tick has gone out.
                self.drive(rig);
                for _ in 0..200 {
                    tokio::task::yield_now().await;
                }
                rig.clock.advance(by);
                let waiting = rig.core.catch_up_waits_until(&channel()) > rig.clock.now_ms();
                let pages = rig.backend.page_requests.load(Ordering::SeqCst);
                rig.core.retry_due_queries();
                self.drive(rig);
                for _ in 0..200 {
                    tokio::task::yield_now().await;
                }
                if waiting && rig.backend.page_requests.load(Ordering::SeqCst) != pages {
                    self.broken.push("read during a server wait");
                }
                self.log.push(format!("timer +{by}"));
            }
            20 => self.retry(rig, rnd).await,
            21 => {
                // Someone else's message that happens to carry one of my nonces.
                if !self.nonces.is_empty() {
                    let nonce = self.nonces[rnd.below(self.nonces.len() as u64) as usize]
                        .0
                        .clone();
                    let n = self.server.add("someone", format!("theirs {step}"));
                    self.server.nonces.insert(n, nonce);
                    self.server.publish(rig);
                    self.broadcast(rig, "newMessage", json!({ "message": self.server.json(n) }));
                    self.log.push(format!("new {n} with my nonce"));
                }
            }
            22 => {
                let gone = rnd.below(3) == 0 && !self.server.gone.is_empty();
                let n = if gone {
                    let at = rnd.below(self.server.gone.len() as u64) as usize;
                    Some(self.server.gone[at])
                } else {
                    let at = rnd.below(self.server.held.len().max(1) as u64) as usize;
                    self.server.held.keys().nth(at).copied()
                };
                if let Some(n) = n {
                    self.open(rig, Some(n));
                    self.log.push(format!("jump {n} gone={gone}"));
                }
            }
            23 => {
                // A client asks for them near the end of what is loaded.
                self.sync(rig);
                self.scroll_down(rig);
                self.asked += 1;
                let core = rig.core.clone();
                self.tasks.push(tokio::spawn(async move {
                    let _ = core.load_newer(channel()).await;
                }));
                self.log.push("newer".into());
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
                // The list is gone from the screen: the next open sends all of it.
                rig.rows.clear();
                self.closed = true;
                self.moved = true;
                self.log.push("close".into());
            }
            27 | 28 => {
                // The reader scrolls up from the newest, or back to it, in the list as core has
                // sent it.
                self.sync(rig);
                if self.at_newest {
                    let up = rnd.below(rig.rows.len().max(1) as u64) as usize;
                    self.top = rig.rows.get(up).map_or(self.top, |row| row.seq);
                    self.at_newest = false;
                    self.paint(rig, &HashSet::new(), false);
                } else {
                    self.scroll_down(rig);
                }
                self.log.push(format!("at newest {}", self.at_newest));
            }
            29 => {
                *rig.backend.attach_error.lock().unwrap() = Some(BackendError {
                    status: [0, 403, 503][rnd.below(3) as usize],
                    code: ErrorCode::Unknown("FAULT".into()),
                    message: "fault".into(),
                    retryable: false,
                    retry_after_ms: None,
                });
                self.attach_faults += 1;
                self.log.push("attach fault".into());
            }
            30 => self.retry_uploads(rig).await,
            _ => {
                self.open(rig, None);
                self.log.push("open".into());
            }
        }
        // The rail beside the conversation shows the unread counts, so they are kept up.
        rig.core.communities();
        self.drive(rig);
        for _ in 0..rnd.below(40) {
            tokio::task::yield_now().await;
        }
        self.sync(rig);
        // The server hears of a read mark at once.
        self.drive(rig);
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        self.read_marks(rig);
        self.check(rig);
        self.log.push(format!(
            "  rows {:?}",
            rig.ids().join(" ").replace("m-", "")
        ));
    }

    /// The reader scrolls back to what they had read, then down to the newest again.
    async fn read_back(&mut self, rig: &mut Rig) {
        for turn in 0..40 {
            self.sync(rig);
            // As far as something they had read before.
            let reached = rig
                .ids()
                .iter()
                .filter_map(|id| number(id))
                .any(|n| n <= self.server.read && !self.mine.contains(&n))
                || rig.core.at_history_start(channel());
            if turn > 0 && reached {
                break;
            }
            self.scroll_up(rig);
            rig.core.load_older(channel()).await.unwrap();
            rig.core.run_until_idle().await;
        }
        self.sync(rig);
        self.scroll_up(rig);
        for _ in 0..40 {
            self.scroll_down(rig);
            if rig.core.at_live_edge(channel()) {
                break;
            }
            rig.core.load_newer(channel()).await.unwrap();
            rig.core.run_until_idle().await;
            self.sync(rig);
        }
        rig.core.run_until_idle().await;
        self.sync(rig);
    }

    async fn finish(&mut self, rig: &mut Rig) -> Vec<&'static str> {
        rig.backend.gate.lock().unwrap().take();
        rig.backend.page_error.lock().unwrap().take();
        rig.backend.around_error.lock().unwrap().take();
        rig.backend.attach_error.lock().unwrap().take();
        for gate in self.gates.drain(..) {
            let _ = gate.send(());
        }
        // `run_until_idle` doesn't end while a send waits for its answer: answer them beside it.
        self.drive(rig);
        for _ in 0..STEPS {
            for _ in 0..100 {
                tokio::task::yield_now().await;
            }
            self.answer_send(rig, false);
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
        rig.core.run_until_idle().await;
        self.sync(rig);
        // Only what the user would do: rows on screen get no second open.
        if rig.rows.is_empty() {
            self.moved = true;
            self.closed = false;
            rig.core.open_conversation_unread(channel()).await.unwrap();
        }
        let pages = |rig: &Rig| rig.backend.page_requests.load(Ordering::SeqCst);
        let before = pages(rig);
        let mut last = before;
        for _ in 0..8 {
            rig.clock.advance(70_000);
            rig.core.retry_due_queries();
            rig.core.run_until_idle().await;
            last = pages(rig);
        }
        rig.clock.advance(400_000);
        rig.core.retry_due_queries();
        rig.core.run_until_idle().await;
        self.sync(rig);
        let mut wrong = Vec::new();
        if pages(rig) != last {
            wrong.push("still retrying");
        }
        // One catch-up is at most a handful of pages here.
        if last - before > 20 {
            wrong.push("too many reads");
        }
        for _ in 0..40 {
            if rig.core.at_live_edge(channel()) {
                break;
            }
            rig.core.load_newer(channel()).await.unwrap();
            rig.core.run_until_idle().await;
            self.sync(rig);
            self.scroll_down(rig);
        }
        self.sync(rig);
        // Broadcasts still on their way come last, so that no reset hides how the pages left it.
        self.flush_echoes(rig);
        rig.core.run_until_idle().await;
        self.sync(rig);
        // The reader goes down to the newest: it's marked as read.
        self.scroll_down(rig);
        rig.core.run_until_idle().await;
        self.sync(rig);
        if self.passed {
            self.read_back(rig).await;
        }
        // Only what no list can hold is left unread after that: more than the row limit, with
        // nothing to say where it began.
        if self.passed
            && !self.server.held.contains_key(&self.server.read)
            && self.server.unread().count() + SCREEN >= self.cap
        {
            self.moved = true;
            self.skipped_to = self.server.next.saturating_sub(1);
            rig.core.jump_to_present(channel()).await.unwrap();
            rig.core.run_until_idle().await;
            self.sync(rig);
            rig.core.run_until_idle().await;
            self.sync(rig);
        }
        self.retry_uploads(rig).await;
        rig.core.run_until_idle().await;
        self.sync(rig);
        if rig
            .rows
            .iter()
            .any(|row| row.uploads.iter().any(|upload| upload.failed.is_some()))
        {
            wrong.push("file left failed");
        }
        let newest = rig
            .rows
            .iter()
            .rev()
            .find_map(|row| row.id.as_deref().and_then(number));
        let marked = rig
            .realtime
            .emitted
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(name, _)| name == "markAsRead")
            .and_then(|(_, payload)| number(payload["lastReadMessageId"].as_str()?));
        // Sent, and got there: one lost with the socket doesn't count.
        if newest.is_some() && (newest != marked || newest > Some(self.server.read)) {
            wrong.push("newest not marked read");
        }
        self.check(rig);
        let total = u64::from(self.asked + self.faults) * 2 + 2 * STEPS as u64;
        if pages(rig) > total * 4 {
            wrong.push("too many reads");
        }
        wrong.append(&mut self.broken);
        let mut shown = Vec::new();
        let mut in_order = Vec::new();
        let oldest_shown = rig
            .rows
            .iter()
            .filter_map(|row| row.id.as_deref().and_then(number))
            .filter(|n| !self.mine.contains(n))
            .min();
        for row in &rig.rows {
            let Some(n) = row.id.as_deref().and_then(number) else {
                // Still pending or failed: fine only for a message the server doesn't have, or one
                // older than what was read.
                let held = row
                    .client_nonce
                    .as_deref()
                    .and_then(|nonce| self.server.mine_with(nonce))
                    .filter(|n| self.server.held.contains_key(n));
                if held.is_some_and(|n| oldest_shown.is_some_and(|oldest| n >= oldest)) {
                    wrong.push("unsettled row of a saved message");
                }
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
            if !self.typed_here.contains(&row.seq) {
                in_order.push(n);
            }
        }
        if !in_order.is_sorted() {
            wrong.push("out of order");
        }
        let mut sorted = shown.clone();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            wrong.push("duplicate");
        }
        if let Some(oldest) = oldest_shown {
            if self
                .server
                .held
                .range(oldest..)
                .any(|(n, _)| !sorted.contains(n))
            {
                wrong.push("missing");
            }
            if let Some(floor) = self.floor
                && self
                    .server
                    .held
                    .range(floor..oldest)
                    .any(|(n, _)| !sorted.contains(n))
            {
                wrong.push("history cut");
            }
        } else if self.server.held.keys().any(|n| !sorted.contains(n)) {
            wrong.push("blank");
        }
        let uploads = rig.backend.uploads.lock().unwrap().clone();
        let attaches = rig.backend.attaches.lock().unwrap().clone();
        for (nonce, _) in &self.nonces {
            let Some(n) = self.server.mine_with(nonce) else {
                continue;
            };
            let held = self.server.held.contains_key(&n);
            let message = id(n);
            let uploaded = uploads
                .iter()
                .filter(|(_, _, to)| to.as_deref() == Some(message.as_str()))
                .count();
            let files: Vec<_> = attaches
                .iter()
                .filter(|(to, _)| *to == message)
                .map(|(_, file)| file)
                .collect();
            let attached = files.iter().collect::<HashSet<_>>().len();
            // Asked again only after a failure, and then for the same file.
            if uploaded > 1 || attached > 1 || files.len() > 1 + self.attach_faults {
                wrong.push("file sent twice");
            }
            // Settled, so the message's id was learned.
            if held && rig.core.send_state(nonce).is_none() && (uploaded != 1 || attached != 1) {
                wrong.push("file never sent");
            }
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
    let mut run = Run {
        cap: if rnd.below(3) == 0 { LOW_CAP } else { MAX_ROWS },
        ..Run::default()
    };
    // Some start with less than a page.
    let first = match rnd.below(4) {
        0 => 1 + rnd.below(4),
        1 => 5 + rnd.below(55),
        _ => 60 + rnd.below(60),
    };
    for _ in 0..first {
        let n = run.server.next;
        run.server.add("someone", format!("m {n}"));
    }
    run.server.read = run.server.next - 1;
    let rig = Rig::new();
    run.server.publish(&rig);
    let mut rig = rig.signed_in().await;
    rig.core.communities();
    rig.core.open_conversation(channel()).await.unwrap();
    rig.core.limit_rows(&channel(), run.cap);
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
        None => {
            let first = number("RESYNC_FUZZ_FIRST").unwrap_or(1);
            first..=first + number("RESYNC_FUZZ_SEEDS").unwrap_or(SEEDS) - 1
        }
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
            if failures.is_empty() && !one {
                println!("seed {seed}:\n{}", log.join("\n"));
            }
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

/// The limit's read and the late answer's each brought less than a screen, more than one
/// together. These failed when the model drew nothing between the two, though seconds pass there:
/// it then held that the reader never saw what the first one brought.
#[tokio::test]
async fn two_catch_ups_on_one_connection_mark_nothing_unseen() {
    for seed in [5976, 9763, 17133, 19421] {
        let (wrong, log) = run(seed).await;
        assert!(
            wrong.is_empty(),
            "seed {seed}: {wrong:?}\n{}",
            log.join("\n")
        );
    }
}
