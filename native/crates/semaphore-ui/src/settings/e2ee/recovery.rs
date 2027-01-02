//! The recovery key: making one (asked first where it costs something), the key shown once, its
//! last two groups typed back, and removing it. The key lives only in [`Stage`]: it goes with the
//! dialog, however that closes, and a draft that was not sent is dropped in core with it.

use super::{E2eeScreens, E2eeTap, E2eeUiEvent, Guard, Own, Pending, Secret, line};
use crate::kit::{
    Button, Dialog, DialogCloseReason, DialogSize, Severity, Skeleton, TextField, Variant, spacing,
    submit_on_enter, text, text_state,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::e2ee::words;
use semaphore_core::model::{E2eeAnswer, E2eeOlder, E2eeRecovery};
use zeroize::Zeroizing;

/// A new key, as it is to be written down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeKey {
    pub draft: u64,
    pub key: Secret,
    /// There is a recovery key, which this one would end.
    pub replaces: bool,
}

pub(super) enum Stage {
    /// What making a new one costs, said before it is made.
    Warn { replaces: bool, older_first: bool },
    /// Core makes the key, for the request `seq`.
    Making { seq: u64 },
    /// No key was made.
    Failed(&'static str),
    Show {
        draft: u64,
        key: Secret,
        replaces: bool,
    },
    Check {
        draft: u64,
        key: Secret,
        replaces: bool,
        input: Entity<InputState>,
        line: Option<&'static str>,
        busy: Option<u64>,
        _subscriptions: Vec<Subscription>,
    },
    /// It was sent, and the server's answer is not known.
    Sent,
    /// "Remove your recovery key?", for the key `id`.
    Remove {
        id: String,
        line: Option<&'static str>,
        busy: Option<u64>,
    },
}

impl Stage {
    /// The draft in core whose key this holds.
    pub(super) fn draft(&self) -> Option<u64> {
        match self {
            Self::Show { draft, .. } | Self::Check { draft, .. } => Some(*draft),
            _ => None,
        }
    }

    pub(super) fn waits(&self, seq: u64) -> bool {
        match self {
            Self::Check { busy, .. } | Self::Remove { busy, .. } => *busy == Some(seq),
            _ => false,
        }
    }

    /// Whether the dialog still has something to say under `recovery`.
    pub(super) fn stays(&self, recovery: &E2eeRecovery) -> bool {
        let unavailable = matches!(recovery, E2eeRecovery::Unavailable);
        match self {
            Self::Warn { .. } | Self::Show { .. } => !unavailable,
            Self::Check { busy, .. } => busy.is_some() || !unavailable,
            Self::Making { .. } | Self::Failed(_) | Self::Sent => true,
            Self::Remove { id, busy, .. } => busy.is_some() || key_of(recovery) == Some(id),
        }
    }
}

#[cfg(any(test, feature = "stories"))]
impl E2eeScreens {
    /// A new key on screen, as a story shows it: made-up groups, no draft in core.
    pub(in crate::settings) fn show_key(&mut self, replaces: bool, cx: &mut Context<Self>) {
        self.next += 1;
        let seq = self.next;
        self.own = Some(Own::Recovery(Stage::Making { seq }));
        let key = MadeKey {
            draft: 1,
            key: Secret("ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789".to_owned().into()),
            replaces,
        };
        self.made(seq, Ok(key), cx);
    }

    /// The step after it, with what core last answered.
    pub(in crate::settings) fn show_key_check(
        &mut self,
        answer: Option<E2eeAnswer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_key(false, cx);
        self.check_key(window, cx);
        if let Some(answer) = answer {
            self.confirmed(answer, true, cx);
        }
    }

    pub(in crate::settings) fn show_no_key(&mut self, answer: Option<E2eeAnswer>) {
        let stage = match answer {
            Some(answer) => Stage::Failed(words::answer_line(answer).unwrap_or(words::FAILED)),
            None => Stage::Making { seq: 0 },
        };
        self.own = Some(Own::Recovery(stage));
    }
}

/// The recovery key on my list.
pub(in crate::settings) fn key_of(recovery: &E2eeRecovery) -> Option<&str> {
    match recovery {
        E2eeRecovery::Saving { id } | E2eeRecovery::On { id, .. } => Some(id),
        _ => None,
    }
}

impl E2eeScreens {
    fn older_first(&self) -> bool {
        self.view.older == Some(E2eeOlder::NeedsRecoveryKey)
    }

