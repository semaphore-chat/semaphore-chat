//! The custom link, at the top of the Invites tab (the web's `CustomLinkCard.tsx`): the
//! community's readable invite link with how many joined through it and, for someone who may edit
//! it, setting, changing and turning it off. A new dialog per opening.

use super::common::phone;
use super::invites::{InvitesEvent, InvitesTab};
use super::rules::{Outcome, Pending, act, failure, invite_url, running};
use crate::kit::{
    Alert, Button, Card, Dialog, Severity, Skeleton, TextField, Variant, spacing, submit_on_enter,
    text, text_state,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::custom_links::{
    custom_link_card_note, custom_link_change_warning, custom_link_joined, custom_link_problem,
    custom_link_problem_text, custom_link_turn_off_text,
};
use semaphore_core::model::{AdminAction, AdminActionKind, LoadState, RegistrationMode};
use semaphore_core::wording;
use semaphore_design::LoungeIcon;

/// What the server answers when the name is someone else's or reserved.
const TAKEN_CODE: &str = "CUSTOM_LINK_TAKEN";

/// The custom link's own state on the Invites tab.
pub(super) struct LinkState {
    name: Entity<InputState>,
    pub(super) mode: RegistrationMode,
    pub(super) has_provider: bool,
    pub(super) editing: Option<Editing>,
    turning_off: Option<TurningOff>,
    /// The link last copied: its button says so while it's still the link.
    copied: Option<String>,
    _subscriptions: Vec<Subscription>,
}

/// The set-or-change dialog.
pub(super) struct Editing {
    /// The name as it was when the dialog opened ("" for none): its words don't move if the
    /// link changes meanwhile.
    opened_with: String,
    /// "Save link" was pressed: the field's own problem shows from then on.
    pressed: bool,
    taken: bool,
    failed: bool,
    sent: Option<Pending>,
}

struct TurningOff {
    name: String,
    failed: bool,
    sent: Option<Pending>,
}

fn set_action() -> AdminAction {
    act(AdminActionKind::SetCustomLink, None)
}

fn remove_action() -> AdminAction {
    act(AdminActionKind::RemoveCustomLink, None)
}

impl LinkState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<InvitesTab>) -> Self {
        let name = text_state(window, cx, false);
        let mut subscriptions = vec![cx.subscribe_in(&name, window, InvitesTab::on_link_name)];
        subscriptions.extend(submit_on_enter(
            std::slice::from_ref(&name),
            window,
            cx,
            |tab: &mut InvitesTab, _, cx| tab.save_link(cx),
        ));
        Self {
            name,
            mode: RegistrationMode::InviteOnly,
            has_provider: false,
            editing: None,
            turning_off: None,
            copied: None,
            _subscriptions: subscriptions,
        }
    }
}

impl InvitesTab {
    /// What the server last said about itself, for the card's note.
    pub fn set_server(
        &mut self,
        mode: RegistrationMode,
        has_provider: bool,
        cx: &mut Context<Self>,
    ) {
        self.link.mode = mode;
        self.link.has_provider = has_provider;
        cx.notify();
    }

    /// Set, change and turn off: `UPDATE_COMMUNITY` and `CREATE_INVITE`.
    fn may_edit_link(&self) -> bool {
        self.caps.update_community && self.caps.create_invite
    }

    /// A permission lost while a dialog is open closes it.
    pub(super) fn link_caps_changed(&mut self) {
        if !self.may_edit_link() {
            self.link.editing = None;
            self.link.turning_off = None;
        }
    }

    /// The dialogs' own changes, as core shows them now.
    pub(super) fn observe_link(&mut self, cx: &mut Context<Self>) {
        let op = &self.view.op;
        let outcome = self
            .link
            .editing
            .as_mut()
            .and_then(|editing| editing.sent.as_mut())
            .map(|sent| sent.observe(op));
        match outcome {
            Some(Outcome::Succeeded) => {
                self.link.editing = None;
                cx.emit(InvitesEvent::LinkSaved);
            }
            Some(Outcome::Failed) => {
                let taken = failure(op, &set_action()).is_some_and(|e| e.code == TAKEN_CODE);
                if let Some(editing) = self.link.editing.as_mut() {
                    editing.sent = None;
                    editing.taken = taken;
                    editing.failed = !taken;
                }
            }
            Some(Outcome::Waiting) | None => {}
        }
        let outcome = self
            .link
            .turning_off
            .as_mut()
            .and_then(|turning| turning.sent.as_mut())
            .map(|sent| sent.observe(&self.view.op));
        match outcome {
            Some(Outcome::Succeeded) => {
                self.link.turning_off = None;
                cx.emit(InvitesEvent::LinkTurnedOff);
            }
            Some(Outcome::Failed) => {
                if let Some(turning) = self.link.turning_off.as_mut() {
                    turning.sent = None;
                    turning.failed = true;
                }
            }
            Some(Outcome::Waiting) | None => {}
        }
    }

