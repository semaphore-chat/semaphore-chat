//! The menu on someone in a voice room (a right-click on their tile or their row in the channel
//! list): the web's `VoiceUserContextMenu.tsx`.
//!
//! "View Profile" for anyone. For someone else: "Mute for Me" and a volume up to 200%, plus, while
//! their screen share carries audio, a second slider for that audio alone (the web's
//! `ScreenShareVolumeControl`; only in your own call). A moderator in a channel room also gets
//! "Server Mute" (or "Server Unmute", only in your own call) and "Kick", as
//! `VoiceModerationCaps` allows. Kick hands the member to the owner, who asks first with W5's
//! moderation kick dialog (`moderation::ModerationDialog`, as `KickConfirmDialog.tsx`).
//!
//! The owner places it at the pointer (`set_position`), drops it on `Close`, and calls core for
//! everything else. A refused server mute is the owner's to show (a toast): the menu has closed by
//! then, as on the web.

use super::model::display_name;
use crate::kit::{Icon, Slider, Variant, text};
use crate::moderation::format::duration_label;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    ParticipantView, TIMEOUT_PRESETS_SECONDS, UserView, VoiceModerationCaps,
};
use semaphore_design::LoungeIcon;
use std::cell::Cell;
use std::rc::Rc;

pub const MAX_VOLUME: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParticipantMenuEvent {
    ViewProfile {
        user_id: String,
    },
    /// The slider moved, or "Mute for Me"/"Unmute for Me": `Core::set_participant_volume`.
    SetVolume {
        identity: String,
        percent: u32,
    },
    /// The screen share slider moved: `Core::set_screen_share_volume`.
    SetScreenShareVolume {
        identity: String,
        percent: u32,
    },
    /// `Core::server_mute`. The menu closes with it.
    ServerMute {
        identity: String,
        mute: bool,
    },
    /// "Kick": the owner opens the moderation kick dialog for them (the menu closes with it).
    Kick {
        user: UserView,
    },
    /// A length from the Timeout submenu: the owner times them out at once (with an Undo toast).
    Timeout {
        user: UserView,
        seconds: u32,
    },
    /// "Remove Timeout", while they're timed out: lifted at once.
    RemoveTimeout {
        user: UserView,
    },
    /// "Ban…": the owner opens the moderation ban dialog for them.
    Ban {
        user: UserView,
    },
    /// Done with: a press outside, Escape, an action that closes it, or the confirm cancelled.
    Close,
}

/// What the member list's moderation menu would offer on them (`ModerationTargetView`): its
/// checks (permission, rank, not yourself) are the server's, so the menu shows what it allows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VoiceMenuModeration {
    pub can_timeout: bool,
    pub can_remove_timeout: bool,
    pub can_ban: bool,
    /// They're timed out now: "Remove Timeout" stands in for "Timeout ›".
    pub timed_out: bool,
}

/// Everything the menu shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParticipantMenuModel {
    pub participant: ParticipantView,
    /// How loud they play here, 0 to 200. Core's `ParticipantView` will carry it.
    pub volume_percent: u32,
    /// The same for the audio of their screen share, 0 to 200.
    pub screen_share_volume_percent: u32,
    /// `Core::voice_moderation_caps(channel_id)`. Server mute is shown only in your own call.
    pub caps: VoiceModerationCaps,
    /// A channel room in a community: moderation only makes sense there.
    pub in_channel: bool,
    /// Timeout and Ban, from `Core::moderation_target` in the room's community.
    pub moderation: VoiceMenuModeration,
}

impl ParticipantMenuModel {
    fn others(&self) -> bool {
        !self.participant.is_self
    }

    pub fn shows_server_mute(&self) -> bool {
        self.others() && self.in_channel && self.caps.can_server_mute
    }

    /// The share's own slider shows only while their screen share carries audio, as on the web.
    pub fn shows_screen_share_volume(&self) -> bool {
        self.others() && self.participant.screen_share_audio
    }

