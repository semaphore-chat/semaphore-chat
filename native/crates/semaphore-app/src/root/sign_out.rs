//! Signing out of this device, also as a server is taken out of the app. While its encrypted
//! chats are off it is done at once. Otherwise core is asked first what it does to this device's
//! keys, and the person where core says so. It lives here, not with a server's screens, which go
//! as soon as the server ends the session.

use super::AppRoot;
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::e2ee::store::has_state_file;
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAnswer, E2eePhase, E2eeRecovery, E2eeSignOut, E2eeStopped, SessionState,
};
use semaphore_core::servers::{ServerId, ServerList};
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::settings::{SignOutChoice, SignOutDialog, SignOutEvent};
use std::sync::Arc;
use std::time::Duration;

/// How often a deletion that is not done yet is asked about.
const DELETING_POLL: Duration = Duration::from_secs(2);
/// When "Try again" is offered for one.
const DELETING_RETRY: Duration = Duration::from_secs(30);

/// Core deletes the keys and is not done: nothing else can be chosen, and the sign-out waits.
struct Waiting {
    /// What is sent again to hear how far it is.
    choice: E2eeSignOut,
    poll: Task<()>,
    _offer: Task<()>,
}

#[cfg(test)]
impl Leaving {
    pub(super) fn waits_for_keys(&self) -> bool {
        self.waiting.is_some()
    }
}

pub(super) struct Leaving {
    pub(super) id: ServerId,
    /// The server is being removed, not only signed out of.
    remove: bool,
    /// An answer to another one of these is dropped.
    number: u64,
    /// The account signed in as it began: a session that ends meanwhile may take its name off
    /// the list.
    account: Option<String>,
    /// The person was told that the keys stay: they are not asked about, only kept.
    promised: bool,
    waiting: Option<Waiting>,
    /// Nothing is left to ask: a later answer is dropped.
    gone: bool,
    pub(super) dialog: Entity<SignOutDialog>,
    _subscription: Subscription,
}

/// Why core asks before signing out.
fn warning_of(answer: E2eeAnswer, phase: E2eePhase) -> Option<&'static str> {
    match answer {
        // A stopped device may hold the only keys, whatever its list says.
        E2eeAnswer::LastDevice => Some(match phase {
            E2eePhase::Stopped(E2eeStopped::StartedOver | E2eeStopped::Forked) => {
                words::MAY_HOLD_ONLY_KEYS
            }
            _ => words::LAST_DEVICE_WARNING,
        }),
        E2eeAnswer::SendingHistory => Some(words::OLDER_STILL_SENDING),
        _ => None,
    }
}

impl AppRoot {
    pub(super) fn leaving_core(&self, id: &ServerId, cx: &App) -> Option<Arc<Core>> {
        // A test's core, with an engine.
        #[cfg(test)]
        if let Some(core) = &self.core_for_leaving {
            return Some(core.clone());
        }
        self.server_root_of(id, cx)
            .and_then(|server| server.read(cx).core())
    }

    /// Whether core has a say in signing out of this server.
    pub(super) fn has_keys_to_ask_about(&self, id: &ServerId, cx: &App) -> bool {
        // Core's view, or the one on screen.
        let shown = self.server_root_of(id, cx).is_some_and(|server| {
            (server.read(cx).e2ee.as_ref())
                .is_some_and(|e2ee| e2ee.screens.read(cx).view().phase != E2eePhase::Off)
        });
        self.leaving_core(id, cx).is_some_and(|core| {
            (shown || core.e2ee().phase != E2eePhase::Off)
                && matches!(core.session(), SessionState::SignedIn { .. })
        })
    }

    /// Notes whose session this server has, for [`Self::keys_kept_for`] once it is over.
    pub(super) fn remember_account(&mut self, id: &ServerId, cx: &App) {
        if let Some(core) = self.server_root_of(id, cx).and_then(|s| s.read(cx).core())
            && let SessionState::SignedIn { me } = core.session()
        {
            self.signed_out_of.insert(id.clone(), me.id);
        }
    }

