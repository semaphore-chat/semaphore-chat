//! The question about a new device of mine, as the web's `DeviceQuestion`: a state machine
//! without input or output. It is told what there is to see and what was tapped, and says what
//! to draw. One question at a time.
//!
//! For the screens: a press counts only if it began [`PRESS_GUARD_MS`] or more after the
//! revision it is for was first drawn, and the first focus is on the text, never on a button.

use std::collections::HashSet;
use std::time::Duration;

use tokio::time::Instant;

use super::words;
use crate::model::{
    E2eeAnswer, E2eeAsk, E2eeBusy, E2eeDevice, E2eeQuestion, E2eeRole, E2eeStep, E2eeWaiting,
};

/// How long a new or changed question takes no press.
pub const PRESS_GUARD_MS: u64 = 500;
/// How long a question waits for the device's name before it opens without one.
const NAME_WAIT: Duration = Duration::from_secs(2);
/// How long an accepted answer may take to show.
const SETTLE: Duration = Duration::from_secs(10);
/// The most app devices a list takes.
const MAX_DEVICES: usize = 10;

/// What there is to see.
pub(crate) struct Seen<'a> {
    /// Nothing is known yet about who waits.
    pub starting: bool,
    pub waiting: &'a [E2eeWaiting],
    pub devices: &'a [E2eeDevice],
    /// The signed-in sessions, if known.
    pub live: Option<HashSet<&'a str>>,
    pub offline: bool,
    pub now: Instant,
    pub now_ms: u64,
}

/// What a question's revision stands for: it goes up when one of these changes.
#[derive(Clone, PartialEq)]
struct Stamp {
    shown: String,
    session: Option<String>,
    name: String,
    ask: E2eeAsk,
    step: E2eeStep,
    yes: bool,
}

struct Open {
    /// As last seen.
    entry: E2eeWaiting,
    name: String,
    /// What was tapped, and when it was taken.
    busy: Option<(E2eeBusy, Option<Instant>)>,
    step: E2eeStep,
    error: Option<&'static str>,
    stamp: Option<Stamp>,
}

/// The open question and what was answered or closed. The latter lasts as long as the app runs.
#[derive(Default)]
pub(crate) struct Questions {
    revision: u64,
    /// Closed without an answer: device and session.
    closed: HashSet<(String, Option<String>)>,
    /// Devices that got a no: they are never offered a yes again.
    declined: HashSet<String>,
    /// The device asked for in Settings.
    wanted: Option<String>,
    open: Option<Open>,
    /// The next device whose name is waited for.
    unnamed: Option<(String, Instant)>,
    /// Devices a yes of this run brought onto the list, with their names: still to be said.
    ready: Vec<(String, String)>,
}

impl Questions {
    /// Another account's run, or a new one: only what was answered and closed stays.
    pub fn new_run(&mut self) {
        self.open = None;
        self.wanted = None;
        self.unnamed = None;
        self.ready.clear();
    }

    pub fn ask(&mut self, device: &str) {
        self.closed.retain(|(id, _)| id != device);
        self.wanted = Some(device.to_owned());
    }

    pub fn close(&mut self) {
        if let Some(open) = self.open.take() {
            if self.wanted.as_deref() == Some(open.entry.id.as_str()) {
                self.wanted = None;
            }
            self.closed.insert((open.entry.id, open.entry.session_id));
        }
    }

    pub fn ready(&self) -> &[(String, String)] {
        &self.ready
    }

    /// False if there was no such notice.
    pub fn dismiss_ready(&mut self, device: &str) -> bool {
        let before = self.ready.len();
        self.ready.retain(|(id, _)| id != device);
        self.ready.len() != before
    }

    /// The consent the open question shows, if `revision` is its revision and it offers a yes.
    pub fn shown(&self, device: &str, revision: u64) -> Option<String> {
        let open = self.open.as_ref()?;
        let stamp = open.stamp.as_ref()?;
        (open.entry.id == device && revision == self.revision && stamp.yes && open.busy.is_none())
            .then(|| stamp.shown.clone())
    }

