//! A server's two dialogs: "Name and address", where the name this device calls it can be
//! changed (the address can't: another address is another server, added and removed), and the
//! question before removing it. Both only draw and report; the owner does the work
//! (`AppRoot`'s `manage.rs`).

use crate::auth::{SERVER_NAME_MAX, clean_server_name};
use crate::kit::{Button, Dialog, TextField, Variant, spacing, submit_on_enter, text, text_state};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::servers::ServerId;

/// What the remove dialog says will happen.
pub fn remove_server_text(name: &str) -> String {
    format!(
        "You'll be signed out of {name} and leave any call you're in there. What this app keeps \
         about it on this device is deleted. Your account and messages stay on the server."
    )
}

/// What it adds when the server can't be told.
pub const REMOVE_UNREACHABLE: &str = "The server can't be reached right now. It's removed from \
this device all the same, but this session may stay listed there until it expires.";

/// Said once a removal gave up waiting for the server.
pub const REMOVE_NOT_HEARD: &str = "The server didn't answer. This session may stay listed \
there until it expires.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerNameEvent {
    /// The trimmed name, or none for the server's own.
    Save {
        name: Option<String>,
    },
    Cancel,
}

pub struct ServerNameDialog {
    url: String,
    name: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ServerNameEvent> for ServerNameDialog {}

impl ServerNameDialog {
    pub fn new(url: &str, current: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = text_state(window, cx, false);
        let shown = current.to_owned();
        name.update(cx, |field, cx| field.set_value(shown, window, cx));
        let subscriptions =
            submit_on_enter(std::slice::from_ref(&name), window, cx, |dialog, _, cx| {
                dialog.save(cx)
            });
        Self {
            url: url.to_owned(),
            name,
            _subscriptions: subscriptions,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let name = clean_server_name(&self.name.read(cx).value());
        cx.emit(ServerNameEvent::Save { name });
    }
}

impl Render for ServerNameDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let address = format!("Address: {}", self.url);
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .child(
                div()
                    .id("server-name-address")
                    .test_support()
                    .role(Role::Note)
                    .aria_label(SharedString::from(address.clone()))
                    .child(text(Variant::Body2, address).text_color(sem.role.text_secondary)),
            )
            .child(
                TextField::new("server-name", &self.name, "Server name (optional)")
                    .placeholder("My Semaphore Chat Server")
                    .helper(format!(
                        "A friendly name for this server, up to {SERVER_NAME_MAX} characters"
                    )),
            );
        let (cancel, save, close) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        Dialog::new("server-name-dialog", "Name and address")
            .body(body)
            .action(
                Button::new("server-name-cancel", "Cancel")
                    .ghost()
                    .on_click(move |_, _, cx| {
                        cancel
                            .update(cx, |_, cx| cx.emit(ServerNameEvent::Cancel))
                            .ok();
                    }),
            )
            .action(
                Button::new("server-name-save", "Save")
                    .primary()
                    .on_click(move |_, _, cx| {
                        save.update(cx, |dialog, cx| dialog.save(cx)).ok();
                    }),
            )
            .on_close(move |_, cx| {
                close
                    .update(cx, |_, cx| cx.emit(ServerNameEvent::Cancel))
                    .ok();
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveServerEvent {
    Remove,
    Cancel,
}

pub struct RemoveServerDialog {
    name: String,
    unreachable: bool,
    /// This device has keys for the server, which stay: it can't be asked what to do with them.
    keeps_keys: bool,
    /// The removal is under way: nothing can be cancelled any more.
    busy: bool,
}

impl EventEmitter<RemoveServerEvent> for RemoveServerDialog {}

impl RemoveServerDialog {
    pub fn new(name: String, unreachable: bool) -> Self {
        Self {
            name,
            unreachable,
            keeps_keys: false,
            busy: false,
        }
    }

    /// For a server whose encrypted chats this device has keys for.
    pub fn with_keys(mut self) -> Self {
        self.keeps_keys = true;
        self
    }

    pub fn set_busy(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
    }

    /// Whether it says that this device's keys stay.
    pub fn keeps_keys(&self) -> bool {
        self.keeps_keys
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            cx.emit(RemoveServerEvent::Cancel);
        }
    }
}

impl Render for RemoveServerDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let line = |id: &'static str, words: String| {
            div()
                .id(id)
                .test_support()
                .role(Role::Note)
                .aria_label(SharedString::from(words.clone()))
                .child(text(Variant::Body2, words).text_color(sem.role.text_secondary))
        };
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(1.5))
            .child(line("remove-server-text", remove_server_text(&self.name)))
            .when(self.unreachable, |body| {
                body.child(line("remove-server-unreachable", REMOVE_UNREACHABLE.into()))
            })
            .when(self.keeps_keys, |body| {
                body.child(line(
                    "remove-server-keys",
                    semaphore_core::e2ee::words::REMOVE_SERVER_KEEPS_KEYS.into(),
                ))
            });
        let (cancel, remove, close) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        Dialog::new("remove-server-dialog", format!("Remove {}?", self.name))
            .body(body)
            .action(
                Button::new("remove-server-cancel", "Cancel")
                    .ghost()
                    .disabled(self.busy)
                    .on_click(move |_, _, cx| {
                        cancel.update(cx, |dialog, cx| dialog.cancel(cx)).ok();
                    }),
            )
            .action(
                Button::new("remove-server-confirm", "Remove this server")
                    .danger()
                    .loading(self.busy)
                    .on_click(move |_, _, cx| {
                        remove
                            .update(cx, |dialog, cx| {
                                if !dialog.busy {
                                    cx.emit(RemoveServerEvent::Remove);
                                }
                            })
                            .ok();
                    }),
            )
            .on_close(move |_, cx| {
                close.update(cx, |dialog, cx| dialog.cancel(cx)).ok();
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChooseServerEvent {
    Chosen(ServerId),
    Cancel,
}

/// A link that names no server, with several: which one it is for.
pub struct ChooseServerDialog {
    title: &'static str,
    servers: Vec<(ServerId, String)>,
}

impl EventEmitter<ChooseServerEvent> for ChooseServerDialog {}

impl ChooseServerDialog {
    pub fn new(title: &'static str, servers: Vec<(ServerId, String)>) -> Self {
        Self { title, servers }
    }
}

impl Render for ChooseServerDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body =
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(spacing(1.))
                .children(self.servers.iter().map(|(id, name)| {
                    let (view, id) = (cx.weak_entity(), id.clone());
                    Button::new(
                        SharedString::from(format!("choose-server-{id}")),
                        name.clone(),
                    )
                    .on_click(move |_, _, cx| {
                        let id = id.clone();
                        view.update(cx, |_, cx| cx.emit(ChooseServerEvent::Chosen(id)))
                            .ok();
                    })
                }));
        let (cancel, close) = (cx.weak_entity(), cx.weak_entity());
        Dialog::new("choose-server-dialog", self.title)
            .body(body)
            .action(
                Button::new("choose-server-cancel", "Cancel")
                    .ghost()
                    .on_click(move |_, _, cx| {
                        cancel
                            .update(cx, |_, cx| cx.emit(ChooseServerEvent::Cancel))
                            .ok();
                    }),
            )
            .on_close(move |_, cx| {
                close
                    .update(cx, |_, cx| cx.emit(ChooseServerEvent::Cancel))
                    .ok();
            })
    }
}