    pub fn shows_kick(&self) -> bool {
        self.others() && self.in_channel && self.caps.can_kick
    }

    /// "Timeout ›" with its lengths: not while they're timed out.
    pub fn shows_timeout(&self) -> bool {
        self.others()
            && self.in_channel
            && self.moderation.can_timeout
            && !self.moderation.timed_out
    }

    /// "Remove Timeout", in Timeout's place while they're timed out.
    pub fn shows_remove_timeout(&self) -> bool {
        self.others()
            && self.in_channel
            && self.moderation.timed_out
            && self.moderation.can_remove_timeout
    }

    pub fn shows_ban(&self) -> bool {
        self.others() && self.in_channel && self.moderation.can_ban
    }
}

/// The submenu's lengths and labels: "60 seconds", "5 minutes" … "1 week".
pub fn timeout_choices() -> Vec<(u32, String)> {
    TIMEOUT_PRESETS_SECONDS
        .iter()
        .map(|&seconds| (seconds, duration_label(seconds)))
        .collect()
}

const MENU_W: f32 = 240.;
const SUBMENU_W: f32 = 180.;
/// The window margin the menu keeps (`snap_to_window_with_margin`).
const EDGE: f32 = 8.;

/// The submenu's height: six lengths, its padding and border.
const SUBMENU_H: f32 = 6. * 36. + 16. + 2.;
/// How long the pointer may rest on another row before the submenu folds: long enough to cross
/// Ban on the way down to a length, short enough to read as a hover.
pub const FOLD_DELAY: std::time::Duration = std::time::Duration::from_millis(300);

/// Where the submenu starts, from the Timeout row's top (`row_top`, in the window): level with
/// the row, or moved up as far as it would run past the window's bottom, never past its top.
pub fn submenu_top(viewport_h: f32, row_top: f32) -> f32 {
    let top = (row_top - 8.).min(viewport_h - EDGE - SUBMENU_H).max(EDGE);
    top - row_top
}

/// Where the submenu starts, from the menu's left edge: to its right, else to its left, else
/// over it against the window's right edge (a phone has room for neither side).
pub fn submenu_left(viewport_w: f32, menu_x: f32) -> f32 {
    // Where the window lets the menu itself sit.
    let menu_x = menu_x.min(viewport_w - EDGE - MENU_W).max(EDGE);
    let right = menu_x + MENU_W - 4.;
    let left = menu_x + 4. - SUBMENU_W;
    let x = if right + SUBMENU_W <= viewport_w - EDGE {
        right
    } else if left >= EDGE {
        left
    } else {
        (viewport_w - EDGE - SUBMENU_W).max(EDGE)
    };
    x - menu_x
}

/// What "Mute for Me" or "Unmute for Me" sets: silence, or back to 100% as the web does.
pub fn toggled_volume(percent: u32) -> u32 {
    if percent == 0 { 100 } else { 0 }
}

pub struct ParticipantMenu {
    model: ParticipantMenuModel,
    position: Point<Pixels>,
    slider: Entity<SliderState>,
    _slider_events: Subscription,
    /// The share's own slider, while their screen share carries audio.
    screen_share_slider: Option<Entity<SliderState>>,
    _screen_share_slider_events: Option<Subscription>,
    /// The Timeout submenu is out.
    timeout_open: bool,
    /// Where the submenu was drawn last, so a press on it isn't a press outside the menu.
    submenu_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The Timeout row's top in the window, as last drawn, to keep the submenu inside it.
    timeout_row_top: Rc<Cell<Option<f32>>>,
    /// The pending fold after the pointer moved on to another row (`fold_soon`).
    fold: Option<Task<()>>,
}

impl EventEmitter<ParticipantMenuEvent> for ParticipantMenu {}