    pub(crate) fn open_link_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_edit_link() {
            return;
        }
        let current = self.view.custom.name.clone().unwrap_or_default();
        self.link.editing = Some(Editing {
            opened_with: current.clone(),
            pressed: false,
            taken: false,
            failed: false,
            sent: None,
        });
        self.link
            .name
            .update(cx, |field, cx| field.set_value(current, window, cx));
        cx.notify();
    }

    /// Typing into the open dialog, for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn type_link_name(
        &mut self,
        typed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = typed.to_owned();
        self.link
            .name
            .update(cx, |field, cx| field.set_value(typed, window, cx));
        cx.notify();
    }

    /// The turn-off question, naming the link as it is now.
    pub(crate) fn ask_turn_off(&mut self, name: &str, cx: &mut Context<Self>) {
        self.link.turning_off = Some(TurningOff {
            name: name.to_owned(),
            failed: false,
            sent: None,
        });
        cx.notify();
    }

    #[cfg(feature = "stories")]
    pub(crate) fn fail_turn_off(&mut self, cx: &mut Context<Self>) {
        if let Some(turning) = self.link.turning_off.as_mut() {
            turning.failed = true;
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn link_name(&self, cx: &App) -> (String, usize) {
        let field = self.link.name.read(cx);
        (field.value().to_string(), field.cursor())
    }

    /// Capitals turn into lower case as they're typed, without moving the cursor.
    fn on_link_name(
        &mut self,
        field: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let (value, cursor) = {
            let field = field.read(cx);
            (field.value().to_string(), field.cursor())
        };
        let lower = value.to_lowercase();
        if lower != value {
            let cursor = value
                .get(..cursor)
                .map_or(lower.len(), |before| before.to_lowercase().len());
            field.update(cx, |field, cx| {
                field.set_value(lower, window, cx);
                field.set_selected_range(cursor..cursor, cx);
            });
        }
        if let Some(editing) = self.link.editing.as_mut() {
            editing.taken = false;
            editing.failed = false;
        }
        cx.notify();
    }

    fn typed_name(&self, cx: &App) -> String {
        self.link.name.read(cx).value().trim().to_owned()
    }

    pub(crate) fn save_link(&mut self, cx: &mut Context<Self>) {
        let name = self.typed_name(cx);
        let saving = running(&self.view.op, &set_action());
        let may_edit = self.may_edit_link();
        let Some(editing) = self.link.editing.as_mut() else {
            return;
        };
        if !may_edit || saving || editing.sent.is_some() || name == editing.opened_with {
            return;
        }
        editing.pressed = true;
        editing.failed = false;
        if custom_link_problem(&name).is_none() {
            editing.sent = Some(Pending::new(set_action(), &self.view.op));
            cx.emit(InvitesEvent::SetLink { name });
        }
        cx.notify();
    }

    fn turn_off_link(&mut self, cx: &mut Context<Self>) {
        let may_edit = self.may_edit_link();
        let Some(turning) = self.link.turning_off.as_mut() else {
            return;
        };
        if !may_edit || turning.sent.is_some() {
            return;
        }
        turning.failed = false;
        turning.sent = Some(Pending::new(remove_action(), &self.view.op));
        cx.emit(InvitesEvent::RemoveLink);
        cx.notify();
    }

    fn copy_link(&mut self, url: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
        // The write says nothing when it fails: read it back.
        let copied = cx.read_from_clipboard().and_then(|item| item.text()) == Some(url.clone());
        if copied {
            self.link.copied = Some(url);
        } else {
            self.link.copied = None;
            cx.emit(InvitesEvent::LinkCopyFailed);
        }
        cx.notify();
    }

    /// The card above the invite list; `None` when there is nothing for this user in it.
    pub(super) fn link_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.caps.create_invite {
            return None;
        }
        let sem = cx.sem().clone();
        let custom = &self.view.custom;
        match custom.state {
            LoadState::Loading if custom.name.is_none() => {
                return Some(
                    div()
                        .id("custom-link-loading")
                        .test_support()
                        .role(Role::ProgressIndicator)
                        .aria_label(wording::CUSTOM_LINK_LOADING)
                        .w_full()
                        .child(Skeleton::text("custom-link-skeleton", 1).width(relative(0.5)))
                        .into_any_element(),
                );
            }
            LoadState::Failed { .. } if custom.name.is_none() => {
                let tab = cx.weak_entity();
                return Some(
                    div()
                        .id("custom-link-failed")
                        .test_support()
                        .w_full()
                        .child(
                            Alert::new(
                                "custom-link-failed-alert",
                                Severity::Danger,
                                wording::CUSTOM_LINK_LOAD_FAILED,
                            )
                            .action("Try again", move |_, cx| {
                                tab.update(cx, |_, cx| cx.emit(InvitesEvent::Retry)).ok();
                            }),
                        )
                        .into_any_element(),
                );
            }
            _ => {}
        }
        let may_edit = self.may_edit_link();
        if !custom.supported || (custom.name.is_none() && !may_edit) {
            return None;
        }
        let mut card = Card::new("custom-link").child(
            text(Variant::Subtitle2, wording::CUSTOM_LINK_TITLE)
                .id("custom-link-title")
                .role(Role::Heading)
                .text_color(sem.role.text),
        );
        let url = custom
            .name
            .as_deref()
            .map(|name| invite_url(&self.link_base, name));
        if let Some(url) = url.clone() {
            let joined = custom_link_joined(custom.uses);
            card = card.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(spacing(0.5))
                    .child(
                        div()
                            .id("custom-link-url")
                            .test_support()
                            .role(Role::Label)
                            .aria_label(url.clone())
                            .w_full()
                            .child(text(Variant::Body1, url).text_color(sem.role.text)),
                    )
                    .child(
                        div()
                            .id("custom-link-count")
                            .test_support()
                            .role(Role::Label)
                            .aria_label(joined.clone())
                            .child(
                                text(Variant::Caption, joined).text_color(sem.role.text_secondary),
                            ),
                    ),
            );
        }
        let note = custom_link_card_note(
            custom.allows_sign_up,
            self.link.mode,
            self.link.has_provider,
        );
        card = card.child(
            div()
                .id("custom-link-note")
                .test_support()
                .role(Role::Note)
                .aria_label(note.clone())
                .w_full()
                .child(text(Variant::Body2, note).text_color(sem.role.text_secondary)),
        );
        let buttons = div().flex().flex_wrap().gap(spacing(1.));
        let buttons = match url {
            None => buttons.child(
                Button::new("custom-link-set", wording::CUSTOM_LINK_SET)
                    .soft()
                    .on_click(cx.listener(|tab, _, window, cx| tab.open_link_dialog(window, cx))),
            ),
            Some(url) => {
                let copied = self.link.copied.as_deref() == Some(url.as_str());
                let name = custom.name.clone().unwrap_or_default();
                buttons
                    .child(
                        Button::new(
                            "custom-link-copy",
                            if copied {
                                "Copied!"
                            } else {
                                wording::CUSTOM_LINK_COPY
                            },
                        )
                        .soft()
                        .start_icon(if copied {
                            LoungeIcon::Check
                        } else {
                            LoungeIcon::Copy
                        })
                        .on_click(cx.listener(move |tab, _, _, cx| tab.copy_link(url.clone(), cx))),
                    )
                    .when(may_edit, |buttons| {
                        buttons
                            .child(
                                Button::new("custom-link-change", "Change")
                                    .ghost()
                                    .on_click(cx.listener(|tab, _, window, cx| {
                                        tab.open_link_dialog(window, cx)
                                    })),
                            )
                            .child(Button::new("custom-link-off", "Turn off").ghost().on_click(
                                cx.listener(move |tab, _, _, cx| tab.ask_turn_off(&name, cx)),
                            ))
                    })
            }
        };
        Some(card.child(buttons).into_any_element())
    }

    /// The open dialog, if one is.
    pub(super) fn link_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<Dialog> {
        if let Some(editing) = &self.link.editing {
            return Some(self.name_dialog(editing, window, cx));
        }
        self.link
            .turning_off
            .as_ref()
            .map(|turning| self.turn_off_dialog(turning, cx))
    }

    fn name_dialog(&self, editing: &Editing, window: &Window, cx: &mut Context<Self>) -> Dialog {
        let sem = cx.sem().clone();
        let saving = editing.sent.is_some();
        let name = self.typed_name(cx);
        let error = if editing.taken {
            Some(wording::CUSTOM_LINK_TAKEN.to_owned())
        } else {
            custom_link_problem(&name)
                .filter(|_| editing.pressed)
                .map(custom_link_problem_text)
        };
        let title = if editing.opened_with.is_empty() {
            wording::CUSTOM_LINK_SET
        } else {
            wording::CUSTOM_LINK_CHANGE_TITLE
        };
        let preview = invite_url(
            &self.link_base,
            if name.is_empty() {
                wording::CUSTOM_LINK_EXAMPLE
            } else {
                &name
            },
        );
        let field = TextField::new(
            "custom-link-name",
            &self.link.name,
            wording::CUSTOM_LINK_FIELD,
        )
        .placeholder(wording::CUSTOM_LINK_EXAMPLE)
        .error(error.is_some())
        .helper(error.unwrap_or_else(|| wording::CUSTOM_LINK_HELPER.to_owned()));
        let body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .child(field)
            .child(
                div()
                    .id("custom-link-preview")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(preview.clone())
                    .w_full()
                    .child(text(Variant::Body2, preview).text_color(sem.role.text_secondary)),
            )
            .children((!editing.opened_with.is_empty()).then(|| {
                Alert::new(
                    "custom-link-warning",
                    Severity::Warning,
                    custom_link_change_warning(&editing.opened_with),
                )
                .announce(false)
            }))
            .children(editing.failed.then(|| {
                Alert::new(
                    "custom-link-save-failed",
                    Severity::Danger,
                    wording::CUSTOM_LINK_SAVE_FAILED,
                )
            }));
        let cancel = cx.weak_entity();
        let submit = cx.weak_entity();
        let close_editing = move |_: &mut Window, cx: &mut App| {
            cancel
                .update(cx, |tab, cx| {
                    if tab.link.editing.as_ref().is_some_and(|e| e.sent.is_none()) {
                        tab.link.editing = None;
                        cx.notify();
                    }
                })
                .ok();
        };
        let close_again = close_editing.clone();
        let dialog = Dialog::new("custom-link-dialog", title)
            .body(body)
            .focus_body()
            .action(
                Button::new("custom-link-cancel", "Cancel")
                    .ghost()
                    .disabled(saving)
                    .on_click(move |_, window, cx| close_editing(window, cx)),
            )
            .action(
                Button::new("custom-link-save", wording::CUSTOM_LINK_SAVE)
                    .primary()
                    .loading(saving)
                    .disabled(name == editing.opened_with)
                    .on_click(move |_, _, cx| {
                        submit.update(cx, |tab, cx| tab.save_link(cx)).ok();
                    }),
            )
            .on_close(close_again);
        if phone(window) {
            dialog
        } else {
            dialog.width(480.)
        }
    }

    fn turn_off_dialog(&self, turning: &TurningOff, cx: &mut Context<Self>) -> Dialog {
        let busy = turning.sent.is_some();
        let cancel = cx.weak_entity();
        let confirm = cx.weak_entity();
        let close_turning = move |_: &mut Window, cx: &mut App| {
            cancel
                .update(cx, |tab, cx| {
                    if tab
                        .link
                        .turning_off
                        .as_ref()
                        .is_some_and(|t| t.sent.is_none())
                    {
                        tab.link.turning_off = None;
                        cx.notify();
                    }
                })
                .ok();
        };
        let close_again = close_turning.clone();
        let mut dialog = Dialog::new(
            "custom-link-off-dialog",
            wording::CUSTOM_LINK_TURN_OFF_TITLE,
        )
        .description(custom_link_turn_off_text(&turning.name));
        if turning.failed {
            dialog = dialog.body(Alert::new(
                "custom-link-off-failed",
                Severity::Danger,
                wording::CUSTOM_LINK_TURN_OFF_FAILED,
            ));
        }
        dialog
            .action(
                Button::new("custom-link-off-cancel", "Cancel")
                    .ghost()
                    .disabled(busy)
                    .on_click(move |_, window, cx| close_turning(window, cx)),
            )
            .action(
                Button::new("custom-link-off-confirm", wording::CUSTOM_LINK_TURN_OFF)
                    .danger()
                    .loading(busy)
                    .on_click(move |_, _, cx| {
                        confirm.update(cx, |tab, cx| tab.turn_off_link(cx)).ok();
                    }),
            )
            .on_close(close_again)
    }
}