    fn open_for(&mut self, device: &str) -> Option<&mut Open> {
        self.open.as_mut().filter(|open| open.entry.id == device)
    }

    pub fn answering(&mut self, device: &str, what: E2eeBusy) {
        if let Some(open) = self.open_for(device)
            && open.step == E2eeStep::Ask
        {
            open.busy = Some((what, None));
            open.error = None;
        }
    }

    pub fn answered(&mut self, device: &str, what: E2eeBusy, answer: E2eeAnswer, now: Instant) {
        let taken = matches!(answer, E2eeAnswer::Taken | E2eeAnswer::Underway);
        if taken && what == E2eeBusy::No {
            self.declined.insert(device.to_owned());
        }
        let Some(open) = self.open_for(device) else {
            return;
        };
        if open.busy.is_none_or(|(busy, _)| busy != what) {
            return;
        }
        if taken {
            open.busy = Some((what, Some(now)));
        } else {
            open.busy = None;
            open.error = Some(match answer {
                E2eeAnswer::Doubt => words::DOUBT,
                E2eeAnswer::Full => words::FULL,
                _ => words::FAILED,
            });
        }
    }

    /// The question to draw now, and when to look again if nothing else happens.
    pub fn update(&mut self, seen: &Seen<'_>) -> (Option<E2eeQuestion>, Option<Instant>) {
        self.advance(seen);
        let wanted = self
            .wanted
            .as_ref()
            .filter(|id| seen.waiting.iter().any(|waiting| waiting.id == **id));
        if wanted.is_some_and(|id| self.open.as_ref().is_some_and(|o| o.entry.id != *id)) {
            self.open = None;
        }
        let mut due = None;
        if self.open.is_none() {
            due = self.open_next(seen);
        }
        let question = self.draw(seen);
        if let Some((_, Some(taken))) = self.open.as_ref().and_then(|open| open.busy) {
            due = Some(taken + SETTLE);
        }
        (question, due)
    }

    /// What has become of the open question.
    fn advance(&mut self, seen: &Seen<'_>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let current = seen
            .waiting
            .iter()
            .find(|waiting| waiting.id == open.entry.id);
        if let Some(current) = current {
            open.entry = current.clone();
            if let Some(name) = &current.name {
                open.name = name.clone();
            }
        }
        let listed = seen.devices.iter().any(|d| d.id == open.entry.id);
        let ended = match &open.entry.session_id {
            Some(session) => seen
                .live
                .as_ref()
                .is_some_and(|live| !live.contains(session.as_str())),
            None => true,
        };
        let mut done = false;
        match (open.step, open.busy) {
            (E2eeStep::Ask, Some((E2eeBusy::Yes, Some(taken)))) => {
                if listed {
                    self.ready.push((open.entry.id.clone(), open.name.clone()));
                    done = true;
                } else if seen.now >= taken + SETTLE {
                    open.busy = None;
                    open.error = Some(words::FAILED);
                }
            }
            (E2eeStep::Ask, Some((E2eeBusy::No, Some(taken)))) => {
                if ended {
                    open.step = E2eeStep::SignedOut;
                    open.busy = None;
                } else if seen.offline || seen.now >= taken + SETTLE {
                    open.step = E2eeStep::SignedOutLater;
                    open.busy = None;
                }
            }
            // Answered elsewhere or signed out; an error stays until it is closed.
            (E2eeStep::Ask, None) => {
                done = current.is_none() && !seen.starting && (listed || open.error.is_none());
            }
            (E2eeStep::SignedOutLater, _) if ended => open.step = E2eeStep::SignedOut,
            _ => {}
        }
        if done {
            self.open = None;
        }
    }

