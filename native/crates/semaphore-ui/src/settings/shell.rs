//! The shell: a nav column beside the open tab, as the web's `FormPageShell`; on a phone a list of
//! the tabs to tap into, with a back button. Also the pieces every tab is drawn with.

use super::{ServerPage, SettingsScreen, SettingsServer, SettingsShellEvent, SettingsTab};
use crate::kit::{ListRow, ServerHeading, Switch, TabItem, Tabs, Variant, spacing, text};
use crate::panel::common::{design_icon, icon_button, is_phone};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::servers::ServerId;
use semaphore_core::servers::merge::{ServerState, THIS_APP};
use semaphore_design::LoungeIcon;

fn tab_icon(tab: SettingsTab) -> LoungeIcon {
    match tab {
        SettingsTab::Notifications => LoungeIcon::Bell,
        SettingsTab::VoiceVideo => LoungeIcon::Volume2,
        SettingsTab::Appearance => LoungeIcon::SwatchBook,
        SettingsTab::Privacy => LoungeIcon::Shield,
        SettingsTab::Language => LoungeIcon::Globe,
        SettingsTab::Sessions => LoungeIcon::MonitorSmartphone,
        SettingsTab::DesktopApp => LoungeIcon::Monitor,
    }
}

impl SettingsScreen {
    fn pick(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.set_tab(tab, cx);
        self.phone_open = true;
        cx.emit(SettingsShellEvent::TabChanged(tab));
        cx.notify();
    }

    fn content(&self) -> AnyView {
        match self.tab {
            SettingsTab::Notifications => self.notifications.clone().into(),
            SettingsTab::VoiceVideo => self.voice.clone().into(),
            SettingsTab::Appearance => self.appearance.clone().into(),
            SettingsTab::Privacy => self.privacy.clone().into(),
            SettingsTab::Language => self.language.clone().into(),
            SettingsTab::Sessions => self.sessions.clone().into(),
            SettingsTab::DesktopApp => self.desktop.clone().into(),
        }
    }

