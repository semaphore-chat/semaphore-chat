//! The floating call card: one watched stream of the call you are in, playing in a small card
//! inside the window while you are away from the call view. In-window only, never the OS's
//! picture-in-picture. A voice-only call (nothing watched) has none: the call bar is enough.
//!
//! - It sits in a corner of the window (bottom right at first), the bottom corners raised clear of
//!   the composer. Drag it anywhere; on release it snaps to the nearest corner, and while it is
//!   dragged dashed outlines show the four. The handle on its inner corner resizes it,
//!   [`CARD_MIN_WIDTH`] to [`CARD_MAX_WIDTH`] wide: a 16:9 picture over a footer line with the
//!   room and how many are in it.
//! - Hovered (or with the focus in it): Mute stream (a share's audio only), Open call view and
//!   Stop watching over the picture. A double-click opens the call view with the stream alone.
//! - Keys, with the card focused: the arrows move it to the corner that way, + and - resize it,
//!   Enter opens the call view. Each move says where it went.
//! - Minimise (the button before Open) shrinks it to a pill ([`PILL_WIDTH`] by [`PILL_HEIGHT`]):
//!   the stream's icon and name, a mark when its sound is off, and Expand. A click or Enter
//!   expands it; it drags and takes the arrow keys like the card; + and - do nothing. The stream
//!   keeps playing, so its sound goes on, but the pill asks for no picture. Both changes are
//!   announced, and the owner remembers which it is ([`CardPlace::minimised`]).
//! - It asks core for the stream at the card's size (not as the focused share, which would be
//!   the top layer whatever the size), like the call surface's picture it replaces.
//!
//! The owner keeps the placement ([`CardPlace`]): it saves it on [`CallCardEvent::Placed`] and
//! hands it back with [`CallCard::set_place`]. Put the card over the whole area it floats in, as
//! that area's last child: it measures the area itself.

use super::TileKind;
use crate::kit::overlays::{ShadowKind, shadow};
use crate::kit::with_tip;
use crate::kit::{
    Icon, IconButton, IconButtonVariant, MediaKind, MediaTile, Politeness, Surface, announce,
};
use crate::theme::SemTheme;
use crate::voice::{Fit, TileDemand, VideoFrames};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    self as t, ICON_SM, LAYOUT_GUTTER, RADIUS_CARD, RADIUS_FULL, SPACE_LG, SPACE_SM, SPACE_XS,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

pub const CARD_MIN_WIDTH: f32 = 240.;
pub const CARD_MAX_WIDTH: f32 = 560.;
pub const CARD_DEFAULT_WIDTH: f32 = 320.;
/// What + and - change the width by.
pub const CARD_STEP: f32 = 40.;
/// The footer line under the picture.
pub const CARD_FOOTER: f32 = 28.;
/// The card's own padding around the picture and footer.
pub const CARD_PAD: f32 = SPACE_XS;
/// The card's edge to its picture: the 1 px border and the padding.
const CARD_INSET: f32 = CARD_PAD + 1.;
/// The gap between the card and the window's edges.
pub const CARD_MARGIN: f32 = SPACE_LG;
/// How far the bottom corners sit above the window's foot: clear of the centre island's composer
/// (`control.md` and the space under it, in the island, in the frame's gutter).
pub const CARD_BOTTOM_CLEAR: f32 = crate::kit::PANE_MIN + 2. * LAYOUT_GUTTER + SPACE_LG;
/// The minimised card: a pill this wide and high.
pub const PILL_WIDTH: f32 = 220.;
pub const PILL_HEIGHT: f32 = 40.;
/// Pointer travel before a press becomes a drag; less is a click.
const DRAG_THRESHOLD: f32 = 5.;
const RESIZE_HANDLE: f32 = 16.;

/// A corner of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

/// An arrow key's way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toward {
    Left,
    Right,
    Up,
    Down,
}

impl CardCorner {
    pub const ALL: [CardCorner; 4] = [
        CardCorner::TopLeft,
        CardCorner::TopRight,
        CardCorner::BottomLeft,
        CardCorner::BottomRight,
    ];

