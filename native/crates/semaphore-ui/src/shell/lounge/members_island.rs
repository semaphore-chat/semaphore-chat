//! "Who's around": the community's members in the right region (design §3.4, the web's
//! `MembersIsland`), an island at wide and a Sheet below (the template). Discord's groups: one per
//! role ("Admin — 3": its online members), "Online — N" (online, no role) and "Offline — N"
//! (everyone offline, greyed: the avatar fades and the name takes the dim ink, which keeps 4.5:1).
//! Each row shows the role, the status text or the voice room they are in. A row opens the member's
//! profile.
//!
//! Native: no "Show more" (core lists one page) and no "Seen 2h ago" (core has no last-seen); a
//! truncated list says so under the heading. A right-click on a row asks for the moderation menu,
//! as W5's members panel did. Row ids are `member-<id>`.

use super::lines::{MemberGroup, MemberGroups, around_line, grouped, listed_notice, member_line};
use super::{Face, IdAct, MemberSummary, Rows, column, focused, text_line};
use crate::kit::{Avatar, AvatarSize, Button, ListRow, Pill, PillSize, Presence, RowSize};
use crate::shell::press::{LONG_PRESS, Press, moved_too_far};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{self as t, SPACE_LG, SPACE_XS};
use semaphore_design::person_colour;
use std::collections::HashMap;
use std::rc::Rc;

type MenuAct = Rc<dyn Fn(&str, Point<Pixels>, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MembersIsland {
    groups: MemberGroups,
    around: Option<u32>,
    truncated: bool,
    online_truncated: bool,
    /// The community or channel listed: "Show more" starts over for another.
    scope: SharedString,
    face: Face,
    on_profile: Option<IdAct>,
    on_menu: Option<MenuAct>,
    scroll: Option<ScrollHandle>,
}

impl MembersIsland {
    pub fn new(groups: MemberGroups, face: Face) -> Self {
        Self {
            groups,
            around: None,
            truncated: false,
            online_truncated: false,
            scope: SharedString::default(),
            face,
            on_profile: None,
            on_menu: None,
            scroll: None,
        }
    }

    /// Online members in the whole community; none when no source knows it.
    pub fn around(mut self, count: Option<u32>) -> Self {
        self.around = count;
        self
    }

    /// The community has more members than these.
    pub fn truncated(mut self, truncated: bool) -> Self {
        self.truncated = truncated;
        self
    }

    /// The server left online members out of the list.
    pub fn online_truncated(mut self, truncated: bool) -> Self {
        self.online_truncated = truncated;
        self
    }

    pub fn scope(mut self, scope: impl Into<SharedString>) -> Self {
        self.scope = scope.into();
        self
    }

    pub fn on_profile(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_profile = Some(Rc::new(handler));
        self
    }

    /// A right-click on a row, at a window position.
    pub fn on_menu(
        mut self,
        handler: impl Fn(&str, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_menu = Some(Rc::new(handler));
        self
    }

    /// The handle of the island or sheet the list scrolls in: a row that takes focus is
    /// brought into view.
    pub fn scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = Some(handle.clone());
        self
    }
}

/// An offline member's avatar (the kit's disabled opacity, the web's `tokens.state.disabled`); the
/// name is dimmed by `muted`, an ink that keeps 4.5:1, not by an alpha.
const OFFLINE_AVATAR_OPACITY: f32 = 0.5;

/// A group's rows drawn at first, and added by each "Show more": the list isn't windowed.
pub(crate) const GROUP_ROWS: usize = 100;

/// How many rows each group shows beyond the first `GROUP_ROWS`, and the row "Show more" just
/// added first, to take focus once it is drawn.
#[derive(Default)]
struct Limits {
    more: HashMap<String, usize>,
    focus: Option<String>,
}

/// A member's dot: offline, away when idle, else online.
pub(crate) fn member_presence(member: &MemberSummary) -> Presence {
    if !member.online {
        Presence::Offline
    } else if member.idle {
        Presence::Away
    } else {
        Presence::Online
    }
}

fn member_row(
    member: &MemberSummary,
    rows: &Rows,
    on_profile: Option<IdAct>,
    on_menu: Option<MenuAct>,
    press: Option<&Entity<Pressing>>,
    cx: &App,
) -> AnyElement {
    let offline = !member.online;
    let mut row = ListRow::new(
        SharedString::from(format!("member-row-{}", member.id)),
        member.name.clone(),
    )
    .size(RowSize::Lg)
    .muted(offline)
    .primary_colour(cx.sem().role_colour(member.colour.as_deref()))
    .leading(
        div()
            .when(offline, |avatar| avatar.opacity(OFFLINE_AVATAR_OPACITY))
            .child(
                Avatar::new(member.name.clone())
                    .size(AvatarSize::Md)
                    .colour(person_colour(Some(&member.id)))
                    .file(member.file.as_deref())
                    .presence(member_presence(member))
                    .decorative(true),
            ),
    );
    if let Some(line) = member_line(member) {
        row = row.secondary(line);
    }
    let state = if offline {
        "offline"
    } else if member.idle {
        "idle"
    } else {
        "online"
    };
    row = row.trailing_label(match &member.role {
        Some(role) => format!("{role}, {state}"),
        None => state.to_owned(),
    });
    if let Some(role) = &member.role {
        row = row
            .cap_trailing(true)
            .trailing(Pill::new(role.clone()).size(PillSize::Sm));
    }
    if let Some(open) = on_profile {
        let id = member.id.clone();
        let press = press.cloned();
        row = row.on_click(move |window, cx| {
            // The release of a long press that opened the menu isn't a click.
            if let Some(press) = &press
                && press.update(cx, |state, _| state.take_fired(&id))
            {
                return;
            }
            open(&id, window, cx)
        });
    }
    let row = focused(row, rows, &member.id, cx);
    let id = member.id.clone();
    let long_press = press.cloned().zip(on_menu.clone());
    div()
        .id(SharedString::from(format!("member-{}", member.id)))
        .test_support()
        .when_some(on_menu, |wrapper, menu| {
            let id = id.clone();
            wrapper.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                menu(&id, event.position, window, cx);
            })
        })
        // On a phone a long press opens the menu, as the web's `useLongPress` (W5).
        .when_some(long_press, |wrapper, (press, menu)| {
            let (down, moved, left) = (press.clone(), press.clone(), press);
            wrapper
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    start_press(&down, &id, event.position, menu.clone(), window, cx);
                })
                .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
                    moved.update(cx, |state, _| state.drag_to(event.position));
                })
                .on_hover(move |hovered, _, cx| {
                    if !*hovered {
                        left.update(cx, |state, _| state.cancel());
                    }
                })
        })
        .child(row)
        .into_any_element()
}

