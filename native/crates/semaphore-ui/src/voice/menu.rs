//! The menu on someone in a voice room (a right-click on their tile or their row in the channel
//! list): the web's `VoiceUserContextMenu.tsx`.
//!
//! "View Profile" for anyone. For someone else: "Mute for Me" and a volume up to 200%, plus, while
//! their screen share carries audio, a second slider for that audio alone (the web's
//! `ScreenShareVolumeControl`; only in your own call). A moderator in a channel room also gets
//! "Server Mute" (or "Server Unmute") and "Remove from call" (both only in your own call) and
//! "Kick", as `VoiceModerationCaps` allows and unless voice presence says they aren't below you
//! (`ParticipantView::may_moderate`). Remove from call takes them out of the call alone; Kick
//! removes them from the community. Both ask first, in the owner's dialogs.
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
use std::collections::HashMap;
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
    /// "Mute soundboard" was checked or unchecked, on this device: `Core::set_soundboard_muted`.
    MuteSoundboard {
        user_id: String,
        muted: bool,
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
    /// "Remove from call": the owner asks first (the menu closes with it).
    RemoveFromCall {
        identity: String,
        name: String,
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
    /// KICK_USER and rank: kick is its own right, apart from the call's `canModerate`.
    pub can_kick: bool,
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
    /// Their soundboard sounds are muted on this device.
    pub soundboard_muted: bool,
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

    /// Someone else, whom presence doesn't say you can't mute or remove from the call.
    fn moderatable(&self) -> bool {
        self.others() && self.in_channel && self.participant.may_moderate()
    }

    pub fn shows_server_mute(&self) -> bool {
        self.moderatable() && self.caps.can_server_mute
    }

    /// The same right as server mute.
    pub fn shows_remove_from_call(&self) -> bool {
        self.shows_server_mute()
    }

    /// "Mute soundboard": for someone else in a channel room; a DM has no soundboard.
    pub fn shows_soundboard_mute(&self) -> bool {
        self.others() && self.in_channel
    }

    /// The share's own slider shows only while their screen share carries audio, as on the web.
    pub fn shows_screen_share_volume(&self) -> bool {
        self.others() && self.participant.screen_share_audio
    }

    pub fn shows_kick(&self) -> bool {
        self.others() && self.in_channel && self.moderation.can_kick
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

/// How far Left and Right move a volume.
const VOLUME_STEP: i32 = 5;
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
    /// The zoom `position` was taken at (`zoom::changed`).
    zoom: Option<f32>,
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
    /// Each row's focus, by element id, for the keys.
    stops: HashMap<SharedString, FocusHandle>,
    /// What had focus when the menu opened: it goes back there on Escape or a choice.
    opener: Option<FocusHandle>,
}

impl EventEmitter<ParticipantMenuEvent> for ParticipantMenu {}

impl ParticipantMenu {
    pub fn new(
        model: ParticipantMenuModel,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Focus starts on View Profile, so the keys work at once.
        let opener = window.focused(cx);
        let first = cx.focus_handle();
        window.focus(&first, cx);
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
            zoom: None,
            slider,
            _slider_events: events,
            screen_share_slider,
            _screen_share_slider_events: screen_share_events,
            timeout_open: false,
            submenu_bounds: Rc::default(),
            timeout_row_top: Rc::default(),
            fold: None,
            stops: HashMap::from([(SharedString::from("participant-profile"), first)]),
            opener,
        }
    }

    /// The rows the keys move through, in the order drawn (not the submenu's).
    fn row_ids(&self) -> Vec<&'static str> {
        let model = &self.model;
        let mut ids = vec!["participant-profile"];
        if !model.others() {
            return ids;
        }
        ids.extend(["participant-local-mute", "participant-volume-block"]);
        let rows = [
            (model.shows_soundboard_mute(), "participant-soundboard-mute"),
            (
                self.screen_share_slider.is_some() && model.shows_screen_share_volume(),
                "participant-share-volume-block",
            ),
            (model.shows_server_mute(), "participant-server-mute"),
            (
                model.shows_remove_from_call(),
                "participant-remove-from-call",
            ),
            (model.shows_kick(), "participant-kick"),
            (model.shows_timeout(), "participant-timeout"),
            (model.shows_remove_timeout(), "participant-remove-timeout"),
            (model.shows_ban(), "participant-ban"),
        ];
        ids.extend(
            rows.into_iter()
                .filter(|(shown, _)| *shown)
                .map(|(_, id)| id),
        );
        ids
    }

    fn submenu_ids() -> Vec<SharedString> {
        timeout_choices()
            .into_iter()
            .map(|(seconds, _)| format!("participant-timeout-{seconds}").into())
            .collect()
    }

    fn stop(&mut self, id: &str, cx: &mut Context<Self>) -> FocusHandle {
        self.stops
            .entry(SharedString::from(id.to_owned()))
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// The row the keys are on.
    fn focused_stop(&self, window: &Window) -> Option<SharedString> {
        self.stops
            .iter()
            .find(|(_, handle)| handle.is_focused(window))
            .map(|(id, _)| id.clone())
    }

    fn focus_stop(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.stop(id, cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// The row the keys were on can go (a right lost while the menu is open), and a focus no
    /// element holds hears no keys: it moves to View Profile, which is always there.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.focused_stop(window) else {
            return;
        };
        let drawn = self.row_ids().iter().any(|id| at == *id)
            || (self.model.shows_timeout() && Self::submenu_ids().contains(&at));
        if !drawn {
            self.focus_stop("participant-profile", window, cx);
        }
    }

    /// Closes, with focus back where it was, before whatever a choice opens takes it.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opener) = &self.opener {
            window.focus(opener, cx);
        }
        cx.emit(ParticipantMenuEvent::Close);
    }

    /// Left or Right on a volume row: five percent, as far as the slider goes.
    fn nudge(&mut self, id: &str, by: i32, window: &mut Window, cx: &mut Context<Self>) {
        let step = |percent: u32| percent.saturating_add_signed(by).min(MAX_VOLUME);
        let identity = self.model.participant.identity.clone();
        if id == "participant-volume-block" {
            let percent = step(self.model.volume_percent);
            self.model.volume_percent = percent;
            self.slider.update(cx, |slider, cx| {
                slider.set_value(percent as f32, window, cx)
            });
            cx.emit(ParticipantMenuEvent::SetVolume { identity, percent });
        } else if let Some(slider) = &self.screen_share_slider {
            let percent = step(self.model.screen_share_volume_percent);
            self.model.screen_share_volume_percent = percent;
            slider.update(cx, |slider, cx| {
                slider.set_value(percent as f32, window, cx)
            });
            cx.emit(ParticipantMenuEvent::SetScreenShareVolume { identity, percent });
        }
        cx.notify();
    }

    /// The menu's keys: Up, Down, Home and End move between rows (within the lengths while in the
    /// submenu), Right opens Timeout and Left leaves it, Left and Right move a volume, and Escape
    /// closes the submenu, then the menu. Enter and Space press the focused row itself.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let Some(at) = self.focused_stop(window) else {
            return;
        };
        let submenu = Self::submenu_ids();
        let in_submenu = submenu.contains(&at);
        let rows: Vec<SharedString> = if in_submenu {
            submenu.clone()
        } else {
            self.row_ids().into_iter().map(SharedString::from).collect()
        };
        let here = rows.iter().position(|id| *id == at).unwrap_or(0);
        let count = rows.len();
        let volume = at == "participant-volume-block" || at == "participant-share-volume-block";
        let target = match event.keystroke.key.as_str() {
            "down" => Some(rows[(here + 1) % count].clone()),
            "up" => Some(rows[(here + count - 1) % count].clone()),
            "home" => Some(rows[0].clone()),
            "end" => Some(rows[count - 1].clone()),
            "right" if at == "participant-timeout" => {
                self.set_timeout_open(true, cx);
                submenu.first().cloned()
            }
            "left" | "escape" if in_submenu => {
                self.set_timeout_open(false, cx);
                Some("participant-timeout".into())
            }
            "left" if volume => {
                self.nudge(&at, -VOLUME_STEP, window, cx);
                None
            }
            "right" if volume => {
                self.nudge(&at, VOLUME_STEP, window, cx);
                None
            }
            "escape" => {
                self.close(window, cx);
                None
            }
            _ => return,
        };
        cx.stop_propagation();
        if let Some(target) = target {
            // Moving on folds the submenu at once: the keys have no diagonal to cross.
            if !in_submenu && target != "participant-timeout" && !submenu.contains(&target) {
                self.set_timeout_open(false, cx);
            }
            self.focus_stop(&target, window, cx);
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
        &mut self,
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
        &mut self,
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
        let focus = self.stop(id, cx);
        let row = div()
            .id(id)
            .track_focus(&focus)
            .focus_visible(move |style| style.bg(hover))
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

    /// A checkbox row. It stays open, as Discord's do, so the tick shows.
    fn soundboard_mute(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let muted = self.model.soundboard_muted;
        let check = sem.role.accent_text;
        let fold = cx.listener(|menu: &mut Self, hovered: &bool, _, cx| {
            if *hovered {
                menu.fold_soon(cx);
            }
        });
        self.item_with(
            "participant-soundboard-mute",
            LoungeIcon::Music,
            (sem.role.text_secondary, sem.role.text),
            "Mute soundboard",
            cx,
            |menu, _, cx| {
                let muted = !menu.model.soundboard_muted;
                menu.model.soundboard_muted = muted;
                cx.emit(ParticipantMenuEvent::MuteSoundboard {
                    user_id: menu.model.participant.user.id.clone(),
                    muted,
                });
                cx.notify();
            },
            move |row| {
                row.role(Role::MenuItemCheckBox)
                    .aria_toggled(if muted {
                        gpui_kit::accesskit::Toggled::True
                    } else {
                        gpui_kit::accesskit::Toggled::False
                    })
                    .child(div().flex_1())
                    .when(muted, |row| {
                        row.child(Icon::new(LoungeIcon::Check).size(16.).color(check))
                    })
                    .on_hover(fold)
            },
        )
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

    fn menu(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let model = self.model.clone();
        let participant = &model.participant;
        let name = display_name(participant).to_owned();
        let user_id = participant.user.id.clone();
        let identity = participant.identity.clone();
        let focused = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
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
            .capture_key_down(crate::kit::ignore_held_activation)
            .on_key_down(cx.listener(Self::on_key))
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
                move |menu, window, cx| {
                    cx.emit(ParticipantMenuEvent::ViewProfile {
                        user_id: user_id.clone(),
                    });
                    menu.close(window, cx);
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
                move |menu, window, cx| {
                    cx.emit(ParticipantMenuEvent::SetVolume {
                        identity: volume_identity.clone(),
                        percent: toggled_volume(menu.model.volume_percent),
                    });
                    menu.close(window, cx);
                },
            ))
            .child(
                Self::folds("participant-volume-block", cx)
                    .track_focus(&self.stop("participant-volume-block", cx))
                    .focus_visible(|style| style.bg(focused))
                    .test_support()
                    .child(Self::volume_block(
                        "User Volume",
                        model.volume_percent,
                        &self.slider,
                        format!("Volume for {name}"),
                        cx,
                    )),
            );
        if model.shows_soundboard_mute() {
            list = list.child(self.soundboard_mute(cx));
        }
        let share_slider = self
            .screen_share_slider
            .clone()
            .filter(|_| model.shows_screen_share_volume());
        if let Some(share_slider) = share_slider {
            // The share's audio, apart from their mic, as the web's tile control: only while the
            // share carries audio at all.
            list = list.child(
                Self::folds("participant-share-volume-block", cx)
                    .track_focus(&self.stop("participant-share-volume-block", cx))
                    .focus_visible(|style| style.bg(focused))
                    .test_support()
                    .child(Self::volume_block(
                        "Screen share volume",
                        model.screen_share_volume_percent,
                        &share_slider,
                        format!("Screen share volume for {name}"),
                        cx,
                    )),
            );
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
                move |menu, window, cx| {
                    cx.emit(ParticipantMenuEvent::ServerMute {
                        identity: mute_identity.clone(),
                        mute,
                    });
                    menu.close(window, cx);
                },
            ));
        }
        if model.shows_remove_from_call() {
            // With Server Mute, under its divider.
            list = list.child(self.item(
                "participant-remove-from-call",
                LoungeIcon::PhoneOff,
                (sem.role.danger, sem.role.danger),
                "Remove from call",
                cx,
                |menu, window, cx| {
                    cx.emit(ParticipantMenuEvent::RemoveFromCall {
                        identity: menu.model.participant.identity.clone(),
                        name: display_name(&menu.model.participant).to_owned(),
                    });
                    menu.close(window, cx);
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
                |menu, window, cx| {
                    cx.emit(ParticipantMenuEvent::Kick {
                        user: menu.model.participant.user.clone(),
                    });
                    menu.close(window, cx);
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
                |menu, window, cx| {
                    cx.emit(ParticipantMenuEvent::RemoveTimeout {
                        user: menu.model.participant.user.clone(),
                    });
                    menu.close(window, cx);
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
                |menu, window, cx| {
                    cx.emit(ParticipantMenuEvent::Ban {
                        user: menu.model.participant.user.clone(),
                    });
                    menu.close(window, cx);
                },
            ));
        }
        list
    }

    /// The lengths, beside "Timeout ›": to its right, or its left where the window ends first, and
    /// moved up where the window ends below it.
    fn timeout_submenu(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            let id = format!("participant-timeout-{seconds}");
            let focus = self.stop(&id, cx);
            let row = div()
                .id(SharedString::from(id))
                .track_focus(&focus)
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
                .focus_visible(|style| {
                    style.bg(sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER))
                })
                .text_color(sem.role.text)
                .child(text(Variant::Body1, label))
                .on_click(cx.listener(move |menu, _, window, cx| {
                    cx.emit(ParticipantMenuEvent::Timeout {
                        user: menu.model.participant.user.clone(),
                        seconds,
                    });
                    menu.close(window, cx);
                }));
            submenu = submenu.child(row);
        }
        submenu
    }
}

