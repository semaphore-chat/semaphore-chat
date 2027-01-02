//! The engine's side of a write into a DM: it asks the rules, stores what they say, and lets
//! the message go in the same step. Only here is a [`Leave`] made from a release.
//!
//! Who asks is `way.rs`. A question that can't be answered is dropped, which reads as not sent.

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::sync::Arc;

use semaphore_e2ee::rules::{Answer, Event, Gate, Mode, Refusal, Seen, State as Rules};
use tokio::sync::oneshot;

use super::way::NotSent;
use crate::Core;
use crate::dm_post::{Leave, Pending};
use crate::e2ee::account::{self, Device};
use crate::e2ee::store::{E2eeAccountStore, ExecuteError, execute};
use crate::e2ee::tap::Claim;

/// What this device holds of a chat.
pub(crate) struct Held {
    pub held: bool,
    /// The other person, if this device holds the chat and knows who that is.
    pub with: Option<String>,
    /// Whether this device can't tell yet if a chat it knows nothing of is encrypted.
    pub finishing_unknown: bool,
}

/// A message or an edit that waits to leave.
pub(crate) struct Written {
    pub chat: String,
    pub with: String,
    /// The message's nonce; for an edit, the id of this try.
    pub id: String,
    /// It was written as an encrypted message: it never goes readable.
    pub bound: bool,
    /// Per member, how often they had started over on the screen it was written on.
    pub restarts: BTreeMap<String, u64>,
    pub retry: bool,
    /// The session it was written in.
    pub session: u64,
}

/// What is done with the rules' answer: with a leave, the request's first poll.
pub(crate) type Go = Box<dyn FnOnce(Result<Leave, NotSent>) -> Pending<()> + Send>;

pub(crate) enum Ask {
    /// `None` without a state.
    Held {
        chat: String,
        reply: oneshot::Sender<Option<Held>>,
    },
    /// Whether the chat is plainly readable, for what is not text.
    Guard {
        chat: String,
        reply: oneshot::Sender<Result<(), NotSent>>,
    },
    Write {
        written: Written,
        claim: Arc<Claim>,
        go: Go,
    },
    /// The server answered a message: it has it, or it says the chat is encrypted.
    Answered { id: String, encrypted: bool },
}

/// What a screen of each chat this device holds is drawn with.
pub(crate) fn drawn(rules: &Rules) -> HashMap<String, Seen> {
    rules
        .chat_ids()
        .into_iter()
        .filter_map(|chat| {
            let with = &rules.chat(&chat)?.with;
            let mut seen = rules.seen(&chat, with);
            // The other person isn't named here yet: whoever it turns out to be, their count
            // is the one that was on the screen.
            if with.is_empty() {
                for user in rules.person_ids() {
                    seen.restarts.extend(rules.seen(&chat, &user).restarts);
                }
            }
            Some((chat, seen))
        })
        .collect()
}

/// Whether the chat is, as far as this device knows, encrypted or turning so.
fn encrypted(rules: &Rules, chat: &str) -> bool {
    rules.mode(chat) != Mode::Readable || rules.turning(chat) == Some(true)
}

/// With no state to ask: nothing goes.
pub(crate) fn no_state(ask: Ask) {
    match ask {
        Ask::Held { reply, .. } => drop(reply.send(None)),
        Ask::Guard { .. } | Ask::Write { .. } | Ask::Answered { .. } => {}
    }
}

