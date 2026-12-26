//! A voice room in the community's left island, Discord-style (native diverges from the web's
//! `VoiceRoomCard` here): a channel row like the text channels' (a speaker icon and the name, the
//! same hit area and hover), and under it one row per person in the room. The row on screen is
//! selected; the room you are connected to elsewhere is strong, its speaker in the positive colour.
//!
//! A click on the row joins the room (when you aren't in it and may) and opens its route; in the
//! room already, it only opens the route. The room you are in is the selected row. Leaving is the
//! call bar's. A right-click on a person's row asks for their participant menu, as a tile's does.
//! The row keeps the old id, `channel-<id>`; a speaker's avatar keeps
//! `voice-user-speaking-<id>`, which the voice steps wait on.

use super::{Act, Retry, RoomPerson, column, text_line};
use crate::kit::{
    Avatar, AvatarSize, Button, ButtonSize, Icon, IconSize, ListRow, Pill, PillButton, PillSize,
    PillTone, Presence, RowSize, Spinner, tipped_mark,
};
use crate::theme::SemTheme;
use crate::voice::StreamKind;
use crate::voice::voice_mark;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{self as t, ICON_SM, SPACE_SM, SPACE_XS};
use semaphore_design::{LoungeIcon, person_colour};
use std::collections::HashSet;
use std::rc::Rc;