    /// How the settings file spells it.
    pub fn key(self) -> &'static str {
        match self {
            CardCorner::TopLeft => "top-left",
            CardCorner::TopRight => "top-right",
            CardCorner::BottomLeft => "bottom-left",
            CardCorner::BottomRight => "bottom-right",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|corner| corner.key() == key)
    }

    /// "top left", as a move announces it.
    pub fn spoken(self) -> &'static str {
        match self {
            CardCorner::TopLeft => "top left",
            CardCorner::TopRight => "top right",
            CardCorner::BottomLeft => "bottom left",
            CardCorner::BottomRight => "bottom right",
        }
    }

    pub fn right(self) -> bool {
        matches!(self, CardCorner::TopRight | CardCorner::BottomRight)
    }

    pub fn bottom(self) -> bool {
        matches!(self, CardCorner::BottomLeft | CardCorner::BottomRight)
    }

    fn of(right: bool, bottom: bool) -> Self {
        match (right, bottom) {
            (false, false) => CardCorner::TopLeft,
            (true, false) => CardCorner::TopRight,
            (false, true) => CardCorner::BottomLeft,
            (true, true) => CardCorner::BottomRight,
        }
    }

    /// The corner an arrow key moves to: the other side that way, or this one at the edge.
    pub fn toward(self, way: Toward) -> Self {
        match way {
            Toward::Left => Self::of(false, self.bottom()),
            Toward::Right => Self::of(true, self.bottom()),
            Toward::Up => Self::of(self.right(), false),
            Toward::Down => Self::of(self.right(), true),
        }
    }
}

/// Where the card is: its corner and width, and whether it is minimised to a pill (the width is
/// kept for when it expands). What the owner saves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardPlace {
    pub corner: CardCorner,
    pub width: f32,
    pub minimised: bool,
}

impl Default for CardPlace {
    fn default() -> Self {
        Self {
            corner: CardCorner::BottomRight,
            width: CARD_DEFAULT_WIDTH,
            minimised: false,
        }
    }
}

/// The card's height at `width`: the 16:9 picture, the footer, the padding.
pub fn card_height(width: f32) -> f32 {
    (width - 2. * CARD_INSET) * 9. / 16. + CARD_FOOTER + 2. * CARD_INSET
}

/// What the card takes up (width, height) at `width`: the pill's size when `minimised`.
pub fn card_size(width: f32, minimised: bool) -> (f32, f32) {
    if minimised {
        (PILL_WIDTH, PILL_HEIGHT)
    } else {
        (width, card_height(width))
    }
}

/// The widest the card can be in an `area` (width, height), up to [`CARD_MAX_WIDTH`]. `None` when
/// even [`CARD_MIN_WIDTH`] doesn't fit: no card then.
pub fn max_width(area: (f32, f32)) -> Option<f32> {
    let across = area.0 - 2. * CARD_MARGIN;
    let tall = area.1 - CARD_MARGIN - CARD_BOTTOM_CLEAR - CARD_FOOTER - 2. * CARD_INSET;
    let limit = CARD_MAX_WIDTH
        .min(across)
        .min(tall * 16. / 9. + 2. * CARD_INSET);
    (limit >= CARD_MIN_WIDTH).then_some(limit)
}

/// `width` kept to the bounds and to what fits the area.
pub fn fit_width(width: f32, area: (f32, f32)) -> Option<f32> {
    max_width(area).map(|max| width.clamp(CARD_MIN_WIDTH, max))
}

/// How far above the area's foot each bottom corner sits: what is under it. On the right the
/// composer ([`CARD_BOTTOM_CLEAR`]); on the left the call slot (the call bar and the surface's
/// rows), which the owner measures and which may be taller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BottomClear {
    pub left: f32,
    pub right: f32,
}

impl Default for BottomClear {
    fn default() -> Self {
        Self {
            left: CARD_BOTTOM_CLEAR,
            right: CARD_BOTTOM_CLEAR,
        }
    }
}

impl BottomClear {
    /// The left corner above a call slot whose top is `slot_top` px above the area's foot (never
    /// less than the composer's clearance).
    pub fn over_call_slot(slot_top: f32) -> Self {
        Self {
            left: (slot_top + CARD_MARGIN).max(CARD_BOTTOM_CLEAR),
            right: CARD_BOTTOM_CLEAR,
        }
    }

