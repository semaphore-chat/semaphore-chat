//! What encrypted chats add to the sessions list, as the web's `SessionsSection.tsx`: the state of
//! this device and its ways out, and on each row its note and buttons. Nothing while they are off.

use super::e2ee::{E2eeScreens, RowEnd, key_of};
use super::{SessionsEvent, SessionsSettings};
use crate::kit::{
    Alert, Button, IconButton, IconButtonVariant, ListRow, Severity, Variant, spacing, text,
};
use crate::panel::common::design_icon;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeDevice, E2eeOlder, E2eePhase, E2eeRecovery, E2eeRecoveryOlder, E2eeRole, E2eeStopped,
    E2eeView, E2eeWayOut, SessionRow,
};
use semaphore_design::LoungeIcon;

/// Where the list stands scrolled, and which waiting device it was scrolled to.
pub(super) struct Rows {
    scroll: ScrollHandle,
    anchor: ScrollAnchor,
    shown: Option<String>,
}

impl Default for Rows {
    fn default() -> Self {
        let scroll = ScrollHandle::new();
        Self {
            anchor: ScrollAnchor::for_handle(scroll.clone()),
            scroll,
            shown: None,
        }
    }
}

impl Rows {
    pub(super) fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub(super) fn forget(&mut self) {
        self.shown = None;
    }
}

/// What core says about one row.
#[derive(Default)]
pub(super) struct RowState {
    /// The listed device of the session.
    pub device: Option<String>,
    pub reads: bool,
    pub waiting: Option<String>,
    pub running: bool,
    note: Option<String>,
    /// `Some(true)`: on their way. `Some(false)`: may be sent.
    older: Option<bool>,
}

fn older_of(device: &E2eeDevice, phase: E2eePhase) -> Option<bool> {
    if phase != E2eePhase::Listed {
        None
    } else if device.sending_older {
        Some(true)
    } else {
        device.can_send_older.then_some(false)
    }
}

fn apps(view: &E2eeView) -> impl Iterator<Item = &E2eeDevice> {
    view.devices
        .iter()
        .filter(|d| d.role == E2eeRole::App && !d.this_device)
}

/// A button's words, by the way out and where this device stands.
fn way_label(way: E2eeWayOut, view: &E2eeView) -> &'static str {
    match way {
        E2eeWayOut::UseRecoveryKey => words::RECOVERY_USE,
        E2eeWayOut::StartOver => match view.phase {
            E2eePhase::Stopped(E2eeStopped::StartedOver) => words::WASNT_ME,
            // The only way out of the wait, as the web words it.
            E2eePhase::Waiting if view.ways_out.len() == 1 => words::NO_DEVICES,
            _ => words::START_OVER,
        },
        E2eeWayOut::ThatWasMe => words::THAT_WAS_ME,
        E2eeWayOut::UseServerDevices => words::USE_SERVER_DEVICES,
        E2eeWayOut::SetUpAgain { .. } => words::SET_UP_AGAIN,
    }
}

fn way_id(way: E2eeWayOut) -> &'static str {
    match way {
        E2eeWayOut::UseRecoveryKey => "e2ee-way-recovery",
        E2eeWayOut::StartOver => "e2ee-way-start-over",
        E2eeWayOut::ThatWasMe => "e2ee-way-that-was-me",
        E2eeWayOut::UseServerDevices => "e2ee-way-use-devices",
        E2eeWayOut::SetUpAgain { .. } => "e2ee-way-set-up",
    }
}

impl SessionsSettings {
    fn screens(&self) -> Option<&Entity<E2eeScreens>> {
        self.e2ee.as_ref().map(|(screens, _)| screens)
    }

