//! My other devices: who waits, letting one in, the notes, ending sessions and leaving the
//! list.
//!
//! A change to a list is made in two calls: a look, which reads the server, and after checking
//! that the task still stands, the post. What a post brought is not trusted: the list is read
//! again, which shows what the server holds, also after a lost answer or a conflict.

use std::collections::HashMap;

use semaphore_e2ee::rules::{Action, Ask, ConsentFact, Event, Note, NoteFact, Status};
use semaphore_e2ee::{
    ChatId, DeviceId, Handover, Hash, List, NoteChat, NoteContext, NoteList, NotePerson, Role,
    SealKey, SignKey, SigningKey, Subject, UserId, base64url, device_id, from_base64url, read_note,
    write_note,
};
use semaphore_wire::types as wire;
use serde_json::json;

use super::{
    Answered, Refusal, RetryKey, Run, answered, device_todo, newest_own, refusal, user_id,
};
use crate::backend::E2eeCallError;
use crate::model::{E2eeAsk, E2eeWaiting};

/// How many pauses a removal of this device is given.
const REMOVAL_PAUSES: usize = 3;

/// A device that waits, with a consent that fits my list.
pub(super) struct Waiting {
    pub(super) row: wire::EeDeviceDto,
    pub(super) consent: String,
    pub(super) fact: ConsentFact,
}

pub(super) struct Session {
    pub(super) name: String,
    signed_in_at_ms: Option<u64>,
}

pub(super) fn sessions_of(rows: Vec<wire::SessionInfoDto>) -> HashMap<String, Session> {
    rows.into_iter()
        .map(|row| {
            let session = Session {
                name: row.device_name,
                signed_in_at_ms: u64::try_from(row.created_at.as_millisecond()).ok(),
            };
            (row.id, session)
        })
        .collect()
}

fn bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    from_base64url(text)?[..].try_into().ok()
}

pub(super) fn id_text(sign: &SignKey) -> String {
    uuid::Uuid::from_bytes(*device_id(sign).as_bytes()).to_string()
}

fn id_of(text: &str) -> Option<[u8; 16]> {
    uuid::Uuid::parse_str(text).ok().map(uuid::Uuid::into_bytes)
}

/// The keys of a waiting row and its consent to join `list`, if the signature fits and the row's
/// id is the one the keys give.
fn consented(row: &wire::EeDeviceDto, list: &List) -> Option<(Subject, [u8; 64], ConsentFact)> {
    let consent = bytes::<64>(row.consent.as_deref()?)?;
    let sign = SignKey::new(bytes(&row.sign_key)?).ok()?;
    let seal = SealKey::new(bytes(&row.seal_key)?).ok()?;
    let fact = ConsentFact::of(list, Role::App, &sign, &seal, &consent)?;
    let subject = Subject {
        sign,
        seal,
        role: Role::App,
    };
    (id_text(&sign) == row.id).then_some((subject, consent, fact))
}

/// The request that adds `list`'s entries from `from` on to the server's list.
pub(super) fn entries_from(list: &List, from: u32) -> Option<wire::AddEeListEntriesDto> {
    let entries = (from..=list.number())
        .map(|number| list.entry(number).map(base64url))
        .collect::<Option<Vec<_>>>()?;
    serde_json::from_value(
        json!({ "generation": list.generation(), "from": from, "entries": entries }),
    )
    .ok()
}

/// `list` with these devices taken off it, as a request. `None` if none of them is on it.
fn removals(
    list: &List,
    key: &SigningKey,
    devices: &[String],
) -> Option<wire::AddEeListEntriesDto> {
    let mut next = list.clone();
    for device in devices {
        let subject = next
            .active()
            .iter()
            .find(|subject| id_text(&subject.sign) == *device)
            .copied();
        if let Some(subject) = subject {
            next.append_remove(key, subject, &[]).ok()?;
        }
    }
    let from = list.number() + 1;
    (next.number() >= from)
        .then(|| entries_from(&next, from))
        .flatten()
}

