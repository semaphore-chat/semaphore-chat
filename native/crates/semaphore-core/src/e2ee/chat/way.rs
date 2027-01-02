//! Which way a write goes: at once where encryption is off here, and else through the engine's
//! rules (`gate.rs`), or not at all.
//!
//! Who a DM is with is what this device holds, and the DM list has to name the same person. The
//! server's word that it is a group is not taken for a chat this device holds.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use semaphore_wire::types as wire;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, timeout_at};

use super::gate::{Ask, Held, Written};
use crate::Core;
use crate::cache::keys;
use crate::dm_post::{Leave, Pending, Posted};
use crate::e2ee::tap::Claim;
use crate::e2ee::words;
use crate::model::Conversation;
use crate::platform::CoreError;

/// The longest a write waits to learn how it has to go, and to be let go.
pub(crate) const SETTLE: Duration = Duration::from_secs(10);
/// How long the DM list is waited for where the device already says who the chat is with.
const COMPARE: Duration = Duration::from_secs(1);

/// How DMs go here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Need {
    /// Neither of the others is known yet. `no_file`: nothing is kept for this account.
    Unknown { no_file: bool },
    /// The server has encrypted chats off and nothing is kept here: as ever. Also a core that
    /// runs no device engine.
    #[default]
    None,
    /// Through the engine.
    Engine,
}

/// Why a write does not go. `encrypted`: it is for an encrypted chat, and never goes readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NotSent {
    pub encrypted: bool,
}

const UNKNOWN: NotSent = NotSent { encrypted: false };

/// What a message or an edit brings to the gate.
pub(crate) struct Sending {
    /// The message's nonce; for an edit, the id of this try.
    pub id: String,
    pub bound: bool,
    pub restarts: BTreeMap<String, u64>,
    pub retry: bool,
    /// The session it was written in: it leaves in that one or not at all.
    pub session: u64,
}

/// Posts with the leave it is given: one of `dm_post`'s writes.
pub(crate) type Post<T> = Box<dyn FnOnce(Leave) -> Pending<Posted<T>> + Send>;

/// Who the DM list says a DM is with.
struct Kind {
    is_group: bool,
    /// How many members besides this user.
    others: usize,
    /// The one other member, where there is exactly one.
    other: Option<String>,
}

fn kind_in(groups: &[wire::DmGroupResponseDto], chat: &str, me: &str) -> Option<Kind> {
    let group = groups.iter().find(|group| group.id == chat)?;
    let mut others = group.members.iter().filter(|member| member.user_id != me);
    let first = others.next().map(|member| member.user_id.clone());
    let rest = others.count();
    Some(Kind {
        is_group: group.is_group,
        others: usize::from(first.is_some()) + rest,
        other: first.filter(|_| rest == 0),
    })
}

/// Where a write goes.
enum Way {
    Off,
    Group(Held),
    Two(String),
}

/// Hands `leave` to the write, unless the session it was written in is over. Nothing is awaited
/// between that and the request's first poll.
async fn posted<T>(
    core: &Core,
    session: u64,
    post: Post<T>,
    leave: Option<Leave>,
) -> Result<Pending<T>, NotSent> {
    if !core.session_is(session) {
        return Err(UNKNOWN);
    }
    let leave = leave.ok_or(NotSent { encrypted: true })?;
    post(leave).await.map_err(|_| NotSent { encrypted: true })
}

/// Counts as a DM waiting to learn how it has to go, while it lives.
struct Waiting(watch::Sender<usize>);

impl Waiting {
    fn on(waiting: watch::Sender<usize>) -> Self {
        waiting.send_modify(|count| *count += 1);
        Self(waiting)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count -= 1);
    }
}

impl Core {
    pub(crate) fn session_is(&self, session: u64) -> bool {
        self.read(|state| state.session_epoch) == session
    }