    fn on_screens(
        &self,
        run: impl Fn(&mut E2eeScreens, &mut Window, &mut Context<E2eeScreens>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let screens = self.screens().map(Entity::downgrade);
        move |_, window, cx| {
            if let Some(screens) = &screens {
                screens
                    .update(cx, |screens, cx| run(screens, window, cx))
                    .ok();
            }
        }
    }

    pub(super) fn signing_out_others(&self, cx: &App) -> bool {
        self.screens()
            .is_some_and(|screens| screens.read(cx).signing_out_others())
    }

    pub(super) fn row_state(&self, row: &SessionRow, cx: &App) -> RowState {
        let Some(screens) = self.screens().map(|s| s.read(cx)) else {
            return RowState::default();
        };
        let view = screens.view();
        if row.is_current {
            return RowState {
                reads: view.phase == E2eePhase::Listed,
                ..RowState::default()
            };
        }
        let of_session = |id: &Option<String>| id.as_deref() == Some(row.id.as_str());
        let device = apps(view).find(|d| of_session(&d.session_id));
        let waiting = view.waiting.iter().find(|w| of_session(&w.session_id));
        let id = device
            .map(|d| d.id.clone())
            .or_else(|| waiting.map(|w| w.id.clone()));
        RowState {
            running: id.as_deref().is_some_and(|id| screens.running(id))
                || device.is_some_and(|d| d.removing),
            device: device.map(|d| d.id.clone()),
            reads: device.is_some(),
            waiting: waiting.map(|w| w.id.clone()),
            note: device.and_then(|d| d.note.clone()),
            older: device.and_then(|d| older_of(d, view.phase)),
        }
    }

    /// "Answer" before the row's own button, on a device that waits.
    pub(super) fn with_answer(
        &self,
        trailing: Option<AnyElement>,
        state: &RowState,
        name: &str,
        cx: &App,
    ) -> Option<AnyElement> {
        let Some(waiting) = state.waiting.clone() else {
            return trailing;
        };
        let running = self
            .screens()
            .is_some_and(|screens| screens.read(cx).running(&waiting));
        let answer = Button::new(
            SharedString::from(format!("e2ee-answer-{waiting}")),
            words::ANSWER,
        )
        .accessibility_label(words::answer_for(name))
        .loading(running)
        .on_click(self.on_screens(move |screens, _, cx| screens.ask(waiting.clone(), cx)));
        Some(
            div()
                .flex()
                .items_center()
                .gap(spacing(1.))
                .child(answer)
                .children(trailing)
                .into_any_element(),
        )
    }

    /// The row with its note and "Send older messages" under it.
    pub(super) fn with_extras(
        &self,
        row: AnyElement,
        state: &RowState,
        name: &str,
        cx: &App,
    ) -> AnyElement {
        if state.note.is_none() && state.older.is_none() && state.waiting.is_none() {
            return row;
        }
        let sem = cx.sem();
        // The button keeps its name while they go, and the line says that they do.
        let sending = state.older == Some(true);
        let older = state
            .older
            .zip(state.device.clone())
            .map(|(sending, device)| {
                let button = Button::new(
                    SharedString::from(format!("e2ee-older-{device}")),
                    words::SEND_OLDER,
                )
                .soft()
                .accessibility_label(words::send_older_to(name))
                .loading(sending)
                .on_click(
                    self.on_screens(move |screens, _, cx| screens.send_older(device.clone(), cx)),
                );
                div().flex().child(button)
            });
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(0.5))
            .child(row)
            .children(state.note.clone().map(|note| {
                div()
                    .px(spacing(2.))
                    .child(text(Variant::Body2, note).text_color(sem.role.text_secondary))
            }))
            .children(sending.then(|| {
                let id = SharedString::from(format!(
                    "e2ee-sending-{}",
                    state.device.as_deref().unwrap_or_default()
                ));
                div()
                    .id(id)
                    .test_support()
                    .role(Role::Note)
                    .aria_label(words::sending_older_to(name))
                    .px(spacing(2.))
                    .child(
                        text(Variant::Body2, words::SENDING_OLDER)
                            .text_color(sem.role.text_secondary),
                    )
            }))
            .children(older.map(|older| older.px(spacing(2.))));
        match &state.waiting {
            Some(waiting) => {
                let first = self
                    .screens()
                    .and_then(|s| s.read(cx).view().waiting.first())
                    .is_some_and(|first| first.id == *waiting);
                body.id(SharedString::from(format!("e2ee-waiting-{waiting}")))
                    .when(first, |body| {
                        body.anchor_scroll(Some(self.rows.anchor.clone()))
                    })
                    .into_any_element()
            }
            None => body.into_any_element(),
        }
    }

