//! Older messages: the sending keys a device has no seal of are listed, opened here and sealed
//! to it, newest first, a page at a time. For another device they are opened with this device's
//! keys, as the rules' task asks. For this device itself they are opened with a typed recovery
//! key; that work has no task, so where it is stays in memory, and it starts from the newest
//! again when the key is typed again: what was posted is no longer listed. After new keys, what
//! this device's earlier ones open is moved to the new ones in the same way, by itself.
//!
//! One request is under way at a time, and everything else goes first. A page is listed, read in
//! parts, each sealed as it arrives, and posted; then where it ended is stored. A request given
//! up is made again, and a run that ends repeats at most one page: a seal that is there is kept.
//!
//! Whether the target may be given keys is asked of the rules before each request, each sealing
//! and for the list head each key names. An opened key lives for its one sealing; nothing of a
//! page is stored but the key ref it ended at and whether a key up to there could not be passed
//! on. A task that reaches the end keeps that for the target.
//!
//! The end of a page is stored only once its seals are. A page that brings nothing new is not
//! asked for again at once: it waits out the pauses, and then for something new.
//!
//! Repair: once per connection, when nothing else is to do, each of my other app devices gets
//! the seals it lacks of keys written while it was on my list, as the rules say. It needs no
//! tap, covers one page, the newest, and stores nothing. It gives way to older messages that
//! are asked for, and a device whose repair is refused, or fails after every pause, is done
//! for this connection. A run waits for its first joined connection.

use std::collections::HashSet;
use std::num::NonZeroU64;
use std::time::Duration;

use semaphore_e2ee::rules::{Action, Event, Head, Status};
use semaphore_e2ee::{DeviceId, Header, List, SealSecret, base64url, from_base64url};
use semaphore_wire::types as wire;
use tokio::time::Instant;

use super::devices::id_text as device_id_text;
use super::{Answered, Refusal, RetryKey, Run, answered, device_todo, give_way, refusal, user_id};
use crate::backend::E2eeCallError;
use crate::e2ee::account;

/// The most missing keys in one answer of the server, and so in one page.
const PAGE: usize = 300;
/// The most keys one read takes.
const KEYS_PER_READ: usize = 100;
/// Sealing lets the core's other work in after this many keys.
const GIVE_WAY_EVERY: usize = 25;
/// The characters of a key ref: a hash in base64url.
const REF_LENGTH: usize = 43;
/// After this many pages in a row with nothing to post, the next one waits a moment: 3,000 keys
/// that can't be opened here cost one pause.
const EMPTY_PAGES: u32 = 10;
const EMPTY_PAUSE: Duration = Duration::from_secs(5);

/// What the seals of older keys are opened with.
#[derive(Clone, Copy)]
enum Opener {
    /// This device's seal key, and those it keeps from earlier.
    Mine,
    /// The recovery key in use.
    Recovery,
}

/// Whom to serve, and how.
struct Goal {
    target: String,
    opener: Opener,
    /// The rules' task this carries out; where a task's page ended is stored.
    task: Option<u64>,
    /// Nobody asked for this: only what the target could read when it was written goes to it.
    repair: bool,
}

impl Goal {
    /// Without a task, this device serves itself: with the typed key, or with its earlier
    /// ones.
    fn retry_key(&self) -> RetryKey {
        if self.repair {
            return RetryKey::Repair;
        }
        self.task.map_or(
            match self.opener {
                Opener::Recovery => RetryKey::Reseal,
                Opener::Mine => RetryKey::Old,
            },
            RetryKey::Task,
        )
    }
}

struct Page {
    /// The keys the target lacks, as listed.
    refs: Vec<String>,
    /// The server had as many as one answer holds, so there may be more.
    full: bool,
    /// Some key of it could not be passed on.
    missing: bool,
    /// How many of them have been read and sealed.
    read: usize,
    seals: Vec<wire::EeKeyRefSealDto>,
    /// The head of my list the seals were made on.
    head: Option<Head>,
}