    fn nav(&self, phone: bool, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(spacing(1.))
            .px(spacing(2.))
            .min_h(px(if phone { 56. } else { 64. }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(1.))
                    .child(design_icon(LoungeIcon::Settings, 24., sem.role.accent))
                    .child(text(Variant::H6, "Settings").text_color(sem.role.text)),
            )
            .child(
                icon_button(
                    "settings-close",
                    LoungeIcon::X,
                    "Close settings",
                    phone,
                    sem.role.text_secondary,
                    cx,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsShellEvent::Close))),
            );
        let nav = div()
            .id("settings-nav")
            .test_support()
            .role(Role::Navigation)
            .aria_label("Settings sections")
            .flex()
            .flex_col()
            .size_full()
            .child(header);
        let list = div().px(spacing(1.)).flex().flex_col();
        let Some(servers) = self.servers.clone() else {
            let rows = SettingsTab::ALL.map(|tab| self.tab_row(tab, phone, cx));
            return nav.child(list.children(rows)).into_any_element();
        };
        let mut rows = vec![
            text(Variant::Body2, THIS_APP)
                .font_weight(FontWeight(600.))
                .text_color(sem.role.text_secondary)
                .px(spacing(1.5))
                .pt(spacing(1.))
                .pb(spacing(0.5))
                .into_any_element(),
        ];
        rows.extend(
            SettingsTab::APP
                .iter()
                .map(|&tab| self.tab_row(tab, phone, cx).into_any_element()),
        );
        for server in &servers.servers {
            rows.push(
                ServerHeading::new(server.mark.clone())
                    .username(server.username.clone())
                    .state(server.state.clone())
                    .into_any_element(),
            );
            let mut pages: Vec<ServerPage> = if server.signed_in {
                std::iter::once(ServerPage::Profile)
                    .chain(SettingsTab::SERVER.into_iter().map(ServerPage::Tab))
                    .collect()
            } else {
                vec![ServerPage::SignIn]
            };
            pages.extend([ServerPage::Name, ServerPage::Remove]);
            rows.extend(pages.into_iter().map(|page| {
                self.server_row(server, &servers.current, page, phone, cx)
                    .into_any_element()
            }));
        }
        let view = cx.weak_entity();
        rows.push(
            Self::row(
                "settings-add-server".into(),
                LoungeIcon::Plus,
                "Add a server",
                false,
                phone,
                cx,
            )
            .on_click(move |_, cx| {
                view.update(cx, |_, cx| cx.emit(SettingsShellEvent::AddServer))
                    .ok();
            })
            .into_any_element(),
        );
        nav.child(
            list.id("settings-groups")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb(spacing(1.))
                .children(rows),
        )
        .into_any_element()
    }

    /// A row of the list: an icon, a name, and on a phone a sign that it opens a page.
    fn row(
        id: SharedString,
        icon: LoungeIcon,
        label: &'static str,
        selected: bool,
        phone: bool,
        cx: &App,
    ) -> ListRow {
        let sem = cx.sem();
        let selected = !phone && selected;
        let row = ListRow::new(id, label)
            .leading(design_icon(
                icon,
                22.,
                // The selected row is the accent pill: its ink reads on it.
                if selected {
                    sem.role.on_accent
                } else {
                    sem.role.text_secondary
                },
            ))
            .selected(selected);
        if phone {
            row.trailing(design_icon(
                LoungeIcon::ChevronRight,
                22.,
                sem.role.text_secondary,
            ))
        } else {
            row
        }
    }

    /// A tab of this screen's own.
    fn tab_row(&self, tab: SettingsTab, phone: bool, cx: &mut Context<Self>) -> ListRow {
        let view = cx.weak_entity();
        Self::row(
            format!("settings-tab-{}", tab.key()).into(),
            tab_icon(tab),
            tab.label(),
            tab == self.tab,
            phone,
            cx,
        )
        .on_click(move |_, cx| {
            view.update(cx, |screen, cx| screen.pick(tab, cx)).ok();
        })
    }

    /// A row of one server's group.
    fn server_row(
        &self,
        of: &SettingsServer,
        current: &ServerId,
        page: ServerPage,
        phone: bool,
        cx: &mut Context<Self>,
    ) -> ListRow {
        let (server, mark) = (&of.id, &of.mark);
        let too_old = of.state.as_deref() == ServerState::TooOld.label();
        let (key, icon, label) = match page {
            ServerPage::Profile => ("profile", LoungeIcon::User, "Your profile"),
            ServerPage::Tab(tab) => (tab.key(), tab_icon(tab), tab.label()),
            // Leads to the server's own screen, which says what to do.
            ServerPage::SignIn if too_old => ("sign-in", LoungeIcon::Info, "Details"),
            ServerPage::SignIn => ("sign-in", LoungeIcon::User, "Sign in"),
            ServerPage::Name => ("name", LoungeIcon::Pencil, "Name and address"),
            ServerPage::Remove => ("remove", LoungeIcon::Trash2, "Remove this server"),
        };
        let here = server == current;
        let view = cx.weak_entity();
        let server = server.clone();
        Self::row(
            format!("settings-server-{server}-{key}").into(),
            icon,
            label,
            here && page == ServerPage::Tab(self.tab),
            phone,
            cx,
        )
        // Told apart from the same page of another server.
        .label(format!("{label}, {}", mark.name))
        .on_click(move |_, cx| {
            let server = server.clone();
            view.update(cx, |screen, cx| match page {
                ServerPage::Tab(tab) if here => screen.pick(tab, cx),
                page => cx.emit(SettingsShellEvent::OpenServer { server, page }),
            })
            .ok();
        })
    }

    /// The open tab's name, and on a server's page whose it is.
    fn title(&self) -> SharedString {
        let server = self
            .servers
            .as_ref()
            .filter(|_| SettingsTab::SERVER.contains(&self.tab))
            .and_then(|all| all.servers.iter().find(|server| server.id == all.current));
        match server {
            Some(server) => format!("{} · {}", self.tab.label(), server.mark.name).into(),
            None => self.tab.label().into(),
        }
    }
}

/// The settings' nav in the shell's left island (`SettingsScreen::sidebar_nav`): the island draws
/// the surface and the corners, so this draws no background or border of its own.
pub struct SettingsNav {
    screen: Entity<SettingsScreen>,
    _observe: Subscription,
}

impl SettingsNav {
    pub(super) fn new(screen: Entity<SettingsScreen>, cx: &mut Context<Self>) -> Self {
        // A tab picked here or by the route: the selected row follows.
        let observe = cx.observe(&screen, |_, _, cx| cx.notify());
        Self {
            screen,
            _observe: observe,
        }
    }
}

impl Render for SettingsNav {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.screen.update(cx, |screen, cx| screen.nav(false, cx))
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let root = div()
            .id("settings-screen")
            .test_support()
            .role(Role::Region)
            .aria_label("Settings")
            .size_full()
            .flex();
        if self.sidebar_nav.is_some() && !is_phone(window) {
            // The centre island's own surface and rounded corners show through: as the web, the
            // open tab fills the island.
            return root.child(div().size_full().min_w_0().child(self.content()));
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
                                .max_w(px(820.))
                                .h_full()
                                .bg(sem.role.surface)
                                .child(self.content()),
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
                    "settings-back",
                    LoungeIcon::ArrowLeft,
                    "Back to settings",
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
                text(Variant::H6, self.title())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(sem.role.text),
            );
        root.flex_col().child(bar).child(
            div()
                .flex_1()
                .min_h_0()
                .bg(sem.role.surface)
                .child(self.content()),
        )
    }
}

