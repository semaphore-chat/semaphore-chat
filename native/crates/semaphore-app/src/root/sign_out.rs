//! Signing out of this device, also as a server is taken out of the app. While its encrypted
//! chats are off it is done at once. Otherwise core is asked first what it does to this device's
//! keys, and the person where core says so. It lives here, not with a server's screens, which go
//! as soon as the server ends the session.

use super::AppRoot;
use gpui_kit::*;
use semaphore_core::Core;
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAnswer, E2eePhase, E2eeRecovery, E2eeSignOut, E2eeStopped, SessionState,
};
use semaphore_core::servers::ServerId;
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::settings::{SignOutChoice, SignOutDialog, SignOutEvent};
use std::sync::Arc;

pub(super) struct Leaving {
    pub(super) id: ServerId,
    /// The server is being removed, not only signed out of.
    remove: bool,
    /// An answer to another one of these is dropped.
    number: u64,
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

    /// Asks core what signing out does, showing that it runs. Nothing while one is under way.
    pub(super) fn ask_to_leave(
        &mut self,
        id: ServerId,
        remove: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.leaving.is_some() {
            return;
        }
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
                // Nothing was changed.
                SignOutEvent::Cancel => this.leaving = None,
            }
            cx.notify();
        });
        self.leaves += 1;
        self.leaving = Some(Leaving {
            id,
            remove,
            number: self.leaves,
            dialog,
            _subscription: subscription,
        });
        self.leave_with(E2eeSignOut::Ask, window, cx);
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
        let core = services.core.clone();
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
        let Some(leaving) = self.leaving.as_ref().filter(|l| l.number == number) else {
            return;
        };
        let (id, remove, dialog) = (leaving.id.clone(), leaving.remove, leaving.dialog.clone());
        let core = self.leaving_core(&id, cx);
        // The server ended the session meanwhile: there is nothing left to ask.
        let over = core
            .as_ref()
            .is_none_or(|core| matches!(core.session(), SessionState::SignedOut));
        let done = matches!(answer, E2eeAnswer::Taken | E2eeAnswer::KeptKeys);
        if done || over {
            let kept =
                answer == E2eeAnswer::KeptKeys || (remove && done && choice == E2eeSignOut::Keep);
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
            if let Some(leaving) = &self.leaving {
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