    /// Whether this device keeps encryption keys or state for its account on this server. Also
    /// without a session: the account is the one the list names, or the one signed out of here.
    pub(super) fn keys_kept_for(&self, id: &ServerId, cx: &App) -> bool {
        let server = self.server_root_of(id, cx);
        let services = server.and_then(|server| server.read(cx).services.clone());
        let Some(services) = services else {
            return false;
        };
        let user = match services.core.session() {
            SessionState::SignedIn { me } => Some(me.id),
            _ => {
                let list = ServerList::load(&services.data_dir, None);
                (list.servers.into_iter())
                    .find(|entry| entry.id == *id)
                    .and_then(|entry| entry.account)
                    .map(|account| account.user_id)
                    .or_else(|| self.signed_out_of.get(id).cloned())
            }
        };
        user.is_some_and(|user| self.keys_kept_of(id, &user, cx))
    }

    /// [`Self::keys_kept_for`] of one account.
    fn keys_kept_of(&self, id: &ServerId, user: &str, cx: &App) -> bool {
        let server = self.server_root_of(id, cx);
        let services = server.and_then(|server| server.read(cx).services.clone());
        let (Some(services), Some(url)) = (services, self.url_of(id, cx)) else {
            return false;
        };
        has_state_file(&services.data_dir, &url, user)
    }

    /// Asks core what signing out does, showing that it runs. Nothing while one is under way.
    pub(super) fn ask_to_leave(
        &mut self,
        id: ServerId,
        remove: bool,
        promised: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.leaving.is_some() {
            return;
        }
        // The list forgets the account as soon as the session ends.
        self.remember_account(&id, cx);
        let name = self.server_name(&id, cx);
        let server = (!remove && self.has_several()).then(|| name.clone());
        let dialog = cx.new(|_| SignOutDialog::new(server, remove.then_some(name)));
        let subscription = cx.subscribe_in(&dialog, window, |this, _, event, window, cx| {
            match *event {
                SignOutEvent::Choose(choice) => {
                    let choice = match choice {
                        SignOutChoice::Keep => E2eeSignOut::Keep,
                        SignOutChoice::Delete => E2eeSignOut::Delete,
                    };
                    this.leave_with(choice, window, cx);
                }
                SignOutEvent::Again => this.delete_again(window, cx),
                // Nothing was changed.
                SignOutEvent::Cancel => this.leaving = None,
            }
            cx.notify();
        });
        let account = self
            .leaving_core(&id, cx)
            .and_then(|core| match core.session() {
                SessionState::SignedIn { me } => Some(me.id),
                _ => None,
            });
        self.leaves += 1;
        self.leaving = Some(Leaving {
            account,
            id,
            remove,
            number: self.leaves,
            promised,
            waiting: None,
            gone: false,
            dialog,
            _subscription: subscription,
        });
        let first = match promised {
            true => E2eeSignOut::Keep,
            false => E2eeSignOut::Ask,
        };
        self.leave_with(first, window, cx);
        cx.notify();
    }

    fn leave_with(&mut self, choice: E2eeSignOut, window: &mut Window, cx: &mut Context<Self>) {
        let Some(leaving) = &self.leaving else {
            return;
        };
        let (number, id) = (leaving.number, leaving.id.clone());
        let server = self.server_root_of(&id, cx);
        let services = server.and_then(|server| server.read(cx).services.clone());
        let Some(services) = services else {
            self.leaving = None;
            return;
        };
        // A test answers for core.
        #[cfg(test)]
        if let Some(asked) = &mut self.core_asked {
            asked.push(choice);
            return;
        }
        let Some(core) = self.leaving_core(&id, cx) else {
            return;
        };
        services.exec.run(
            window,
            cx,
            async move { core.e2ee_sign_out(choice).await },
            move |this, answer, window, cx| this.left(number, choice, answer, window, cx),
        );
    }