impl ParticipantMenu {
    pub fn new(
        model: ParticipantMenuModel,
        position: Point<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (slider, events) = Self::slider(model.volume_percent, cx);
        let (screen_share_slider, screen_share_events) = if model.shows_screen_share_volume() {
            let (slider, events) = Self::screen_share_slider(model.screen_share_volume_percent, cx);
            (Some(slider), Some(events))
        } else {
            (None, None)
        };
        Self {
            model,
            position,
            slider,
            _slider_events: events,
            screen_share_slider,
            _screen_share_slider_events: screen_share_events,
            timeout_open: false,
            submenu_bounds: Rc::default(),
            timeout_row_top: Rc::default(),
            fold: None,
        }
    }

    /// Opens or closes the Timeout submenu (a hover or a press on "Timeout ›").
    pub fn set_timeout_open(&mut self, open: bool, cx: &mut Context<Self>) {
        let open = open && self.model.shows_timeout();
        self.fold = None;
        if open != self.timeout_open {
            self.timeout_open = open;
            if !open {
                self.submenu_bounds.set(None);
            }
            cx.notify();
        }
    }

    pub fn timeout_open(&self) -> bool {
        self.timeout_open
    }

    /// The pointer rests on another row: the submenu folds after `FOLD_DELAY`, unless the pointer
    /// reaches the submenu or "Timeout ›" first (a diagonal move crosses Ban on the way).
    pub fn fold_soon(&mut self, cx: &mut Context<Self>) {
        if !self.timeout_open || self.fold.is_some() {
            return;
        }
        self.fold = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FOLD_DELAY).await;
            this.update(cx, |menu, cx| menu.set_timeout_open(false, cx))
                .ok();
        }));
    }

    /// The pointer reached the submenu: a pending fold is dropped.
    pub fn keep_open(&mut self) {
        self.fold = None;
    }

    /// A hover on `id`'s block folds the submenu soon, as another row's does.
    fn folds(id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(id)
            .on_hover(cx.listener(|menu: &mut Self, hovered: &bool, _, cx| {
                if *hovered {
                    menu.fold_soon(cx);
                }
            }))
    }

    fn make_slider(
        percent: u32,
        cx: &mut Context<Self>,
        apply: impl Fn(&mut Self, u32, &mut Context<Self>) + 'static,
    ) -> (Entity<SliderState>, Subscription) {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(MAX_VOLUME as f32)
                .step(1.)
                .default_value(percent.min(MAX_VOLUME) as f32)
        });
        let events = cx.subscribe(&slider, move |menu: &mut Self, _, event, cx| {
            let (SliderEvent::Change(SliderValue::Single(value))
            | SliderEvent::Release(SliderValue::Single(value))) = *event
            else {
                return;
            };
            let percent = value.round().clamp(0., MAX_VOLUME as f32) as u32;
            apply(menu, percent, cx);
        });
        (slider, events)
    }

    fn slider(percent: u32, cx: &mut Context<Self>) -> (Entity<SliderState>, Subscription) {
        Self::make_slider(percent, cx, |menu, percent, cx| {
            if percent != menu.model.volume_percent {
                menu.model.volume_percent = percent;
                cx.emit(ParticipantMenuEvent::SetVolume {
                    identity: menu.model.participant.identity.clone(),
                    percent,
                });
                cx.notify();
            }
        })
    }

    fn screen_share_slider(
        percent: u32,
        cx: &mut Context<Self>,
    ) -> (Entity<SliderState>, Subscription) {
        Self::make_slider(percent, cx, |menu, percent, cx| {
            if percent != menu.model.screen_share_volume_percent {
                menu.model.screen_share_volume_percent = percent;
                cx.emit(ParticipantMenuEvent::SetScreenShareVolume {
                    identity: menu.model.participant.identity.clone(),
                    percent,
                });
                cx.notify();
            }
        })
    }

    pub fn model(&self) -> &ParticipantMenuModel {
        &self.model
    }

    pub fn set_model(&mut self, model: ParticipantMenuModel, cx: &mut Context<Self>) {
        let same_person = model.participant.identity == self.model.participant.identity;
        if model.volume_percent != self.model.volume_percent || !same_person {
            let (slider, events) = Self::slider(model.volume_percent, cx);
            self.slider = slider;
            self._slider_events = events;
        }
        let shows_share = model.shows_screen_share_volume();
        if shows_share
            && (self.screen_share_slider.is_none()
                || !same_person
                || model.screen_share_volume_percent != self.model.screen_share_volume_percent)
        {
            let (slider, events) = Self::screen_share_slider(model.screen_share_volume_percent, cx);
            self.screen_share_slider = Some(slider);
            self._screen_share_slider_events = Some(events);
        } else if !shows_share {
            self.screen_share_slider = None;
            self._screen_share_slider_events = None;
        }
        self.model = model;
        if !self.model.shows_timeout() {
            self.timeout_open = false;
            self.submenu_bounds.set(None);
        }
        cx.notify();
    }

    /// Where the pointer was, in window coordinates.
    pub fn set_position(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.position = position;
        cx.notify();
    }

    fn item(
        &self,
        id: &'static str,
        glyph: LoungeIcon,
        colors: (Hsla, Hsla),
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        // Every row but "Timeout ›" folds the submenu.
        let fold = cx.listener(|menu: &mut Self, hovered: &bool, _, cx| {
            if *hovered {
                menu.fold_soon(cx);
            }
        });
        self.item_with(id, glyph, colors, label, cx, on_click, move |row| {
            row.on_hover(fold)
        })
    }

    /// An item, with `extend` adding to its row (a trailing chevron, a hover). Unlike `item`, its
    /// hover is `extend`'s to give.
    #[allow(clippy::too_many_arguments)]
    fn item_with(
        &self,
        id: &'static str,
        glyph: LoungeIcon,
        (icon_color, color): (Hsla, Hsla),
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        extend: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
    ) -> AnyElement {
        let hover = cx
            .sem()
            .role
            .text
            .opacity(semaphore_design::lounge::STATE_HOVER);
        let label = label.into();
        let row = div()
            .id(id)
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .min_h(px(36.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .text_color(color)
            .child(Icon::new(glyph).size(20.).color(icon_color))
            .child(text(Variant::Body1, label))
            .on_click(cx.listener(move |menu, _, window, cx| on_click(menu, window, cx)));
        extend(row).test_support().into_any_element()
    }

    fn divider(cx: &App) -> impl IntoElement {
        div().my(px(8.)).h(px(1.)).bg(cx.sem().role.hairline)
    }

    /// A labelled slider block: the caption row with its percent, then the slider.
    fn volume_block(
        label: &'static str,
        percent: u32,
        slider: &Entity<SliderState>,
        aria: String,
        cx: &App,
    ) -> impl IntoElement {
        let sem = cx.sem().clone();
        div()
            .px(px(16.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(text(Variant::Caption, label).text_color(sem.role.text_secondary))
                    .child(
                        text(Variant::Caption, format!("{percent}%"))
                            .text_color(sem.role.text_secondary),
                    ),
            )
            .child(Slider::new(slider, aria).label_hidden())
    }

    fn menu(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let model = &self.model;
        let participant = &model.participant;
        let name = display_name(participant).to_owned();
        let user_id = participant.user.id.clone();
        let identity = participant.identity.clone();
        let mut list = div()
            .id("participant-menu")
            .test_support()
            .role(Role::Menu)
            .aria_label(format!("Actions for {name}"))
            .w(px(MENU_W))
            .py(px(8.))
            .rounded(px(4.))
            .bg(sem.role.surface)
            .text_color(sem.role.text)
            .border_1()
            .border_color(sem.role.hairline)
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|menu, event: &MouseDownEvent, _, cx| {
                // The submenu hangs outside the list's bounds, but a press on it is inside.
                let on_submenu = menu
                    .submenu_bounds
                    .get()
                    .is_some_and(|bounds| bounds.contains(&event.position));
                if !on_submenu {
                    cx.emit(ParticipantMenuEvent::Close);
                }
            }))
            .child(self.item(
                "participant-profile",
                LoungeIcon::User,
                (sem.role.text_secondary, sem.role.text),
                "View Profile",
                cx,
                move |_, _, cx| {
                    cx.emit(ParticipantMenuEvent::ViewProfile {
                        user_id: user_id.clone(),
                    });
                    cx.emit(ParticipantMenuEvent::Close);
                },
            ));
        if !model.others() {
            return list;
        }
        let silenced = model.volume_percent == 0;
        let volume_identity = identity.clone();
        list = list
            .child(Self::divider(cx))
            .child(self.item(
                "participant-local-mute",
                if silenced {
                    LoungeIcon::Volume2
                } else {
                    LoungeIcon::VolumeX
                },
                (sem.role.text_secondary, sem.role.text),
                if silenced {
                    "Unmute for Me"
                } else {
                    "Mute for Me"
                },
                cx,
                move |menu, _, cx| {
                    cx.emit(ParticipantMenuEvent::SetVolume {
                        identity: volume_identity.clone(),
                        percent: toggled_volume(menu.model.volume_percent),
                    });
                    cx.emit(ParticipantMenuEvent::Close);
                },
            ))
            .child(
                Self::folds("participant-volume-block", cx).child(Self::volume_block(
                    "User Volume",
                    model.volume_percent,
                    &self.slider,
                    format!("Volume for {name}"),
                    cx,
                )),
            );
        if let Some(share_slider) = self
            .screen_share_slider
            .as_ref()
            .filter(|_| model.shows_screen_share_volume())
        {
            // The share's audio, apart from their mic, as the web's tile control: only while the
            // share carries audio at all.
            list = list.child(Self::folds("participant-share-volume-block", cx).child(
                Self::volume_block(
                    "Screen share volume",
                    model.screen_share_volume_percent,
                    share_slider,
                    format!("Screen share volume for {name}"),
                    cx,
                ),
            ));
        }
        if model.shows_server_mute() {
            let mute = !participant.server_muted;
            let mute_identity = identity.clone();
            list = list.child(Self::divider(cx)).child(self.item(
                "participant-server-mute",
                LoungeIcon::MicOff,
                (sem.role.warning, sem.role.text),
                if mute { "Server Mute" } else { "Server Unmute" },
                cx,
                move |_, _, cx| {
                    cx.emit(ParticipantMenuEvent::ServerMute {
                        identity: mute_identity.clone(),
                        mute,
                    });
                    cx.emit(ParticipantMenuEvent::Close);
                },
            ));
        }
        if model.shows_kick() {
            list = list.child(Self::divider(cx)).child(self.item(
                "participant-kick",
                LoungeIcon::UserMinus,
                (sem.role.danger, sem.role.danger),
                "Kick",
                cx,
                |menu, _, cx| {
                    cx.emit(ParticipantMenuEvent::Kick {
                        user: menu.model.participant.user.clone(),
                    });
                    cx.emit(ParticipantMenuEvent::Close);
                },
            ));
        }
        let danger = (sem.role.danger, sem.role.danger);
        let moderates = model.shows_timeout() || model.shows_remove_timeout() || model.shows_ban();
        if moderates && !model.shows_kick() {
            list = list.child(Self::divider(cx));
        }
        if model.shows_timeout() {
            let open = self.timeout_open;
            let chevron = sem.role.danger;
            let hover = cx.listener(|menu: &mut Self, hovered: &bool, _, cx| {
                if *hovered {
                    menu.set_timeout_open(true, cx);
                }
            });
            let row = self.item_with(
                "participant-timeout",
                LoungeIcon::Timer,
                danger,
                "Timeout",
                cx,
                // Opens (a hover has usually opened it already, so a press never folds it).
                |menu, _, cx| menu.set_timeout_open(true, cx),
                move |row| {
                    row.aria_expanded(open)
                        .child(div().flex_1())
                        .child(Icon::new(LoungeIcon::ChevronRight).size(16.).color(chevron))
                        .on_hover(hover)
                },
            );
            // The row's place in the window, for the submenu's vertical clamp. A change is drawn
            // again at once, so the submenu never shows a frame past the window's bottom.
            let row_top = self.timeout_row_top.clone();
            let measure = canvas(
                move |drawn, window, _| {
                    let top = f32::from(drawn.origin.y);
                    if row_top.get() != Some(top) {
                        row_top.set(Some(top));
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full();
            let mut wrap = div().relative().child(measure).child(row);
            if open {
                // Painted after the menu, so the menu's own border never crosses it where they
                // overlap (a phone's narrow window puts it over the menu).
                wrap = wrap.child(deferred(self.timeout_submenu(window, cx)).with_priority(2));
            }
            list = list.child(wrap);
        }
        if model.shows_remove_timeout() {
            list = list.child(self.item(
                "participant-remove-timeout",
                LoungeIcon::Timer,
                (sem.role.text_secondary, sem.role.text),
                "Remove Timeout",
                cx,
                |menu, _, cx| {
                    cx.emit(ParticipantMenuEvent::RemoveTimeout {
                        user: menu.model.participant.user.clone(),
                    });
                    cx.emit(ParticipantMenuEvent::Close);
                },
            ));
        }
        if model.shows_ban() {
            list = list.child(self.item(
                "participant-ban",
                LoungeIcon::Ban,
                danger,
                "Ban\u{2026}",
                cx,
                |menu, _, cx| {
                    cx.emit(ParticipantMenuEvent::Ban {
                        user: menu.model.participant.user.clone(),
                    });
                    cx.emit(ParticipantMenuEvent::Close);
                },
            ));
        }
        list
    }

    /// The lengths, beside "Timeout ›": to its right, or its left where the window ends first, and
    /// moved up where the window ends below it.
    fn timeout_submenu(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let left = submenu_left(
            f32::from(window.viewport_size().width),
            f32::from(self.position.x),
        );
        let top = self.timeout_row_top.get().map_or(-8., |row_top| {
            submenu_top(f32::from(window.viewport_size().height), row_top)
        });
        let bounds = self.submenu_bounds.clone();
        let mut submenu = div()
            .id("participant-timeout-menu")
            .test_support()
            .role(Role::Menu)
            .aria_label("Timeout length")
            .absolute()
            .top(px(top))
            .w(px(SUBMENU_W))
            .py(px(8.))
            .rounded(px(4.))
            .bg(sem.role.surface)
            .text_color(sem.role.text)
            .border_1()
            .border_color(sem.role.hairline)
            .shadow_lg()
            .occlude()
            .on_hover(cx.listener(|menu: &mut Self, hovered: &bool, _, _| {
                if *hovered {
                    menu.keep_open();
                }
            }))
            .child(
                canvas(move |drawn, _, _| bounds.set(Some(drawn)), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            );
        submenu = submenu.left(px(left));
        for (seconds, label) in timeout_choices() {
            let row = div()
                .id(SharedString::from(format!("participant-timeout-{seconds}")))
                .test_support()
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .min_h(px(36.))
                .px(px(16.))
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|style| {
                    style.bg(sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER))
                })
                .text_color(sem.role.text)
                .child(text(Variant::Body1, label))
                .on_click(cx.listener(move |menu, _, _, cx| {
                    cx.emit(ParticipantMenuEvent::Timeout {
                        user: menu.model.participant.user.clone(),
                        seconds,
                    });
                    cx.emit(ParticipantMenuEvent::Close);
                }));
            submenu = submenu.child(row);
        }
        submenu
    }
}

impl Render for ParticipantMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        deferred(
            anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(8.))
                .child(self.menu(window, cx)),
        )
        .with_priority(1)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    fn model(is_self: bool, in_channel: bool, mute: bool, kick: bool) -> ParticipantMenuModel {
        ParticipantMenuModel {
            participant: ParticipantView {
                identity: "u2".into(),
                is_self,
                ..ParticipantView::default()
            },
            volume_percent: 100,
            screen_share_volume_percent: 100,
            caps: VoiceModerationCaps {
                can_server_mute: mute,
                can_kick: kick,
            },
            in_channel,
            moderation: VoiceMenuModeration::default(),
        }
    }

    #[test]
    fn moderation_shows_by_caps_for_others_in_a_channel_only() {
        assert!(model(false, true, true, true).shows_server_mute());
        assert!(model(false, true, true, true).shows_kick());
        assert!(!model(false, true, false, true).shows_server_mute());
        assert!(!model(false, true, true, false).shows_kick());
        // A DM call has no community to moderate.
        assert!(!model(false, false, true, true).shows_server_mute());
        assert!(!model(false, false, true, true).shows_kick());
        // Nobody moderates themselves.
        assert!(!model(true, true, true, true).shows_server_mute());
        assert!(!model(true, true, true, true).shows_kick());
    }

    #[test]
    fn mute_for_me_silences_and_unmute_goes_back_to_full() {
        assert_eq!(toggled_volume(150), 0);
        assert_eq!(toggled_volume(1), 0);
        assert_eq!(toggled_volume(0), 100);
    }

    #[test]
    fn the_screen_share_slider_shows_only_while_the_share_carries_audio() {
        let mut sharing = model(false, true, false, false);
        sharing.participant.screen_share_audio = true;
        assert!(sharing.shows_screen_share_volume());
        // A screen without audio, or no share at all, has nothing for the slider to turn.
        assert!(!model(false, true, false, false).shows_screen_share_volume());
        // Nobody sets their own.
        let mut own = model(true, true, false, false);
        own.participant.screen_share_audio = true;
        assert!(!own.shows_screen_share_volume());
    }

    fn moderator(is_self: bool, in_channel: bool, timed_out: bool) -> ParticipantMenuModel {
        let mut model = model(is_self, in_channel, true, true);
        model.moderation = VoiceMenuModeration {
            can_timeout: true,
            can_remove_timeout: true,
            can_ban: true,
            timed_out,
        };
        model
    }

    #[test]
    fn timeout_and_ban_show_as_the_moderation_target_allows() {
        let open = moderator(false, true, false);
        assert!(open.shows_timeout());
        assert!(!open.shows_remove_timeout());
        assert!(open.shows_ban());
        // Without the permission (or outranked), nothing.
        assert!(!model(false, true, true, true).shows_timeout());
        assert!(!model(false, true, true, true).shows_ban());
        // Only ban allowed.
        let mut ban_only = model(false, true, false, false);
        ban_only.moderation.can_ban = true;
        assert!(ban_only.shows_ban());
        assert!(!ban_only.shows_timeout());
        // Never on yourself, never in a DM call.
        assert!(!moderator(true, true, false).shows_timeout());
        assert!(!moderator(true, true, false).shows_ban());
        assert!(!moderator(false, false, false).shows_timeout());
        assert!(!moderator(false, false, false).shows_ban());
    }

    #[test]
    fn remove_timeout_stands_in_while_they_are_timed_out() {
        let timed_out = moderator(false, true, true);
        assert!(!timed_out.shows_timeout());
        assert!(timed_out.shows_remove_timeout());
        let mut no_lift = timed_out.clone();
        no_lift.moderation.can_remove_timeout = false;
        assert!(!no_lift.shows_remove_timeout());
    }

    #[test]
    fn the_submenu_offers_the_webs_lengths() {
        let labels: Vec<_> = timeout_choices().into_iter().map(|(_, l)| l).collect();
        assert_eq!(
            labels,
            [
                "60 seconds",
                "5 minutes",
                "10 minutes",
                "1 hour",
                "1 day",
                "1 week"
            ]
        );
    }

    fn menu_rig(
        cx: &mut gpui_kit::TestAppContext,
        model: ParticipantMenuModel,
    ) -> crate::dms::rig::Rig<ParticipantMenu, ParticipantMenuEvent> {
        crate::dms::rig::rig(cx, 1200., move |window, cx| {
            ParticipantMenu::new(model, point(px(100.), px(100.)), window, cx)
        })
    }

    #[gpui_kit::test]
    fn a_timeout_length_times_them_out_then_closes(cx: &mut gpui_kit::TestAppContext) {
        let rig = menu_rig(cx, moderator(false, true, false));
        assert!(!rig.has(cx, "participant-timeout-300"));
        rig.click(cx, "participant-timeout");
        assert!(rig.has(cx, "participant-timeout-menu"));
        // A press on the submenu is not a press outside the menu: the length is taken.
        rig.click(cx, "participant-timeout-300");
        let user = ParticipantView::default().user;
        assert_eq!(
            rig.events(),
            [
                ParticipantMenuEvent::Timeout { user, seconds: 300 },
                ParticipantMenuEvent::Close
            ]
        );
    }

    #[gpui_kit::test]
    fn ban_and_remove_timeout_hand_over_then_close(cx: &mut gpui_kit::TestAppContext) {
        let rig = menu_rig(cx, moderator(false, true, true));
        assert!(!rig.has(cx, "participant-timeout"));
        rig.click(cx, "participant-remove-timeout");
        rig.click(cx, "participant-ban");
        let user = ParticipantView::default().user;
        assert_eq!(
            rig.events(),
            [
                ParticipantMenuEvent::RemoveTimeout { user: user.clone() },
                ParticipantMenuEvent::Close,
                ParticipantMenuEvent::Ban { user },
                ParticipantMenuEvent::Close
            ]
        );
    }

    #[gpui_kit::test]
    fn a_member_sees_neither(cx: &mut gpui_kit::TestAppContext) {
        let rig = menu_rig(cx, model(false, true, false, false));
        assert!(!rig.has(cx, "participant-timeout"));
        assert!(!rig.has(cx, "participant-ban"));
    }

    #[test]
    fn the_submenu_stays_inside_the_windows_height() {
        // Room below: level with the row.
        assert_eq!(submenu_top(720., 200.), -8.);
        // Near the bottom: moved up so it ends at the margin.
        let row_top = 632.;
        let top = row_top + submenu_top(720., row_top);
        assert_eq!(top + SUBMENU_H, 720. - EDGE);
        // A window shorter than the submenu: from the top margin.
        assert_eq!(30. + submenu_top(200., 30.), EDGE);
    }

    #[gpui_kit::test]
    fn another_row_folds_the_submenu_after_a_moment(cx: &mut gpui_kit::TestAppContext) {
        let rig = menu_rig(cx, moderator(false, true, false));
        let act = |cx: &mut gpui_kit::TestAppContext,
                   f: fn(&mut ParticipantMenu, &mut Context<ParticipantMenu>)| {
            rig.with(cx, move |view, _, cx| view.update(cx, f));
        };
        let open = |cx: &mut gpui_kit::TestAppContext| {
            rig.with(cx, |view, _, cx| view.read(cx).timeout_open())
        };
        act(cx, |menu, cx| menu.set_timeout_open(true, cx));
        // Crossing Ban on the way to a length: the submenu is reached in time.
        act(cx, |menu, cx| menu.fold_soon(cx));
        act(cx, |menu, _| menu.keep_open());
        cx.executor().advance_clock(FOLD_DELAY * 2);
        assert!(open(cx));
        // Resting on another row: it folds.
        act(cx, |menu, cx| menu.fold_soon(cx));
        cx.executor().advance_clock(FOLD_DELAY / 2);
        assert!(open(cx), "not yet");
        cx.executor().advance_clock(FOLD_DELAY);
        assert!(!open(cx));
    }

    #[test]
    fn the_submenu_opens_where_the_window_has_room() {
        // Room on the right.
        assert_eq!(submenu_left(1280., 360.), MENU_W - 4.);
        // Against the right edge: to the left.
        assert_eq!(submenu_left(1280., 1000.), 4. - SUBMENU_W);
        // A phone: over the menu, inside the window.
        let x = 80. + submenu_left(390., 80.);
        assert!(x >= EDGE && x + SUBMENU_W <= 390. - EDGE);
    }
}