impl Render for ParticipantMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Opened at a point, which a zoom moves.
        if crate::zoom::changed(&mut self.zoom, window) {
            self.close(window, cx);
        }
        self.keep_focus(window, cx);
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
            moderation: VoiceMenuModeration {
                can_kick: kick,
                ..VoiceMenuModeration::default()
            },
            soundboard_muted: false,
        }
    }

    #[test]
    fn mute_soundboard_shows_for_others_in_a_channel_only() {
        assert!(model(false, true, false, false).shows_soundboard_mute());
        assert!(!model(true, true, false, false).shows_soundboard_mute());
        // A DM has no soundboard.
        assert!(!model(false, false, false, false).shows_soundboard_mute());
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
    fn presence_hides_moderation_on_someone_out_of_reach() {
        let mut person = model(false, true, true, true);
        for (can_moderate, shown) in [(None, true), (Some(true), true), (Some(false), false)] {
            person.participant.can_moderate = can_moderate;
            assert_eq!(person.shows_server_mute(), shown);
            assert_eq!(person.shows_remove_from_call(), shown);
            // Kick is another right: presence says nothing about it.
            assert!(person.shows_kick());
        }
        // What is only mine stays.
        assert!(person.shows_soundboard_mute());
    }

    #[test]
    fn remove_from_call_takes_server_mutes_right_and_never_yourself_or_a_dm() {
        assert!(model(false, true, true, false).shows_remove_from_call());
        assert!(!model(false, true, false, true).shows_remove_from_call());
        assert!(!model(true, true, true, true).shows_remove_from_call());
        assert!(!model(false, false, true, true).shows_remove_from_call());
    }

    #[gpui_kit::test]
    fn remove_from_call_hands_over_then_closes(cx: &mut gpui_kit::TestAppContext) {
        let rig = menu_rig(cx, model(false, true, true, true));
        rig.click(cx, "participant-remove-from-call");
        assert!(matches!(
            rig.events().as_slice(),
            [
                ParticipantMenuEvent::RemoveFromCall { identity, .. },
                ParticipantMenuEvent::Close
            ] if identity == "u2"
        ));
    }

    /// The answer changes while the menu is open: the rows go.
    #[gpui_kit::test]
    fn an_open_menu_follows_the_answer(cx: &mut gpui_kit::TestAppContext) {
        let rig = menu_rig(cx, model(false, true, true, true));
        assert!(rig.has(cx, "participant-remove-from-call"));
        let mut outranked = model(false, true, true, true);
        outranked.participant.can_moderate = Some(false);
        outranked.moderation.can_kick = false;
        rig.with(cx, move |view, _, cx| {
            view.update(cx, |menu, cx| menu.set_model(outranked, cx));
        });
        assert!(!rig.has(cx, "participant-remove-from-call"));
        assert!(!rig.has(cx, "participant-server-mute"));
        assert!(!rig.has(cx, "participant-kick"));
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
            can_kick: true,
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
    fn a_zoom_closes_the_menu(cx: &mut gpui_kit::TestAppContext) {
        let rig = menu_rig(cx, moderator(false, true, false));
        rig.with(cx, |_, window, cx| window.set_ui_zoom(1.5, cx));
        assert_eq!(rig.events(), [ParticipantMenuEvent::Close]);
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

#[cfg(test)]
mod key_tests {
    use super::*;
    use crate::dms::rig::{Rig, rig};
    use core::prelude::v1::test;
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;

    type MenuRig = Rig<ParticipantMenu, ParticipantMenuEvent>;

    fn menu(cx: &mut TestAppContext) -> MenuRig {
        rig(cx, 900., |window, cx| {
            ParticipantMenu::new(
                ParticipantMenuModel {
                    soundboard_muted: false,
                    participant: ParticipantView {
                        identity: "u2".into(),
                        ..ParticipantView::default()
                    },
                    volume_percent: 100,
                    screen_share_volume_percent: 100,
                    caps: VoiceModerationCaps::default(),
                    in_channel: true,
                    moderation: VoiceMenuModeration {
                        can_timeout: true,
                        can_ban: true,
                        ..VoiceMenuModeration::default()
                    },
                },
                point(px(10.), px(10.)),
                window,
                cx,
            )
        })
    }

    fn press(rig: &MenuRig, cx: &mut TestAppContext, keys: &[&'static str]) {
        for key in keys {
            rig.with(cx, |_, window, cx| window.press(key, cx));
        }
    }

    /// The row the keys are on can go while the menu is open (a role change): they keep working.
    #[gpui_kit::test]
    fn losing_the_focused_row_does_not_trap_the_keys(cx: &mut TestAppContext) {
        let rig = menu(cx);
        rig.with(cx, |_, _, _| ());
        // Up from the first row wraps to Ban.
        press(&rig, cx, &["up"]);
        rig.with(cx, |view, _, cx| {
            view.update(cx, |menu, cx| {
                let mut model = menu.model.clone();
                model.moderation.can_ban = false;
                menu.set_model(model, cx);
            })
        });
        rig.with(cx, |_, _, _| ());
        press(&rig, cx, &["escape"]);
        assert_eq!(rig.events(), [ParticipantMenuEvent::Close]);
    }

    /// The Enter that opened the menu, still down: its repeats and release choose nothing.
    #[gpui_kit::test]
    fn a_held_enter_chooses_nothing(cx: &mut TestAppContext) {
        let rig = menu(cx);
        rig.with(cx, |_, window, _| window.activate_window());
        let keystroke = Keystroke::parse("enter").unwrap();
        let held = keystroke.clone();
        rig.with(cx, move |_, window, cx| {
            window.dispatch_event(
                KeyDownEvent {
                    keystroke: held,
                    is_held: true,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
        });
        rig.with(cx, move |_, window, cx| {
            window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
        });
        assert_eq!(rig.events(), []);
    }

    #[gpui_kit::test]
    fn arrows_and_enter_choose_a_row(cx: &mut TestAppContext) {
        let rig = menu(cx);
        rig.with(cx, |_, _, _| ());
        press(&rig, cx, &["down", "enter"]);
        assert_eq!(
            rig.events(),
            [
                ParticipantMenuEvent::SetVolume {
                    identity: "u2".into(),
                    percent: 0
                },
                ParticipantMenuEvent::Close
            ]
        );
    }

    #[gpui_kit::test]
    fn left_and_right_move_the_volume(cx: &mut TestAppContext) {
        let rig = menu(cx);
        rig.with(cx, |_, _, _| ());
        press(&rig, cx, &["down", "down", "right", "left", "left"]);
        let volumes: Vec<u32> = rig
            .events()
            .into_iter()
            .filter_map(|event| match event {
                ParticipantMenuEvent::SetVolume { percent, .. } => Some(percent),
                _ => None,
            })
            .collect();
        assert_eq!(volumes, [105, 100, 95]);
    }

    #[gpui_kit::test]
    fn right_opens_timeout_and_escape_backs_out_a_level_at_a_time(cx: &mut TestAppContext) {
        let rig = menu(cx);
        rig.with(cx, |_, _, _| ());
        // Up from the first row wraps to the last (Ban), then Timeout.
        press(&rig, cx, &["up", "up", "right"]);
        assert!(rig.has(cx, "participant-timeout-menu"));
        press(&rig, cx, &["escape"]);
        assert!(!rig.has(cx, "participant-timeout-menu"));
        assert!(rig.events().is_empty());
        press(&rig, cx, &["right", "down", "enter"]);
        assert!(matches!(
            rig.events().first(),
            Some(ParticipantMenuEvent::Timeout { seconds: 300, .. })
        ));
        rig.clear();
        // The menu is still drawn here (the app drops it on Close), focus back in its submenu.
        press(&rig, cx, &["escape", "escape"]);
        assert_eq!(rig.events(), [ParticipantMenuEvent::Close]);
    }
}