    /// What core answered: on with the sign-out, or the person is asked.
    pub(super) fn left(
        &mut self,
        number: u64,
        choice: E2eeSignOut,
        answer: E2eeAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(leaving) = (self.leaving.as_ref()).filter(|l| l.number == number && !l.gone)
        else {
            return;
        };
        let (id, remove, dialog) = (leaving.id.clone(), leaving.remove, leaving.dialog.clone());
        let (promised, waiting) = (leaving.promised, leaving.waiting.is_some());
        let core = self.leaving_core(&id, cx);
        // The server ended the session meanwhile: there is nothing left to ask.
        let over = self.session_over(&id, cx);
        let done = matches!(answer, E2eeAnswer::Taken | E2eeAnswer::KeptKeys);
        // Keep deletes nothing, whatever it answers. Core itself may have, as for a device
        // that another one took off the list.
        if promised {
            let kept = self.keys_kept_for(&id, cx);
            self.leave_now(id, remove, kept, window, cx);
            return;
        }
        if waiting {
            if done || over {
                if !done {
                    self.say_if_keys_kept(&id, cx);
                }
                let kept = answer == E2eeAnswer::KeptKeys;
                self.leave_now(id, remove, kept, window, cx);
            } else {
                self.poll_later(window, cx);
            }
            return;
        }
        if done {
            let kept = answer == E2eeAnswer::KeptKeys || (remove && choice == E2eeSignOut::Keep);
            self.leave_now(id, remove, kept, window, cx);
            return;
        }
        // Core goes on by itself: the keys are as good as gone.
        if answer == E2eeAnswer::Underway && choice != E2eeSignOut::Keep {
            if over {
                self.say_if_keys_kept(&id, cx);
                self.leave_now(id, remove, false, window, cx);
            } else {
                self.wait_for_keys(choice, window, cx);
            }
            return;
        }
        // Nothing was changed, and the session is over: it is said what became of the keys.
        if over {
            let delete = choice == E2eeSignOut::Delete;
            if delete {
                self.say_keys_not_deleted(&id, cx);
            }
            let kept = !delete && self.keys_kept_for(&id, cx);
            self.leave_now(id, remove, kept, window, cx);
            return;
        }
        match choice {
            E2eeSignOut::Ask => {
                let view = core.map(|core| core.e2ee()).unwrap_or_default();
                let warning = warning_of(answer, view.phase);
                let not_ready = answer == E2eeAnswer::LastDevice
                    && matches!(
                        view.recovery,
                        E2eeRecovery::TurningOn | E2eeRecovery::Saving { .. }
                    );
                let line = match warning {
                    Some(_) => None,
                    None => words::answer_line(answer),
                };
                dialog.update(cx, |dialog, cx| dialog.ask(warning, not_ready, line, cx));
            }
            // Nothing is said to be deleted before core says it is.
            E2eeSignOut::Delete => {
                dialog.update(cx, |dialog, cx| dialog.failed(words::KEYS_NOT_DELETED, cx))
            }
            E2eeSignOut::Keep => dialog.update(cx, |dialog, cx| dialog.failed(words::FAILED, cx)),
        }
        cx.notify();
    }

    fn session_over(&self, id: &ServerId, cx: &App) -> bool {
        self.leaving_core(id, cx)
            .is_none_or(|core| matches!(core.session(), SessionState::SignedOut))
    }

    fn wait_for_keys(&mut self, choice: E2eeSignOut, window: &mut Window, cx: &mut Context<Self>) {
        let offer = self.offer_again(window, cx);
        let Some(leaving) = &mut self.leaving else {
            return;
        };
        leaving.waiting = Some(Waiting {
            choice,
            poll: Task::ready(()),
            _offer: offer,
        });
        leaving
            .dialog
            .update(cx, |dialog, cx| dialog.deleting(false, cx));
        self.poll_later(window, cx);
        cx.notify();
    }

