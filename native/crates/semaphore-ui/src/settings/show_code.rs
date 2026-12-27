//! "Sign in on your phone" on the sessions tab, after the web's `Settings/ShowCode.tsx`: the row
//! and its dialog. The steps, titles and bodies are `Core::show_code`; this lays them out, holds
//! the password field, and keeps the approve button from a press in its first second.

use super::{SessionsEvent, SessionsSettings};
use crate::kit::{
    Alert, Button, Dialog, DialogCloseReason, ListRow, PasswordField, Politeness, QrCode, Severity,
    Skeleton, Variant, announce, spacing, submit_on_enter, text, text_state,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{Private, ShowCodeStep, ShowCodeView};
use semaphore_core::wording::{
    CONTINUE_IN_BROWSER, COPY_CODE, SEE_DEVICES, SHOW_CODE, SHOW_CODE_LIFE, SHOW_CODE_REFUSE,
    SHOW_CODE_ROW_HINT, SHOW_CODE_TITLE, SHOW_CODE_TYPE_INSTEAD, SHOW_NEW_CODE,
};
use std::mem::{Discriminant, discriminant};
use std::time::Duration;

/// How long the approve button ignores presses once it is on screen.
pub(super) const APPROVE_GUARD: Duration = Duration::from_secs(1);

/// What the row and the dialog ask the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowCodeEvent {
    /// "Show code", "Show a new code" and trying again: `Core::open_show_code`.
    Open,
    /// The password entered: `Core::prove_with_password`.
    Prove(Private),
    /// "Sign in this phone": `Core::approve_show_code`.
    Approve,
    /// "Cancel", "Don't sign in", Escape, leaving: `Core::close_show_code`.
    Close,
    /// The letters went to the clipboard.
    Copied,
    /// "See your devices": close, and read the list again.
    SeeDevices,
    /// The window is on screen, or isn't: `Core::set_show_code_shown`.
    Shown(bool),
}

/// The dialog's own state: what `Core` doesn't keep.
pub(super) struct ShowCodeUi {
    view: ShowCodeView,
    /// The server offers it: the row is there.
    offered: bool,
    /// The step (and whether a password is being checked) that `sync` last acted on.
    seen: Option<(Discriminant<ShowCodeStep>, bool)>,
    password: Option<Entity<InputState>>,
    /// The approve button takes presses.
    ready: bool,
    arming: Option<Task<()>>,
    /// A story shows the button one way, whatever the clock says.
    #[cfg(feature = "stories")]
    held: Option<bool>,
    /// The first action's focus: "Don't sign in" when a phone has read the code.
    first: FocusHandle,
    /// The window is on screen.
    shown: bool,
    watching: Option<Subscription>,
    field_events: Vec<Subscription>,
}

impl ShowCodeUi {
    pub(super) fn new(cx: &mut Context<SessionsSettings>) -> Self {
        Self {
            view: ShowCodeView::default(),
            offered: false,
            seen: None,
            password: None,
            ready: false,
            arming: None,
            #[cfg(feature = "stories")]
            held: None,
            first: cx.focus_handle(),
            shown: true,
            watching: None,
            field_events: Vec::new(),
        }
    }
}

/// The digits one by one, as a screen reader should say them.
fn spoken_digits(digits: &str) -> String {
    let each: Vec<String> = digits
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(String::from)
        .collect();
    each.join(" ")
}

/// The body of a scanned code as its two parts: what the device asks, and the warning.
fn asks_and_warning(body: &str) -> (&str, &str) {
    body.rsplit_once('\n').unwrap_or((body, ""))
}

/// What a step that appears in an open dialog says aloud. Never the code or its letters.
fn announcement(view: &ShowCodeView) -> Option<String> {
    match &view.step {
        ShowCodeStep::Scanned { digits, .. } => {
            let (asks, _) = asks_and_warning(&view.body);
            let said = [view.title.as_str(), asks, &spoken_digits(digits.text())]
                .join(" ")
                .trim_end()
                .to_owned();
            Some(said)
        }
        ShowCodeStep::NoWayToProve => Some(view.body.clone()),
        ShowCodeStep::Done | ShowCodeStep::Expired | ShowCodeStep::CouldNotTell => {
            Some(view.title.clone())
        }
        _ => None,
    }
}

