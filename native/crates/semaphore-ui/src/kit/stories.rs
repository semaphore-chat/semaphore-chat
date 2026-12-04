//! Every primitive, so a screenshot reviews them all at once, in any theme.

use super::{
    Alert, Avatar, AvatarSize, Badge, Button, ButtonSize, CheckState, Checkbox, Dialog, Icon,
    IconButton, LinearProgress, ListRow, Paper, Pill, Radio, SecondaryTone, SelectField, Severity,
    Skeleton, Slider, Spinner, Switch, Table, TableColumn, TableRow, Tabs, TextField, Tip, Toast,
    Variant, link, select_state, text, text_state,
};
use super::{Menu as KitMenu, MenuItem as KitMenuItem};
use crate::stories::Story;
use crate::theme::{FONT_FAMILY, SemTheme};
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::slider::SliderState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;

struct Gallery {
    username: Entity<InputState>,
    filled: Entity<InputState>,
    failed: Entity<InputState>,
    choice: Entity<SelectState<Vec<SharedString>>>,
    volume: Entity<SliderState>,
    switched: bool,
    checked: bool,
    radio: usize,
    tab: usize,
    dialog: bool,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filled = text_state(window, cx, false);
        filled.update(cx, |state, cx| state.set_value("mike", window, cx));
        Self {
            username: text_state(window, cx, false),
            filled,
            failed: text_state(window, cx, false),
            choice: select_state(
                vec!["Ocean Teal".into(), "Sky Blue".into(), "Deep Indigo".into()],
                Some(1),
                window,
                cx,
            ),
            volume: cx.new(|_| SliderState::new().min(0.).max(100.).default_value(60.)),
            switched: true,
            checked: true,
            radio: 0,
            tab: 0,
            dialog: false,
        }
    }
}