    fn of(self, corner: CardCorner) -> f32 {
        if corner.right() {
            self.right
        } else {
            self.left
        }
    }
}

/// The top-left corner of something `size` (see [`card_size`]) in its area, in `corner`, with the
/// default clearance.
pub fn card_origin(corner: CardCorner, size: (f32, f32), area: (f32, f32)) -> (f32, f32) {
    card_origin_clear(corner, size, area, BottomClear::default())
}

/// The top-left corner of something `size` (see [`card_size`]) in its area, in `corner`, the
/// bottom corners `clear` of what is under them. A bottom corner never goes above the top margin.
pub fn card_origin_clear(
    corner: CardCorner,
    size: (f32, f32),
    area: (f32, f32),
    clear: BottomClear,
) -> (f32, f32) {
    let x = if corner.right() {
        area.0 - CARD_MARGIN - size.0
    } else {
        CARD_MARGIN
    };
    let y = if corner.bottom() {
        (area.1 - clear.of(corner) - size.1)
            .round()
            .max(CARD_MARGIN)
    } else {
        CARD_MARGIN
    };
    (x, y)
}

/// The corner a card whose centre is at `centre` snaps to: the area's quarter it is in.
pub fn nearest_corner(centre: (f32, f32), area: (f32, f32)) -> CardCorner {
    CardCorner::of(centre.0 > area.0 / 2., centre.1 > area.1 / 2.)
}

/// The width after the resize handle (on the card's inner corner) moved `dx` across: a card on the
/// right grows leftward, one on the left rightward. Not yet bounded.
pub fn resized(width: f32, corner: CardCorner, dx: f32) -> f32 {
    if corner.right() {
        width - dx
    } else {
        width + dx
    }
}

/// The stream on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardStream {
    /// The track's sid: what the frames are keyed by and the demand names.
    pub sid: String,
    pub name: String,
    pub kind: TileKind,
    pub speaking: bool,
    /// A share with audio: whether its volume is at 0. `None`: nothing to mute (a camera, or a
    /// share without audio).
    pub audio_muted: Option<bool>,
}

/// What the card shows besides the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallCardModel {
    pub stream: CardStream,
    /// The call's room, as the call bar names it.
    pub room: String,
    /// Everyone in the call, you included.
    pub count: usize,
    pub reconnecting: bool,
    /// Its buttons stay up: touch screens, which never hover, and review screenshots.
    pub always_show_controls: bool,
}

/// "dropbear · Screen" or "pri · Camera": the label on the picture.
pub fn card_label(stream: &CardStream) -> String {
    let kind = match stream.kind {
        TileKind::Screen => "Screen",
        TileKind::Camera => "Camera",
    };
    format!("{} \u{b7} {kind}", stream.name)
}

/// "Squad Up · 4 in call", or "Reconnecting…".
pub fn card_footer(model: &CallCardModel) -> String {
    if model.reconnecting {
        "Reconnecting\u{2026}".into()
    } else {
        format!("{} \u{b7} {} in call", model.room, model.count)
    }
}

/// What the card asks of its owner.
#[derive(Debug, Clone, PartialEq)]
pub enum CallCardEvent {
    /// The call view, with this stream alone.
    Open,
    StopWatching,
    /// Mute the share's audio, or give it back its volume.
    ToggleMute,
    /// Moved, resized, minimised or expanded: save it (the card already shows it).
    Placed(CardPlace),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DragKind {
    Move,
    Resize,
}

/// A press on the card, in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    kind: DragKind,
    start: (f32, f32),
    now: (f32, f32),
    /// Past the threshold: a drag, not a click.
    moved: bool,
}

impl Drag {
    fn delta(&self) -> (f32, f32) {
        (self.now.0 - self.start.0, self.now.1 - self.start.1)
    }
}

pub struct CallCard {
    model: CallCardModel,
    frames: Option<Arc<VideoFrames>>,
    place: CardPlace,
    drag: Option<Drag>,
    /// The zoom a drag's positions were taken at (`zoom::changed`).
    zoom: Option<f32>,
    /// The area the card floats in, from its last paint.
    area: Rc<Cell<Option<Bounds<Pixels>>>>,
    hovered: bool,
    focus: FocusHandle,
    demands: Rc<dyn Fn(Vec<TileDemand>)>,
    clear: BottomClear,
    /// A drag that moved just ended on the card: the click that follows is its release.
    dragged: bool,
    /// The pill was expanded by a click: ignore a click that continues that sequence (a count
    /// above 1) until a fresh first click arrives.
    click_guard: bool,
}