impl SessionsSettings {
    /// `Core::show_code`, read again on `ViewChanged { ShowCode }`, and whether the server offers
    /// it (`ServerInfo::device_link_sign_in`).
    pub fn set_show_code(&mut self, offered: bool, view: ShowCodeView, cx: &mut Context<Self>) {
        self.code.offered = offered;
        self.code.view = view;
        // Now, not at the next frame: the tab may not be drawn again, and the typed password
        // must not outlive the dialog.
        if self.code.view.step == ShowCodeStep::Closed {
            self.code.password = None;
            self.code.field_events.clear();
            self.code.seen = None;
        }
        cx.notify();
    }

    /// The approve button as a story shows it.
    #[cfg(feature = "stories")]
    pub(super) fn hold_approve(&mut self, ready: bool) {
        self.code.held = Some(ready);
    }

    fn emit_code(&mut self, event: ShowCodeEvent, cx: &mut Context<Self>) {
        cx.emit(SessionsEvent::Code(event));
    }

    /// Acts on a step that changed since the last frame: the password field, focus, the approve
    /// guard and what is read aloud. Runs from `render`, which has the window.
    pub(super) fn sync_show_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.code.watching.is_none() {
            self.code.shown = window.visibility() != WindowVisibility::Hidden;
            self.code.watching = Some(cx.observe_window_visibility(
                window,
                |this, visibility, _, cx| {
                    this.code.shown = visibility != WindowVisibility::Hidden;
                    let shown = this.code.shown;
                    this.emit_code(ShowCodeEvent::Shown(shown), cx);
                    this.arm_approve(cx);
                    cx.notify();
                },
            ));
        }
        let step = &self.code.view.step;
        let busy = matches!(step, ShowCodeStep::Prove { busy: true, .. });
        let now = (discriminant(step), busy);
        if self.code.seen == Some(now) {
            return;
        }
        let before = self.code.seen.replace(now);
        let step = step.clone();

        if !matches!(step, ShowCodeStep::Prove { .. }) {
            self.code.password = None;
            self.code.field_events.clear();
        } else if matches!(step, ShowCodeStep::Prove { password: true, .. })
            && self.code.password.is_none()
        {
            let field = text_state(window, cx, true);
            let mut events = submit_on_enter(
                std::slice::from_ref(&field),
                window,
                cx,
                |this: &mut Self, _, cx| this.submit_password(cx),
            );
            events.push(cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
            self.code.field_events = events;
            self.code.password = Some(field);
        }

        // The same step, checked again: a failed approval, or an answer that changed the words.
        if before.is_none_or(|(step_before, _)| step_before != now.0) {
            self.arm_approve(cx);
            if let Some(said) = announcement(&self.code.view) {
                window.defer(cx, move |window, cx| {
                    announce(said, Politeness::Polite, window, cx)
                });
            }
        }
        if !self.code.shown && step != ShowCodeStep::Closed {
            self.emit_code(ShowCodeEvent::Shown(false), cx);
        }

        // A stray Enter must refuse, never approve, wherever focus was when the phone scanned.
        // Also after a wrong password: the field was disabled while it was checked.
        if step != ShowCodeStep::Closed && !busy {
            match (&step, &self.code.password) {
                (ShowCodeStep::Prove { password: true, .. }, Some(field)) => {
                    let field = field.clone();
                    window.defer(cx, move |window, cx| {
                        field.update(cx, |field, cx| field.focus(window, cx));
                    });
                }
                (ShowCodeStep::Approving { .. }, _) => {}
                _ => {
                    let first = self.code.first.clone();
                    window.defer(cx, move |window, cx| window.focus(&first, cx));
                }
            }
        }
    }