fn section(title: &'static str, secondary: Hsla, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(text(Variant::SectionLabel, title).text_color(secondary))
        .child(body)
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let secondary = sem.role.text_secondary;
        let primary = sem.role.text;
        let view = cx.entity().downgrade();

        let left = div()
            .w(px(420.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(section(
                "Typography",
                secondary,
                div()
                    .flex()
                    .flex_col()
                    .child(text(Variant::H5, "Heading five"))
                    .child(text(Variant::H6, "Heading six"))
                    .child(text(Variant::Body1, "Body one, as messages use"))
                    .child(text(Variant::ListItem, "List item, channel names"))
                    .child(text(Variant::Meta, "Meta, timestamps").text_color(secondary))
                    .child(div().flex().child(link("link", "A link", cx, |_, _| {}))),
            ))
            .child(section(
                "Buttons",
                secondary,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        row()
                            .child(Button::new("b1", "Contained").primary())
                            .child(Button::new("b2", "Outlined").soft())
                            .child(Button::new("b3", "Text").text()),
                    )
                    .child(
                        row()
                            .child(
                                Button::new("b4", "Open")
                                    .primary()
                                    .start_icon(LoungeIcon::ExternalLink)
                                    .size(ButtonSize::Lg),
                            )
                            .child(Button::new("b5", "Disabled").primary().disabled(true))
                            .child(Button::new("b6", "Saving").soft().loading(true))
                            .child(Button::new("open-dialog", "Dialog").soft().on_click({
                                let view = view.clone();
                                move |_, _, cx| {
                                    view.update(cx, |this, cx| {
                                        this.dialog = true;
                                        cx.notify();
                                    })
                                    .ok();
                                }
                            })),
                    )
                    .child(
                        row()
                            .child(Button::new("b7", "Saving").primary().loading(true))
                            .child(Button::new("b8", "Delete").danger())
                            .child(
                                Button::new("b9", "Timeout")
                                    .danger(),
                            ),
                    )
                    .child(
                        row()
                            .child(
                                Button::new("b10", "Delete")
                                    .danger()
                                    .disabled(true),
                            )
                            .child(
                                Button::new("b11", "Timeout")
                                    .danger()
                                    .disabled(true),
                            )
                            .child(
                                Button::new("b12", "Deleting")
                                    .danger()
                                    .loading(true),
                            )
                            .child(
                                Button::new("b13", "Timing out")
                                    .danger()
                                    .loading(true),
                            ),
                    )
                    .child(
                        row()
                            .child(IconButton::new("i1", LoungeIcon::Search, "Search"))
                            .child(IconButton::new("i2", LoungeIcon::Settings, "Settings").small())
                            .child(IconButton::new("i3", LoungeIcon::Pin, "Pin").selected(true))
                            .child(IconButton::new("i4", LoungeIcon::Trash2, "Delete").disabled(true))
                            .child(
                                Icon::new(LoungeIcon::Megaphone)
                                    .size(semaphore_design::lounge::ICON_XL)
                                    .color(sem.role.accent),
                            )
                            .child(Icon::new(LoungeIcon::MicOff).size(18.).color(sem.role.danger)),
                    ),
            ))
            .child(section(
                "Fields",
                secondary,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .pt(px(6.))
                    .child(
                        TextField::new("username", &self.username, "Username")
                            .required(true),
                    )
                    .child(
                        TextField::new("filled", &self.filled, "Filled")
                            .helper("A helper line"),
                    )
                    .child(
                        TextField::new("failed", &self.failed, "Server URL")
                            .error(true)
                            .helper("Couldn't reach that server"),
                    )
                    .child(
                        SelectField::new("accent", &self.choice, "Accent"),
                    ),
            ))
            .child(section(
                "Selection",
                secondary,
                div()
                    .flex()
                    .flex_col()
                    .child(
                        row()
                            .child(Switch::new("s1", "On", self.switched).on_change({
                                let view = view.clone();
                                move |value, _, cx| {
                                    view.update(cx, |this, cx| {
                                        this.switched = value;
                                        cx.notify();
                                    })
                                    .ok();
                                }
                            }))
                            .child(Switch::new("s2", "Off", false))
                            .child(Switch::new("s3", "Disabled", true).disabled(true))
                            .child(Checkbox::new("c1", "Checked", self.checked).on_change({
                                let view = view.clone();
                                move |value, _, cx| {
                                    view.update(cx, |this, cx| {
                                        this.checked = value;
                                        cx.notify();
                                    })
                                    .ok();
                                }
                            }))
                            .child(Checkbox::new("c2", "Off", false)),
                    )
                    .child(
                        div()
                            .w(px(300.))
                            .flex()
                            .flex_col()
                            .child(Checkbox::new("c3", "Partly selected", false)
                                .state(CheckState::Indeterminate))
                            .child(
                                Checkbox::new("c4", "Granted", true)
                                    .description("CREATE_MESSAGE"),
                            )
                            .child(
                                Checkbox::new(
                                    "c5",
                                    "A label long enough that it has to wrap onto several lines before the row runs out of width",
                                    true,
                                )
                                .description("And a caption under the label, muted and smaller"),
                            )
                            .child(
                                Checkbox::new("c6", "Partly selected, off", false)
                                    .state(CheckState::Indeterminate)
                                    .description("You don't have permission")
                                    .disabled(true),
                            )
                            .child(Checkbox::new("c7", "Box only", false).label_hidden()),
                    )
                    .child(row().children((0..3).map(|index| {
                        let view = view.clone();
                        Radio::new(
                            ("radio", index),
                            ["One", "Two", "Three"][index],
                            self.radio == index,
                        )
                        .on_select(move |_, cx| {
                            view.update(cx, |this, cx| {
                                this.radio = index;
                                cx.notify();
                            })
                            .ok();
                        })
                    })))
                    .child(
                        div()
                            .w(px(240.))
                            .py(px(8.))
                            .child(Slider::new(&self.volume, "Volume")),
                    ),
            ));

        let right = div()
            .flex_1()
            .min_w(px(360.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(section(
                "Tabs",
                secondary,
                Tabs::new(
                    "tabs",
                    vec!["Overview".into(), "Members".into(), "Roles".into()],
                    self.tab,
                )
                .on_select({
                    let view = view.clone();
                    move |index, _, cx| {
                        view.update(cx, |this, cx| {
                            this.tab = index;
                            cx.notify();
                        })
                        .ok();
                    }
                }),
            ))
            .child(section(
                "List rows",
                secondary,
                Paper::new()
                    .p(px(8.))
                    .child(
                        ListRow::new("l1", "Selected row")
                            .selected(true)
                            .leading(Icon::new(LoungeIcon::Hash).size(18.).color(sem.role.accent)),
                    )
                    .child(
                        ListRow::new("l2", "A row with a very long name that has to stop before the badge at its end")
                            .secondary("And a secondary line")
                            .leading(Avatar::new("AB").size(AvatarSize::Sm).colour(sem.roles.accent))
                            .trailing(Badge::new("3 unread").count(3)),
                    )
                    .child(ListRow::new("l3", "Disabled row").disabled(true)),
            ))
            .child(section(
                "Avatars, badges and chips",
                secondary,
                row()
                    .gap(px(16.))
                    .child(Badge::new("32 unread").count(32).on(Avatar::new("MI").size(crate::kit::AvatarSize::Lg)))
                    .child(
                        Badge::new("150 unread")
                            .count(150)
                            .on(Avatar::new("NC").colour(sem.roles.warning)),
                    )
                    .child(Avatar::new("PF").size(AvatarSize::Sm).colour(sem.roles.positive))
                    .child(Pill::new("Connected"))
                    .child(Pill::new("With icon").icon(LoungeIcon::Check))
                    .child(Badge::new("7 unread").count(7)),
            ))
            .child(section(
                "Progress and skeleton",
                secondary,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(LinearProgress::new("p1", Some(60.), "Upload"))
                    .child(
                        row()
                            .gap(px(16.))
                            .child(Spinner::new("spin").size(crate::kit::IconSize::Xl))
                            .child(Skeleton::circle("sk1", crate::kit::AvatarSize::Md))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(Skeleton::text("sk2", 1).width(relative(0.6)).line(crate::kit::SkeletonLine::Meta))
                                    .child(Skeleton::text("sk3", 1).width(relative(0.4)).line(crate::kit::SkeletonLine::Small)),
                            ),
                    ),
            ))
            .child(section(
                "Alerts",
                secondary,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(Alert::new("kit-stories-alert-1", Severity::Danger, "Login failed. Please try again."))
                    .child(Alert::new("kit-stories-alert-2", Severity::Warning, "Your session expires soon."))
                    .child(Alert::new("kit-stories-alert-3", Severity::Info, "You've been signed out."))
                    .child(Alert::new("kit-stories-alert-4", Severity::Success, "Saved.")),
            ))
            .child(section(
                "Table",
                secondary,
                Paper::new().child(Table::new(
                    "Members",
                    vec![
                        TableColumn::new("name", "Name"),
                        TableColumn::new("role", "Role"),
                        TableColumn::new("joined", "Joined"),
                    ],
                    vec![
                        TableRow::new("mike")
                            .text("name", "Mike")
                            .text("role", "Owner")
                            .text("joined", "Sep 16"),
                        TableRow::new("priya")
                            .text("name", "Priya Nilsson")
                            .text("role", "Member")
                            .text("joined", "Sep 18"),
                    ],
                )),
            ))
            .child(section(
                "Menu, tooltip and toast",
                secondary,
                row()
                    .gap(px(16.))
                    .items_start()
                    .child(KitMenu::new(
                        "Actions",
                        vec![
                        KitMenuItem::new("m1", "Edit", |_, _| {}),
                        KitMenuItem::new("m2", "Disabled", |_, _| {}).disabled(true),
                        KitMenuItem::new("m3", "Delete", |_, _| {}).destructive(),
                        KitMenuItem::new("m4", "Kick", |_, _| {}).icon(LoungeIcon::UserMinus),
                        KitMenuItem::new("m5", "Timeout", |_, _| {})
                            .icon(LoungeIcon::Timer)
                            .secondary("Last try failed: the call timed out")
                            .secondary_tone(SecondaryTone::Error),
                        KitMenuItem::new("m6", "Ban", |_, _| {})
                            .icon(LoungeIcon::Ban)
                            .destructive()
                            .secondary("You don't have permission")
                            .disabled(true),
                        KitMenuItem::new("m7", "Pin message", |_, _| {})
                            .icon(LoungeIcon::Pin)
                            .secondary("In progress\u{2026}")
                            .min_height(48.),
                    ],
                    ))
                    .child(cx.new(|_| Tip("A tooltip".into())))
                    .child(
                        Toast::new("message-sent", "Message sent").action("Undo", |_, _| {}),
                    ),
            ));

        div()
            .id("gallery")
            .relative()
            .size_full()
            .font_family(FONT_FAMILY)
            .bg(sem.role.ground)
            .text_color(primary)
            .child(
                div()
                    .id("gallery-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .p(px(24.))
                    .flex()
                    .flex_wrap()
                    .gap(px(32.))
                    .child(left)
                    .child(right),
            )
            .when(self.dialog, |gallery| {
                let view = view.clone();
                let close = view.clone();
                gallery.child(
                    Dialog::new("leave-this-community-dialog", "Leave this community?")
                        .body(text(
                            Variant::Body1,
                            "You'll lose access to its channels until someone invites you back.",
                        ))
                        .action(Button::new("dialog-cancel", "Cancel").text().on_click(
                            move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    this.dialog = false;
                                    cx.notify();
                                })
                                .ok();
                            },
                        ))
                        .action(Button::new("dialog-ok", "Leave").quiet_danger())
                        .on_close(move |_, cx| {
                            close
                                .update(cx, |this, cx| {
                                    this.dialog = false;
                                    cx.notify();
                                })
                                .ok();
                        }),
                )
            })
    }
}