    fn open_stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.close_own(cx);
        self.own = Some(Own::Recovery(stage));
        cx.notify();
    }

    /// "Make a recovery key", or a new one.
    pub(in crate::settings) fn make_key(&mut self, cx: &mut Context<Self>) {
        let replaces = key_of(&self.view.recovery).is_some();
        let older_first = self.older_first();
        if replaces || older_first {
            self.open_stage(
                Stage::Warn {
                    replaces,
                    older_first,
                },
                cx,
            );
        } else {
            self.request_key(cx);
        }
    }

    fn request_key(&mut self, cx: &mut Context<Self>) {
        self.next += 1;
        let seq = self.next;
        self.open_stage(Stage::Making { seq }, cx);
        cx.emit(E2eeUiEvent::MakeKey { seq });
    }

    /// What `Core::e2ee_recovery_make` gave for [`E2eeUiEvent::MakeKey`] `seq`.
    pub fn made(&mut self, seq: u64, made: Result<MadeKey, E2eeAnswer>, cx: &mut Context<Self>) {
        let waits = matches!(
            self.own,
            Some(Own::Recovery(Stage::Making { seq: asked })) if asked == seq
        );
        match made {
            Ok(MadeKey {
                draft,
                key,
                replaces,
            }) => {
                if waits {
                    self.own = Some(Own::Recovery(Stage::Show {
                        draft,
                        key,
                        replaces,
                    }));
                } else {
                    // Its dialog was closed: nobody will see it, so it is dropped in core too.
                    self.cancel_draft(draft, false, cx);
                }
            }
            Err(answer) => {
                let said = words::answer_line(answer).unwrap_or(words::FAILED);
                if waits {
                    self.own = Some(Own::Recovery(Stage::Failed(said)));
                } else {
                    self.say(said, true, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_draft(&mut self, draft: u64, warn: bool, cx: &mut Context<Self>) {
        self.tap(
            Pending::RecoveryCancel { warn },
            E2eeTap::RecoveryCancel { draft },
            cx,
        );
    }

    fn copy_key(&mut self, cx: &mut Context<Self>) {
        let Some(Own::Recovery(Stage::Show { key, .. })) = &self.own else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(key.0.to_string()));
        self.say(words::RECOVERY_COPIED, false, cx);
    }

    /// "I wrote it down": the key goes off the screen, and its last two groups are asked for.
    fn check_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.own, Some(Own::Recovery(Stage::Show { .. }))) {
            return;
        }
        let input = text_state(window, cx, false);
        let subscriptions =
            submit_on_enter(std::slice::from_ref(&input), window, cx, |this, _, cx| {
                this.confirm_key(cx)
            });
        if let Some(Own::Recovery(Stage::Show {
            draft,
            key,
            replaces,
        })) = self.own.take()
        {
            self.own = Some(Own::Recovery(Stage::Check {
                draft,
                key,
                replaces,
                input,
                line: None,
                busy: None,
                _subscriptions: subscriptions,
            }));
        }
        cx.notify();
    }

    fn back_to_key(&mut self, cx: &mut Context<Self>) {
        if let Some(Own::Recovery(Stage::Check { busy: None, .. })) = &self.own
            && let Some(Own::Recovery(Stage::Check {
                draft,
                key,
                replaces,
                ..
            })) = self.own.take()
        {
            self.own = Some(Own::Recovery(Stage::Show {
                draft,
                key,
                replaces,
            }));
            cx.notify();
        }
    }

    fn confirm_key(&mut self, cx: &mut Context<Self>) {
        let seq = self.next + 1;
        let Some(Own::Recovery(Stage::Check {
            draft,
            input,
            line,
            busy,
            ..
        })) = &mut self.own
        else {
            return;
        };
        let typed = Zeroizing::new(input.read(cx).value().to_string());
        if busy.is_some() || typed.trim().is_empty() {
            return;
        }
        let draft = *draft;
        *line = None;
        *busy = Some(seq);
        let tap = E2eeTap::RecoveryConfirm {
            draft,
            typed: Secret(typed),
        };
        self.tap(Pending::RecoveryConfirm, tap, cx);
    }

    pub(super) fn confirmed(&mut self, answer: E2eeAnswer, waited: bool, cx: &mut Context<Self>) {
        use E2eeAnswer as A;
        if !waited {
            // Closed while it ran, and the draft canceled with it: only news is said. The key
            // may be on all the same.
            match answer {
                A::Stale | A::Mismatch => {}
                A::Taken | A::Underway => self.say(words::RECOVERY_SENT, true, cx),
                _ => self.say_answer(answer, cx),
            }
            return;
        }
        match answer {
            A::Taken => self.own = None,
            A::Underway => self.own = Some(Own::Recovery(Stage::Sent)),
            A::Stale => {
                self.own = None;
                self.say_answer(answer, cx);
                self.say(words::RECOVERY_NOT_TURNED_ON, true, cx);
            }
            _ => {
                if let Some(Own::Recovery(Stage::Check { line, busy, .. })) = &mut self.own {
                    *line = words::answer_line(answer);
                    *busy = None;
                }
                // The view came ahead of the answer.
                self.follow_view(cx);
                if self.own.is_none() {
                    self.say_answer(answer, cx);
                }
            }
        }
    }

    /// "Remove recovery key": asked first.
    pub(in crate::settings) fn ask_remove_key(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = key_of(&self.view.recovery).map(str::to_owned) {
            self.open_stage(
                Stage::Remove {
                    id,
                    line: None,
                    busy: None,
                },
                cx,
            );
        }
    }

    fn remove_key(&mut self, cx: &mut Context<Self>) {
        let seq = self.next + 1;
        let Some(Own::Recovery(Stage::Remove { id, line, busy })) = &mut self.own else {
            return;
        };
        if busy.is_some() {
            return;
        }
        let id = id.clone();
        *line = None;
        *busy = Some(seq);
        self.tap(Pending::RecoveryRemove, E2eeTap::RecoveryRemove { id }, cx);
    }

    /// "Later" on the offer of a recovery key.
    pub(in crate::settings) fn recovery_later(&mut self, cx: &mut Context<Self>) {
        if !(self.pending.values()).any(|p| matches!(p, Pending::RecoveryLater)) {
            self.tap(Pending::RecoveryLater, E2eeTap::RecoveryLater, cx);
        }
    }

    /// A dialog that shows or checks the key: a stray press beside it must not lose the key.
    fn key_dialog(&self, id: &'static str, title: &str, cx: &mut Context<Self>) -> Dialog {
        let close = cx.weak_entity();
        let dialog = Dialog::new(id, title.to_owned())
            .size(DialogSize::Md)
            .on_request_close(move |reason, _, cx| {
                if reason != DialogCloseReason::Scrim {
                    close.update(cx, |this, cx| this.close_dialogs(cx)).ok();
                }
            });
        self.named(dialog)
    }

    pub(super) fn recovery_dialog(
        &self,
        stage: &Stage,
        guard: Option<&Guard>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let column = || div().w_full().flex().flex_col().gap(spacing(1.5));
        let body_text = |words: &'static str| text(Variant::Body2, words).text_color(sem.role.text);
        let warning = |id, words: &'static str| line(id, Severity::Warning, words).announce(false);
        match stage {
            Stage::Warn {
                replaces,
                older_first,
            } => {
                let make = if *replaces {
                    words::RECOVERY_MAKE_NEW
                } else {
                    words::RECOVERY_MAKE
                };
                let body = column()
                    .children(replaces.then(|| warning("e2ee-warning", words::RECOVERY_REPLACES)))
                    .children(
                        older_first
                            .then(|| warning("e2ee-older-first", words::RECOVERY_OLDER_FIRST)),
                    );
                let go = Button::new("e2ee-key-make", make)
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| this.request_key(cx)));
                self.dialog("e2ee-key-warn", make, cx)
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(go)
                    .into_any_element()
            }
            Stage::Making { .. } => {
                let body = column().child(
                    div()
                        .id("e2ee-making")
                        .test_support()
                        .role(Role::ProgressIndicator)
                        .aria_label(words::CHECKING)
                        .child(Skeleton::text("e2ee-making-lines", 3)),
                );
                self.dialog("e2ee-key-making", words::RECOVERY_KEY, cx)
                    .size(DialogSize::Md)
                    .body(body)
                    .action(self.cancel(cx, false))
                    .into_any_element()
            }
            Stage::Failed(said) => self
                .dialog("e2ee-key-failed", words::RECOVERY_KEY, cx)
                .body(column().child(line("e2ee-line", Severity::Danger, said)))
                .action(self.cancel(cx, false))
                .into_any_element(),
            Stage::Show { key, replaces, .. } => {
                let body = column()
                    .child(body_text(words::RECOVERY_WRITE_DOWN))
                    .child(key_block(key, cx))
                    .children(replaces.then(|| warning("e2ee-warning", words::RECOVERY_REPLACES)))
                    .child(
                        text(Variant::Body2, words::RECOVERY_HOUSE_KEY)
                            .text_color(sem.role.text_secondary),
                    );
                let copy = Button::new("e2ee-key-copy", words::COPY)
                    .soft()
                    .on_click(cx.listener(|this, _, _, cx| this.copy_key(cx)));
                let wrote = Button::new("e2ee-key-wrote", words::RECOVERY_WROTE_IT)
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.check_key(window, cx)));
                self.key_dialog("e2ee-key-show", words::RECOVERY_KEY, cx)
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(copy)
                    .action(wrote)
                    .into_any_element()
            }
            Stage::Check {
                input,
                line: said,
                busy,
                ..
            } => {
                let busy = busy.is_some();
                let body = column()
                    .child(
                        TextField::new("e2ee-key-groups", input, words::RECOVERY_CHECK)
                            .disabled(busy),
                    )
                    .children(said.map(|said| line("e2ee-line", Severity::Danger, said)));
                let back = Button::new("e2ee-key-back", words::BACK)
                    .soft()
                    .unavailable(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.back_to_key(cx)));
                let done = Button::new("e2ee-key-confirm", words::DONE)
                    .primary()
                    .loading(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_key(cx)));
                self.key_dialog("e2ee-key-check", words::RECOVERY_KEY, cx)
                    .focus_body()
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(back)
                    .action(done)
                    .into_any_element()
            }
            Stage::Sent => self
                .dialog("e2ee-key-sent", words::RECOVERY_KEY, cx)
                .body(column().child(warning("e2ee-warning", words::RECOVERY_SENT)))
                .action(
                    Button::new("e2ee-done", words::DONE)
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.close_dialogs(cx))),
                )
                .into_any_element(),
            Stage::Remove {
                line: said, busy, ..
            } => {
                let busy = busy.is_some();
                let body = column()
                    .child(warning("e2ee-warning", words::RECOVERY_REMOVE_ASK))
                    .children(
                        self.older_first()
                            .then(|| warning("e2ee-older-first", words::RECOVERY_OLDER_FIRST)),
                    )
                    .children(said.map(|said| line("e2ee-line", Severity::Danger, said)));
                let go = Button::new("e2ee-key-remove", words::REMOVE_RECOVERY_KEY)
                    .danger()
                    .loading(busy);
                let go = match guard {
                    Some(guard) => self.guarded(go, guard, cx, |this, cx| this.remove_key(cx)),
                    None => go,
                };
                self.dialog("e2ee-key-removal", words::REMOVE_RECOVERY_KEY, cx)
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(go)
                    .into_any_element()
            }
        }
    }
}

/// The key, large, its groups four to a line and two on a narrow window. A screen reader reads it
/// when it is focused, and nothing announces it.
fn key_block(key: &Secret, cx: &App) -> AnyElement {
    let sem = cx.sem();
    let groups: Vec<&str> = key.0.split('-').collect();
    div()
        .id("e2ee-key-shown")
        .test_support()
        .tab_index(0)
        .role(Role::Group)
        .aria_label(SharedString::from(key.0.to_string()))
        .w_full()
        .flex()
        .flex_col()
        .gap(spacing(1.))
        .p(spacing(2.))
        .bg(sem.role.ground)
        .rounded(spacing(1.))
        .children(groups.chunks(4).map(|four| {
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(spacing(1.))
                .children(four.chunks(2).map(|two| {
                    div()
                        .flex()
                        .gap(spacing(1.))
                        .children(two.iter().map(|group| {
                            div().w(spacing(9.)).flex().justify_center().child(
                                text(Variant::H6, (*group).to_owned()).text_color(sem.role.text),
                            )
                        }))
                }))
        }))
        .into_any_element()
}