    /// The approve button takes presses a second after it is on screen.
    fn arm_approve(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "stories")]
        if let Some(ready) = self.code.held {
            self.code.ready = ready;
            return;
        }
        self.code.ready = false;
        let on_screen =
            self.code.shown && matches!(self.code.view.step, ShowCodeStep::Scanned { .. });
        self.code.arming = on_screen.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(APPROVE_GUARD).await;
                this.update(cx, |this, cx| {
                    this.code.ready = true;
                    cx.notify();
                })
                .ok();
            })
        });
    }

    /// A press on the approve button. Checked again here: a press can land on a frame drawn
    /// before the second started again.
    fn press_approve(&mut self, cx: &mut Context<Self>) {
        let scanned = matches!(self.code.view.step, ShowCodeStep::Scanned { .. });
        if self.code.ready && self.code.shown && scanned {
            self.emit_code(ShowCodeEvent::Approve, cx);
        }
    }

    fn submit_password(&mut self, cx: &mut Context<Self>) {
        let Some(field) = &self.code.password else {
            return;
        };
        let password = field.read(cx).value().to_string();
        if password.is_empty() {
            return;
        }
        self.emit_code(ShowCodeEvent::Prove(Private::new(password)), cx);
    }

    /// The row above the devices; not there when the server doesn't offer the codes.
    pub(super) fn show_code_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.code.offered.then(|| {
            ListRow::new("show-code-row", SHOW_CODE_TITLE)
                .secondary(SHOW_CODE_ROW_HINT)
                .trailing(Button::new("show-code-open", SHOW_CODE).on_click(
                    cx.listener(|this, _, _, cx| this.emit_code(ShowCodeEvent::Open, cx)),
                ))
                .into_any_element()
        })
    }

    /// The dialog, while there is one.
    pub(super) fn show_code_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = &self.code.view;
        if view.step == ShowCodeStep::Closed {
            return None;
        }
        let sem = cx.sem().clone();
        let first = self.code.first.clone();
        let button = |this: &Context<Self>, id: &'static str, label: &str, event: ShowCodeEvent| {
            Button::new(id, label.to_owned()).on_click(this.listener(move |this, _, _, cx| {
                this.emit_code(event.clone(), cx);
            }))
        };
        let cancel = |this: &Context<Self>| {
            button(this, "show-code-cancel", "Cancel", ShowCodeEvent::Close)
                .ghost()
                .track_focus(&first)
        };
        let only = |this: &Context<Self>, label: &str| {
            button(this, "show-code-close", label, ShowCodeEvent::Close)
                .primary()
                .track_focus(&first)
        };
        let again = |this: &Context<Self>, label: &str| {
            button(this, "show-code-again", label, ShowCodeEvent::Open).primary()
        };
        // A long address or name has no spaces to wrap at.
        let line = |content: String| {
            text(Variant::Body2, content)
                .w_full()
                .min_w_0()
                .whitespace_normal()
        };
        let centred = |variant: Variant, content: String| {
            text(variant, content)
                .w_full()
                .text_center()
                .whitespace_normal()
        };
        let alert = |severity: Severity| {
            view.alert
                .as_ref()
                .map(|alert| Alert::new("show-code-alert", severity, alert.clone()))
        };
        let close = cx.weak_entity();
        let keep_on_scrim = matches!(
            view.step,
            ShowCodeStep::Waiting { .. }
                | ShowCodeStep::Scanned { .. }
                | ShowCodeStep::Approving { .. }
        );
        let mut dialog = Dialog::new("show-code-dialog", view.title.clone()).on_request_close(
            move |reason, _, cx| {
                // A stray press beside the box must not drop a code a phone is reading.
                if reason == DialogCloseReason::Scrim && keep_on_scrim {
                    return;
                }
                close
                    .update(cx, |this, cx| this.emit_code(ShowCodeEvent::Close, cx))
                    .ok();
            },
        );
        // A screen reader reads the step's words with the title.
        if !view.body.is_empty() {
            dialog = dialog.aria_note(view.body.clone());
        }
        let column = || div().flex().flex_col().gap(spacing(2.)).w_full().min_w_0();
        dialog = match &view.step {
            ShowCodeStep::Closed => dialog,
            ShowCodeStep::Checking => dialog
                .body(
                    div()
                        .id("show-code-checking")
                        .test_support()
                        .role(Role::ProgressIndicator)
                        .aria_label("Checking")
                        .child(Skeleton::text("show-code-skeleton", 2)),
                )
                .action(cancel(cx)),
            ShowCodeStep::CheckFailed => dialog
                .body(column().children(alert(Severity::Danger)))
                .action(cancel(cx))
                .action(again(cx, SHOW_CODE)),
            ShowCodeStep::Off | ShowCodeStep::NoWayToProve | ShowCodeStep::LocalAddress => dialog
                .body(line(view.body.clone()))
                .action(only(cx, "Close")),
            ShowCodeStep::Prove {
                password,
                browser_url,
                busy,
            } => {
                let busy = *busy;
                let field = self.code.password.as_ref().filter(|_| *password);
                let body = column()
                    .children(alert(Severity::Danger))
                    .child(line(view.body.clone()))
                    .children(field.map(|field| {
                        PasswordField::new("show-code-password", field, "Password").disabled(busy)
                    }))
                    .children(browser_url.clone().map(|url| {
                        // The web page's own version of this dialog, opened as
                        // "Change in browser" opens it.
                        div().flex().flex_col().child(
                            Button::new("show-code-browser", CONTINUE_IN_BROWSER)
                                .full_width()
                                .disabled(busy)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(SessionsEvent::ChangeSignIn { url: url.clone() })
                                })),
                        )
                    }));
                let dialog = dialog.focus_body().body(body).action(cancel(cx));
                match field {
                    Some(field) => dialog.action(
                        Button::new("show-code-prove", SHOW_CODE)
                            .primary()
                            .loading(busy)
                            .disabled(field.read(cx).value().is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.submit_password(cx))),
                    ),
                    None => dialog,
                }
            }
            ShowCodeStep::Waiting { code } => {
                let letters = code.letters.text().to_owned();
                let copy = cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(letters.clone()));
                    this.emit_code(ShowCodeEvent::Copied, cx);
                });
                let body = column()
                    .children(alert(Severity::Warning))
                    .child(line(view.body.clone()))
                    .child(
                        div().flex().justify_center().child(
                            QrCode::new("show-code-qr", code.qr_label.text().to_owned())
                                .content(code.qr_text.text().to_owned()),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .min_w_0()
                            .child(
                                centred(Variant::Body2, SHOW_CODE_TYPE_INSTEAD.to_owned())
                                    .text_color(sem.role.text_secondary),
                            )
                            .child(centred(Variant::Subtitle2, code.server.clone()))
                            .child(centred(Variant::H5, code.letters.text().to_owned()))
                            .child(
                                centred(Variant::Meta, SHOW_CODE_LIFE.to_owned())
                                    .text_color(sem.role.text_secondary),
                            ),
                    );
                dialog
                    .body(body)
                    .action(cancel(cx))
                    .action(Button::new("show-code-copy", COPY_CODE).on_click(copy))
            }
            ShowCodeStep::Scanned {
                digits, approve, ..
            }
            | ShowCodeStep::Approving {
                digits, approve, ..
            } => {
                let approving = matches!(view.step, ShowCodeStep::Approving { .. });
                let (asks, warning) = asks_and_warning(&view.body);
                let digits = digits.text();
                let body = column()
                    .children(alert(Severity::Warning))
                    .child(line(asks.to_owned()))
                    .children((!digits.is_empty()).then(|| centred(Variant::H5, digits.to_owned())))
                    .child(Alert::new(
                        "show-code-warning",
                        Severity::Warning,
                        warning.to_owned(),
                    ));
                let dialog = dialog.body(body).action(
                    button(
                        cx,
                        "show-code-refuse",
                        SHOW_CODE_REFUSE,
                        ShowCodeEvent::Close,
                    )
                    .ghost()
                    .track_focus(&first),
                );
                if digits.is_empty() {
                    dialog
                } else {
                    dialog.action(
                        Button::new("show-code-approve", approve.clone())
                            .on_click(cx.listener(|this, _, _, cx| this.press_approve(cx)))
                            .primary()
                            .loading(approving)
                            .unavailable(!approving && !self.code.ready),
                    )
                }
            }
            ShowCodeStep::Done => dialog
                .body(line(view.body.clone()))
                .action(only(cx, "Done")),
            ShowCodeStep::Expired => dialog
                .body(line(view.body.clone()))
                .action(cancel(cx))
                .action(again(cx, SHOW_NEW_CODE)),
            ShowCodeStep::CouldNotTell => dialog.body(line(view.body.clone())).action(
                button(
                    cx,
                    "show-code-devices",
                    SEE_DEVICES,
                    ShowCodeEvent::SeeDevices,
                )
                .primary()
                .track_focus(&first),
            ),
        };
        Some(dialog.into_any_element())
    }
}

#[cfg(feature = "stories")]
#[path = "show_code_stories.rs"]
pub(super) mod stories;
#[cfg(test)]
#[path = "show_code_tests.rs"]
mod tests;
