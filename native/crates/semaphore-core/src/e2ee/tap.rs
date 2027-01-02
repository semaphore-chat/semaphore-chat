//! What a person tapped, on its way to the running engine, and its time limit.
//!
//! A tap is *pending* until the engine claims it, right before the first thing it does that
//! can't be undone, or until whoever tapped gives up. Never both: a tap that was answered as not
//! done is never carried out later.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use semaphore_e2ee::RecoveryKey;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use zeroize::Zeroizing;

use crate::Core;
use crate::model::{E2eeAnswer, E2eeRecoveryMade, E2eeSignOut, RecordPoint, RecoveryText};

/// How long a tap waits to be claimed; a claimed one is then given as long again to end.
pub(crate) const TAP_LIMIT: Duration = Duration::from_secs(10);

const PENDING: u8 = 0;
const CLAIMED: u8 = 1;
const GIVEN_UP: u8 = 2;

#[derive(Default)]
pub(crate) struct Claim(AtomicU8);

impl Claim {
    fn settle(&self, to: u8) -> bool {
        match self
            .0
            .compare_exchange(PENDING, to, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => true,
            Err(now) => now == to,
        }
    }

    /// The engine's: from here on the tap is carried out. False if it was given up.
    pub(crate) fn claim(&self) -> bool {
        self.settle(CLAIMED)
    }

    /// The caller's: false if the engine has claimed it.
    pub(crate) fn give_up(&self) -> bool {
        self.settle(GIVEN_UP)
    }

    fn claimed(&self) -> bool {
        self.0.load(Ordering::SeqCst) == CLAIMED
    }

    pub(crate) fn given_up(&self) -> bool {
        self.0.load(Ordering::SeqCst) == GIVEN_UP
    }
}

/// Gives the tap up if the caller stops waiting for it.
struct GiveUp(Arc<Claim>);

impl Drop for GiveUp {
    fn drop(&mut self) {
        self.0.give_up();
    }
}

pub(crate) enum Tap {
    Yes {
        device: String,
        revision: u64,
        older: bool,
    },
    SendOlder {
        device: String,
    },
    Ask {
        device: String,
    },
    CloseQuestion {
        device: String,
        revision: u64,
    },
    Dismiss {
        key: String,
    },
    No {
        device: String,
    },
    SignOut(E2eeSignOut),
    /// The new key goes back by itself, beside the answer.
    RecoveryMake {
        shown: oneshot::Sender<Shown>,
    },
    /// What was typed is wiped when this is dropped.
    RecoveryConfirm {
        draft: u64,
        typed: Zeroizing<String>,
    },
    /// The typed key, read already. It is wiped when this is dropped.
    Recover {
        key: Box<RecoveryKey>,
        remove: Option<String>,
    },
    RecoveryLater,
    RecoveryRemove {
        id: String,
    },
    OlderSeen,
    ThatWasMe,
    /// Turn a chat's encryption on or off.
    Turn {
        chat: String,
        on: bool,
    },
    CancelTurn {
        chat: String,
    },
    WriteReadable {
        chat: String,
        record: Option<RecordPoint>,
    },
    UseServerDevices {
        doubt: String,
    },
    SetUpAgain,
    /// The password is wiped when this is dropped.
    StartOver {
        password: Option<Zeroizing<String>>,
    },
}

pub(crate) struct Shown {
    pub draft: u64,
    pub key: RecoveryText,
    pub replaces: bool,
}

pub(crate) struct Tapped {
    pub tap: Tap,
    pub claim: Arc<Claim>,
    pub answer: oneshot::Sender<E2eeAnswer>,
}

pub(crate) type Taps = mpsc::UnboundedSender<Tapped>;