/// A press on a member row, on a phone, until it is released, dragged or long enough.
#[derive(Default)]
pub(crate) struct Pressing {
    press: Option<Press>,
    timer: Option<Task<()>>,
}

impl Pressing {
    /// The menu opened from `id`'s press: its release is swallowed once.
    /// A click ends the press, whatever it was: the press and its timer go (a short tap must not
    /// open the menu after the profile). Whether the menu had opened from `id`'s press, so its
    /// release is swallowed.
    fn take_fired(&mut self, id: &str) -> bool {
        let fired = self
            .press
            .as_ref()
            .is_some_and(|press| press.fired && press.user_id == id);
        self.press = None;
        self.timer = None;
        fired
    }

    fn drag_to(&mut self, at: Point<Pixels>) {
        if self
            .press
            .as_ref()
            .is_some_and(|press| !press.fired && moved_too_far(press.at, at))
        {
            self.cancel();
        }
    }

    fn cancel(&mut self) {
        if self.press.as_ref().is_some_and(|press| !press.fired) {
            self.press = None;
            self.timer = None;
        }
    }
}

fn start_press(
    state: &Entity<Pressing>,
    id: &str,
    at: Point<Pixels>,
    menu: MenuAct,
    window: &mut Window,
    cx: &mut App,
) {
    let weak = state.downgrade();
    let user_id = id.to_owned();
    let timer = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(LONG_PRESS).await;
        cx.update(|window, cx| {
            let Some(state) = weak.upgrade() else { return };
            let due = state.update(cx, |state, _| match &mut state.press {
                Some(press) if press.user_id == user_id && !press.fired => {
                    press.fired = true;
                    Some(press.at)
                }
                _ => None,
            });
            if let Some(at) = due {
                menu(&user_id, at, window, cx);
            }
        })
        .ok();
    });
    state.update(cx, |state, _| {
        state.press = Some(Press {
            user_id: id.to_owned(),
            at,
            fired: false,
        });
        state.timer = Some(timer);
    });
}

