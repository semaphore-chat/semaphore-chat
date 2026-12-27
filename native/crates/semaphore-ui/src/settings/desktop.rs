//! The desktop app tab: close to tray, who opens `semaphore://` links, link preview images, the
//! server (the web's "Backend Configuration") and the versions ("App Information"). No start-up
//! options.

use super::shell::{info_row, section, switch_row, tab_page};
use super::{DesktopAppEvent, DesktopAppSettings, LinkHandler};
use crate::kit::{Button, ButtonSize, Severity, Switch, Variant, spacing, text};
use crate::panel::common::design_icon;
use crate::theme::SemTheme;
use crate::update::{ReadyHow, UpdateStatus, copy_label};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::wording::{AUTOMATIC_UPDATE_CHECKS, UPDATE_NOT_CHECKED};
use semaphore_design::LoungeIcon;

/// What the Server section says before its details.
pub(crate) const SERVER_ABOUT: &str = "This app can be signed in to several servers at once. Add \
another and it sits beside this one. Removing a server signs you out of it on this device; your \
account and messages stay on it.";

/// The line under the links switch: what the owner means for this app, when there is more to say
/// than who it is.
pub(crate) fn link_note(links: LinkHandler, open_links: bool) -> Option<&'static str> {
    match links {
        LinkHandler::Registered => None,
        LinkHandler::PackageOwned => {
            Some("Your installed package opens semaphore:// links with Semaphore.")
        }
        LinkHandler::AnotherApp if open_links => {
            Some("Another app owns semaphore:// links now; turning this on takes them back.")
        }
        LinkHandler::AnotherApp => Some("Another app opens semaphore:// links on this computer."),
        LinkHandler::NotRegistered => Some("No app opens semaphore:// links on this computer yet."),
        LinkHandler::ManagedElsewhere => Some(
            "Your mimeapps.list is managed by another tool (it's a symlink), so Semaphore can't change which app opens semaphore:// links.",
        ),
        LinkHandler::Unknown => {
            Some("Couldn't tell which app opens semaphore:// links on this computer.")
        }
    }
}