    /// Listed, and no session of it is left to sign out.
    pub(super) fn signed_out_rows(&self, cx: &App) -> Vec<AnyElement> {
        let Some(screens) = self.screens().map(|s| s.read(cx)) else {
            return Vec::new();
        };
        let view = screens.view();
        let sem = cx.sem().clone();
        let signed_in = |id: &str| self.view.sessions.iter().any(|row| row.id == id);
        apps(view)
            .filter(|d| !d.session_id.as_deref().is_some_and(signed_in))
            .map(|device| {
                let id = device.id.clone();
                let remove = IconButton::new(
                    SharedString::from(format!("e2ee-remove-{id}")),
                    LoungeIcon::Trash2,
                    format!("{} {}", words::REMOVE, words::SIGNED_OUT_DEVICE),
                )
                .small()
                .variant(IconButtonVariant::Ghost)
                .loading(device.removing || screens.running(&id))
                .on_click(self.on_screens({
                    let id = id.clone();
                    move |screens, _, cx| screens.end(id.clone(), RowEnd::Remove, cx)
                }));
                let row = ListRow::new(
                    SharedString::from(format!("e2ee-signed-out-{id}")),
                    words::SIGNED_OUT_DEVICE,
                )
                .secondary(words::CAN_READ)
                .leading(design_icon(
                    LoungeIcon::Laptop,
                    24.,
                    sem.role.text_secondary,
                ))
                .trailing(remove)
                .into_any_element();
                let state = RowState {
                    device: Some(id),
                    note: device.note.clone(),
                    older: older_of(device, view.phase),
                    ..RowState::default()
                };
                self.with_extras(row, &state, words::SIGNED_OUT_DEVICE, cx)
            })
            .collect()
    }