    /// `work`, ended with `None` when the session `session` is over first.
    pub(crate) async fn while_session<T>(
        &self,
        session: u64,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        let mut signals = self.read(|state| state.e2ee.signals());
        let over = async {
            loop {
                signals.borrow_and_update();
                if !self.session_is(session) || signals.changed().await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            biased;
            () = over => None,
            done = work => Some(done),
        }
    }

    /// Whether the token the backend holds is another account's than the signed-in one.
    fn another_accounts_token(&self) -> bool {
        let session = self
            .services()
            .and_then(|services| services.backend.e2ee_session());
        session.is_some_and(|session| self.read(|state| session.user != state.me_id()))
    }

    /// Whether anything that is not text goes into any DM without being asked about.
    pub(crate) fn dms_open(&self) -> bool {
        self.read(|state| state.e2ee.need() == Need::None && !state.e2ee.any_refused())
    }

    /// The server refused a write as to an encrypted chat, although encryption was read as off:
    /// the chat counts as encrypted here, and the settings are read again.
    pub(crate) fn dm_refused(&self, chat: &str) {
        if self.dm_need() != Need::None {
            return;
        }
        self.write(|state, _| {
            state.e2ee.refuse(chat);
            state.bind_sends();
        });
    }

    fn cached_kind(&self, chat: &str) -> Option<Kind> {
        self.read(|state| {
            let groups = state.cache.dm_groups(&keys::op(keys::DMS))?;
            kind_in(groups, chat, state.me_id())
        })
    }

    /// From the DM list, read again if the chat isn't in it.
    async fn dm_kind(&self, chat: &str, until: Instant) -> Option<Kind> {
        if let Some(kind) = self.cached_kind(chat) {
            return Some(kind);
        }
        let backend = self.services()?.backend.clone();
        let read = timeout_at(
            until,
            backend.direct_messages_controller_find_user_dm_groups(),
        );
        let groups = read.await.ok()?.ok()?;
        kind_in(&groups, chat, &self.read(|state| state.me_id().to_owned()))
    }

    pub(crate) fn dm_need(&self) -> Need {
        self.read(|state| state.e2ee.need())
    }

    /// Waits until it is known how DMs go here.
    async fn settle_need(&self, until: Instant) -> Result<Need, NotSent> {
        let mut need = self.read(|state| state.e2ee.need_changes());
        if matches!(*need.borrow(), Need::Unknown { .. }) {
            // A reading of the settings that failed is tried again for this.
            self.read(|state| state.e2ee.asked());
        }
        let _waiting = matches!(*need.borrow(), Need::Unknown { .. })
            .then(|| Waiting::on(self.read(|state| state.e2ee.waiting())));
        let known = need.wait_for(|need| !matches!(need, Need::Unknown { .. }));
        match timeout_at(until, known).await {
            Ok(Ok(need)) => Ok(*need),
            _ => Err(UNKNOWN),
        }
    }

    fn ask(&self, ask: Ask) -> Result<(), NotSent> {
        if self.another_accounts_token() {
            return Err(UNKNOWN);
        }
        let asks = self.read(|state| state.e2ee.asks()).ok_or(UNKNOWN)?;
        asks.send(ask).map_err(|_| UNKNOWN)
    }

    async fn way(&self, chat: &str, until: Instant) -> Result<Way, NotSent> {
        // A group doesn't wait for the settings where nothing is kept.
        if self.dm_need() == (Need::Unknown { no_file: true })
            && self
                .cached_kind(chat)
                .is_some_and(|kind| kind.is_group && kind.others >= 2)
        {
            return Ok(Way::Group(Held {
                held: false,
                with: None,
                finishing_unknown: false,
            }));
        }
        if self.settle_need(until).await? == Need::None {
            return Ok(Way::Off);
        }
        let (reply, answer) = oneshot::channel();
        let asked = self.ask(Ask::Held {
            chat: chat.to_owned(),
            reply,
        });
        // Nobody to ask is as no state.
        let held = match asked {
            Ok(()) => timeout_at(until, answer)
                .await
                .map_err(|_| UNKNOWN)?
                .unwrap_or_default(),
            Err(_) => None,
        };
        let Some(held) = held else {
            return self.way_without_state(chat, until).await;
        };
        let limit = match held.with {
            Some(_) => until.min(Instant::now() + COMPARE),
            None => until,
        };
        let kind = self.dm_kind(chat, limit).await;
        if let Some(with) = &held.with {
            let other_person =
                kind.is_some_and(|kind| !kind.is_group && kind.other.as_ref() != Some(with));
            return if other_person {
                Err(NotSent { encrypted: true })
            } else {
                Ok(Way::Two(with.clone()))
            };
        }
        let kind = kind.ok_or(UNKNOWN)?;
        // "Group" is not taken for a chat this device holds, also where it has no name for it.
        if !held.held && kind.is_group && (!held.finishing_unknown || kind.others >= 2) {
            return Ok(Way::Group(held));
        }
        kind.other.map(Way::Two).ok_or(UNKNOWN)
    }

    /// With no state to ask, as when the file is damaged or the app is open twice: only a group
    /// of two or more others is written to. For a chat of two the server's records say whether
    /// it is an encrypted one.
    async fn way_without_state(&self, chat: &str, until: Instant) -> Result<Way, NotSent> {
        let kind = self.dm_kind(chat, until).await.ok_or(UNKNOWN)?;
        if kind.is_group && kind.others >= 2 {
            return Ok(Way::Group(Held {
                held: false,
                with: None,
                finishing_unknown: true,
            }));
        }
        if self.another_accounts_token() {
            return Err(UNKNOWN);
        }
        let backend = self.services().ok_or(UNKNOWN)?.backend.clone();
        let session = backend.e2ee_session().ok_or(UNKNOWN)?;
        let records = timeout_at(until, backend.e2ee_records(&session, chat.to_owned()));
        let encrypted = matches!(records.await, Ok(Ok(found)) if !found.records.is_empty());
        Err(NotSent { encrypted })
    }

    /// Where a write to `conversation` goes: a channel or a DM. A thread whose parent nothing
    /// here knows has its parent read.
    pub(crate) async fn home_for(
        &self,
        conversation: &Conversation,
        until: Instant,
    ) -> Result<Conversation, NotSent> {
        let Conversation::Thread { parent_message_id } = conversation else {
            return Ok(conversation.clone());
        };
        if let Some(home) = self.read(|state| state.thread_home(conversation)) {
            return Ok(home);
        }
        let backend = self.services().ok_or(UNKNOWN)?.backend.clone();
        let read = backend.messages_controller_find_one(parent_message_id.clone());
        let read = timeout_at(until, read);
        let parent = read.await.map_err(|_| UNKNOWN)?.map_err(|_| UNKNOWN)?;
        match (parent.direct_message_group_id, parent.channel_id) {
            (Some(id), _) => Ok(Conversation::DirectMessage { id }),
            (None, Some(id)) => Ok(Conversation::Channel { id }),
            (None, None) => Err(UNKNOWN),
        }
    }

    /// Posts one message or edit into `conversation` the way it has to go now. With
    /// encryption off, and for what is known here to be a channel's, the request is on its way
    /// before this first waits.
    pub(crate) async fn through<T: Send + 'static>(
        &self,
        conversation: &Conversation,
        sending: Sending,
        until: Instant,
        post: Post<T>,
    ) -> Result<Pending<T>, NotSent> {
        let session = sending.session;
        let local = self.read(|state| state.thread_home(conversation));
        let local = local.unwrap_or_else(|| conversation.clone());
        let bound = sending.bound || self.read(|state| state.counts_encrypted(&local));
        if matches!(local, Conversation::Channel { .. }) {
            let leave = Leave::channel(&local, &sending.id, bound);
            return posted(self, session, post, leave).await;
        }
        let off = |post| async {
            let leave = self.read(|state| state.off_leave(&sending.id, bound));
            posted(self, session, post, leave).await
        };
        // Asked without waiting: where encryption is off a write goes as it would without any
        // of this.
        if self.dm_need() == Need::None {
            return off(post).await;
        }
        // A thread's DM is looked up only where it matters how DMs go.
        if matches!(conversation, Conversation::Thread { .. })
            && self.settle_need(until).await? == Need::None
        {
            return off(post).await;
        }
        let home = self.home_for(conversation, until).await?;
        let Conversation::DirectMessage { id: chat } = home.clone() else {
            let leave = Leave::channel(&home, &sending.id, bound);
            return posted(self, session, post, leave).await;
        };
        let with = match self.way(&chat, until).await? {
            Way::Off => return off(post).await,
            Way::Group(held) => {
                let leave = Leave::group(&held, &sending.id, bound);
                return posted(self, session, post, leave).await;
            }
            Way::Two(with) => with,
        };
        let claim = Arc::new(Claim::default());
        let (reply, mut answer) = oneshot::channel();
        let core = self.clone();
        self.ask(Ask::Write {
            written: Written {
                chat,
                with,
                id: sending.id,
                bound,
                restarts: sending.restarts,
                retry: sending.retry,
                session,
            },
            claim: claim.clone(),
            go: Box::new(move |leave| {
                Box::pin(async move {
                    let out = match leave {
                        Ok(leave) => posted(&core, session, post, Some(leave)).await,
                        Err(why) => Err(why),
                    };
                    let _ = reply.send(out);
                })
            }),
        })?;
        let answered = match timeout_at(until, &mut answer).await {
            Ok(answered) => answered,
            // Let go in the meantime: the answer is on its way.
            Err(_) if !claim.give_up() => answer.await,
            Err(_) => return Err(NotSent { encrypted: bound }),
        };
        answered.unwrap_or(Err(NotSent { encrypted: bound }))
    }