impl Render for DesktopAppSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let state = self.state.clone();
        let view = cx.weak_entity();
        let tray_view = view.clone();
        let tray = section("Window", cx).child(switch_row(
            Switch::new("desktop-close-to-tray", "Close to tray", state.close_to_tray).label_hidden().on_change(
                move |on, _, cx| {
                    tray_view
                        .update(cx, |_, cx| cx.emit(DesktopAppEvent::SetCloseToTray(on)))
                        .ok();
                },
            ),
            "Close to tray",
            Some("Closing the window keeps Semaphore running in the tray, so calls and notifications carry on".into()),
            cx,
        ));
        let blocked = state.links_blocked.clone();
        let open_links_view = view.clone();
        let links = section("Links", cx)
            .child(switch_row(
                Switch::new(
                    "desktop-open-links",
                    "Open semaphore:// links with this app",
                    state.open_links,
                ).label_hidden()
                .disabled(blocked.is_some())
                .on_change(move |on, _, cx| {
                    open_links_view
                        .update(cx, |_, cx| cx.emit(DesktopAppEvent::SetOpenLinks(on)))
                        .ok();
                }),
                "Open semaphore:// links with this app",
                Some(
                    "Register Semaphore for semaphore:// links (invites, shared messages) and open \
                     them here. Turning it off takes the registration away when this app made it."
                        .into(),
                ),
                cx,
            ))
            // Who opens the scheme now, from the app's own status check.
            .child(
                div()
                    .id("desktop-link-owner")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(SharedString::from(format!(
                        "Opens semaphore:// links: {}",
                        state.links.owner()
                    )))
                    .child(info_row(
                        "Opens semaphore:// links:",
                        state.links.owner(),
                        cx,
                    )),
            )
            .children(
                link_note(state.links, state.open_links).map(|note| {
                    div()
                        .id("desktop-link-status")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(SharedString::from(note))
                        .child(text(Variant::Caption, note).text_color(sem.role.text_secondary))
                }),
            )
            .children(blocked.clone().or(state.links_note.clone()).map(|note| {
                div()
                    .id("desktop-links-note")
                    .test_support()
                    .role(Role::Note)
                    .aria_label(SharedString::from(note.clone()))
                    .child(text(Variant::Caption, note).text_color(sem.role.text_secondary))
            }));
        let server_name = state.server_name.clone();
        let server = section("Server", cx)
            .child(
                div()
                    .id("desktop-server-about")
                    .test_support()
                    .role(Role::Note)
                    .aria_label(SERVER_ABOUT)
                    .child(text(Variant::Body2, SERVER_ABOUT).text_color(sem.role.text_secondary)),
            )
            .children(server_name.map(|name| info_row("Name:", name, cx)))
            .child(
                div()
                    .id("desktop-server-url")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(SharedString::from(format!("Address: {}", state.server_url)))
                    .child(info_row("Address:", state.server_url.clone(), cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(spacing(1.))
                    .child(
                        Button::new("desktop-add-server", "Add a server")
                            .primary()
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(DesktopAppEvent::AddServer)),
                            ),
                    )
                    .child(
                        Button::new("desktop-rename-server", "Name and address")
                            .ghost()
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(DesktopAppEvent::RenameServer)),
                            ),
                    )
                    .child(
                        Button::new("desktop-remove-server", "Remove this server")
                            .ghost()
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(DesktopAppEvent::RemoveServer)),
                            ),
                    ),
            );
        let (severity, mut summary) = state.update.summary();
        // A build that checks, before its first check (for good while automatic checks are off).
        if state.update_enabled && state.update == UpdateStatus::Unknown {
            summary = UPDATE_NOT_CHECKED.into();
        }
        let (icon, tone) = match severity {
            Severity::Danger => (LoungeIcon::CircleAlert, sem.role.danger),
            Severity::Warning => (LoungeIcon::TriangleAlert, sem.role.warning),
            Severity::Info => (LoungeIcon::Info, sem.role.accent),
            Severity::Success => (LoungeIcon::CircleCheck, sem.role.positive),
        };
        let command = match &state.update {
            UpdateStatus::Ready {
                how: ReadyHow::Package { command },
                ..
            } => command.clone(),
            _ => None,
        };
        let copy_command = command.map(|command| {
            let (icon, label) = copy_label(self.copied_command.as_deref() == Some(&command));
            Button::new("desktop-copy-update-command", label)
                .soft()
                .size(ButtonSize::Sm)
                .start_icon(icon)
                .on_click(cx.listener(move |view, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                    view.copied_command = Some(command.clone());
                    cx.notify();
                }))
        });
        let auto_view = view.clone();
        let auto_update = state.update_enabled.then(|| {
            switch_row(
                Switch::new(
                    "desktop-auto-update",
                    AUTOMATIC_UPDATE_CHECKS,
                    state.auto_update,
                )
                .label_hidden()
                .on_change(move |on, _, cx| {
                    auto_view
                        .update(cx, |_, cx| cx.emit(DesktopAppEvent::SetAutoUpdate(on)))
                        .ok();
                }),
                AUTOMATIC_UPDATE_CHECKS,
                Some("Looks for a new version when the app opens and every hour.".into()),
                cx,
            )
        });
        let updates =
            section("Updates", cx)
                .children(auto_update)
                .child(
                    div()
                        .id("desktop-update-status")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(SharedString::from(summary.clone()))
                        .flex()
                        .items_start()
                        .gap(spacing(1.))
                        .child(div().pt(px(2.)).child(design_icon(icon, 18., tone)))
                        .child(
                            text(Variant::Body2, summary)
                                .flex_1()
                                .min_w_0()
                                .text_color(sem.role.text),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(spacing(1.))
                        .children(copy_command)
                        .child(
                            Button::new("desktop-check-updates", "Check for updates")
                                .soft()
                                .size(ButtonSize::Sm)
                                .start_icon(LoungeIcon::RefreshCw)
                                .disabled(!state.update_enabled || state.update.busy())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(DesktopAppEvent::CheckForUpdates)
                                })),
                        ),
                )
                .children(state.update_note.clone().map(|note| {
                    div()
                        .id("desktop-update-note")
                        .test_support()
                        .role(Role::Note)
                        .aria_label(SharedString::from(note.clone()))
                        .child(text(Variant::Caption, note).text_color(sem.role.text_secondary))
                }));
        let logs = state.log_folder;
        let debug_logging = state.debug_logging;
        let logs_note = state.logs_note.clone();
        let debug_view = view.clone();
        let export_view = view.clone();
        let about = section("About", cx)
            .child(info_row("App Version:", state.app_version.clone(), cx))
            .child(info_row(
                "Server Version:",
                state
                    .server_version
                    .clone()
                    .unwrap_or_else(|| "Unknown".into()),
                cx,
            ))
            .children(logs.then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .child(switch_row(
                        Switch::new("desktop-debug-logging", "Debug logging", debug_logging)
                            .label_hidden()
                            .on_change(move |on, _, cx| {
                                debug_view
                                    .update(cx, |_, cx| {
                                        cx.emit(DesktopAppEvent::SetDebugLogging(on))
                                    })
                                    .ok();
                            }),
                        "Debug logging",
                        Some("Records more detail for 24 hours. Logs stay on this device.".into()),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(spacing(1.5))
                            .child(
                                Button::new("desktop-open-logs", "Open log folder")
                                    .soft()
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(DesktopAppEvent::OpenLogFolder)
                                    })),
                            )
                            .child(
                                Button::new("desktop-export-logs", "Export logs")
                                    .soft()
                                    .size(ButtonSize::Sm)
                                    .start_icon(LoungeIcon::Download)
                                    .on_click(move |_, _, cx| {
                                        export_view
                                            .update(cx, |_, cx| {
                                                cx.emit(DesktopAppEvent::ExportLogs)
                                            })
                                            .ok();
                                    }),
                            ),
                    )
                    .child(
                        text(
                            Variant::Caption,
                            "Logs and crash reports live in the app's data folder.",
                        )
                        .text_color(sem.role.text_secondary),
                    )
                    .children(logs_note.map(|(severity, note)| {
                        let color = match severity {
                            Severity::Danger => sem.role.danger,
                            Severity::Warning => sem.role.warning,
                            Severity::Success => sem.role.positive,
                            Severity::Info => sem.role.text_secondary,
                        };
                        div()
                            .id("desktop-logs-note")
                            .test_support()
                            .role(Role::Note)
                            .aria_label(SharedString::from(note.clone()))
                            .child(text(Variant::Caption, note).text_color(color))
                    }))
            }));
        tab_page(
            "desktop-settings",
            "Desktop App",
            None,
            Vec::new(),
            div()
                .flex()
                .flex_col()
                .gap(spacing(3.))
                .child(tray)
                .child(links)
                .child(updates)
                .child(server)
                .child(about),
            cx,
        )
    }
}
