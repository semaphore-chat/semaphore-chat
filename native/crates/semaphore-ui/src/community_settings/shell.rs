//! The shell: the section nav beside the open tab, as the web's `FormPageShell` on a desktop; on a
//! phone a list of the sections to tap into, with a back button. A section these caps don't open
//! shows disabled with why, as the web's disabled tabs (but saying why).

use super::common::{empty_line, locked_note, settings_page};
use super::rules::{CommunityTab, needs};
use super::{CommunitySettingsScreen, CommunityShellEvent};
use crate::kit::{Button, ListRow, Spinner, Variant, spacing, text};
use crate::panel::common::{design_icon, error_block, icon_button, is_phone};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::LoadState;
use semaphore_design::LoungeIcon;

fn tab_icon(tab: CommunityTab) -> LoungeIcon {
    match tab {
        CommunityTab::Overview => LoungeIcon::Settings,
        CommunityTab::Members => LoungeIcon::Users,
        CommunityTab::Channels => LoungeIcon::Hash,
        CommunityTab::PrivateChannels => LoungeIcon::Lock,
        CommunityTab::Roles => LoungeIcon::ShieldUser,
        CommunityTab::MentionGroups => LoungeIcon::AtSign,
        CommunityTab::Emoji => LoungeIcon::Smile,
        CommunityTab::Moderation => LoungeIcon::Shield,
        CommunityTab::Soundboard => LoungeIcon::ListMusic,
        CommunityTab::Invites => LoungeIcon::Link,
    }
}

impl CommunitySettingsScreen {
    fn pick(&mut self, tab: CommunityTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.tab_chosen = true;
        self.phone_open = true;
        cx.emit(CommunityShellEvent::TabChanged(tab));
        cx.notify();
    }

    fn locked(&self, tab: CommunityTab) -> Option<String> {
        match self.permissions.state {
            LoadState::Ready => tab.locked(&self.permissions.caps),
            _ => None,
        }
    }