/// Answers one question. `Some`: the device as it is stored now.
pub(crate) async fn serve(
    core: &Core,
    epoch: u64,
    store: &dyn E2eeAccountStore,
    device: &Device,
    ask: Ask,
) -> Result<Option<Device>, ExecuteError> {
    let rules = &device.state;
    match ask {
        Ask::Held { chat, reply } => {
            let held = rules.chat(&chat);
            let _ = reply.send(Some(Held {
                held: held.is_some(),
                with: held
                    .map(|held| held.with.clone())
                    .filter(|with| !with.is_empty()),
                finishing_unknown: rules.finishing_unknown(),
            }));
            Ok(None)
        }
        Ask::Guard { chat, reply } => {
            let finishing = match rules.chat(&chat) {
                Some(_) => rules.finishing(&chat),
                None => rules.finishing_unknown(),
            };
            let _ = reply.send(if encrypted(rules, &chat) {
                Err(NotSent { encrypted: true })
            } else if finishing {
                Err(NotSent { encrypted: false })
            } else {
                Ok(())
            });
            Ok(None)
        }
        Ask::Answered {
            id,
            encrypted: refused,
        } => {
            if rules.draft(&id).is_none() {
                return Ok(None);
            }
            let mut next = device.clone();
            let _ = next.apply(if refused {
                Event::Refused {
                    message: id,
                    why: Refusal::Encrypted,
                }
            } else {
                Event::Done { message: id }
            });
            stored(core, epoch, store, next).await
        }
        Ask::Write { written, claim, go } => {
            write(core, epoch, store, device, written, &claim, go).await
        }
    }
}

async fn stored(
    core: &Core,
    epoch: u64,
    store: &dyn E2eeAccountStore,
    next: Device,
) -> Result<Option<Device>, ExecuteError> {
    let next = execute(store, account::save(next)).await?;
    if let Some(next) = &next {
        core.set_drawn(epoch, drawn(&next.state));
    }
    Ok(next)
}

async fn write(
    core: &Core,
    epoch: u64,
    store: &dyn E2eeAccountStore,
    device: &Device,
    written: Written,
    claim: &Claim,
    go: Go,
) -> Result<Option<Device>, ExecuteError> {
    if claim.given_up() || !core.session_is(epoch) || written.session != epoch {
        return Ok(None);
    }
    let Written {
        chat,
        with,
        id,
        bound,
        mut restarts,
        retry,
        session: _,
    } = written;
    let mut next = device.clone();
    // A draft from an earlier try says what was true then: it is written anew, with the
    // higher count of each person.
    if let Some(old) = next.state.draft(&id) {
        for (user, count) in &old.seen {
            let seen = restarts.entry(user.clone()).or_default();
            *seen = (*seen).max(*count);
        }
        let _ = next.apply(Event::Done {
            message: id.clone(),
        });
    }
    let seen = Seen {
        encrypted: bound,
        restarts,
    };
    let answer = next.apply(Event::Write {
        message: id.clone(),
        chat: chat.clone(),
        with,
        seen,
    });
    if answer == Answer::OtherPerson {
        go(Err(NotSent { encrypted: bound })).await;
        return Ok(None);
    }
    if retry {
        let _ = next.apply(Event::TapRetry {
            message: id.clone(),
        });
    }
    let now = core.now_ms() / 1000;
    let gate = match next
        .state
        .clone()
        .outgoing(&id, now)
        .save(|_, _, _| Ok::<_, Infallible>(()))
    {
        Ok((rules, gate)) => {
            next.state = rules;
            gate
        }
        Err((_, never)) => match never {},
    };
    let Some(next) = stored(core, epoch, store, next).await? else {
        return Ok(None);
    };
    let refused = NotSent {
        encrypted: bound || encrypted(&next.state, &chat),
    };
    match gate {
        Gate::Blocked(_) => go(Err(refused)).await,
        // Nothing here seals: what must be sealed stays.
        Gate::Send(plan) if plan.sealed() => go(Err(NotSent { encrypted: true })).await,
        // From the claim to the request's first poll nothing is awaited.
        Gate::Send(plan) => {
            if claim.claim() && core.read(|state| state.session_epoch) == epoch {
                let leave = next.state.release(plan, now).map(Leave::from);
                go(leave.map_err(|_| refused)).await;
            }
        }
    }
    Ok(Some(next))
}