impl Core {
    /// "Yes, that is me", on the open question. `revision` is
    /// [`E2eeQuestion::revision`] of what the person pressed: anything else by now answers
    /// [`E2eeAnswer::Stale`]. `older` is "Show older messages too": false
    /// sends the device no older keys.
    ///
    /// [`E2eeQuestion::revision`]: crate::model::E2eeQuestion::revision
    pub async fn e2ee_yes(&self, device: String, revision: u64, older: bool) -> E2eeAnswer {
        let tap = Tap::Yes {
            device,
            revision,
            older,
        };
        self.e2ee_tap(tap, E2eeAnswer::Failed).await
    }

    /// "Send older messages to this device", on a listed device's row, and with my recovery
    /// key's id "Add older messages from this device". [`E2eeAnswer::Taken`]
    /// once it is stored as to be done; [`E2eeAnswer::Stale`] if it may not be done anymore.
    pub async fn e2ee_send_older(&self, device: String) -> E2eeAnswer {
        self.e2ee_tap(Tap::SendOlder { device }, E2eeAnswer::Failed)
            .await
    }

    /// "No": it is stored first, so that session is ended and the device is taken off the list
    /// whenever a list of mine names it, also if one does later. The list is read after that,
    /// where the server can be reached. Works without the server, which is told later.
    /// [`E2eeAnswer::SessionOnly`] if it is listed and only its session can be ended now.
    pub async fn e2ee_no(&self, device: String) -> E2eeAnswer {
        self.e2ee_tap(Tap::No { device }, E2eeAnswer::Failed).await
    }

    /// "Answer" in Settings: opens the question about a waiting device.
    pub async fn e2ee_ask(&self, device: String) -> E2eeAnswer {
        self.e2ee_tap(Tap::Ask { device }, E2eeAnswer::Failed).await
    }

    /// Close or Done on the question. A question closed without an answer does not come back by
    /// itself. [`E2eeAnswer::Stale`] unless `device` and `revision` are what is shown.
    pub async fn e2ee_close_question(&self, device: String, revision: u64) -> E2eeAnswer {
        let tap = Tap::CloseQuestion { device, revision };
        self.e2ee_tap(tap, E2eeAnswer::Failed).await
    }

    /// A notice was shown. Call it only once it was really on a visible screen.
    pub async fn e2ee_dismiss(&self, key: String) -> E2eeAnswer {
        self.e2ee_tap(Tap::Dismiss { key }, E2eeAnswer::Failed)
            .await
    }

    /// What signing out does to this device's keys, before the session is ended. The session may
    /// be ended after [`E2eeAnswer::Taken`] and [`E2eeAnswer::KeptKeys`];
    /// [`E2eeAnswer::LastDevice`] and [`E2eeAnswer::SendingHistory`] ask the person first and
    /// have changed nothing.
    pub async fn e2ee_sign_out(&self, choice: E2eeSignOut) -> E2eeAnswer {
        // Without a running engine no key is touched.
        let absent = match choice {
            E2eeSignOut::Delete => E2eeAnswer::Failed,
            E2eeSignOut::Ask | E2eeSignOut::Keep => E2eeAnswer::Taken,
        };
        self.e2ee_tap(Tap::SignOut(choice), absent).await
    }

    /// "Start over": without a password, asks whether one is needed and whether to warn.
    /// [`E2eeAnswer::StartOverInBrowser`]: this account has no password to give here.
    pub async fn e2ee_start_over(&self, password: Option<Zeroizing<String>>) -> E2eeAnswer {
        self.e2ee_tap(Tap::StartOver { password }, E2eeAnswer::Failed)
            .await
    }