impl RenderOnce for MembersIsland {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let secondary = cx.sem().role.text_secondary;
        let groups = &self.groups.groups;
        // A phone's long press (W5), kept while the island is drawn.
        let phone = crate::kit::WidthRange::current(window).is_phone();
        let press = window.use_keyed_state("members-press", cx, |_, _| Pressing::default());
        let limits = window.use_keyed_state(
            SharedString::from(format!("members-limits-{}", self.scope)),
            cx,
            |_, _| Limits::default(),
        );
        let shown_of = |group: &MemberGroup| {
            let more = limits.read(cx).more.get(&group.key).copied().unwrap_or(0);
            group.members.len().min(GROUP_ROWS + more)
        };
        let shown_counts: Vec<usize> = groups.iter().map(shown_of).collect();
        let rows = Rows::new(
            "members-list",
            groups
                .iter()
                .zip(&shown_counts)
                .flat_map(|(group, shown)| &group.members[..*shown])
                .map(|member| (member.id.clone(), member.name.clone()))
                .collect(),
            None,
            self.scroll.clone(),
            window,
            cx,
        );
        eprintln!(
            "render pending={:?} focused={:?}",
            limits.read(cx).focus,
            window.focused(cx)
        );
        if let Some(id) = limits.update(cx, |limits, _| limits.focus.take())
            && let Some((handle, _)) = rows.focus(&id)
        {
            // After the frame: the row it belongs to is in the tree by then.
            window.defer(cx, move |window, cx| window.focus(&handle, cx));
        }
        let sections: Vec<AnyElement> = groups
            .iter()
            .zip(&shown_counts)
            .filter(|(group, _)| !group.members.is_empty())
            .map(|(group, &shown)| {
                let count = group.total.unwrap_or(group.members.len() as u32);
                column()
                    .gap(px(SPACE_XS))
                    .child(
                        text_line(
                            t::TEXT_SECTION,
                            format!("{} — {}", group.title, grouped(count)),
                        )
                        .text_color(secondary),
                    )
                    .children(group.members[..shown].iter().map(|member| {
                        member_row(
                            member,
                            &rows,
                            self.on_profile.clone(),
                            self.on_menu.clone(),
                            phone.then_some(&press),
                            cx,
                        )
                    }))
                    .when(shown < group.members.len(), |section| {
                        let (limits, key) = (limits.clone(), group.key.clone());
                        let first_new = group.members[shown].id.clone();
                        section.child(
                            div().child(
                                Button::new(
                                    SharedString::from(format!("members-more-{}", group.key)),
                                    "Show more",
                                )
                                .accessibility_label(format!("Show more {} members", group.title))
                                .soft()
                                .on_click(move |_, _, cx| {
                                    limits.update(cx, |limits, cx| {
                                        *limits.more.entry(key.clone()).or_default() += GROUP_ROWS;
                                        limits.focus = Some(first_new.clone());
                                        cx.notify();
                                    });
                                }),
                            ),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        let notice = listed_notice(self.truncated, self.online_truncated, &self.groups);
        let line = around_line(self.around);
        column()
            .gap(px(SPACE_LG))
            .child(
                column()
                    .gap(px(SPACE_XS))
                    .child(text_line(t::TEXT_TITLE, "Who's around"))
                    .when_some(line, |heading, line| {
                        heading.child(text_line(t::TEXT_META, line).text_color(secondary))
                    })
                    .when_some(notice, |heading, notice| {
                        heading.child(text_line(t::TEXT_META, notice).text_color(secondary))
                    }),
            )
            .child(
                self.face
                    .view("members-load")
                    .lines(8)
                    .empty("No members yet. People show here once they join.")
                    .error_title("Couldn't load members")
                    .content(rows.keys(column()).gap(px(SPACE_LG)).children(sections)),
            )
    }
}