    /// Opens the next question, or says when to if its name has not come.
    fn open_next(&mut self, seen: &Seen<'_>) -> Option<Instant> {
        let asked = |id: &str| seen.waiting.iter().find(|waiting| waiting.id == id);
        let next = self.wanted.as_deref().and_then(asked).or_else(|| {
            seen.waiting.iter().find(|waiting| {
                !self.declined.contains(&waiting.id)
                    && !self
                        .closed
                        .contains(&(waiting.id.clone(), waiting.session_id.clone()))
            })
        });
        let Some(next) = next else {
            self.unnamed = None;
            return None;
        };
        let name = match &next.name {
            Some(name) => name.clone(),
            None => {
                let since = match &self.unnamed {
                    Some((id, since)) if *id == next.id => *since,
                    _ => seen.now,
                };
                self.unnamed = Some((next.id.clone(), since));
                if seen.now < since + NAME_WAIT {
                    return Some(since + NAME_WAIT);
                }
                words::NEW_DEVICE.to_owned()
            }
        };
        self.unnamed = None;
        self.open = Some(Open {
            entry: next.clone(),
            name,
            busy: None,
            step: E2eeStep::Ask,
            error: None,
            stamp: None,
        });
        None
    }

    fn draw(&mut self, seen: &Seen<'_>) -> Option<E2eeQuestion> {
        let open = self.open.as_mut()?;
        let asking = open.step == E2eeStep::Ask;
        let yes =
            asking && open.entry.ask == E2eeAsk::Ask && !self.declined.contains(&open.entry.id);
        let stamp = Stamp {
            shown: open.entry.shown.clone(),
            session: open.entry.session_id.clone(),
            name: open.name.clone(),
            ask: open.entry.ask,
            step: open.step,
            yes,
        };
        if open.stamp.as_ref() != Some(&stamp) {
            self.revision += 1;
            open.stamp = Some(stamp);
        }
        let full = || {
            let apps = seen.devices.iter().filter(|d| d.role == E2eeRole::App);
            apps.count() >= MAX_DEVICES
        };
        let note = match open.step {
            E2eeStep::SignedOut => Some(words::DENIED_BODY),
            E2eeStep::SignedOutLater => Some(words::SIGNED_OUT_LATER),
            E2eeStep::Ask => match open.entry.ask {
                E2eeAsk::Ask => None,
                E2eeAsk::Doubt => Some(words::DOUBT),
                E2eeAsk::Full if full() => Some(words::FULL),
                E2eeAsk::Full => Some(words::FAILED),
            },
        };
        let signed_in = open.entry.signed_in_at_ms.map(|at| {
            let (now, at) = (seen.now_ms as i64, i64::try_from(at).unwrap_or(i64::MAX));
            if now.saturating_sub(at) < 60_000 {
                words::SIGNED_IN_NOW.to_owned()
            } else {
                words::signed_in_ago(&crate::wording::relative_time(now, at))
            }
        });
        let lower = open.name.to_ascii_lowercase();
        let phone = ["android", "iphone", "ipad", "phone", "mobile"]
            .iter()
            .any(|word| lower.contains(word));
        let text = |shown: bool, text: &str| shown.then(|| text.to_owned());
        Some(E2eeQuestion {
            device: open.entry.id.clone(),
            revision: self.revision,
            title: match open.step {
                E2eeStep::SignedOut => words::DENIED_TITLE,
                _ => words::QUESTION_TITLE,
            }
            .to_owned(),
            name: open.name.clone(),
            signed_in,
            phone,
            warning: text(yes, words::YES_WARNING),
            yes: text(yes, words::YES_BUTTON),
            no: text(asking, words::NO_BUTTON),
            done: text(!asking, words::DONE),
            note: note.map(str::to_owned),
            error: open.error.map(str::to_owned),
            busy: open.busy.map(|(busy, _)| busy),
            step: open.step,
        })
    }
}

#[cfg(test)]
#[path = "question_tests.rs"]
mod tests;