impl EventEmitter<CallCardEvent> for CallCard {}

impl CallCard {
    pub fn new(
        model: CallCardModel,
        place: CardPlace,
        frames: Option<Arc<VideoFrames>>,
        demands: Rc<dyn Fn(Vec<TileDemand>)>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            model,
            frames,
            place,
            drag: None,
            zoom: None,
            area: Rc::default(),
            hovered: false,
            focus: cx.focus_handle().tab_stop(true),
            demands,
            clear: BottomClear::default(),
            dragged: false,
            click_guard: false,
        }
    }

    /// A new stream ends a drag or hover the old one had.
    pub fn set_model(&mut self, model: CallCardModel, cx: &mut Context<Self>) {
        if self.model.stream.sid != model.stream.sid {
            self.reset_transient(cx);
        }
        if self.model != model {
            self.model = model;
            cx.notify();
        }
    }

    /// What is under the bottom corners (see [`BottomClear`]).
    pub fn set_bottom_clear(&mut self, clear: BottomClear, cx: &mut Context<Self>) {
        if self.clear != clear {
            self.clear = clear;
            cx.notify();
        }
    }

    /// The card stopped being drawn: a drag it had can't get its release, and the pointer has
    /// left. Forget both, so it comes back still.
    pub fn reset_transient(&mut self, cx: &mut Context<Self>) {
        self.click_guard = false;
        if self.drag.is_some() || self.hovered {
            self.drag = None;
            self.hovered = false;
            cx.notify();
        }
    }

    /// The owner's saved placement. Ignored while a drag runs: the drag's release says.
    pub fn set_place(&mut self, place: CardPlace, cx: &mut Context<Self>) {
        if self.drag.is_none() && self.place != place {
            self.place = place;
            cx.notify();
        }
    }

    pub fn place(&self) -> CardPlace {
        self.place
    }

    /// A move drag `by` this far from where it started, held: for the stories.
    pub fn preview_move(&mut self, by: (f32, f32), cx: &mut Context<Self>) {
        self.drag = Some(Drag {
            kind: DragKind::Move,
            start: (0., 0.),
            now: by,
            moved: true,
        });
        cx.notify();
    }

    fn area_size(&self) -> Option<(f32, f32)> {
        self.area
            .get()
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
    }

    fn start_drag(&mut self, kind: DragKind, at: Point<Pixels>, cx: &mut Context<Self>) {
        let at = (f32::from(at.x), f32::from(at.y));
        self.dragged = false;
        self.drag = Some(Drag {
            kind,
            start: at,
            now: at,
            moved: false,
        });
        cx.notify();
    }

    fn drag_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.now = (f32::from(at.x), f32::from(at.y));
        let (dx, dy) = drag.delta();
        if !drag.moved && dx.hypot(dy) >= DRAG_THRESHOLD {
            drag.moved = true;
        }
        if drag.moved {
            cx.notify();
        }
    }

    fn end_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        cx.notify();
        self.dragged = drag.moved;
        let Some(area) = self.area_size().filter(|_| drag.moved) else {
            return;
        };
        let Some(max) = max_width(area) else {
            return;
        };
        let width = if self.place.minimised {
            self.place.width
        } else {
            self.place.width.clamp(CARD_MIN_WIDTH, max)
        };
        let place = match drag.kind {
            DragKind::Move => {
                let size = card_size(width, self.place.minimised);
                let (x, y) = card_origin_clear(self.place.corner, size, area, self.clear);
                let (dx, dy) = drag.delta();
                let centre = (x + dx + size.0 / 2., y + dy + size.1 / 2.);
                CardPlace {
                    corner: nearest_corner(centre, area),
                    width,
                    ..self.place
                }
            }
            DragKind::Resize => CardPlace {
                width: if self.place.minimised {
                    self.place.width
                } else {
                    resized(width, self.place.corner, drag.delta().0)
                        .clamp(CARD_MIN_WIDTH, max)
                        .round()
                },
                ..self.place
            },
        };
        self.placed(place, window, cx);
    }

    fn placed(&mut self, place: CardPlace, window: &mut Window, cx: &mut Context<Self>) {
        if place == self.place {
            return;
        }
        let said = if place.minimised != self.place.minimised {
            Some(if place.minimised {
                "The card is minimised to a pill. Press Enter to expand it".to_owned()
            } else {
                "The card is expanded".to_owned()
            })
        } else if place.corner != self.place.corner {
            Some(format!("Moved to the {}", place.corner.spoken()))
        } else if !place.minimised {
            Some(format!("{} pixels wide", place.width.round()))
        } else {
            None
        };
        self.place = place;
        if let Some(said) = said {
            announce(said, Politeness::Polite, window, cx);
        }
        cx.emit(CallCardEvent::Placed(place));
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Only the card's own keys: a focused button inside has its own.
        if !self.focus.is_focused(window) {
            return;
        }
        // Plain keys only (Shift for a "+" that needs it): a modified arrow is someone else's.
        let mods = event.keystroke.modifiers;
        let shift_ok = event.keystroke.key == "+";
        if mods.control || mods.alt || mods.platform || mods.function || (mods.shift && !shift_ok) {
            return;
        }
        let minimised = self.place.minimised;
        let way = match event.keystroke.key.as_str() {
            "left" => Some(Toward::Left),
            "right" => Some(Toward::Right),
            "up" => Some(Toward::Up),
            "down" => Some(Toward::Down),
            _ => None,
        };
        let max = self
            .area_size()
            .and_then(max_width)
            .unwrap_or(CARD_MAX_WIDTH);
        if way.is_none() && minimised && event.keystroke.key == "enter" {
            cx.stop_propagation();
            self.set_minimised(false, window, cx);
            return;
        }
        let place = self.place;
        let next = match (way, event.keystroke.key.as_str()) {
            (Some(way), _) => CardPlace {
                corner: place.corner.toward(way),
                ..place
            },
            // The pill has no size to change.
            (None, "+" | "=" | "-") if minimised => return,
            (None, "+" | "=") => CardPlace {
                width: (place.width + CARD_STEP).clamp(CARD_MIN_WIDTH, max),
                ..place
            },
            (None, "-") => CardPlace {
                width: (place.width - CARD_STEP).clamp(CARD_MIN_WIDTH, max),
                ..place
            },
            (None, "enter") => {
                cx.stop_propagation();
                cx.emit(CallCardEvent::Open);
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.placed(next, window, cx);
    }

    fn set_minimised(&mut self, minimised: bool, window: &mut Window, cx: &mut Context<Self>) {
        let changed = self.place.minimised != minimised;
        self.dragged = false;
        self.hovered = false;
        self.placed(
            CardPlace {
                minimised,
                ..self.place
            },
            window,
            cx,
        );
        if changed {
            window.focus(&self.focus, cx);
        }
    }

    /// Whether `event` continues the click sequence that expanded the pill: a count above 1 is
    /// ignored until a click with a count of 1 starts a new sequence.
    fn swallows_click(&mut self, event: &ClickEvent) -> bool {
        if event.click_count() <= 1 {
            self.click_guard = false;
            false
        } else {
            self.click_guard
        }
    }

    fn controls(&self, label: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let mute = self.model.stream.audio_muted.map(|muted| {
            let (icon, words) = if muted {
                (LoungeIcon::VolumeX, format!("Unmute {label}"))
            } else {
                (LoungeIcon::Volume2, format!("Mute {label}"))
            };
            IconButton::new("call-card-mute", icon, words)
                .small()
                .variant(IconButtonVariant::Soft)
                .selected(muted)
                .on_click(cx.listener(|card, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if card.swallows_click(event) {
                        return;
                    }
                    cx.emit(CallCardEvent::ToggleMute);
                }))
        });
        div()
            .id("call-card-controls")
            .absolute()
            .top(px(CARD_PAD + SPACE_XS))
            // A press on a button is the button's, never the start of a drag.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // In the bottom-left corner the resize handle takes the top right: clear of it.
            .right(px(if self.place.corner == CardCorner::BottomLeft {
                CARD_PAD + RESIZE_HANDLE
            } else {
                CARD_PAD + SPACE_XS
            }))
            .flex()
            .gap(px(SPACE_XS))
            .children(mute)
            .child(
                IconButton::new(
                    "call-card-minimise",
                    LoungeIcon::Minus,
                    format!("Minimise {label}"),
                )
                .small()
                .variant(IconButtonVariant::Soft)
                .on_click(cx.listener(|card, event: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if card.swallows_click(event) {
                        return;
                    }
                    card.set_minimised(true, window, cx);
                })),
            )
            .child(
                IconButton::new(
                    "call-card-open",
                    LoungeIcon::Maximize,
                    format!("Open {label} in the call view"),
                )
                .small()
                .variant(IconButtonVariant::Soft)
                .on_click(cx.listener(|card, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if card.swallows_click(event) {
                        return;
                    }
                    cx.emit(CallCardEvent::Open);
                })),
            )
            .child(
                IconButton::new(
                    "call-card-stop",
                    LoungeIcon::X,
                    format!("Stop watching {label}"),
                )
                .small()
                .variant(IconButtonVariant::Soft)
                .on_click(cx.listener(|card, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if card.swallows_click(event) {
                        return;
                    }
                    cx.emit(CallCardEvent::StopWatching);
                })),
            )
    }

    /// The minimised card: the stream's icon and name, a mark while its sound is off, and Expand.
    /// `report` is the (empty) demand report: no picture asked for, the sound kept.
    fn pill(
        &self,
        label: &str,
        (x, y): (f32, f32),
        dragging: bool,
        focused: bool,
        report: AnyElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let sem = cx.sem().clone();
        let sem = &sem;
        let stream = &self.model.stream;
        let icon = match stream.kind {
            TileKind::Screen => LoungeIcon::Monitor,
            TileKind::Camera => LoungeIcon::Video,
        };
        let muted = stream.audio_muted == Some(true);
        div()
            .id("call-card-pill")
            .test_support()
            .role(Role::Group)
            .aria_label(format!(
                "{label}, minimised. Arrow keys move it, Enter expands it"
            ))
            .track_focus(&self.focus)
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(PILL_WIDTH))
            .h(px(PILL_HEIGHT))
            .pl(px(SPACE_SM + SPACE_XS))
            .pr(px(SPACE_XS))
            .flex()
            .items_center()
            .gap(px(SPACE_SM))
            .occlude()
            .rounded(px(RADIUS_FULL))
            .bg(sem.role.surface)
            .border_1()
            .border_color(if focused {
                sem.role.focus
            } else {
                sem.role.hairline
            })
            .shadow(shadow(sem, ShadowKind::Overlay))
            .cursor(if dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|card, event: &MouseDownEvent, _, cx| {
                    card.start_drag(DragKind::Move, event.position, cx);
                }),
            )
            .on_click(cx.listener(|card, event: &ClickEvent, window, cx| {
                if card.swallows_click(event) {
                    return;
                }
                // The release of a drag is no click; a key is never that release.
                if event.is_keyboard() {
                    card.dragged = false;
                } else if std::mem::take(&mut card.dragged) {
                    return;
                }
                if !event.is_keyboard() {
                    card.click_guard = true;
                }
                card.set_minimised(false, window, cx);
            }))
            .child(Icon::new(icon).size(ICON_SM).color(sem.role.text_secondary))
            .child(
                super::super::text_line(t::TEXT_META, label.to_owned())
                    .id("call-card-pill-label")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(sem.role.text),
            )
            .when(muted, |pill| {
                pill.child(
                    with_tip(div().id("call-card-pill-muted"), "Sound off")
                        .test_support()
                        .child(
                            Icon::new(LoungeIcon::VolumeX)
                                .size(ICON_SM)
                                .color(sem.role.text_dim),
                        ),
                )
            })
            .child(
                div()
                    // A press on the button is the button's, never the start of a drag.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        IconButton::new(
                            "call-card-expand",
                            LoungeIcon::Maximize,
                            format!("Expand {label}"),
                        )
                        .small()
                        .variant(IconButtonVariant::Soft)
                        .on_click(cx.listener(
                            |card, event: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                if card.swallows_click(event) {
                                    return;
                                }
                                if !event.is_keyboard() {
                                    card.click_guard = true;
                                }
                                card.set_minimised(false, window, cx);
                            },
                        )),
                    ),
            )
            .child(report)
    }

    fn picture(&self, visible: Rc<RefCell<Vec<TileDemand>>>) -> MediaTile {
        let stream = &self.model.stream;
        let kind = match stream.kind {
            TileKind::Screen => MediaKind::Screen,
            TileKind::Camera => MediaKind::Camera,
        };
        let sid = stream.sid.clone();
        let screen = stream.kind == TileKind::Screen;
        let frames = self.frames.clone();
        MediaTile::new("call-card-tile", card_label(stream), kind)
            .on_surface(Surface::Surface)
            .speaking(stream.speaking)
            .video(move |slot| {
                let paint_sid = sid.clone();
                canvas(
                    move |bounds, window, _| {
                        let scale = window.scale_factor();
                        // At the card's size: never the focused share's top layer.
                        visible.borrow_mut().push(TileDemand {
                            track_sid: sid,
                            width_px: (f32::from(bounds.size.width) * scale) as u32,
                            height_px: (f32::from(bounds.size.height) * scale) as u32,
                            focused: false,
                        });
                    },
                    move |bounds, _, window, cx| {
                        if let Some(frames) = &frames {
                            let fit = if screen {
                                Fit::Contain
                            } else {
                                Fit::Cover {
                                    corners: slot.corners,
                                }
                            };
                            frames.paint(&paint_sid, bounds, slot.radius, fit, window, cx);
                        }
                    },
                )
                .absolute()
                .size_full()
                .into_any_element()
            })
    }
}

