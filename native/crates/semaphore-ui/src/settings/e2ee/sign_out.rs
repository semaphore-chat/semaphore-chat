//! Signing this device out while encrypted chats have something to ask, also as a server is taken
//! out of the app: progress while core decides, then keep, delete or cancel. It only draws and
//! reports; the owner talks to the server's core and outlives that server's screens.

use super::{Guard, line};
use crate::kit::{Button, Dialog, DialogSize, Severity, Skeleton, spacing};
use crate::shell::SIGN_OUT_TITLE;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::e2ee::words;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOutChoice {
    /// "Sign out and keep this device's keys".
    Keep,
    /// "Sign out and delete them".
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOutEvent {
    Choose(SignOutChoice),
    /// "Try again", while the keys are being deleted.
    Again,
    Cancel,
}

#[derive(Default)]
struct Asked {
    /// Why it is asked.
    warning: Option<&'static str>,
    /// The recovery key is not finished.
    not_ready: bool,
    /// What the last try came to.
    line: Option<&'static str>,
    busy: Option<SignOutChoice>,
    /// Another question has its own press guard.
    number: u32,
}

pub struct SignOutDialog {
    /// The server's name under the title, while there is more than one.
    server: Option<SharedString>,
    /// The server that is being removed.
    removing: Option<SharedString>,
    /// The keys are being deleted and it is not done, with whether "Try again" is offered.
    deleting: Option<bool>,
    /// `None`: core is still deciding, or the keys are being deleted.
    asked: Option<Asked>,
    asked_so_far: u32,
    /// Whether the press now held may count. `None` without one, as with a click from assistive
    /// technology.
    began: Option<bool>,
}

impl EventEmitter<SignOutEvent> for SignOutDialog {}

impl SignOutDialog {
    pub fn new(server: Option<String>, removing: Option<String>) -> Self {
        Self {
            server: server.map(SharedString::from),
            removing: removing.map(SharedString::from),
            deleting: None,
            asked: None,
            asked_so_far: 0,
            began: None,
        }
    }

    /// Core asks the person, or could not do it: nothing is changed.
    pub fn ask(
        &mut self,
        warning: Option<&'static str>,
        not_ready: bool,
        line: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        self.deleting = None;
        self.asked_so_far += 1;
        self.asked = Some(Asked {
            warning,
            not_ready,
            line,
            busy: None,
            number: self.asked_so_far,
        });
        cx.notify();
    }

    /// Back to progress: nothing is left to ask, and what follows takes a moment.
    pub fn running(&mut self, cx: &mut Context<Self>) {
        self.asked = None;
        self.deleting = None;
        cx.notify();
    }

    /// The keys are being deleted and it is not done: nothing else can be chosen anymore.
    pub fn deleting(&mut self, try_again: bool, cx: &mut Context<Self>) {
        self.asked = None;
        self.deleting = Some(try_again);
        cx.notify();
    }

    /// A choice was tried and came to nothing.
    pub fn failed(&mut self, line: &'static str, cx: &mut Context<Self>) {
        if let Some(asked) = &mut self.asked {
            asked.line = Some(line);
            asked.busy = None;
            cx.notify();
        }
    }

    /// Whether the question is up with nothing under way.
    pub fn asking(&self) -> bool {
        self.asked
            .as_ref()
            .is_some_and(|asked| asked.busy.is_none())
    }

    fn choose(&mut self, choice: SignOutChoice, cx: &mut Context<Self>) {
        if let Some(asked) = &mut self.asked
            && asked.busy.is_none()
        {
            asked.busy = Some(choice);
            asked.line = None;
            cx.emit(SignOutEvent::Choose(choice));
            cx.notify();
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.asking() {
            cx.emit(SignOutEvent::Cancel);
        }
    }

    fn guarded(
        &self,
        button: Button,
        choice: SignOutChoice,
        guard: &Guard,
        cx: &mut Context<Self>,
    ) -> Button {
        let (start, click) = (cx.weak_entity(), cx.weak_entity());
        let (at_start, at_click) = (guard.clone(), guard.clone());
        button
            .on_press_start(move |held, _, cx| {
                start
                    .update(cx, |this, cx| {
                        // A repeat of a press that began here changes nothing.
                        if !(held && this.began.is_some()) {
                            this.began = Some(!held && at_start.ready(cx));
                        }
                    })
                    .ok();
            })
            .on_click(move |_, _, cx| {
                click
                    .update(cx, |this, cx| {
                        let began = this.began.take();
                        if at_click.ready(cx) && began != Some(false) {
                            this.choose(choice, cx);
                        }
                    })
                    .ok();
            })
    }
}

impl Render for SignOutDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title: SharedString = match &self.removing {
            Some(name) => format!("Remove {name}?").into(),
            None => SIGN_OUT_TITLE.into(),
        };
        let column = || div().w_full().flex().flex_col().gap(spacing(1.5));
        let close = cx.weak_entity();
        let named = |dialog: Dialog| match (&self.server, &self.removing) {
            (Some(server), None) => dialog.description(server.clone()),
            _ => dialog,
        };
        if let Some(try_again) = self.deleting {
            let body = column().child(
                div()
                    .id("sign-out-deleting")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label(words::KEYS_BEING_DELETED)
                    .flex()
                    .flex_col()
                    .gap(spacing(1.))
                    .child(crate::kit::text(
                        crate::kit::Variant::Body2,
                        words::KEYS_BEING_DELETED,
                    ))
                    .child(Skeleton::text("sign-out-deleting-lines", 2)),
            );
            let again = try_again.then(|| {
                Button::new("sign-out-again", words::TRY_AGAIN)
                    .soft()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SignOutEvent::Again)))
            });
            let mut dialog = named(Dialog::new("e2ee-deleting", title)).body(body);
            if let Some(again) = again {
                dialog = dialog.action(again);
            }
            return dialog.into_any_element();
        }
        let Some(asked) = &self.asked else {
            let body = column().child(
                div()
                    .id("sign-out-running")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label(words::SIGNING_OUT_HERE)
                    .flex()
                    .flex_col()
                    .gap(spacing(1.))
                    .child(crate::kit::text(
                        crate::kit::Variant::Body2,
                        words::SIGNING_OUT_HERE,
                    ))
                    .child(Skeleton::text("sign-out-running-lines", 2)),
            );
            return named(Dialog::new("e2ee-leaving", title))
                .body(body)
                .into_any_element();
        };
        let guard = Guard::new(format!("e2ee-sign-out-{}", asked.number), window, cx);
        let busy = asked.busy;
        let body = column()
            .children(
                asked
                    .warning
                    .map(|said| line("sign-out-warning", Severity::Warning, said).announce(false)),
            )
            .children(asked.not_ready.then(|| {
                line(
                    "sign-out-not-ready",
                    Severity::Warning,
                    words::RECOVERY_NOT_READY,
                )
                .announce(false)
            }))
            .children(
                asked
                    .line
                    .map(|said| line("sign-out-line", Severity::Danger, said)),
            );
        let cancel = Button::new("sign-out-cancel", words::CANCEL)
            .ghost()
            .unavailable(busy.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx)));
        let keep = Button::new("sign-out-keep", words::SIGN_OUT_KEEP)
            .soft()
            .loading(busy == Some(SignOutChoice::Keep))
            .unavailable(busy == Some(SignOutChoice::Delete));
        let delete = Button::new("sign-out-delete", words::SIGN_OUT_DELETE)
            .danger()
            .loading(busy == Some(SignOutChoice::Delete))
            .unavailable(busy == Some(SignOutChoice::Keep));
        let keep = self.guarded(keep, SignOutChoice::Keep, &guard, cx);
        let delete = self.guarded(delete, SignOutChoice::Delete, &guard, cx);
        named(Dialog::new("e2ee-leave", title))
            // The labels are long.
            .size(DialogSize::Md)
            .body(body)
            .action(cancel)
            .action(keep)
            .action(delete)
            .on_close(move |_, cx| {
                close.update(cx, |this, cx| this.cancel(cx)).ok();
            })
            .into_any_element()
    }
}