/// Japanese, Chinese and Korean in every type size, a CJK name beside a Latin one, and a long
/// line that wraps: the rig image's Noto CJK font, so these shots show glyphs, not boxes.
struct Cjk;

impl Render for Cjk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let line = |variant: Variant, label: &'static str, sample: &'static str| {
            div()
                .flex()
                .gap(px(16.))
                .items_baseline()
                .child(
                    div()
                        .w(px(120.))
                        .flex_shrink_0()
                        .child(text(Variant::Caption, label).text_color(sem.role.text_secondary)),
                )
                .child(div().flex_1().min_w_0().child(text(variant, sample)))
        };
        div()
            .id("kit-cjk")
            .size_full()
            .bg(sem.role.ground)
            .text_color(sem.role.text)
            .font_family(FONT_FAMILY)
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(line(Variant::H5, "H5 · Japanese", "日本語のチャンネル"))
            .child(line(Variant::H6, "H6 · Chinese", "简体中文 · 繁體中文"))
            .child(line(Variant::Body1, "Body1 · Korean", "한국어 메시지를 보냈습니다"))
            .child(line(Variant::Body2, "Body2 · mixed", "Ban 山田太郎 (yamada_t) for 1 week"))
            .child(line(
                Variant::Caption,
                "Caption",
                "あなたは「カウチ協同組合」から削除されました",
            ))
            .child(
                div().max_w(px(420.)).child(text(
                    Variant::Body1,
                    "長いメッセージは折り返されます。モデレーターが理由を入力すると、ここに表示されます。\
                     这是一条很长的消息，用来检查自动换行。",
                )),
            )
    }
}