/// `list` with this device taken off it, as a request.
pub(super) fn removal(list: &List, key: &SigningKey) -> Option<wire::AddEeListEntriesDto> {
    removals(list, key, &[id_text(&key.public())])
}

/// The rules' note as the writer takes it.
fn handover(note: Note) -> Handover {
    let head = |head: &semaphore_e2ee::rules::Head| {
        Some(NoteList {
            generation: u32::try_from(head.generation).ok()?,
            number: u32::try_from(head.number).ok()?,
            hash: Hash(bytes(&head.hash)?),
        })
    };
    Handover {
        left_out: u32::try_from(note.left_out).unwrap_or(u32::MAX),
        chats: note
            .chats
            .iter()
            .filter_map(|(chat, _, point)| {
                Some(NoteChat {
                    chat: ChatId::new(id_of(chat)?),
                    number: u32::try_from(point.number).ok()?,
                    hash: Hash(bytes(&point.hash)?),
                })
            })
            .collect(),
        people: note
            .people
            .iter()
            .filter_map(|(user, newest, older)| {
                let lists = older
                    .iter()
                    .chain([newest])
                    .map(head)
                    .collect::<Option<_>>()?;
                Some(NotePerson {
                    user: UserId::new(id_of(user)?),
                    lists,
                })
            })
            .collect(),
    }
}