    /// "Make a recovery key", also to replace the one there is: gives the new key, which counts
    /// once its last two groups are typed back ([`Self::e2ee_recovery_confirm`]). Nothing is
    /// sent or stored. Making again drops the key made before, unless that one was sent and is
    /// not settled, or while older messages are arriving with the recovery key:
    /// [`E2eeAnswer::Underway`] then, and nothing changes.
    ///
    /// While [`E2eeView::older`](crate::model::E2eeView::older) is
    /// [`E2eeOlder::NeedsRecoveryKey`](crate::model::E2eeOlder::NeedsRecoveryKey), a screen says
    /// [`words::RECOVERY_OLDER_FIRST`](crate::e2ee::words::RECOVERY_OLDER_FIRST) first. A new
    /// key that replaces the old one ends the old one's use.
    pub async fn e2ee_recovery_make(&self) -> E2eeRecoveryMade {
        let (shown, mut key) = oneshot::channel();
        let tap = Tap::RecoveryMake { shown };
        let answer = self.e2ee_tap(tap, E2eeAnswer::Failed).await;
        match key.try_recv() {
            Ok(Shown {
                draft,
                key,
                replaces,
            }) => E2eeRecoveryMade::Shown {
                draft,
                key,
                replaces,
            },
            Err(_) => E2eeRecoveryMade::No(answer),
        }
    }

    /// "I wrote it down", with the key's last two groups. [`E2eeAnswer::Taken`] once the key is
    /// on my list. [`E2eeAnswer::Underway`]: the server's answer is not known, and it is tried
    /// again by itself. [`E2eeAnswer::Mismatch`]: other groups. [`E2eeAnswer::Stale`]: the draft
    /// is gone, or the recovery key it would replace is no longer the one on the list.
    pub async fn e2ee_recovery_confirm(
        &self,
        draft: u64,
        last_groups: Zeroizing<String>,
    ) -> E2eeAnswer {
        let typed = last_groups;
        self.e2ee_tap(Tap::RecoveryConfirm { draft, typed }, E2eeAnswer::Failed)
            .await
    }

    /// Closes the screen of a new key, without waiting for the engine. [`E2eeAnswer::Taken`]:
    /// the draft is dropped, and nothing of it was sent. [`E2eeAnswer::Underway`]: it was sent
    /// already, so it stays and is tried until the server has answered
    /// ([`words::RECOVERY_SENT`](crate::e2ee::words::RECOVERY_SENT)). [`E2eeAnswer::Stale`]:
    /// there is no such draft.
    pub fn e2ee_recovery_cancel(&self, draft: u64) -> E2eeAnswer {
        self.read(|state| {
            let answer = state.e2ee.recovery().cancel(draft);
            state.e2ee.wake();
            answer
        })
    }

    /// "Use your recovery key", on a waiting device and on a listed one that lacks older
    /// messages. [`E2eeAnswer::Taken`] once this device is on my list; the older messages then
    /// come by themselves, and [`E2eeView::older`] says how far that is.
    /// [`E2eeAnswer::Typo`]: not a recovery key. [`E2eeAnswer::Replaced`]: not the one on my
    /// list. [`E2eeAnswer::Full`]: 10 devices, so call again with the id of one to take off as
    /// `remove`, which is [`E2eeAnswer::Stale`] unless it is an app device on the list.
    /// [`E2eeAnswer::Underway`]: the server's answer is not known, or a new recovery key that
    /// was sent is not settled; the view says how it went.
    ///
    /// [`E2eeView::older`]: crate::model::E2eeView::older
    pub async fn e2ee_recover(
        &self,
        typed: Zeroizing<String>,
        remove: Option<String>,
    ) -> E2eeAnswer {
        let Ok(key) = RecoveryKey::read(&typed) else {
            return E2eeAnswer::Typo;
        };
        drop(typed);
        let key = Box::new(key);
        self.e2ee_tap(Tap::Recover { key, remove }, E2eeAnswer::Failed)
            .await
    }

    /// "Later": the offer of a recovery key does not come back.
    pub async fn e2ee_recovery_later(&self) -> E2eeAnswer {
        self.e2ee_tap(Tap::RecoveryLater, E2eeAnswer::Failed).await
    }