/// The dashed outline of the card's place in `corner`, the one it would snap to marked.
fn corner_outline(
    corner: CardCorner,
    size: (f32, f32),
    area: (f32, f32),
    clear: BottomClear,
    target: bool,
    minimised: bool,
    sem: &crate::theme::Sem,
) -> impl IntoElement + use<> {
    let (x, y) = card_origin_clear(corner, size, area, clear);
    div()
        .id(SharedString::from(format!(
            "call-card-corner-{}",
            corner.key()
        )))
        .test_support()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(size.0))
        .h(px(size.1))
        .rounded(px(if minimised { RADIUS_FULL } else { RADIUS_CARD }))
        .border_2()
        .border_dashed()
        .border_color(if target {
            sem.role.accent
        } else {
            sem.role.text_dim
        })
}

impl Render for CallCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A drag's positions are in the old zoom's px: it ends where it began.
        if crate::zoom::changed(&mut self.zoom, window) {
            self.drag = None;
        }
        let sem = cx.sem().clone();
        let area = self.area.clone();
        let dragging = self.drag.is_some();
        let this = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, _| {
                if area.get() != Some(bounds) {
                    area.set(Some(bounds));
                    window.refresh();
                }
            },
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                // A drag follows the pointer anywhere in the window and ends wherever it's let go.
                let moved = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        moved
                            .update(cx, |card, cx| card.drag_to(event.position, cx))
                            .ok();
                    }
                });
                let released = this.clone();
                // In the capture phase: a button's click stops the bubble, and the drag must end.
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        released
                            .update(cx, |card, cx| card.end_drag(window, cx))
                            .ok();
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let root = div().absolute().inset_0().child(measure);
        let Some(size) = self.area_size() else {
            return root;
        };
        let Some(max) = max_width(size) else {
            return root;
        };

        let drag = self.drag.filter(|drag| drag.moved);
        let minimised = self.place.minimised;
        let mut width = self.place.width.clamp(CARD_MIN_WIDTH, max);
        let (mut x, mut y) = card_origin_clear(
            self.place.corner,
            card_size(width, minimised),
            size,
            self.clear,
        );
        let mut outlines = Vec::new();
        match drag {
            Some(drag) if drag.kind == DragKind::Move => {
                let (w, h) = card_size(width, minimised);
                let (dx, dy) = drag.delta();
                x = (x + dx).clamp(0., (size.0 - w).max(0.));
                y = (y + dy).clamp(0., (size.1 - h).max(0.));
                let centre = (x + w / 2., y + h / 2.);
                let target = nearest_corner(centre, size);
                outlines = CardCorner::ALL
                    .into_iter()
                    .map(|corner| {
                        corner_outline(
                            corner,
                            (w, h),
                            size,
                            self.clear,
                            corner == target,
                            minimised,
                            &sem,
                        )
                    })
                    .collect();
            }
            Some(drag) if !minimised => {
                width =
                    resized(width, self.place.corner, drag.delta().0).clamp(CARD_MIN_WIDTH, max);
                (x, y) =
                    card_origin_clear(self.place.corner, card_size(width, false), size, self.clear);
            }
            Some(_) | None => {}
        }

        let label = card_label(&self.model.stream);
        let focused = self.focus.is_focused(window);
        let shown = self.model.always_show_controls
            || self.hovered
            || self.focus.contains_focused(window, cx)
            || dragging;
        let visible: Rc<RefCell<Vec<TileDemand>>> = Rc::default();
        let corner = self.place.corner;
        // The handle sits on the corner facing into the window.
        let handle = div()
            .id("call-card-resize")
            .test_support()
            .absolute()
            .size(px(RESIZE_HANDLE))
            .map(|handle| {
                let handle = if corner.bottom() {
                    handle.top_0()
                } else {
                    handle.bottom_0()
                };
                if corner.right() {
                    handle.left_0()
                } else {
                    handle.right_0()
                }
            })
            .cursor(if corner.right() == corner.bottom() {
                CursorStyle::ResizeUpLeftDownRight
            } else {
                CursorStyle::ResizeUpRightDownLeft
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|card, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    card.start_drag(DragKind::Resize, event.position, cx);
                }),
            );
        let footer = div()
            .h(px(CARD_FOOTER))
            .px(px(SPACE_SM))
            .flex()
            .items_center()
            .gap(px(SPACE_SM))
            .child(
                div()
                    .size(px(8.))
                    .flex_shrink_0()
                    .rounded(px(RADIUS_FULL))
                    .bg(if self.model.reconnecting {
                        sem.role.warning
                    } else {
                        sem.role.positive
                    }),
            )
            .child(
                super::super::text_line(t::TEXT_META, card_footer(&self.model))
                    .id("call-card-footer")
                    .test_support()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(sem.role.text_secondary),
            );
        let demands = self.demands.clone();
        let reported = visible.clone();
        // Last in paint order: the picture has said where it is by now.
        let report = canvas(
            |_, _, _| (),
            move |_, _, _, _| demands(reported.borrow().clone()),
        )
        .absolute()
        .size_0();

        if minimised {
            return root.children(outlines).child(self.pill(
                &label,
                (x, y),
                drag.is_some(),
                focused,
                report.into_any_element(),
                cx,
            ));
        }
        let card = div()
            .id("call-card")
            .test_support()
            .role(Role::Group)
            .aria_label(format!(
                "Watching {label}. Arrow keys move it, plus and minus resize it, Enter opens the call view"
            ))
            .track_focus(&self.focus)
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .p(px(CARD_PAD))
            .flex()
            .flex_col()
            .occlude()
            .rounded(px(RADIUS_CARD))
            .bg(sem.role.surface)
            .border_1()
            .border_color(if focused {
                sem.role.focus
            } else {
                sem.role.hairline
            })
            .shadow(shadow(&sem, ShadowKind::Overlay))
            .cursor(if drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_hover(cx.listener(|card, hovered: &bool, _, cx| {
                card.hovered = *hovered;
                cx.notify();
            }))
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|card, event: &MouseDownEvent, _, cx| {
                    card.start_drag(DragKind::Move, event.position, cx);
                }),
            )
            .on_click(cx.listener(|card, event: &ClickEvent, _, cx| {
                if card.swallows_click(event) {
                    return;
                }
                if event.click_count() == 2 {
                    cx.emit(CallCardEvent::Open);
                }
            }))
            .child(self.picture(visible))
            .child(footer)
            .when(shown, |card| card.child(self.controls(&label, cx)))
            .child(handle)
            .child(report);
        root.children(outlines).child(card)
    }
}

#[cfg(test)]
#[path = "card_tests.rs"]
mod tests;
