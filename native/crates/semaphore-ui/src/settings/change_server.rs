//! The "Change server" dialog in Settings › Desktop app: an address (scheme and host, as the
//! connect step has it) and an optional name.
//!
//! The dialog only draws and reports. The owner tests the address first, then signs out, then
//! moves to the new server (`AppRoot`'s `server.rs`); it tells the dialog where that has got to
//! with [`ChangeServerDialog::set_phase`] and [`ChangeServerDialog::show_error`]. Cancel, Escape
//! and the scrim close it at any time but while the sign-out runs: from then on there is no way
//! back, and the dialog shows as busy.

use crate::auth::{INSECURE_NOTICE, SERVER_NAME_MAX, clean_server_name};
use crate::kit::{
    Alert, Button, Dialog, SelectField, Severity, TextField, Variant, field_label_row,
    field_message, select_state, spacing, submit_on_enter, text, text_state,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SelectState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::links::{
    ServerInput, ServerScheme, canonical_server_url, server_input_from_saved, split_server_input,
};

/// The scheme dropdown's choices, in the order drawn.
const SCHEMES: [&str; 2] = ["https://", "http://"];

/// Where a change of server has got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChangeServerPhase {
    #[default]
    Idle,
    /// The address is being tested. Cancel works.
    Testing,
    /// Signing out of the old server. Nothing can be cancelled any more.
    SigningOut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeServerEvent {
    /// "Change server": a canonical address and a trimmed name, if there is one.
    Submit { url: String, name: Option<String> },
    /// Cancel, Escape or the scrim.
    Cancel,
}

pub struct ChangeServerDialog {
    /// The server being left, as the text names it.
    current: String,
    /// The address and name the fields started with.
    started: (String, Option<String>),
    scheme: Entity<SelectState<Vec<SharedString>>>,
    url: Entity<InputState>,
    name: Entity<InputState>,
    phase: ChangeServerPhase,
    /// What the field says is wrong with the address.
    url_error: Option<String>,
    /// Why the change didn't happen, from the owner.
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChangeServerEvent> for ChangeServerDialog {}

impl ChangeServerDialog {
    /// `current` names the server in the text; the fields start as the server in use, so a name
    /// can be changed without typing the address again.
    pub fn new(
        current: String,
        current_url: &str,
        current_name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = server_input_from_saved(current_url);
        let url = text_state(window, cx, false);
        let name = text_state(window, cx, false);
        let scheme = select_state(
            SCHEMES
                .iter()
                .map(|label| SharedString::from(*label))
                .collect(),
            Some(scheme_index(input.scheme)),
            window,
            cx,
        );
        url.update(cx, |field, cx| field.set_value(input.host, window, cx));
        if let Some(shown) = current_name {
            name.update(cx, |field, cx| {
                field.set_value(shown.to_owned(), window, cx)
            });
        }
        let mut subscriptions = vec![cx.subscribe_in(&url, window, Self::on_url_event)];
        subscriptions.extend(submit_on_enter(
            &[url.clone(), name.clone()],
            window,
            cx,
            |dialog, _, cx| dialog.submit(cx),
        ));
        Self {
            current,
            started: (
                current_url.to_owned(),
                current_name.and_then(clean_server_name),
            ),
            scheme,
            url,
            name,
            phase: ChangeServerPhase::Idle,
            url_error: None,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn phase(&self) -> ChangeServerPhase {
        self.phase
    }

    /// Where the change has got to. Testing and signing out clear an earlier failure.
    pub fn set_phase(&mut self, phase: ChangeServerPhase, cx: &mut Context<Self>) {
        self.phase = phase;
        if phase != ChangeServerPhase::Idle {
            self.error = None;
        }
        cx.notify();
    }

    /// The change failed: say why, and let the person edit and try again.
    pub fn show_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.phase = ChangeServerPhase::Idle;
        self.error = Some(message);
        cx.notify();
    }

    /// The failure on show, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn selected_scheme(&self, cx: &App) -> ServerScheme {
        match self
            .scheme
            .read(cx)
            .selected_value()
            .map(|label| label.as_ref())
        {
            Some("http://") => ServerScheme::Http,
            _ => ServerScheme::Https,
        }
    }

    /// A paste or a typed `http://` moves the scheme into the dropdown, as on the connect step.
    fn on_url_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        self.url_error = None;
        let text = self.url.read(cx).value().to_string();
        let selected = self.selected_scheme(cx);
        let input = split_server_input(&text, selected);
        if input.host != text {
            self.url
                .update(cx, |field, cx| field.set_value(input.host, window, cx));
        }
        if input.scheme != selected {
            self.scheme.update(cx, |state, cx| {
                state.set_selected_index(
                    Some(IndexPath::default().row(scheme_index(input.scheme))),
                    window,
                    cx,
                )
            });
        }
        cx.notify();
    }

    /// The button and Enter: nothing while a change is under way; an address that doesn't parse
    /// stays here as the field's error.
    pub(super) fn submit(&mut self, cx: &mut Context<Self>) {
        if self.phase != ChangeServerPhase::Idle {
            return;
        }
        let input = ServerInput {
            scheme: self.selected_scheme(cx),
            host: self.url.read(cx).value().to_string(),
        };
        match canonical_server_url(&input) {
            Ok(url) => {
                self.url_error = None;
                // A name left as it was is the old server's, not a new one's.
                let name = clean_server_name(&self.name.read(cx).value())
                    .filter(|name| url == self.started.0 || Some(name) != self.started.1.as_ref());
                cx.emit(ChangeServerEvent::Submit { url, name });
            }
            Err(error) => {
                self.url_error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.phase != ChangeServerPhase::SigningOut {
            cx.emit(ChangeServerEvent::Cancel);
        }
    }
}

fn scheme_index(scheme: ServerScheme) -> usize {
    match scheme {
        ServerScheme::Https => 0,
        ServerScheme::Http => 1,
    }
}

impl Render for ChangeServerDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let phase = self.phase;
        let locked = phase != ChangeServerPhase::Idle;
        let view = cx.weak_entity();
        let address = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(0.5))
            .child(field_label_row("Server address".into(), false, &sem.roles))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(spacing(1.))
                    .child(
                        div().w(relative(0.32)).flex_none().child(
                            SelectField::new("change-server-scheme", &self.scheme, "Protocol")
                                .label_hidden()
                                .disabled(locked),
                        ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            TextField::new("change-server-url", &self.url, "Server address")
                                .label_hidden()
                                .placeholder("chat.example.com")
                                .error(self.url_error.is_some())
                                .disabled(locked),
                        ),
                    ),
            )
            .children(field_message(
                "change-server-url-message".into(),
                self.url_error.clone().map(SharedString::from).or_else(|| {
                    (self.selected_scheme(cx) == ServerScheme::Http).then(|| INSECURE_NOTICE.into())
                }),
                self.url_error.is_some(),
                &sem.roles,
            ));
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .child(
                div().id("change-server-text").test_support().child(
                    text(
                        Variant::Body2,
                        format!(
                            "You'll be signed out of {} and leave any call you're in.",
                            self.current
                        ),
                    )
                    .text_color(sem.role.text_secondary),
                ),
            )
            .child(address)
            .child(
                TextField::new("change-server-name", &self.name, "Server name (optional)")
                    .placeholder("My Semaphore Chat Server")
                    .helper(format!(
                        "A friendly name for this server, up to {SERVER_NAME_MAX} characters"
                    ))
                    .disabled(locked),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| Alert::new("change-server-error", Severity::Danger, error)),
            );
        let close = view.clone();
        let cancel = view.clone();
        let submit = view;
        Dialog::new("change-server-dialog", "Change server")
            .body(body)
            .action(
                Button::new("change-server-cancel", "Cancel")
                    .ghost()
                    .disabled(phase == ChangeServerPhase::SigningOut)
                    .on_click(move |_, _, cx| {
                        cancel.update(cx, |dialog, cx| dialog.cancel(cx)).ok();
                    }),
            )
            .action(
                Button::new("change-server-submit", "Change server")
                    .primary()
                    .loading(locked)
                    .on_click(move |_, _, cx| {
                        submit.update(cx, |dialog, cx| dialog.submit(cx)).ok();
                    }),
            )
            .on_close(move |_, cx| {
                close.update(cx, |dialog, cx| dialog.cancel(cx)).ok();
            })
    }
}