    /// Takes my recovery key off the list, after the person said so. `id` is the one the view
    /// names; [`E2eeAnswer::Stale`] for anything else. While older messages are arriving with
    /// the key: [`E2eeAnswer::Underway`], and nothing changes.
    ///
    /// While [`E2eeView::older`](crate::model::E2eeView::older) is
    /// [`E2eeOlder::NeedsRecoveryKey`](crate::model::E2eeOlder::NeedsRecoveryKey), the screen
    /// that asks also says
    /// [`words::RECOVERY_OLDER_FIRST`](crate::e2ee::words::RECOVERY_OLDER_FIRST).
    pub async fn e2ee_recovery_remove(&self, id: String) -> E2eeAnswer {
        self.e2ee_tap(Tap::RecoveryRemove { id }, E2eeAnswer::Failed)
            .await
    }

    /// Closes what is said once older messages are back ([`E2eeOlder::Back`]); a later run says
    /// it again. [`E2eeAnswer::Stale`] if that is not what shows.
    ///
    /// [`E2eeOlder::Back`]: crate::model::E2eeOlder::Back
    pub async fn e2ee_older_seen(&self) -> E2eeAnswer {
        self.e2ee_tap(Tap::OlderSeen, E2eeAnswer::Failed).await
    }

    /// "That was me", on a device stopped because its list was started over: it gets new keys,
    /// keeps the old ones, and waits for a yes. [`E2eeAnswer::Taken`] once that is stored.
    pub async fn e2ee_that_was_me(&self) -> E2eeAnswer {
        self.e2ee_tap(Tap::ThatWasMe, E2eeAnswer::Failed).await
    }

    /// "Use the devices the server has now", after the person looked at them. `doubt` is
    /// [`E2eeView::doubt`](crate::model::E2eeView::doubt) of what was on the screen:
    /// [`E2eeAnswer::Stale`] if that is no longer so.
    pub async fn e2ee_use_server_devices(&self, doubt: String) -> E2eeAnswer {
        self.e2ee_tap(Tap::UseServerDevices { doubt }, E2eeAnswer::Failed)
            .await
    }

    /// "Set up again", after the person said so: new keys. Old keys that can be read stay.
    /// Where the view's way out says `deletes_keys`, the keys this device can't read are
    /// deleted. [`E2eeAnswer::Failed`] while a store can't be asked.
    pub async fn e2ee_set_up_again(&self) -> E2eeAnswer {
        self.e2ee_tap(Tap::SetUpAgain, E2eeAnswer::Failed).await
    }

    /// "Try again": asks the secret store and the server anew.
    pub fn e2ee_retry(&self) {
        self.read(|state| state.e2ee.retry());
    }

    pub(crate) async fn e2ee_tap(&self, tap: Tap, absent: E2eeAnswer) -> E2eeAnswer {
        let Some((key, taps)) = self.read(|state| state.e2ee.taps()) else {
            return absent;
        };
        // A run that outlives its session takes no tap of the next one.
        let current = self
            .services()
            .and_then(|services| self.e2ee_key(&services.backend));
        if current != Some(key) {
            return E2eeAnswer::Failed;
        }
        let claim = Arc::new(Claim::default());
        let guard = GiveUp(claim.clone());
        let (answer, mut answered) = oneshot::channel();
        let tapped = Tapped { tap, claim, answer };
        if taps.send(tapped).is_err() {
            return absent;
        }
        // A run that ended without an answer had begun a claimed tap, or had done nothing.
        let dropped = || match guard.0.claimed() {
            true => E2eeAnswer::Underway,
            false => E2eeAnswer::Failed,
        };
        if let Ok(answer) = timeout(TAP_LIMIT, &mut answered).await {
            return answer.unwrap_or_else(|_| dropped());
        }
        if guard.0.give_up() {
            return E2eeAnswer::Failed;
        }
        match timeout(TAP_LIMIT, answered).await {
            Ok(answer) => answer.unwrap_or_else(|_| dropped()),
            Err(_) => E2eeAnswer::Underway,
        }
    }
}