    fn offer_again(&self, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(DELETING_RETRY).await;
            this.update(cx, |this, cx| {
                if let Some(leaving) = this.leaving.as_ref().filter(|l| l.waiting.is_some()) {
                    leaving
                        .dialog
                        .update(cx, |dialog, cx| dialog.deleting(true, cx));
                }
            })
            .ok();
        })
    }

    fn poll_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(DELETING_POLL).await;
            this.update_in(cx, |this, window, cx| {
                let Some(leaving) = &this.leaving else {
                    return;
                };
                let (id, remove) = (leaving.id.clone(), leaving.remove);
                let Some(choice) = leaving.waiting.as_ref().map(|waiting| waiting.choice) else {
                    return;
                };
                // A session that ended takes no tap, and with encrypted chats off none
                // finishes this.
                if !this.has_keys_to_ask_about(&id, cx) {
                    this.say_if_keys_kept(&id, cx);
                    this.leave_now(id, remove, false, window, cx);
                } else {
                    this.leave_with(choice, window, cx);
                }
            })
            .ok();
        });
        if let Some(waiting) = self.leaving.as_mut().and_then(|l| l.waiting.as_mut()) {
            waiting.poll = task;
        }
    }

    /// "Try again": core takes the deletion up where it stopped.
    fn delete_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offer = self.offer_again(window, cx);
        let Some(leaving) = &mut self.leaving else {
            return;
        };
        let Some(waiting) = &mut leaving.waiting else {
            return;
        };
        *waiting = Waiting {
            choice: E2eeSignOut::Delete,
            poll: Task::ready(()),
            _offer: offer,
        };
        leaving
            .dialog
            .update(cx, |dialog, cx| dialog.deleting(false, cx));
        self.leave_with(E2eeSignOut::Delete, window, cx);
    }

    fn say_keys_not_deleted(&self, id: &ServerId, cx: &mut Context<Self>) {
        let text = match self.has_several().then(|| self.server_name(id, cx)) {
            Some(name) => format!("{name}: {}", words::KEYS_NOT_DELETED),
            None => words::KEYS_NOT_DELETED.to_owned(),
        };
        let request = ToastRequest::new(text)
            .id(format!("e2ee-keys-kept-{id:?}"))
            .danger();
        let toasts = self.toasts();
        cx.defer(move |cx| {
            toasts.show(request, cx);
        });
    }

    /// A deletion that core will not finish: said if the keys are still here.
    fn say_if_keys_kept(&self, id: &ServerId, cx: &mut Context<Self>) {
        let account = self.leaving.as_ref().and_then(|l| l.account.as_deref());
        if account.is_some_and(|user| self.keys_kept_of(id, user, cx)) {
            self.say_keys_not_deleted(id, cx);
        }
    }

    /// Nothing is left to ask. `kept`: this device's keys stayed, which is said.
    fn leave_now(
        &mut self,
        id: ServerId,
        remove: bool,
        kept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.has_several().then(|| self.server_name(&id, cx));
        let said = id.clone();
        if remove {
            // Its progress stays up until the server is gone, so nothing else starts meanwhile.
            if let Some(leaving) = &mut self.leaving {
                leaving.gone = true;
                leaving.waiting = None;
                leaving.dialog.update(cx, |dialog, cx| dialog.running(cx));
            }
            self.remove_now(id, window, cx);
        } else {
            self.leaving = None;
            self.sign_out_of(&id, cx);
        }
        if kept {
            let words = if remove {
                words::REMOVE_SERVER_KEEPS_KEYS
            } else {
                words::KEYS_KEPT
            };
            let text = match name {
                Some(name) => format!("{name}: {words}"),
                None => words.to_owned(),
            };
            let request = ToastRequest::new(text).id(format!("e2ee-keys-kept-{said:?}"));
            let toasts = self.toasts();
            cx.defer(move |cx| {
                toasts.show(request, cx);
            });
        }
        cx.notify();
    }

    /// The dialog over everything. A question about a session that is over goes.
    pub(super) fn leaving_element(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let leaving = self.leaving.as_ref()?;
        let over = leaving.dialog.read(cx).asking()
            && self
                .leaving_core(&leaving.id, cx)
                .is_none_or(|core| matches!(core.session(), SessionState::SignedOut));
        if over {
            self.leaving = None;
            return None;
        }
        Some(leaving.dialog.clone().into_any_element())
    }
}