// ---- What every tab is drawn with. ----

/// A settings tab's page: its heading, an optional line under it and actions at the right, over
/// its scrolling body, as the web's `SectionHeading` and the community settings' `settings_page`.
/// The shell's centre island draws the surface and the corners, so the page paints no background.
pub(super) fn tab_page(
    id: &'static str,
    title: &'static str,
    caption: Option<SharedString>,
    actions: Vec<AnyElement>,
    body: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let scroll = None;
    tab_page_scrolled(id, title, caption, actions, body, scroll, cx)
}

/// [`tab_page`] whose body's scrolling `scroll` follows, to bring a row of it into view.
pub(super) fn tab_page_scrolled(
    id: &'static str,
    title: &'static str,
    caption: Option<SharedString>,
    actions: Vec<AnyElement>,
    body: impl IntoElement,
    scroll: Option<&ScrollHandle>,
    cx: &App,
) -> AnyElement {
    let sem = cx.sem();
    let heading = div()
        .flex()
        .items_start()
        .justify_between()
        .gap(spacing(1.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(text(Variant::H6, title).text_color(sem.role.text))
                .children(caption.map(|caption| {
                    text(Variant::Body2, caption).text_color(sem.role.text_secondary)
                })),
        )
        .child(div().flex().flex_wrap().gap(spacing(1.)).children(actions));
    div()
        .id(id)
        .test_support()
        .role(Role::Region)
        .aria_label(title)
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id(SharedString::from(format!("{id}-scroll")))
                .test_support()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .when_some(scroll, |body, scroll| body.track_scroll(scroll))
                .p(spacing(3.))
                .flex()
                .flex_col()
                .gap(spacing(2.))
                .child(heading)
                .child(body),
        )
        .into_any_element()
}

/// A section's title, and the web's caption under it.
pub(super) fn section(title: &'static str, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(spacing(1.))
        .child(text(Variant::Subtitle2, title).text_color(cx.sem().role.text))
}

pub(super) fn caption(content: impl Into<SharedString>, cx: &App) -> Div {
    text(Variant::Caption, content).text_color(cx.sem().role.text_secondary)
}

/// A switch with its label and caption beside it, as `FormControlLabel` lays them out: the kit's
/// switch draws no label of its own.
pub(super) fn switch_row(
    switch: Switch,
    label: impl Into<SharedString>,
    caption: Option<SharedString>,
    cx: &App,
) -> Div {
    let sem = cx.sem();
    div().flex().items_start().gap(px(4.)).child(switch).child(
        div()
            .flex_1()
            .min_w_0()
            // The label's first line centred on the switch's track, as the kit's own choice row.
            .pt(spacing(1.))
            .flex()
            .flex_col()
            .child(text(Variant::Body1, label).text_color(sem.role.text))
            .children(caption.map(|caption| {
                text(Variant::Caption, caption).text_color(sem.role.text_secondary)
            })),
    )
}

/// The web's exclusive `ToggleButtonGroup`, as the kit's segmented tabs. Each option keeps the id
/// `<id>-<label in kebab case>`.
pub(super) fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(T, &'static str)],
    chosen: T,
    on_pick: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let values: Vec<T> = options.iter().map(|&(value, _)| value).collect();
    let items = options
        .iter()
        .map(|&(_, label)| {
            TabItem::new(label).id(format!("{id}-{}", label.to_lowercase().replace(' ', "-")))
        })
        .collect();
    let selected = values
        .iter()
        .position(|&value| value == chosen)
        .unwrap_or(0);
    div().flex().child(
        Tabs::items(id, items, selected)
            .segmented()
            .on_select(move |index, window, cx| on_pick(values[index], window, cx)),
    )
}

/// A label and its value on one line, the value at the right: the web's "App Version:" rows.
pub(super) fn info_row(label: &'static str, value: impl Into<SharedString>, cx: &App) -> Div {
    let sem = cx.sem();
    div()
        .flex()
        .justify_between()
        .gap(spacing(2.))
        .child(
            text(Variant::Body2, label)
                .text_color(sem.role.text_secondary)
                .flex_shrink_0(),
        )
        .child(
            text(Variant::Body2, value)
                .text_color(sem.role.text)
                .min_w_0()
                .text_right(),
        )
}