/// Every icon of the design system's set, named, at the four icon sizes: each must draw, in the
/// text colour.
struct LoungeIcons;

impl Render for LoungeIcons {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use semaphore_design::lounge::{ICON_LG, ICON_MD, ICON_SM, ICON_XS};
        let sem = cx.sem().clone();
        div()
            .id("kit-lounge-icons")
            .size_full()
            .overflow_y_scroll()
            .bg(sem.role.surface)
            .text_color(sem.role.text)
            .font_family(FONT_FAMILY)
            .p(px(16.))
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(LoungeIcon::ALL.into_iter().map(|icon| {
                div()
                    .w(px(112.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().flex().items_end().gap(px(6.)).children(
                        [ICON_XS, ICON_SM, ICON_MD, ICON_LG].map(|size| Icon::new(icon).size(size)),
                    ))
                    .child(text(Variant::Xs, icon.name()).text_color(sem.role.text_secondary))
            }))
    }
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("kit-gallery", |_, window, cx| {
            cx.new(|cx| Gallery::new(window, cx)).into()
        }),
        Story::new("kit-cjk", |_, _, cx| cx.new(|_| Cjk).into()),
        Story::new("kit-lounge-icons", |_, _, cx| {
            cx.new(|_| LoungeIcons).into()
        }),
    ]
}