struct Work {
    goal: Goal,
    /// The key ref the next page starts after.
    before: Option<String>,
    page: Option<Page>,
    /// Some key of the pages that are through could not be passed on.
    missing: bool,
    /// The refs of the last page that is through.
    last: HashSet<String>,
    /// How often the mark was refused.
    restarts: u32,
    /// How many pages in a row had nothing to post.
    empty: u32,
}

impl Work {
    fn new(goal: Goal, mark: Option<(String, bool)>) -> Self {
        let (before, missing) = match mark {
            Some((before, missing)) => (Some(before), missing),
            None => (None, false),
        };
        Self {
            goal,
            before,
            page: None,
            missing,
            last: HashSet::new(),
            restarts: 0,
            empty: 0,
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    work: Option<Work>,
    /// The head of my list that "what does this device lack" was last answered for.
    pub(super) asked: Option<Head>,
    /// Until when the server asked to be left alone. Nothing new shortens it.
    wait: Option<Instant>,
    /// The joins of the socket counted when the engine last looked; what came with that count
    /// has been read since, or is about to be.
    pub(super) joins: u64,
    /// The count when this run began outside the rooms: repair waits for a later one.
    before: u64,
    /// The connection `repaired` is about.
    connection: u64,
    /// The devices that had their page of repair on it.
    repaired: HashSet<String>,
}

impl History {
    /// For a run that begins when `before` joins are of connections that are gone.
    pub(super) fn new(before: u64) -> Self {
        Self {
            before,
            ..Self::default()
        }
    }

    /// Whether the work under way is a repair.
    pub(super) fn repairing(&self) -> bool {
        self.work.as_ref().is_some_and(|work| work.goal.repair)
    }

    pub(super) fn forget(&mut self) {
        self.work = None;
    }

    pub(super) fn waits_until(&self) -> Option<Instant> {
        self.wait
    }
}

pub(super) enum Brought {
    Missing(Result<Vec<wire::EeKeyHeaderDto>, E2eeCallError>),
    Keys(Result<Vec<wire::EeKeyDto>, E2eeCallError>),
    Sealed(Result<Vec<wire::EeKeySealResultDto>, E2eeCallError>),
    /// Whether this device lacks any key, asked on this head of my list.
    Lacking(Head, Result<Vec<wire::EeKeyHeaderDto>, E2eeCallError>),
}

impl Brought {
    pub(super) fn error(&self) -> Option<&E2eeCallError> {
        match self {
            Self::Missing(result) => result.as_ref().err(),
            Self::Keys(result) => result.as_ref().err(),
            Self::Sealed(result) => result.as_ref().err(),
            Self::Lacking(_, result) => result.as_ref().err(),
        }
    }
}

fn is_key_ref(text: &str) -> bool {
    text.len() == REF_LENGTH
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn head_of(list: &List) -> Option<Head> {
    Some(Head {
        generation: u64::from(list.generation()),
        number: u64::from(list.number()),
        hash: base64url(list.hash_at(list.number())?.as_bytes()),
    })
}

pub(super) fn device_id(text: &str) -> Option<DeviceId> {
    let id = uuid::Uuid::parse_str(text).ok()?;
    Some(DeviceId::new(id.into_bytes()))
}

impl Run<'_> {
    /// My list and its head, if the rules let this device hand older keys to `target` on it.
    pub(super) fn hand_over(&self, target: &str) -> Option<(&List, Head)> {
        // A no counts also while the removal is not under way.
        if !self.keys_usable() || self.status() != Some(Status::Listed) || self.unwanted(target) {
            return None;
        }
        let list = self.own_list()?;
        let head = head_of(list)?;
        let state = &self.device.as_ref()?.state;
        state.may_hand_over(&head, target).then_some((list, head))
    }

    /// [`Self::hand_over`], and for this device itself only while the typed key is my list's.
    fn serves(&self, target: &str, opener: Opener) -> Option<(&List, Head)> {
        match opener {
            Opener::Recovery if !self.may_bring_back(target) => None,
            _ => self.hand_over(target),
        }
    }

    /// What this device itself lacks comes before what others do: it can only pass on what it
    /// has.
    fn own_goal(&self) -> Option<Goal> {
        let device = self.device.as_ref()?;
        let recovery = device.reseal().map(|_| Opener::Recovery);
        let old = device.reseal_old().then_some(Opener::Mine);
        recovery.into_iter().chain(old).find_map(|opener| {
            let goal = Goal {
                target: device.state.own().device.clone(),
                opener,
                task: None,
                repair: false,
            };
            (self.retries.due(goal.retry_key()) && self.serves(&goal.target, opener).is_some())
                .then_some(goal)
        })
    }

    /// Whether the work still has its reason: its task, or for the earlier keys the file saying
    /// so.
    fn still_wanted(&self, goal: &Goal) -> bool {
        if goal.repair {
            return true;
        }
        match (goal.task, goal.opener) {
            (Some(task), _) => self.has_task(task),
            (None, Opener::Mine) => self.device.as_ref().is_some_and(|held| held.reseal_old()),
            (None, Opener::Recovery) => true,
        }
    }

    /// The first work that can be done now.
    fn next_goal(&self) -> Option<Goal> {
        if let Some(goal) = self.own_goal() {
            return Some(goal);
        }
        device_todo(&self.device).iter().find_map(|task| {
            let Action::SealHistory { device } = &task.action else {
                return None;
            };
            let goal = Goal {
                target: device.clone(),
                opener: Opener::Mine,
                task: Some(task.id),
                repair: false,
            };
            (self.retries.due(goal.retry_key()) && self.hand_over(device).is_some()).then_some(goal)
        })
    }

    /// Whether older messages wait to be sent or moved. Not the typed recovery key's work:
    /// that may wait for the key for good.
    fn older_waits(&self) -> bool {
        let older = (device_todo(&self.device).iter())
            .any(|task| matches!(task.action, Action::SealHistory { .. }));
        older || self.device.as_ref().is_some_and(|held| held.reseal_old())
    }

    /// The next of my other app devices that has not had its repair on this connection. Only
    /// once nothing is left that older keys are sent or brought back for.
    fn repair_goal(&mut self) -> Option<Goal> {
        let connection = self.history.joins;
        if self.history.connection != connection {
            self.history.connection = connection;
            self.history.repaired.clear();
        }
        if connection <= self.history.before
            || self.older_waits()
            || !self.retries.due(RetryKey::Repair)
        {
            return None;
        }
        let state = &self.device.as_ref()?.state;
        let (own, user) = (&state.own().device, self.who.user());
        let target = (self.own_list()?.active().iter())
            .map(|entry| device_id_text(&entry.sign))
            .find(|id| {
                id != own
                    && !self.history.repaired.contains(id)
                    && state.is_app_device(user, id)
                    && self.hand_over(id).is_some()
            })?;
        Some(Goal {
            target,
            opener: Opener::Mine,
            task: None,
            repair: true,
        })
    }

    /// Starts the next request, if there is one to make. True if something was done at once.
    pub(super) fn send_older(&mut self) -> bool {
        if self
            .history
            .wait
            .is_some_and(|until| until > Instant::now())
        {
            return false;
        }
        // A task that is gone, or may not be served now, is let go of. One that waits for its
        // pause keeps its page, unless another can be worked on meanwhile. A repair is let go
        // of also for its pause, and for older messages that wait.
        let stays = self.history.work.as_ref().is_some_and(|work| {
            let goal = &work.goal;
            let gives_way =
                goal.repair && (!self.retries.due(RetryKey::Repair) || self.older_waits());
            !gives_way
                && self.still_wanted(goal)
                && self.serves(&goal.target, goal.opener).is_some()
        });
        let due = (self.history.work.as_ref())
            .is_some_and(|work| self.retries.due(work.goal.retry_key()));
        if !stays || !due {
            match self.next_goal() {
                Some(goal) => {
                    let mark = self
                        .device
                        .as_ref()
                        .and_then(|device| device.history_mark(&goal.target, goal.task?));
                    self.history.work = Some(Work::new(goal, mark));
                }
                None if stays => return false,
                None => {
                    self.history.work = None;
                    self.ask_lacking();
                    if self.server.is_some() {
                        return false;
                    }
                    let Some(goal) = self.repair_goal() else {
                        return false;
                    };
                    self.history.work = Some(Work::new(goal, None));
                }
            }
        }
        let Some(work) = &mut self.history.work else {
            return false;
        };
        let (target, opener) = (work.goal.target.clone(), work.goal.opener);
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        let Some(page) = &work.page else {
            let before = work.before.clone();
            self.server = Some(Box::pin(async move {
                let limit = NonZeroU64::new(PAGE as u64);
                let call = backend.e2ee_missing_keys(&session, target, before, limit);
                Answered::Older(Brought::Missing(answered(call).await))
            }));
            return false;
        };
        if page.read < page.refs.len() {
            let refs = page.refs[page.read..].iter().take(KEYS_PER_READ);
            let refs: Vec<String> = refs.cloned().collect();
            self.server = Some(Box::pin(async move {
                let call = backend.e2ee_keys(&session, refs);
                Answered::Older(Brought::Keys(answered(call).await))
            }));
            return false;
        }
        let made_on = page.head.clone();
        let seals = page.seals.clone();
        // Sealed on a list that has moved: the page is done again on the one there is now.
        let current = self.serves(&target, opener).map(|(_, head)| head);
        if current != made_on {
            if let Some(work) = &mut self.history.work {
                work.page = None;
            }
            return true;
        }
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_post_seals(&session, target, seals);
            Answered::Older(Brought::Sealed(answered(call).await))
        }));
        false
    }

    /// Asks whether this device lacks any older key, where that is due.
    fn ask_lacking(&mut self) {
        let Some(head) = self.lacking_head() else {
            return;
        };
        let Some(device) = &self.device else {
            return;
        };
        let target = device.state.own().device.clone();
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_missing_keys(&session, target, None, NonZeroU64::new(1));
            Answered::Older(Brought::Lacking(head, answered(call).await))
        }));
    }

    /// Nothing lacking ends the wait for the recovery key, as far as a list read then still
    /// names it. Anything else stands until my list or the server says something new.
    async fn lacking_brought(
        &mut self,
        head: Head,
        result: Result<Vec<wire::EeKeyHeaderDto>, E2eeCallError>,
    ) {
        match result {
            Ok(keys) if keys.is_empty() => {
                if self.recovering.is_none() {
                    self.recovered(None).await;
                }
            }
            Ok(_) => {
                self.history.asked = Some(head);
                self.retries.done(RetryKey::Reseal);
            }
            Err(error) => {
                let asked = match &error {
                    E2eeCallError::Failed { retry_after_ms, .. } => {
                        retry_after_ms.map(Duration::from_millis)
                    }
                    _ => None,
                };
                if let Some(asked) = asked {
                    self.history.wait = Some(Instant::now() + asked);
                }
                match refusal(&error) {
                    Refusal::Off => self.off = true,
                    Refusal::NotOnDevice => {
                        self.forget_registration().await;
                        self.retries.fail(RetryKey::Reseal);
                    }
                    Refusal::Retry => self.retries.fail_after(RetryKey::Reseal, asked),
                    Refusal::Failed(why) => {
                        log::warn!("e2ee: a look for older keys was refused ({why})");
                        self.retries.hold(RetryKey::Reseal);
                    }
                }
            }
        }
    }

    pub(super) async fn older_brought(&mut self, brought: Brought) {
        let brought = match brought {
            Brought::Lacking(head, result) => return self.lacking_brought(head, result).await,
            other => other,
        };
        // Nothing is kept of work that ended while the request ran.
        let stays = self
            .history
            .work
            .as_ref()
            .is_some_and(|work| self.still_wanted(&work.goal));
        if !stays {
            self.history.work = None;
            return;
        }
        match brought {
            Brought::Missing(Ok(keys)) => self.listed_missing(keys).await,
            Brought::Keys(Ok(keys)) => self.seal_older(keys).await,
            // What each seal came to changes nothing: one that is there is kept, and one of a
            // key that is gone is not wanted.
            Brought::Sealed(Ok(_)) => self.page_done().await,
            Brought::Missing(Err(error)) => {
                // The key the last page ended at is gone: from the newest again.
                let marked = self
                    .history
                    .work
                    .as_ref()
                    .is_some_and(|w| w.before.is_some());
                if marked
                    && matches!(
                        error,
                        E2eeCallError::Failed {
                            status: Some(400),
                            ..
                        }
                    )
                {
                    self.start_again().await;
                } else {
                    self.older_refused(&error).await;
                }
            }
            Brought::Keys(Err(error)) => self.older_refused(&error).await,
            Brought::Lacking(..) => {}
            Brought::Sealed(Err(error)) => {
                // A chat was deleted meanwhile, and nothing was stored: the page is listed
                // again, without it.
                if matches!(
                    error,
                    E2eeCallError::Failed {
                        status: Some(404),
                        ..
                    }
                ) {
                    if let Some(work) = &mut self.history.work {
                        work.page = None;
                    }
                    self.page_refused("the chat of a key is gone");
                } else {
                    self.older_refused(&error).await;
                }
            }
        }
    }

    async fn listed_missing(&mut self, keys: Vec<wire::EeKeyHeaderDto>) {
        let listed = keys.len();
        if listed == 0 {
            let task = self.history.work.as_ref().and_then(|work| work.goal.task);
            self.older_done(task).await;
            return;
        }
        let Some(work) = &mut self.history.work else {
            return;
        };
        let mut missing = false;
        let refs: Vec<String> = keys
            .into_iter()
            .map(|key| key.ref_)
            .take(PAGE)
            .filter(|key_ref| {
                let good = is_key_ref(key_ref);
                missing |= !good;
                good
            })
            .collect();
        let nothing_new = refs.last() == work.before.as_ref()
            || refs.iter().all(|key_ref| work.last.contains(key_ref));
        if refs.is_empty() || nothing_new {
            self.page_refused("a page of keys brought nothing new");
            return;
        }
        work.page = Some(Page {
            refs,
            full: listed >= PAGE,
            missing,
            read: 0,
            seals: Vec::new(),
            head: None,
        });
    }

    /// The mark was refused: the work starts from the newest again, and everything still
    /// lacking is listed anew. The first time at once.
    async fn start_again(&mut self) {
        let Some(work) = &mut self.history.work else {
            return;
        };
        work.before = None;
        work.missing = false;
        work.last.clear();
        work.restarts += 1;
        let again = work.restarts > 1;
        self.store_mark(None).await;
        if again {
            self.page_refused("the mark was refused again");
        }
    }

    /// The same is not asked again at once: after the pauses, and then for something new.
    fn page_refused(&mut self, why: &str) {
        let Some(work) = &self.history.work else {
            return;
        };
        let key = work.goal.retry_key();
        self.retries.fail(key);
        if self.retries.held(key) {
            log::warn!("e2ee: older keys wait for something new ({why})");
            self.need_sync = true;
            self.give_up();
        }
    }

    /// Lets go of work that is given up. A repair's device is done for this connection, and
    /// the others have their turn.
    fn give_up(&mut self) {
        let Some(work) = self.history.work.take() else {
            return;
        };
        if work.goal.repair {
            self.retries.done(RetryKey::Repair);
            self.history.repaired.insert(work.goal.target);
        }
    }

    /// Seals what of one read this device can open and may pass on.
    async fn seal_older(&mut self, keys: Vec<wire::EeKeyDto>) {
        let Some(work) = &self.history.work else {
            return;
        };
        let (target, opener) = (work.goal.target.clone(), work.goal.opener);
        let repair = work.goal.repair;
        let secrets = self.openers(opener);
        let mut seals = Vec::new();
        let Some((list, head)) = self.serves(&target, opener) else {
            self.history.work = None;
            return;
        };
        let Some(page) = &work.page else {
            return;
        };
        // The list moved between two parts of the page: it is listed again.
        if page.head.as_ref().is_some_and(|made_on| *made_on != head) {
            if let Some(work) = &mut self.history.work {
                work.page = None;
            }
            return;
        }
        let asked = &page.refs[page.read..];
        let asked = &asked[..asked.len().min(KEYS_PER_READ)];
        for (at, key) in keys.iter().enumerate() {
            if asked.contains(&key.ref_) {
                seals.extend(self.seal_for(key, &secrets, list, &target, repair));
            }
            if at % GIVE_WAY_EVERY == GIVE_WAY_EVERY - 1 {
                give_way().await;
            }
        }
        let read = page.read + asked.len();
        // No seal for this device, one that doesn't open, a header that isn't right.
        let missing = asked.iter().any(|key_ref| {
            !seals
                .iter()
                .any(|seal: &wire::EeKeyRefSealDto| *seal.key_ref == **key_ref)
        });
        drop(keys);
        let Some(page) = self
            .history
            .work
            .as_mut()
            .and_then(|work| work.page.as_mut())
        else {
            return;
        };
        page.read = read;
        page.missing |= missing;
        page.head = Some(head);
        page.seals.append(&mut seals);
        if page.read == page.refs.len() && page.seals.is_empty() {
            self.page_done().await;
        }
    }

    /// The device ids and seal keys to open with.
    fn openers(&self, opener: Opener) -> Vec<(String, SealSecret)> {
        let Some(device) = &self.device else {
            return Vec::new();
        };
        match opener {
            Opener::Recovery => (self.recovering.as_ref())
                .zip(user_id(self.who.user()))
                .map(|(held, user)| {
                    let id = device_id_text(&held.key.signing_key(user).public());
                    (id, held.key.seal_secret(user))
                })
                .into_iter()
                .collect(),
            Opener::Mine => device
                .keys()
                .map(|pair| (pair.device(), pair.seal_secret()))
                .into_iter()
                .chain(
                    device
                        .old_keys()
                        .iter()
                        .map(|old| (old.device(), old.seal_secret())),
                )
                .collect(),
        }
    }

    /// `key` sealed to `target`, or `None` if it can't be opened here or must not go.
    fn seal_for(
        &self,
        key: &wire::EeKeyDto,
        secrets: &[(String, SealSecret)],
        list: &List,
        target: &str,
        repair: bool,
    ) -> Option<wire::EeKeyRefSealDto> {
        let header = Header::read_outer(&from_base64url(&key.header)?).ok()?;
        if base64url(header.key_ref().as_bytes()) != key.ref_ {
            return None;
        }
        // The head this key's writer knew me by.
        let me = user_id(self.who.user())?;
        let named = &header.members().iter().find(|m| m.user == me)?.head;
        let named = Head {
            generation: u64::from(named.generation),
            number: u64::from(named.number),
            hash: base64url(named.hash.as_bytes()),
        };
        let state = &self.device.as_ref()?.state;
        let allowed = if repair {
            state.may_repair(&named, target)
        } else {
            state.may_hand_over(&named, target)
        };
        if !allowed {
            return None;
        }
        let opened = secrets.iter().find_map(|(device, secret)| {
            let seal = key.seals.iter().find(|seal| seal.device == *device)?;
            let sealed = from_base64url(&seal.sealed)?;
            semaphore_e2ee::open_outer(&sealed, &header, device_id(device)?, secret).ok()
        })?;
        let mut random = |out: &mut [u8]| getrandom::fill(out).expect("the system's random source");
        let sealed =
            semaphore_e2ee::seal_outer(&mut random, &header, &opened, list, device_id(target)?)
                .ok()?;
        serde_json::from_value(serde_json::json!({
            "keyRef": key.ref_,
            "sealed": base64url(&sealed),
        }))
        .ok()
    }

    /// The page is through: on to the next, or the end.
    async fn page_done(&mut self) {
        let Some(work) = &mut self.history.work else {
            return;
        };
        let (key, task) = (work.goal.retry_key(), work.goal.task);
        let repair = work.goal.repair;
        let Some(page) = work.page.take() else {
            return;
        };
        // One page: the rest is looked at on the next connection.
        if repair {
            self.older_done(None).await;
            return;
        }
        work.missing |= page.missing;
        let next = page.refs.last().cloned().filter(|_| page.full);
        let Some(last) = next else {
            self.older_done(task).await;
            return;
        };
        work.before = Some(last.clone());
        work.empty = if page.seals.is_empty() {
            work.empty + 1
        } else {
            0
        };
        if work.empty >= EMPTY_PAGES {
            work.empty = 0;
            let until = Instant::now() + EMPTY_PAUSE;
            self.history.wait = Some(self.history.wait.map_or(until, |wait| wait.max(until)));
        }
        work.last = page.refs.into_iter().collect();
        // A mark that keeps being refused counts up to the pauses.
        if work.restarts <= 1 {
            self.retries.done(key);
        }
        self.store_mark(Some(last)).await;
    }

    /// The task is through. What it left out is stored with its end, in one write.
    async fn older_done(&mut self, task: Option<u64>) {
        let Some(work) = self.history.work.take() else {
            return;
        };
        if work.goal.repair {
            self.retries.done(RetryKey::Repair);
            self.history.repaired.insert(work.goal.target);
            return;
        }
        match (task, work.goal.opener) {
            (_, Opener::Recovery) => return self.recovered(Some(work.missing)).await,
            (None, Opener::Mine) => return self.moved(work.missing).await,
            (Some(_), Opener::Mine) => {}
        }
        let (Some(task), Some(mut next)) = (task, self.device.clone()) else {
            return;
        };
        if !self.has_task(task) {
            return;
        }
        // What this device lacks itself it could not pass on.
        let missing = work.missing || next.own_older_missing();
        next.set_older_missing(&work.goal.target, missing);
        // The mark goes with the task.
        let _ = next.apply(Event::Did { id: task });
        if self.commit(account::save(next)).await {
            self.retries.done(RetryKey::Open);
            self.retries.done(RetryKey::Task(task));
        }
    }

    /// Stores where the page ended. A write that fails opens the account again.
    async fn store_mark(&mut self, before: Option<String>) {
        let Some(work) = &self.history.work else {
            return;
        };
        let (Some(task), Some(mut next)) = (work.goal.task, self.device.clone()) else {
            return;
        };
        next.set_history_mark(&work.goal.target, task, before, work.missing);
        self.commit(account::save(next)).await;
    }

    /// Whether the last sending of older keys to `target` from here left some out.
    pub(super) fn older_missing(&self, target: &str) -> Option<bool> {
        self.device.as_ref()?.older_missing(target)
    }

    async fn older_refused(&mut self, error: &E2eeCallError) {
        let Some(work) = &self.history.work else {
            return;
        };
        let (key, repair) = (work.goal.retry_key(), work.goal.repair);
        let asked = match error {
            E2eeCallError::Failed { retry_after_ms, .. } => {
                retry_after_ms.map(Duration::from_millis)
            }
            _ => None,
        };
        if let Some(asked) = asked {
            self.history.wait = Some(Instant::now() + asked);
        }
        match refusal(error) {
            Refusal::Off => self.off = true,
            Refusal::NotOnDevice => {
                self.forget_registration().await;
                self.retries.fail(key);
            }
            Refusal::Retry => self.retries.fail_after(key, asked),
            // The list moved while the server took the seals.
            Refusal::Failed(_)
                if matches!(
                    error,
                    E2eeCallError::Failed {
                        status: Some(409),
                        ..
                    }
                ) =>
            {
                self.need_sync = true;
                self.retries.fail(key);
            }
            // The task stays, until something new: the rules drop it when the device is off
            // the list.
            Refusal::Failed(why) => {
                log::warn!("e2ee: older keys were refused ({why})");
                self.need_sync = true;
                self.retries.hold(key);
                self.give_up();
            }
        }
        // The pauses ran out.
        if repair && self.retries.held(key) {
            self.give_up();
        }
    }
}