    /// Tells the rules what the server answered to a message that went through them.
    pub(crate) fn dm_answered(&self, id: &str, encrypted: bool) {
        if self.dm_need() == Need::Engine {
            let id = id.to_owned();
            let _ = self.ask(Ask::Answered { id, encrypted });
        }
    }

    /// Before anything that is not text goes into a DM (a file, a reaction, a clip): refused
    /// unless the chat is plainly readable, with `words` where it is not and "Couldn't send."
    /// where that could not be learned, and once the session `session` it was asked for in is
    /// over. With encryption off here nothing is waited for.
    pub(crate) async fn guard_dm(
        &self,
        chat: &str,
        words: &str,
        session: u64,
    ) -> Result<(), CoreError> {
        let home = Conversation::DirectMessage {
            id: chat.to_owned(),
        };
        let checked = async {
            if self.read(|state| state.counts_encrypted(&home)) {
                return Err(NotSent { encrypted: true });
            }
            if self.dm_need() == Need::None {
                return Ok(());
            }
            let until = Instant::now() + SETTLE;
            let Way::Two(_) = self.way(chat, until).await? else {
                return Ok(());
            };
            let (reply, answer) = oneshot::channel();
            self.ask(Ask::Guard {
                chat: chat.to_owned(),
                reply,
            })?;
            timeout_at(until, answer)
                .await
                .map_err(|_| UNKNOWN)?
                .map_err(|_| UNKNOWN)?
        };
        let checked = checked.await;
        self.same_write_session(session)?;
        checked.map_err(|why: NotSent| CoreError::Failed {
            message: if why.encrypted {
                words.to_owned()
            } else {
                words::COULD_NOT_SEND.to_owned()
            },
        })
    }

    fn same_write_session(&self, session: u64) -> Result<(), CoreError> {
        match self.session_is(session) {
            true => Ok(()),
            false => Err(CoreError::Cancelled {
                what: "sending".into(),
            }),
        }
    }

    /// [`Self::guard_dm`] for whatever conversation something goes into.
    pub(crate) async fn guard_conversation(
        &self,
        conversation: &Conversation,
        words: &str,
        session: u64,
    ) -> Result<(), CoreError> {
        if matches!(conversation, Conversation::Channel { .. }) || self.dms_open() {
            return self.same_write_session(session);
        }
        let until = Instant::now() + SETTLE;
        match self.home_for(conversation, until).await {
            Ok(Conversation::DirectMessage { id }) => self.guard_dm(&id, words, session).await,
            Ok(_) => self.same_write_session(session),
            Err(_) => Err(CoreError::Failed {
                message: words::COULD_NOT_SEND.to_owned(),
            }),
        }
    }
}