type MenuAct = Rc<dyn Fn(&str, Point<Pixels>, &mut Window, &mut App)>;
/// Watch (`true`) or stop watching (`false`) one of a person's streams, by user id.
pub type WatchAct = Rc<dyn Fn(&str, StreamKind, bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct VoiceRoomCard {
    state: RoomPeople,
    id: String,
    name: SharedString,
    people: Vec<RoomPerson>,
    you: Option<String>,
    speaking: HashSet<String>,
    you_are_here: bool,
    open: bool,
    can_join: bool,
    joining: bool,
    on_join: Option<Act>,
    on_open: Option<Act>,
    on_menu: Option<MenuAct>,
    on_watch: Option<WatchAct>,
}

impl VoiceRoomCard {
    /// `id` is the room's channel id.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<SharedString>,
        people: Vec<RoomPerson>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            people,
            state: RoomPeople::Known,
            you: None,
            speaking: HashSet::new(),
            you_are_here: false,
            open: false,
            can_join: true,
            joining: false,
            on_join: None,
            on_open: None,
            on_menu: None,
            on_watch: None,
        }
    }

    /// Your user id, to say "You".
    /// Loading or failed: said under the room's row, so it does not look empty.
    pub fn people_state(mut self, state: RoomPeople) -> Self {
        self.state = state;
        self
    }

    pub fn you(mut self, you: Option<String>) -> Self {
        self.you = you;
        self
    }

    /// Who is talking: known only in your own room.
    pub fn speaking(mut self, speaking: HashSet<String>) -> Self {
        self.speaking = speaking;
        self
    }

    /// This device is in the room's call.
    pub fn you_are_here(mut self, here: bool) -> Self {
        self.you_are_here = here;
        self
    }

    /// The room's route is the one on screen: the selected row.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Join is allowed here (the CONNECT permission).
    pub fn can_join(mut self, can: bool) -> Self {
        self.can_join = can;
        self
    }

    /// Your join to this room is running.
    pub fn joining(mut self, joining: bool) -> Self {
        self.joining = joining;
        self
    }

    pub fn on_join(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_join = Some(Rc::new(handler));
        self
    }

    /// The row opens the room's route (after `on_join`, when it joins).
    pub fn on_open(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// A right-click on a person's row, at a window position.
    pub fn on_menu(
        mut self,
        handler: impl Fn(&str, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_menu = Some(Rc::new(handler));
        self
    }

    /// The Live button and the camera button of a person in your room: watch that stream, or stop.
    /// Without it they are marks only.
    pub fn on_watch(
        mut self,
        handler: impl Fn(&str, StreamKind, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_watch = Some(Rc::new(handler));
        self
    }
}

/// What a watch control is called, and what it does next: "Watch Ann's screen" while it isn't
/// watched, "Stop watching Ann's screen" while it is.
pub fn watch_label(name: &str, kind: StreamKind, watching: bool) -> String {
    let what = match kind {
        StreamKind::Screen => "screen",
        StreamKind::Camera => "camera",
    };
    if watching {
        format!("Stop watching {name}'s {what}")
    } else {
        format!("Watch {name}'s {what}")
    }
}

/// Whether the room's people are known, for the line that says they aren't.
#[derive(Debug, Clone, Default)]
pub enum RoomPeople {
    #[default]
    Known,
    Loading,
    /// The read failed: the line offers Try again.
    Failed(Retry),
}

const PEOPLE_LOADING: &str = "Loading people";
const PEOPLE_FAILED: &str = "Couldn't load who's here";

/// Indent of a person's row: under the channel name, past the row's icon.
const PERSON_INDENT: f32 = 28.;
/// A person's row height.
const PERSON_ROW: f32 = 28.;

impl RenderOnce for VoiceRoomCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let here = self.you_are_here;
        let joins = !here && self.can_join;
        let (join, open) = (self.on_join.clone(), self.on_open.clone());
        let label = if here {
            format!("{}, open the room", self.name)
        } else if joins {
            format!("Join {}", self.name)
        } else {
            format!("{}, you can't join this room", self.name)
        };
        let icon = if !here && !self.can_join {
            LoungeIcon::Lock
        } else {
            LoungeIcon::Volume2
        };
        let row = ListRow::new(
            SharedString::from(format!("channel-{}", self.id)),
            self.name.clone(),
        )
        .size(RowSize::Sm)
        // On screen: the selected pill, as a text channel's. Connected elsewhere: strong, with
        // the speaker in the positive colour, so the open channel stays the only pill.
        .selected(self.open)
        .strong(here && !self.open)
        .leading({
            let glyph = if here && !self.open {
                Icon::new(icon).color(sem.role.positive)
            } else {
                Icon::new(icon)
            };
            if icon == LoungeIcon::Lock {
                tipped_mark(
                    SharedString::from(format!("channel-locked-{}", self.id)),
                    glyph,
                    "You can't join this room",
                )
                .into_any_element()
            } else {
                glyph.into_any_element()
            }
        })
        .label(label)
        // Joining: a spinner, but the row still opens the room (ListRow's `busy` would ignore
        // the press).
        .when(self.joining, |row| {
            row.trailing(
                Spinner::new(ElementId::Name(format!("channel-{}-busy", self.id).into()))
                    .size(IconSize::Sm),
            )
        })
        .on_click(move |window, cx| {
            if joins && let Some(join) = &join {
                join(window, cx);
            }
            if let Some(open) = &open {
                open(window, cx);
            }
        });
        let you = self.you.as_deref();
        let on_menu = self.on_menu.clone();
        let people = self.people.iter().map(|person| {
            let speaking = here && self.speaking.contains(&person.id);
            let face = Avatar::new(person.name.clone())
                .size(AvatarSize::Xs)
                .colour(person_colour(Some(&person.id)))
                .file(person.file.as_deref())
                .presence(speaking.then_some(Presence::Speaking))
                .decorative(true);
            // The old voice row's id for a speaker's ring, which the voice steps wait on.
            let face = if speaking {
                div()
                    .id(SharedString::from(format!(
                        "voice-user-speaking-{}",
                        person.id
                    )))
                    .test_support()
                    .flex()
                    .child(face)
                    .into_any_element()
            } else {
                face.into_any_element()
            };
            let name = if you == Some(person.id.as_str()) {
                format!("{}{}", person.name, semaphore_core::wording::YOU_SUFFIX)
            } else {
                person.name.clone()
            };
            let mut marks: Vec<AnyElement> = Vec::new();
            // Without an owner (a story) the buttons are there and do nothing.
            let watch = person.watchable.then(|| {
                self.on_watch
                    .clone()
                    .unwrap_or_else(|| Rc::new(|_, _, _, _, _| {}))
            });
            if person.camera && person.watchable {
                let mark = match &watch {
                    Some(watch) => {
                        let (act, user) = (watch.clone(), person.id.clone());
                        let (watching, label) = (
                            person.watching_camera,
                            watch_label(&person.name, StreamKind::Camera, person.watching_camera),
                        );
                        let button = PillButton::new(
                            SharedString::from(format!("room-watch-camera-{}", person.id)),
                            label.clone(),
                        )
                        .icon(LoungeIcon::Video)
                        .pressed(watching)
                        .on_click(move |_, window, cx| {
                            act(&user, StreamKind::Camera, !watching, window, cx)
                        });
                        button.into_any_element()
                    }
                    None => tipped_mark(
                        SharedString::from(format!("room-camera-on-{}", person.id)),
                        Icon::new(LoungeIcon::Video)
                            .size(ICON_SM)
                            .color(sem.role.text_secondary),
                        "Camera on",
                    )
                    .into_any_element(),
                };
                marks.push(mark);
            }
            if person.streaming {
                marks.push(match &watch {
                    Some(watch) => {
                        let (act, user) = (watch.clone(), person.id.clone());
                        let (watching, label) = (
                            person.watching_screen,
                            watch_label(&person.name, StreamKind::Screen, person.watching_screen),
                        );
                        // The Live pill, clickable: watching, it fills and shows an eye.
                        let button = PillButton::new(
                            SharedString::from(format!("room-watch-screen-{}", person.id)),
                            label.clone(),
                        )
                        .text("Live")
                        .tip(Some(label.clone()))
                        .tone(PillTone::Danger)
                        .pressed(watching)
                        .when(watching, |button| button.icon(LoungeIcon::Eye))
                        .on_click(move |_, window, cx| {
                            act(&user, StreamKind::Screen, !watching, window, cx)
                        });
                        button.into_any_element()
                    }
                    None => Pill::new("Live")
                        .tone(PillTone::Danger)
                        .size(PillSize::Sm)
                        .into_any_element(),
                });
            }
            // A moderator's mute is amber and says so; your own of them is apart from theirs.
            if person.muted {
                let (color, label) = if person.server_muted {
                    (sem.role.warning, "Muted by a moderator")
                } else {
                    (sem.role.text_secondary, "Muted")
                };
                marks.push(voice_mark(
                    format!("room-muted-{}", person.id),
                    LoungeIcon::MicOff,
                    color,
                    label,
                ));
            }
            if person.deafened {
                marks.push(voice_mark(
                    format!("room-deafened-{}", person.id),
                    LoungeIcon::HeadphoneOff,
                    sem.role.text_secondary,
                    "Deafened",
                ));
            }
            if person.muted_for_you {
                marks.push(voice_mark(
                    format!("room-muted-for-you-{}", person.id),
                    LoungeIcon::VolumeX,
                    sem.role.text_secondary,
                    "Muted for you",
                ));
            }
            if let Some(replay) = &person.replay {
                marks.push(voice_mark(
                    format!("room-replay-{}", person.id),
                    LoungeIcon::History,
                    sem.role.text_secondary,
                    replay.clone(),
                ));
            }
            let menu_id = person.id.clone();
            div()
                .id(SharedString::from(format!(
                    "room-person-{}-{}",
                    self.id, person.id
                )))
                .test_support()
                .when_some(on_menu.clone(), |wrapper, menu| {
                    let id = menu_id.clone();
                    wrapper.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                        cx.stop_propagation();
                        menu(&id, event.position, window, cx);
                    })
                })
                .min_h(px(PERSON_ROW))
                .pl(px(PERSON_INDENT))
                .pr(px(SPACE_SM))
                .flex()
                .items_center()
                .gap(px(SPACE_SM))
                .min_w_0()
                .child(face)
                .child(
                    text_line(t::TEXT_META, name)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(if speaking {
                            sem.role.text
                        } else {
                            sem.role.text_secondary
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .children(marks),
                )
        });
        let line = || div().pl(px(PERSON_INDENT)).min_h(px(PERSON_ROW));
        let state = match self.state {
            RoomPeople::Known => None,
            // Only while there is nobody to show: a refetch over known people is not news.
            RoomPeople::Loading if self.people.is_empty() => Some(
                line()
                    .id(SharedString::from(format!("room-{}-loading", self.id)))
                    .test_support()
                    .role(Role::Status)
                    .aria_label(PEOPLE_LOADING)
                    .flex()
                    .items_center()
                    .gap(px(SPACE_SM))
                    .child(
                        Spinner::new(ElementId::Name(format!("room-{}-spinner", self.id).into()))
                            .size(IconSize::Sm),
                    )
                    .child(
                        text_line(t::TEXT_META, PEOPLE_LOADING)
                            .truncate()
                            .text_color(sem.role.text_secondary),
                    )
                    .into_any_element(),
            ),
            RoomPeople::Loading => None,
            RoomPeople::Failed(retry) => Some(
                line()
                    .id(SharedString::from(format!("room-{}-failed", self.id)))
                    .test_support()
                    .role(Role::Status)
                    .aria_label(PEOPLE_FAILED)
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(
                        text_line(t::TEXT_META, PEOPLE_FAILED)
                            .truncate()
                            .text_color(sem.role.danger),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("room-{}-retry", self.id)),
                            "Try again",
                        )
                        .text()
                        .size(ButtonSize::Sm)
                        .on_click(move |_, window, cx| (retry.0)(window, cx)),
                    )
                    .into_any_element(),
            ),
        };
        column()
            .id(SharedString::from(format!("room-{}", self.id)))
            .test_support()
            .child(row)
            .children(people)
            .children(state)
    }
}