    fn content(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let kept = self.tab == CommunityTab::Invites && self.had_permissions;
        match &self.permissions.state {
            LoadState::Loading if !kept => {
                return div()
                    .id("community-settings-loading")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label("Loading permissions")
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Spinner::new("community-settings-spinner").size(crate::kit::IconSize::Xl),
                    )
                    .into_any_element();
            }
            LoadState::Failed { .. } if !kept => {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(error_block(
                        "community-settings-retry",
                        "Failed to load community",
                        "Please try again.",
                        cx.listener(|_, _, _, cx| cx.emit(CommunityShellEvent::RetryPermissions)),
                        cx,
                    ))
                    .into_any_element();
            }
            _ => {}
        }
        if let Some(reason) = self.locked(self.tab) {
            return settings_page(
                "community-tab-locked",
                self.tab.label(),
                None,
                Vec::new(),
                crate::kit::Alert::new(
                    "community-settings-shell-alert",
                    crate::kit::Severity::Warning,
                    reason,
                ),
                window,
                cx,
            );
        }
        match self.tab {
            CommunityTab::Overview => self.overview.clone().into_any_element(),
            CommunityTab::Members => self.members.clone().into_any_element(),
            CommunityTab::Channels => self.channels.clone().into_any_element(),
            CommunityTab::PrivateChannels => self.private_channels.clone().into_any_element(),
            CommunityTab::MentionGroups => self.mention_groups.clone().into_any_element(),
            CommunityTab::Emoji => self.emoji.clone().into_any_element(),
            CommunityTab::Soundboard => self.soundboard.clone().into_any_element(),
            CommunityTab::Invites => self.invites.clone().into_any_element(),
            CommunityTab::Roles => self.slot(self.roles.clone(), window, cx),
            CommunityTab::Moderation => self.slot(self.moderation.clone(), window, cx),
        }
    }

    fn slot(&self, view: Option<AnyView>, window: &Window, cx: &App) -> AnyElement {
        match view {
            Some(view) => view.into_any_element(),
            None => settings_page(
                "community-tab-slot",
                self.tab.label(),
                None,
                Vec::new(),
                empty_line("Not available yet.", cx),
                window,
                cx,
            ),
        }
    }

    fn nav(&self, phone: bool, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let name = if self.community_name.is_empty() {
            "Community".to_owned()
        } else {
            self.community_name.clone()
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(spacing(1.))
            .px(spacing(2.))
            .min_h(px(if phone { 56. } else { 64. }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        text(Variant::Caption, name)
                            .truncate()
                            .text_color(sem.role.text_secondary),
                    )
                    .child(text(Variant::H6, "Manage Community").text_color(sem.role.text)),
            )
            .child(
                icon_button(
                    "community-settings-close",
                    LoungeIcon::X,
                    "Close community settings",
                    phone,
                    sem.role.text_secondary,
                    cx,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(CommunityShellEvent::Close))),
            );
        let rows: Vec<_> = CommunityTab::ALL
            .into_iter()
            .map(|tab| {
                let view = cx.weak_entity();
                let locked = self.locked(tab);
                let mut row = ListRow::new(
                    SharedString::from(format!("community-tab-{}", tab.key())),
                    tab.label(),
                )
                .leading(design_icon(
                    tab_icon(tab),
                    22.,
                    if locked.is_some() {
                        sem.role.text_dim
                    } else if !phone && tab == self.tab {
                        // The selected row is the accent pill: its ink reads on it.
                        sem.role.on_accent
                    } else {
                        sem.role.text_secondary
                    },
                ))
                .selected(!phone && tab == self.tab)
                .disabled(locked.is_some());
                if let Some(reason) = locked {
                    // "Needs “View members”": the nav is narrow.
                    let short = reason
                        .trim_start_matches("You need the ")
                        .trim_end_matches(" permission");
                    row = row.secondary(format!("Needs {short}"));
                } else {
                    row = row.on_click(move |_, cx| {
                        view.update(cx, |screen, cx| screen.pick(tab, cx)).ok();
                    });
                    if phone {
                        row = row.trailing(design_icon(
                            LoungeIcon::ChevronRight,
                            22.,
                            sem.role.text_secondary,
                        ));
                    }
                }
                row
            })
            .collect();
        // The web puts "Delete community" at the foot of the settings list.
        let delete_ready = matches!(self.permissions.state, LoadState::Ready);
        let delete_locked =
            (!self.permissions.caps.delete_community).then(|| needs("Delete community"));
        let delete_view = cx.weak_entity();
        let delete = Button::new("community-delete", "Delete community")
            .quiet_danger()
            .start_icon(LoungeIcon::Trash2)
            .disabled(delete_locked.is_some() || !delete_ready)
            .on_click(move |_, window, cx| {
                delete_view
                    .update(cx, |screen, cx| screen.open_delete(window, cx))
                    .ok();
            });
        div()
            .id("community-settings-nav")
            .test_support()
            .role(Role::Navigation)
            .aria_label("Community management sections")
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(
                div()
                    .id("community-settings-nav-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(spacing(1.))
                    .pb(spacing(1.))
                    .flex()
                    .flex_col()
                    .children(rows)
                    .child(
                        div()
                            .mt(spacing(1.))
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(spacing(1.))
                            .child(delete)
                            .children(delete_locked.map(|reason| {
                                locked_note("community-delete-locked", reason, cx).w_full()
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The nav's "Delete community" opens the overview's dialog (the tab that draws it).
    fn open_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != CommunityTab::Overview {
            self.tab = CommunityTab::Overview;
            self.tab_chosen = true;
            self.phone_open = true;
            cx.emit(CommunityShellEvent::TabChanged(CommunityTab::Overview));
        }
        self.overview
            .update(cx, |tab, cx| tab.open_delete("", window, cx));
        cx.notify();
    }
}

/// The community settings' nav in the shell's left island (`CommunitySettingsScreen::sidebar_nav`):
/// the island draws the surface and the corners, so this draws no background or border of its own.
pub struct CommunitySettingsNav {
    screen: Entity<CommunitySettingsScreen>,
    _observe: Subscription,
}

impl CommunitySettingsNav {
    pub(super) fn new(screen: Entity<CommunitySettingsScreen>, cx: &mut Context<Self>) -> Self {
        // A tab picked here or by the route: the selected row follows.
        let observe = cx.observe(&screen, |_, _, cx| cx.notify());
        Self {
            screen,
            _observe: observe,
        }
    }
}

impl Render for CommunitySettingsNav {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.screen.update(cx, |screen, cx| screen.nav(false, cx))
    }
}

impl Render for CommunitySettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let root = div()
            .id("community-settings")
            .test_support()
            .role(Role::Region)
            .aria_label("Community settings")
            .size_full()
            .flex();
        if self.sidebar_nav.is_some() && !is_phone(window) {
            // The centre island's own surface and rounded corners show through: as the web, the
            // open section fills the island.
            return root.child(div().size_full().min_w_0().child(self.content(window, cx)));
        }
        let root = root.bg(sem.role.ground);
        if !is_phone(window) {
            return root
                .child(
                    div()
                        .w(px(260.))
                        .flex_shrink_0()
                        .h_full()
                        .bg(sem.role.surface)
                        .border_r_1()
                        .border_color(sem.role.hairline)
                        .child(self.nav(false, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .w_full()
                                .max_w(px(1100.))
                                .h_full()
                                .child(self.content(window, cx)),
                        ),
                );
        }
        if !self.phone_open {
            return root.child(
                div()
                    .size_full()
                    .bg(sem.role.surface)
                    .child(self.nav(true, cx)),
            );
        }
        let bar = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(spacing(1.))
            .px(spacing(1.))
            .min_h(px(56.))
            .border_b_1()
            .border_color(sem.role.hairline)
            .bg(sem.role.surface)
            .child(
                icon_button(
                    "community-settings-back",
                    LoungeIcon::ArrowLeft,
                    "Back to community settings",
                    true,
                    sem.role.text_secondary,
                    cx,
                )
                .on_click(cx.listener(|screen, _, _, cx| {
                    screen.phone_open = false;
                    cx.notify();
                })),
            )
            .child(
                text(Variant::H6, self.tab.label())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(sem.role.text),
            );
        root.flex_col()
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.content(window, cx)))
    }
}