impl Run<'_> {
    /// Of the server's lists, the one the rules go by. `None` if the server gave another.
    pub(super) fn own_list(&self) -> Option<&List> {
        let held = newest_own(&self.device.as_ref()?.state)?;
        let last = held.entries.last()?;
        self.lists.iter().find(|list| {
            u64::from(list.generation()) == held.generation
                && list.number() as usize == held.entries.len()
                && list
                    .hash_at(list.number())
                    .is_some_and(|hash| base64url(hash.as_bytes()) == last.hash)
        })
    }

    pub(super) fn read_waiting(&mut self, rows: &[wire::EeDeviceDto]) {
        let waiting = self
            .own_list()
            .into_iter()
            .flat_map(|list| {
                rows.iter()
                    .filter(|row| row.status.as_str() == "waiting")
                    .filter_map(|row| {
                        let (_, _, fact) = consented(row, list)?;
                        Some(Waiting {
                            consent: row.consent.clone()?,
                            row: row.clone(),
                            fact,
                        })
                    })
            })
            .collect::<Vec<_>>();
        // A device not seen before may be of a session not asked about yet.
        self.need_sessions |= !waiting.is_empty();
        self.waiting = waiting;
    }

    pub(super) fn waiting_view(&self) -> Vec<E2eeWaiting> {
        let Some(device) = &self.device else {
            return Vec::new();
        };
        let state = &device.state;
        self.waiting
            .iter()
            .filter_map(|waiting| {
                let id = &waiting.row.id;
                let answered = state.own().adding.contains_key(id)
                    || state.todo().iter().any(
                        |task| matches!(&task.action, Action::EndSession { device } if device == id),
                    );
                if answered {
                    return None;
                }
                let ask = match state.ask_about(id, &waiting.fact) {
                    Ask::Ask => E2eeAsk::Ask,
                    Ask::Full => E2eeAsk::Full,
                    Ask::Doubt => E2eeAsk::Doubt,
                    Ask::No => return None,
                };
                let session_id = waiting.row.session_id.clone();
                // Until the sessions are known, none is taken as ended.
                let session = match &self.live {
                    Some(live) => Some(live.get(session_id.as_deref()?)?),
                    None => None,
                };
                Some(E2eeWaiting {
                    id: id.clone(),
                    session_id,
                    name: session.map(|session| session.name.clone()),
                    signed_in_at_ms: session.and_then(|session| session.signed_in_at_ms),
                    ask,
                    shown: waiting.consent.clone(),
                })
            })
            .collect()
    }

    /// What is read for the screens or because the server said so. True if a call was started.
    pub(super) fn read_beside(&mut self) -> bool {
        if self.need_sessions && self.retries.due(RetryKey::Sessions) {
            self.need_sessions = false;
            self.reading_sessions = true;
            let (backend, session) = (self.backend.clone(), self.key.session.clone());
            self.server = Some(Box::pin(async move {
                Answered::Sessions(answered(backend.e2ee_sessions(&session)).await)
            }));
            return true;
        }
        let due = |user: &&String| {
            let id = uuid::Uuid::parse_str(user).ok();
            id.is_none_or(|id| self.retries.due(RetryKey::Lists(id)))
        };
        while let Some(user) = self.others.iter().find(due).cloned() {
            self.others.remove(&user);
            let held = self
                .device
                .as_ref()
                .is_some_and(|device| device.state.person(&user).is_some());
            let Ok(id) = uuid::Uuid::parse_str(&user) else {
                continue;
            };
            // A writer of a sealed message may be someone the rules have not met.
            if !held && !self.opening.awaiting.contains(&user) {
                continue;
            }
            self.reading = Some(user.clone());
            let (backend, session) = (self.backend.clone(), self.key.session.clone());
            self.server = Some(Box::pin(async move {
                let call = backend.e2ee_controller_get_lists(&session, Some(vec![id]));
                let result = answered(call).await;
                Answered::Other { user, result }
            }));
            return true;
        }
        false
    }

    pub(super) fn read_sessions(
        &mut self,
        result: Result<Vec<wire::SessionInfoDto>, E2eeCallError>,
    ) {
        self.reading_sessions = false;
        match result {
            Ok(rows) => {
                let live = sessions_of(rows);
                let asked = self.sessions.values().flatten();
                self.gone
                    .extend(asked.filter(|id| !live.contains_key(*id)).cloned());
                self.live = Some(live);
                self.retries.done(RetryKey::Sessions);
            }
            Err(_) => {
                self.need_sessions = true;
                self.retries.fail(RetryKey::Sessions);
            }
        }
    }

    // Letting a device in

    /// A device that signed in with a code of this one is let in without a question: the
    /// approval was the yes. Once. With no room, or in doubt, it is asked about as any other.
    pub(super) async fn add_scanned(&mut self) -> bool {
        if !self.keys_usable() || self.status() != Some(Status::Listed) {
            return false;
        }
        // Until its session is known to be signed in, it is not let in.
        let signed_in = |id: &Option<String>| {
            id.as_deref()
                .is_some_and(|id| self.live.as_ref().is_some_and(|live| live.contains_key(id)))
        };
        let now = self.core.now_ms();
        let found = self.core.read(|state| {
            self.waiting
                .iter()
                .filter(|waiting| signed_in(&waiting.row.session_id))
                .find_map(|waiting| {
                    let expected = state.e2ee.take_expected_for(&self.who, &waiting.row, now)?;
                    Some((waiting, expected))
                })
        });
        let Some((waiting, expected)) = found else {
            return false;
        };
        let device = waiting.row.id.clone();
        let (consent_for, consent) = (waiting.fact.clone(), waiting.consent.clone());
        let ask = self
            .device
            .as_ref()
            // A no outlasts an approval.
            .filter(|held| !held.state.own().refused.contains(&device))
            .map(|held| held.state.ask_about(&device, &consent_for));
        if ask != Some(Ask::Ask) {
            return false;
        }
        self.shown.insert(device.clone(), consent);
        self.change(Event::TapYes {
            device,
            consent_for,
            history: expected.older,
        })
        .await
    }

    pub(super) fn look_to_add(&mut self, task: u64, device: String) {
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let result = async {
                let me = answered(backend.e2ee_controller_get_me(&session)).await?;
                let sessions = answered(backend.e2ee_sessions(&session)).await?;
                Ok((me, sessions))
            }
            .await;
            Answered::AddLook {
                task,
                device,
                result,
            }
        }));
    }

    /// The look is in: signs and sends the entry, if it is still asked for.
    pub(super) async fn add(
        &mut self,
        task: u64,
        device: &str,
        me: wire::EeMeResponseDto,
        sessions: Vec<wire::SessionInfoDto>,
    ) {
        let row = me.devices.iter().find(|row| row.id == device).cloned();
        self.live = Some(sessions_of(sessions));
        // Reading it lets the rules drop a task that is done or no longer wanted.
        if !self.synced(me).await || !self.has_task(task) {
            return;
        }
        // Asked just now.
        self.need_sessions = false;
        let gone = |why: &str| Event::Failed {
            id: task,
            why: why.to_owned(),
        };
        let Some(row) = row.filter(|row| row.status.as_str() != "removed") else {
            self.change(gone("gone")).await;
            return;
        };
        // Listed by the server, and not on the list it gave: read again after a pause.
        if row.status.as_str() == "listed" {
            self.retries.fail(RetryKey::Task(task));
            return;
        }
        let signed_in = row
            .session_id
            .as_deref()
            .is_some_and(|id| self.live.as_ref().is_some_and(|live| live.contains_key(id)));
        if row.status.as_str() != "waiting" || !signed_in {
            self.change(gone("gone")).await;
            return;
        }
        let other = self
            .shown
            .get(device)
            .is_some_and(|shown| row.consent.as_ref() != Some(shown));
        let Some(list) = self.own_list() else {
            self.need_sync = true;
            self.retries.fail(RetryKey::Task(task));
            return;
        };
        let Some((subject, consent, _)) = consented(&row, list).filter(|_| !other) else {
            self.change(gone("consent")).await;
            return;
        };
        let Some(keys) = self.device.as_ref().and_then(|device| device.keys()) else {
            return;
        };
        let mut next = list.clone();
        let added = next
            .append_add(&keys.signing_key(), subject, consent, &[])
            .ok()
            .and_then(|()| entries_from(&next, next.number()));
        let Some(body) = added else {
            self.change(gone("list")).await;
            return;
        };
        if self.suspended() {
            return;
        }
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        let user = self.who.user().to_owned();
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_add_entries(&session, user, body);
            let result = answered(call).await.map(drop);
            Answered::Added { task, result }
        }));
    }

    pub(super) async fn added(&mut self, task: u64, result: Result<(), E2eeCallError>) {
        match result {
            Err(E2eeCallError::Failed { code, .. }) if code.as_deref() == Some("CONFLICT") => {}
            Err(error) => return self.refused(task, &error).await,
            Ok(()) => {}
        }
        // Read what the list is now; paced, so a server that stays behind is not asked in a row.
        self.need_sync = true;
        self.retries.fail(RetryKey::Task(task));
    }

    // Taking other devices off the list

    pub(super) fn look_to_unlist(&mut self, task: u64) {
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let result = answered(backend.e2ee_controller_get_me(&session)).await;
            Answered::UnlistLook { task, result }
        }));
    }

    /// The look is in: all removals that are still wanted go in one request.
    pub(super) async fn unlist(&mut self, task: u64, me: wire::EeMeResponseDto) {
        // The rules drop the task for a device that is off the list by now.
        if !self.synced(me).await || !self.has_task(task) {
            return;
        }
        let devices: Vec<String> = device_todo(&self.device)
            .iter()
            .filter_map(|task| match &task.action {
                Action::RemoveEntry { device } => Some(device.clone()),
                _ => None,
            })
            .collect();
        let body = self
            .own_list()
            .zip(self.device.as_ref().and_then(|device| device.keys()))
            .and_then(|(list, keys)| removals(list, &keys.signing_key(), &devices));
        let Some(body) = body else {
            self.need_sync = true;
            self.retries.fail(RetryKey::Task(task));
            return;
        };
        if self.suspended() {
            return;
        }
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        let user = self.who.user().to_owned();
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_controller_add_entries(&session, user, body);
            let result = answered(call).await.map(drop);
            Answered::Unlisted { task, result }
        }));
    }

    /// The task stays until the list shows the device gone: the rules would make it again if it
    /// were called failed, so one the server refuses waits for something new.
    pub(super) fn unlisted(&mut self, task: u64, result: Result<(), E2eeCallError>) {
        let refused = result.as_ref().err().map(refusal);
        match refused {
            Some(Refusal::Off) => self.off = true,
            Some(Refusal::Failed(code)) if code != "CONFLICT" => {
                log::warn!("e2ee: a removal was refused ({code})");
                self.retries.hold(RetryKey::Task(task));
            }
            _ => {
                self.need_sync = true;
                self.retries.fail(RetryKey::Task(task));
            }
        }
    }

    // Notes

    pub(super) fn look_to_note(&mut self, task: u64, device: String) {
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let result = answered(backend.e2ee_controller_get_me(&session)).await;
            Answered::NoteLook {
                task,
                device,
                result,
            }
        }));
    }

    pub(super) async fn note(&mut self, task: u64, device: &str, me: wire::EeMeResponseDto) {
        // The rules drop the task for a device that is off the list by now.
        if !self.synced(me).await || !self.has_task(task) || self.unwanted(device) {
            return;
        }
        if self.own_list().is_none() {
            self.need_sync = true;
            self.retries.fail(RetryKey::Task(task));
            return;
        }
        let Some(body) = self.note_body(device) else {
            let why = "note".to_owned();
            self.change(Event::Failed { id: task, why }).await;
            return;
        };
        if self.suspended() {
            return;
        }
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        let device = device.to_owned();
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_keys_controller_put_handover(&session, device, body);
            let result = answered(call).await.map(drop);
            Answered::Noted { task, result }
        }));
    }

    /// The note for `device` as the request that stores it. `None` without the list, the keys
    /// or an id.
    pub(super) fn note_body(&self, device: &str) -> Option<wire::PutEeHandoverDto> {
        let list = self.own_list()?;
        let held = self.device.as_ref()?;
        let (keys, receiver) = (held.keys()?, id_of(device)?);
        let written = write_note(
            &mut |out: &mut [u8]| getrandom::fill(out).expect("the system's random source"),
            &keys.signing_key(),
            list,
            DeviceId::new(receiver),
            &handover(held.state.note()),
        );
        serde_json::from_value(json!({ "note": base64url(&written.ok()?) })).ok()
    }

    pub(super) async fn noted(&mut self, task: u64, result: Result<(), E2eeCallError>) {
        match result {
            Ok(()) => self.done(task).await,
            // A note is stored already: an earlier try, whose answer was lost.
            Err(E2eeCallError::Failed { code, .. }) if code.as_deref() == Some("CONFLICT") => {
                self.done(task).await;
            }
            Err(error) => self.refused(task, &error).await,
        }
    }

    pub(super) fn fetch_note(&mut self, task: u64) {
        let Some(own) = self.device.as_ref().map(|d| d.state.own().device.clone()) else {
            return;
        };
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let call = backend.e2ee_keys_controller_get_handover(&session, own);
            let result = answered(call).await;
            Answered::Note { task, result }
        }));
    }

    pub(super) async fn take_note(
        &mut self,
        task: u64,
        result: Result<wire::EeHandoverDto, E2eeCallError>,
    ) {
        let dto = match result {
            Ok(dto) => dto,
            // Not written yet, or the server does not know this session's device yet.
            Err(E2eeCallError::Failed {
                status: Some(403 | 404),
                ..
            }) => return self.retries.fail(RetryKey::Task(task)),
            Err(error) => return self.refused(task, &error).await,
        };
        if !self.has_task(task) {
            return;
        }
        let Some(list) = self.own_list() else {
            self.need_sync = true;
            self.retries.fail(RetryKey::Task(task));
            return;
        };
        let (Some(keys), Some(user)) = (
            self.device.as_ref().and_then(|device| device.keys()),
            user_id(self.who.user()),
        ) else {
            return;
        };
        let secret = keys.seal_secret();
        let context = NoteContext {
            list,
            user,
            own: keys.signing_key().public(),
            secret: &secret,
        };
        let read = from_base64url(&dto.note).and_then(|bytes| read_note(&bytes, &context).ok());
        match read {
            Some(note) => {
                let fact = NoteFact::of(&note, user, |_| None);
                self.change(Event::Note(fact)).await;
            }
            None => {
                log::warn!("e2ee: a note was refused");
                self.retries.hold(RetryKey::Task(task));
            }
        }
    }

    // Sessions

    /// Ends the session the server names for another device of mine.
    pub(super) fn end_other(&mut self, task: u64, device: String) {
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let result = async {
                let me = answered(backend.e2ee_controller_get_me(&session)).await?;
                let theirs = me
                    .devices
                    .into_iter()
                    .find(|row| row.id == device)
                    .and_then(|row| row.session_id)
                    .filter(|theirs| *theirs != session.session);
                let Some(theirs) = theirs else {
                    return Ok(());
                };
                match answered(backend.e2ee_end_session(&session, theirs)).await {
                    Ok(_)
                    | Err(E2eeCallError::Failed {
                        status: Some(404), ..
                    }) => Ok(()),
                    Err(error) => Err(error),
                }
            }
            .await;
            Answered::OtherEnded { task, result }
        }));
    }

    // Leaving

    /// Taking this device off the list, when its own tap did not get to it.
    pub(super) fn look_to_leave(&mut self, task: u64) {
        let (backend, session) = (self.backend.clone(), self.key.session.clone());
        self.server = Some(Box::pin(async move {
            let result = answered(backend.e2ee_controller_get_me(&session)).await;
            Answered::RemoveLook { task, result }
        }));
    }

    pub(super) async fn remove_self(&mut self, task: u64, me: wire::EeMeResponseDto) {
        if !self.synced(me).await || !self.has_task(task) {
            return;
        }
        let body = self
            .own_list()
            .zip(self.device.as_ref().and_then(|device| device.keys()))
            .and_then(|(list, keys)| removal(list, &keys.signing_key()));
        match body {
            Some(_) if self.suspended() => {}
            Some(body) => {
                // Held like the tap's: the server ends the session of a device it takes off.
                self.removal_sent = true;
                let (backend, session) = (self.backend.clone(), self.key.session.clone());
                let user = self.who.user().to_owned();
                self.server = Some(Box::pin(async move {
                    let call = backend.e2ee_controller_add_entries(&session, user, body);
                    let result = answered(call).await.map(drop);
                    Answered::Removed { task, result }
                }));
            }
            // Off the list already, or nothing to say it with.
            None => self.done(task).await,
        }
    }

    /// The keys are to go also when the server can't be told: a conflict and a lost answer are
    /// tried again after the first pauses, anything else not at all.
    pub(super) async fn not_removed(&mut self, task: u64, error: &E2eeCallError) {
        let passing = match refusal(error) {
            Refusal::Retry | Refusal::NotOnDevice => true,
            Refusal::Failed(code) => code == "CONFLICT",
            Refusal::Off => false,
        };
        if passing && self.retries.tries(RetryKey::Task(task)) < REMOVAL_PAUSES {
            self.retries.fail(RetryKey::Task(task));
        } else {
            let why = "unreachable".to_owned();
            self.change(Event::Failed { id: task, why }).await;
        }
    }
}

/// The waiting device with this id.
pub(super) fn row_of<'a>(waiting: &'a [Waiting], device: &str) -> Option<&'a Waiting> {
    waiting.iter().find(|waiting| waiting.row.id == device)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_carries_how_much_was_left_out() {
        let note = Note {
            chats: Vec::new(),
            people: Vec::new(),
            left_out: 3,
        };
        assert_eq!(handover(note).left_out, 3);
    }
}