    /// Why encrypted chats are not working here or what is still missing, and the ways out.
    pub(super) fn this_device(&self, cx: &App) -> Option<AnyElement> {
        let screens = self.screens()?.read(cx);
        let view = screens.view();
        if view.phase == E2eePhase::Off {
            return None;
        }
        let mut parts: Vec<AnyElement> = Vec::new();
        if let Some(line) = &view.line {
            let severity = match view.phase {
                E2eePhase::Waiting => Severity::Info,
                _ => Severity::Warning,
            };
            parts.push(
                Alert::new("e2ee-state", severity, line.clone())
                    .announce(false)
                    .into_any_element(),
            );
        } else if view.phase == E2eePhase::Listed
            && view.ways_out.contains(&E2eeWayOut::UseServerDevices)
        {
            parts.push(
                Alert::new("e2ee-state", Severity::Warning, words::DISAGREE)
                    .announce(false)
                    .into_any_element(),
            );
        }
        if let Some(older) = view.older {
            let message = match older {
                E2eeOlder::NeedsRecoveryKey => words::OLDER_TYPE_AGAIN.to_owned(),
                E2eeOlder::ComingBack => words::OLDER_COMING.to_owned(),
                E2eeOlder::Moving => words::OLDER_MOVING.to_owned(),
                E2eeOlder::Back {
                    some_missing: false,
                } => words::OLDER_BACK.to_owned(),
                E2eeOlder::Back { some_missing: true } => {
                    format!("{} {}", words::OLDER_BACK, words::OLDER_SOME_MISSING)
                }
            };
            let mut alert = Alert::new("e2ee-older", Severity::Info, message).announce(false);
            if matches!(older, E2eeOlder::Back { .. }) {
                let close = self.on_screens(|screens, _, cx| screens.older_seen(cx));
                alert = alert.on_close(move |window, cx| close(&ClickEvent::default(), window, cx));
            }
            parts.push(alert.into_any_element());
        }
        let mut buttons: Vec<Button> = Vec::new();
        if view.can_retry {
            buttons.push(
                Button::new("e2ee-way-retry", words::TRY_AGAIN)
                    .soft()
                    .on_click(self.on_screens(|screens, _, cx| screens.retry(cx))),
            );
        }
        for &way in &view.ways_out {
            buttons.push(
                Button::new(way_id(way), way_label(way, view))
                    .soft()
                    .loading(way == E2eeWayOut::ThatWasMe && screens.that_was_me_running())
                    .on_click(
                        self.on_screens(move |screens, window, cx| screens.open(way, window, cx)),
                    ),
            );
        }
        if !buttons.is_empty() {
            parts.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(spacing(1.))
                    .children(buttons)
                    .into_any_element(),
            );
        }
        parts.extend(self.recovery_key(view, cx));
        (!parts.is_empty()).then(|| {
            div()
                .id("e2ee-this-device")
                .test_support()
                .role(Role::Group)
                .aria_label("Encrypted chats")
                .flex()
                .flex_col()
                .gap(spacing(1.))
                .children(parts)
                .into_any_element()
        })
    }

    /// Where my recovery key stands, and what can be done with it.
    fn recovery_key(&self, view: &E2eeView, cx: &App) -> Option<AnyElement> {
        let sem = cx.sem().clone();
        let mut offer = false;
        let line = match &view.recovery {
            E2eeRecovery::Unavailable => return None,
            E2eeRecovery::None { offer: asked } => {
                offer = *asked;
                words::RECOVERY_WHAT
            }
            E2eeRecovery::TurningOn => words::RECOVERY_TURNING_ON,
            E2eeRecovery::Saving { .. } => words::RECOVERY_SAVING,
            E2eeRecovery::On { older, .. } => match older {
                E2eeRecoveryOlder::All => words::RECOVERY_ON,
                E2eeRecoveryOlder::SomeMissing => words::RECOVERY_SOME_MISSING,
                E2eeRecoveryOlder::Unknown => words::HAVE_RECOVERY_KEY,
            },
        };
        let button = |id: &'static str, label: &'static str| Button::new(id, label).soft();
        let make = |label| {
            button("e2ee-recovery-make", label)
                .on_click(self.on_screens(|screens, _, cx| screens.make_key(cx)))
        };
        let mut buttons: Vec<Button> = Vec::new();
        match &view.recovery {
            E2eeRecovery::None { .. } => {
                buttons.push(make(words::RECOVERY_MAKE));
                if offer {
                    buttons.push(
                        button("e2ee-recovery-later", words::LATER)
                            .ghost()
                            .loading(
                                self.screens()
                                    .is_some_and(|screens| screens.read(cx).later_running()),
                            )
                            .on_click(self.on_screens(|screens, _, cx| screens.recovery_later(cx))),
                    );
                }
            }
            E2eeRecovery::On {
                id, can_add_older, ..
            } if *can_add_older => {
                let running = self
                    .screens()
                    .is_some_and(|screens| screens.read(cx).running(id));
                let id = id.clone();
                buttons.push(
                    button("e2ee-recovery-add-older", words::RECOVERY_ADD_OLDER)
                        .loading(running)
                        .on_click(
                            self.on_screens(move |screens, _, cx| {
                                screens.send_older(id.clone(), cx)
                            }),
                        ),
                );
            }
            _ => {}
        }
        if key_of(&view.recovery).is_some() {
            buttons.push(make(words::RECOVERY_MAKE_NEW));
            buttons.push(
                button("e2ee-recovery-remove", words::REMOVE_RECOVERY_KEY)
                    .ghost()
                    .on_click(self.on_screens(|screens, _, cx| screens.ask_remove_key(cx))),
            );
        }
        let block = div()
            .id("e2ee-recovery")
            .test_support()
            .role(Role::Group)
            .aria_label(words::RECOVERY_KEY)
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(text(Variant::Subtitle2, words::RECOVERY_KEY).text_color(sem.role.text))
            .child(
                div()
                    .id("e2ee-recovery-line")
                    .test_support()
                    .role(Role::Note)
                    .aria_label(line)
                    .child(text(Variant::Body2, line).text_color(sem.role.text_secondary)),
            )
            .children(offer.then(|| {
                Alert::new(
                    "e2ee-recovery-offer",
                    Severity::Warning,
                    words::LOSS_WARNING,
                )
                .announce(false)
            }))
            .when(!buttons.is_empty(), |block| {
                block.child(div().flex().flex_wrap().gap(spacing(1.)).children(buttons))
            });
        Some(block.into_any_element())
    }

    /// The first waiting device's row, once for each that comes first.
    pub(super) fn scroll_to_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self
            .screens()
            .and_then(|s| s.read(cx).view().waiting.first())
            .map(|first| first.id.clone());
        let listed = matches!(self.view.state, semaphore_core::model::LoadState::Ready);
        if listed && first != self.rows.shown {
            self.rows.shown = first;
            if self.rows.shown.is_some() {
                let anchor = self.rows.anchor.clone();
                // Once the row has its place.
                window.on_next_frame(move |window, cx| anchor.scroll_to(window, cx));
            }
        }
    }

    pub(super) fn sign_out_listed(
        &mut self,
        device: String,
        session_id: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(screens) = self.screens() {
            screens.update(cx, |screens, cx| {
                screens.end(device, RowEnd::SignOut { session_id, name }, cx)
            });
        }
    }

    /// "Sign out all": listed devices are taken off the list first.
    pub(super) fn revoke_others(&mut self, cx: &mut Context<Self>) {
        let devices: Vec<String> = self
            .screens()
            .map(|s| apps(s.read(cx).view()).map(|d| d.id.clone()).collect())
            .unwrap_or_default();
        match self.screens() {
            Some(screens) if !devices.is_empty() => {
                screens.update(cx, |screens, cx| screens.sign_out_others(devices, cx))
            }
            _ => cx.emit(SessionsEvent::RevokeOthers),
        }
    }
}
