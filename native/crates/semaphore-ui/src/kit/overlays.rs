//! Menu, Popover, Dialog and Tooltip, on the design system (`design/guide/components.md`), and
//! Paper for the screens not yet converted.
//!
//! Every colour is a role (`sem.roles`) or a state tint over one, every size a token from
//! `design/tokens.json` (`semaphore_design::lounge`). The overlays hold no flow logic: they report
//! what happened (an item chosen, Escape, Tab, a press on the scrim) and the owner decides. In a
//! window with a behaviour host (`kit::BehaviourRoot`) each is a layer of the overlay stack
//! (`kit/behaviour/overlay.rs`), which decides the order and returns focus.

use super::behaviour::list_focus::{ListFocusHost, ListKeys, ListOrientation, key_event, list_key};
use super::behaviour::overlay::{
    CloseReason, FocusLayer, LAYER_CONTEXT, LayerHandle, LayerKind, LayerScope, LayerSpec,
    layer_keys, use_layer,
};
use super::behaviour::{self, BehaviourHost};
use super::modal::{ModalAlign, ModalClose, ModalReason, modal};
use super::{Action, Icon, Surface, SurfaceScope, ValueAction};
use crate::theme::color::{alpha, blend, hsla_of};
use crate::theme::{Sem, SemTheme};
use gpui_kit::accesskit::Toggled;
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::Rgba as Token;
use semaphore_design::behaviour::list_focus;
use semaphore_design::chat::strip_bidi;
use semaphore_design::lounge::{
    self as t, BORDER_FOCUS, BORDER_HAIRLINE, BORDER_SELECTED, CONTROL_MD, CONTROL_SM, ICON_LG,
    ICON_MD, LAYOUT_DIALOG_MD, LAYOUT_DIALOG_SM, LAYOUT_GUTTER, RADIUS_CARD, RADIUS_ISLAND,
    RADIUS_MD, RADIUS_SM, SPACE_2XS, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS,
    STATE_DISABLED, STATE_HOVER, STATE_HOVER_ON_FILL, STATE_PRESSED, TextStyle,
};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// Shared paint (lists and overlays)

/// One run of text in a `design/tokens.json` text style. It inherits its colour.
pub(crate) fn type_text(style: TextStyle, content: impl Into<SharedString>) -> Div {
    type_box(style).child(content.into())
}

/// `type_text` without its words, for a line whose child styles itself (highlighted runs).
pub(crate) fn type_box(style: TextStyle) -> Div {
    div()
        .font_family(style.family)
        .text_size(px(style.size))
        .line_height(px(style.line_height))
        .font_weight(FontWeight(style.weight as f32))
}

/// The kit's opaque state colour: `amount` of the `text` role mixed over `under`, as the web's
/// `mix(palette.text, under, amount)`.
pub(crate) fn state_over(sem: &Sem, under: Token, amount: f32) -> Hsla {
    hsla_of(blend(sem.roles.text, under, amount))
}

/// The colour `design/tokens.json`'s shadows are an alpha of.
const SHADOW_BLACK: Token = Token(0x000000ff);

/// Which of `design/tokens.json`'s shadows: an island's (and the dock's) or a floating panel's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShadowKind {
    Island,
    Overlay,
}

/// `shadow.island` or `shadow.overlay`: deeper in dark mode, lighter in light.
pub(crate) fn shadow(sem: &Sem, kind: ShadowKind) -> Vec<BoxShadow> {
    let s = match kind {
        ShadowKind::Island => t::SHADOW_ISLAND,
        ShadowKind::Overlay => t::SHADOW_OVERLAY,
    };
    vec![BoxShadow {
        // `design/tokens.json` gives a shadow as an alpha of black, per mode.
        color: hsla_of(alpha(
            SHADOW_BLACK,
            if sem.is_dark { s.alpha } else { s.alpha_light },
        )),
        offset: point(px(s.x), px(s.y)),
        blur_radius: px(s.blur),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// The look every floating panel shares (a menu, a popover): the `surface` role, a hairline edge,
/// the card radius and the overlay shadow. The web's `overlaySurface`.
pub(crate) fn overlay_surface<E: Styled>(element: E, sem: &Sem) -> E {
    element
        .bg(sem.role.surface)
        .text_color(sem.role.text)
        .border(px(BORDER_HAIRLINE))
        .border_color(sem.role.hairline)
        .rounded(px(RADIUS_CARD))
        .shadow(shadow(sem, ShadowKind::Overlay))
}

// ---------------------------------------------------------------------------------------------
// Paper

/// MuiPaper for the screens not yet converted to the design system: the `surface` role and a
/// hairline. Elevated, it takes the overlay shadow. New screens use an Island or a Card.
#[derive(IntoElement)]
pub struct Paper {
    children: Vec<AnyElement>,
    elevated: bool,
    radius: f32,
    base: Div,
}

impl Paper {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
            elevated: false,
            radius: 4.,
            base: div(),
        }
    }

    pub fn elevated(mut self) -> Self {
        self.elevated = true;
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
}

impl Default for Paper {
    fn default() -> Self {
        Self::new()
    }
}

impl ParentElement for Paper {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Paper {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Paper {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem();
        self.base
            .bg(sem.role.surface)
            .text_color(sem.role.text)
            .border_1()
            .border_color(sem.role.hairline)
            .rounded(px(self.radius))
            .when(self.elevated, |paper| {
                paper.shadow(shadow(sem, ShadowKind::Overlay))
            })
            .children(self.children)
    }
}

// ---------------------------------------------------------------------------------------------
// Menu

/// The second line of a [`MenuItem`]: muted for a reason, or `danger` for a failed last try.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecondaryTone {
    #[default]
    Muted,
    Error,
}

/// An item's tone, as the web's `tone`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuTone {
    #[default]
    Default,
    /// A destructive action: the `danger` role. Put it last, apart from the rest.
    Danger,
}

/// For an element's `capture_key_down`, on a menu item or around several: the repeats of a held
/// Enter or Space choose nothing. The Enter that opened a menu goes on repeating on whatever now
/// has the focus, and GPUI presses a control on the release of a key it saw go down, so a repeat
/// must not count as going down. A press that began on the item still chooses it, once.
///
/// It goes by `is_held`, which Wayland and Windows set. GPUI's X11 client reports every repeat as
/// a first press, so there this does nothing.
pub(crate) fn ignore_held_activation(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
        window.prevent_default();
        cx.stop_propagation();
    }
}

/// One line of a [`Menu`]. It can stand alone too, for a menu that builds its own list (the
/// moderation menu's header and dividers), because it is an element of its own.
#[derive(IntoElement)]
pub struct MenuItem {
    id: SharedString,
    label: SharedString,
    secondary: Option<SharedString>,
    secondary_tone: SecondaryTone,
    icon: Option<LoungeIcon>,
    shortcut: Vec<SharedString>,
    tone: MenuTone,
    disabled: bool,
    min_height: f32,
    /// The state of a toggle in a row: `Some(true)` is drawn selected; announced as on or off.
    selected: Option<bool>,
    /// What a row item shows in place of its label (an emoji); the label then only names it.
    glyph: Option<SharedString>,
    /// Set by a [`Menu`] for an item in a row: a small square, not a line.
    compact: bool,
    on_select: Action,
    /// Set by a [`Menu`]: its keyboard focus for this item, and what follows a choice.
    focus: Option<FocusHandle>,
    after_select: Option<Action>,
    /// Set by a [`Menu`] for an item in a row: a press on it makes it the row's cursor.
    make_cursor: Option<Action>,
}

impl MenuItem {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            secondary: None,
            secondary_tone: SecondaryTone::Muted,
            icon: None,
            shortcut: Vec::new(),
            tone: MenuTone::Default,
            disabled: false,
            min_height: CONTROL_MD,
            selected: None,
            glyph: None,
            compact: false,
            on_select: Rc::new(on_select),
            focus: None,
            after_select: None,
            make_cursor: None,
        }
    }

    /// A smaller line under the label: why the item is off, or what it is doing.
    pub fn secondary(mut self, secondary: impl Into<SharedString>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    pub fn secondary_tone(mut self, tone: SecondaryTone) -> Self {
        self.secondary_tone = tone;
        self
    }

    pub fn icon(mut self, icon: LoungeIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Keys shown at the end, one key cap each: `["Shift", "D"]`. They count as the item's text
    /// for typeahead, as on the web.
    pub fn shortcut(mut self, keys: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.shortcut = keys.into_iter().map(Into::into).collect();
        self
    }

    pub fn tone(mut self, tone: MenuTone) -> Self {
        self.tone = tone;
        self
    }

    /// `tone(MenuTone::Danger)`.
    pub fn destructive(self) -> Self {
        self.tone(MenuTone::Danger)
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A phone's rows take touch height (`control.lg`); a desktop's are `control.md`, the least.
    pub fn min_height(mut self, height: f32) -> Self {
        self.min_height = height.max(CONTROL_MD);
        self
    }

    /// For an item in a [`MenuEntry::Row`]: whether it is on (drawn with the accent border and
    /// tint, announced as on or off). Not set, the item is not a toggle.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// For an item in a row: the visible mark (an emoji). The label is still its accessible name.
    pub fn glyph(mut self, glyph: impl Into<SharedString>) -> Self {
        self.glyph = Some(glyph.into());
        self
    }

    /// What typeahead matches: the label, then the shortcut keys.
    fn typeahead_label(&self) -> String {
        let mut label = self.label.to_string();
        for key in &self.shortcut {
            label.push(' ');
            label.push_str(key);
        }
        label
    }
}

/// A key cap in a menu item: the `fill` role, `radius.sm`, `text.small`.
fn key_cap(key: SharedString, sem: &Sem) -> Div {
    type_text(t::TEXT_SMALL, key)
        .min_w(px(ICON_MD))
        .px(px(SPACE_XS))
        .flex()
        .justify_center()
        .rounded(px(RADIUS_SM))
        .bg(sem.role.fill)
        .border(px(BORDER_HAIRLINE))
        .border_color(sem.role.hairline)
        .text_color(sem.role.text_secondary)
}

impl RenderOnce for MenuItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem();
        let danger = self.tone == MenuTone::Danger;
        let (label_color, icon_color) = if danger {
            (sem.role.danger, sem.role.danger)
        } else {
            (sem.role.text, sem.role.text_secondary)
        };
        let secondary_color = match self.secondary_tone {
            SecondaryTone::Muted => sem.role.text_secondary,
            SecondaryTone::Error => sem.role.danger,
        };
        let under = sem.roles.surface;
        let (hover, pressed, ring) = (
            state_over(sem, under, STATE_HOVER),
            state_over(sem, under, STATE_PRESSED),
            sem.role.focus,
        );
        let accessible = match &self.secondary {
            Some(secondary) => format!("{}, {secondary}", self.label),
            None => self.label.to_string(),
        };
        let compact = self.compact;
        let selected = self.selected == Some(true);
        let selected_tint = hsla_of(blend(sem.roles.accent, under, STATE_HOVER_ON_FILL));
        let accent = sem.role.accent;
        let handler = self.on_select.clone();
        let after = self.after_select.clone();
        let make_cursor = self.make_cursor.clone();
        let icon = self.icon.map(|icon| {
            Icon::new(icon)
                .size(ICON_MD)
                .color(icon_color)
                .into_any_element()
        });
        let keys = (!self.shortcut.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(SPACE_2XS))
                .ml(px(SPACE_LG))
                .children(self.shortcut.iter().cloned().map(|key| key_cap(key, sem)))
        });
        let role = if self.selected.is_some() {
            Role::MenuItemCheckBox
        } else {
            Role::MenuItem
        };
        // A base button with the menu item role: it reports a disabled item as disabled and
        // takes it out of the Tab order.
        // A row's compact items are bare icons (or emoji): each names itself on hover.
        let tip = compact.then(|| accessible.clone());
        base::Button::new(ElementId::Name(self.id.clone()))
            .role(role)
            .disabled(self.disabled)
            .accessibility_label(accessible)
            .when_some(tip, with_tip)
            .when_some(self.selected, |item, on| {
                item.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            // In a menu, focus moves by the arrow keys, not Tab: Tab leaves the menu. In a row only
            // the item the row's cursor is on holds the row's handle; the others are not stops.
            .when_some(self.focus.as_ref(), |row, focus| {
                row.track_focus(focus).tab_stop(false)
            })
            .when(compact && self.focus.is_none(), |row| {
                row.tab_stop(false).focusable(false)
            })
            .when(!compact, |row| {
                row.w_full().min_h(px(self.min_height)).px(px(SPACE_MD))
            })
            .when(compact, |row| row.size(px(CONTROL_SM)).flex_none())
            .relative()
            .rounded(px(RADIUS_MD))
            .flex()
            .items_center()
            .when(!compact, |row| row.justify_start())
            .when(compact, |row| row.justify_center())
            .gap(px(SPACE_SM))
            .text_color(label_color)
            .when(self.disabled, |row| row.opacity(STATE_DISABLED))
            // The keyboard focus ring, inside the item: a constant-width border, so nothing
            // shifts when it shows. A selected item's accent border and tint sit on a face
            // inside it, so the focus ring stays distinguishable.
            .border(px(BORDER_FOCUS))
            .border_color(transparent_black())
            .when(selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .top(px(SPACE_2XS))
                        .left(px(SPACE_2XS))
                        .right(px(SPACE_2XS))
                        .bottom(px(SPACE_2XS))
                        .rounded(px(RADIUS_SM))
                        .bg(selected_tint)
                        .border(px(BORDER_SELECTED))
                        .border_color(accent),
                )
            })
            .when(!compact, |row| {
                row.children(icon).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(type_text(t::TEXT_BODY, self.label.clone()).truncate())
                        .children(self.secondary.clone().map(|secondary| {
                            type_text(t::TEXT_META, secondary).text_color(secondary_color)
                        })),
                )
            })
            .when(compact, |row| {
                row.child(
                    div()
                        .text_size(px(ICON_LG))
                        .line_height(px(ICON_LG))
                        .child(self.glyph.clone().unwrap_or_else(|| self.label.clone())),
                )
            })
            .children(keys)
            .capture_key_down(ignore_held_activation)
            .when(!self.disabled, |row| {
                row.cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(pressed))
                    .focus_visible(move |style| style.bg(pressed).border_color(ring))
                    .when_some(make_cursor, |row, make_cursor| {
                        row.on_any_mouse_down(move |_, window, cx| make_cursor(window, cx))
                    })
                    .on_click(move |_, window, cx| {
                        handler(window, cx);
                        if let Some(after) = &after {
                            after(window, cx);
                        }
                    })
            })
    }
}

/// An entry of a [`Menu`]: an item, a row of small items, or a divider that groups them.
pub enum MenuEntry {
    Item(MenuItem),
    /// Small square items side by side (quick reactions): one stop in the Up and Down order, with
    /// Left and Right moving inside it. It never wraps; the menu grows to fit it. With no items it
    /// draws nothing and is not a stop.
    Row {
        id: SharedString,
        label: SharedString,
        items: Vec<MenuItem>,
    },
    Divider(SharedString),
}

impl MenuEntry {
    pub fn divider(id: impl Into<SharedString>) -> Self {
        Self::Divider(id.into())
    }

    /// A row of items; `label` names the group ("Quick reactions"). Give each item a `glyph` and
    /// a label that says what it does.
    pub fn row(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        items: impl IntoIterator<Item = MenuItem>,
    ) -> Self {
        Self::Row {
            id: id.into(),
            label: label.into(),
            items: items.into_iter().collect(),
        }
    }
}

impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> Self {
        Self::Item(item)
    }
}

/// Why a [`Menu`] asks to close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCloseReason {
    /// An item was chosen (after its own action ran).
    Selected,
    Escape,
    /// Tab or Shift+Tab: a menu closes rather than letting focus leave it.
    Tab,
    /// A press outside the menu (the window's behaviour host reports it).
    PressOutside,
    /// The layer the menu was opened in has closed: the owner must close it.
    ParentClosed,
}

impl MenuCloseReason {
    fn from_stack(reason: CloseReason) -> Self {
        match reason {
            CloseReason::Escape | CloseReason::Back => MenuCloseReason::Escape,
            CloseReason::Tab => MenuCloseReason::Tab,
            CloseReason::PressOutside | CloseReason::Scrim => MenuCloseReason::PressOutside,
            CloseReason::ParentClosed => MenuCloseReason::ParentClosed,
        }
    }
}

actions!(kit_menu, [MenuTab]);

/// The key context of a [`Menu`]: Tab is the menu's there, ahead of the window's focus move.
const MENU_CONTEXT: &str = "KitMenu";

/// A hosted menu's contexts: its own, and the layer's (Escape goes to the stack).
const MENU_LAYER_CONTEXT: &str = "KitMenu KitLayer";

/// Binds the menu's Tab keys once per app.
struct MenuKeysBound;
impl Global for MenuKeysBound {}

fn bind_menu_keys(cx: &mut App) {
    if !cx.has_global::<MenuKeysBound>() {
        cx.bind_keys([
            KeyBinding::new("tab", MenuTab, Some(MENU_CONTEXT)),
            KeyBinding::new("shift-tab", MenuTab, Some(MENU_CONTEXT)),
        ]);
        cx.set_global(MenuKeysBound);
    }
}

/// The menu's keyboard: the list-focus host with wrapping at the ends, as the web's MUI menu list.
struct MenuKeys {
    list: ListFocusHost,
    focused_once: bool,
    /// The menu's own focus: where it starts when it has no ordinary item to start on.
    own: FocusHandle,
    /// Where Left and Right left each row's cursor: its item's id, by the row's id.
    cursors: HashMap<String, String>,
    /// The rows as the last render drew them, for the keys.
    rows: Vec<RowKeys>,
    /// What had focus when the menu took it: focus goes back there on Escape or a choice, when
    /// the window has no behaviour host to do it.
    opener: Option<FocusHandle>,
}

/// One row of small items as the keys see it.
struct RowKeys {
    id: String,
    ids: Vec<String>,
    disabled: Vec<bool>,
    cursor: usize,
    /// The row's one list-focus handle, tracked by the item at `cursor`.
    handle: FocusHandle,
}

/// The item a row's cursor rests on: where it was if that item is still there and on, else the
/// first one that is on, else the first.
fn settle_cursor(previous: Option<&str>, ids: &[String], disabled: &[bool]) -> usize {
    match previous.and_then(|id| ids.iter().position(|known| known == id)) {
        Some(at) if disabled.get(at) == Some(&false) => at,
        _ => disabled.iter().position(|off| !off).unwrap_or(0),
    }
}

/// The next item that is on, `forward` or back, wrapping at the ends as the menu's lines do;
/// `None` when none is.
fn step_cursor(at: usize, disabled: &[bool], forward: bool) -> Option<usize> {
    let count = disabled.len();
    (1..=count)
        .map(|offset| {
            if forward {
                (at + offset) % count
            } else {
                (at + count - offset % count) % count
            }
        })
        .find(|next| !disabled[*next])
}

/// Left or Right with no modifier: `Some(true)` for Right.
fn row_arrow(keystroke: &Keystroke) -> Option<bool> {
    let m = &keystroke.modifiers;
    if m.control || m.alt || m.platform || m.function || m.shift {
        return None;
    }
    match keystroke.key.as_str() {
        "right" => Some(true),
        "left" => Some(false),
        _ => None,
    }
}

/// Moves the cursor of the row that has focus. True when it did (the key was the row's).
fn row_move(keys: &Entity<MenuKeys>, forward: bool, window: &mut Window, cx: &mut App) -> bool {
    let moved = keys.update(cx, |keys, _| {
        let row = keys
            .rows
            .iter_mut()
            .find(|row| row.handle.is_focused(window))?;
        let next = step_cursor(row.cursor, &row.disabled, forward)?;
        row.cursor = next;
        keys.cursors.insert(row.id.clone(), row.ids[next].clone());
        Some(())
    });
    if moved.is_some() {
        // The handle stays; the next frame draws it on the item the cursor now rests on.
        window.refresh();
    }
    moved.is_some()
}

fn menu_list(keys: &mut MenuKeys) -> &mut ListFocusHost {
    &mut keys.list
}

/// Makes the pressed item the row's cursor and moves the row's handle there, so the keys
/// keep working on the item under the pointer.
fn row_press(keys: &Entity<MenuKeys>, row: String, item: String, handle: FocusHandle) -> Action {
    let keys = keys.clone();
    Rc::new(move |window, cx| {
        keys.update(cx, |keys, _| {
            if let Some(row_keys) = keys.rows.iter_mut().find(|known| known.id == row)
                && let Some(at) = row_keys.ids.iter().position(|id| id == &item)
            {
                row_keys.cursor = at;
            }
            keys.cursors.insert(row.clone(), item.clone());
        });
        window.focus(&handle, cx);
        window.prevent_default();
        window.refresh();
    })
}

const MENU_PARAMS: list_focus::Params = list_focus::Params {
    wrap: true,
    selection_follows_focus: false,
    typeahead_ms: t::MOTION_TYPEAHEAD_MS,
};

const MENU_KEYS: ListKeys = ListKeys {
    orientation: ListOrientation::Vertical,
    typeahead: true,
    allow_shift: true,
};

/// What a key does in a menu: a list-focus event, a close request, or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuKey {
    Move(list_focus::Event),
    Close(MenuCloseReason),
}

/// The menu's key map (`design/guide/components.md`, "Menu"): Up and Down, Home and End, a letter
/// for typeahead (Space too while a prefix is being typed), and Escape to close. Enter and Space
/// choose the focused item through the item's own button; Tab is a key binding (`MenuTab`), so it
/// comes ahead of the window's focus move.
pub(crate) fn menu_key(keystroke: &Keystroke, typing: bool) -> Option<MenuKey> {
    let m = &keystroke.modifiers;
    if keystroke.key == "escape" && !(m.control || m.alt || m.platform || m.function) {
        return Some(MenuKey::Close(MenuCloseReason::Escape));
    }
    key_event(keystroke, MENU_KEYS, typing).map(MenuKey::Move)
}

/// A menu of actions on one thing, as the web's Menu: items, dividers, icons, shortcut key caps
/// and a danger tone, on the overlay surface. Put it where it opens from (the owner anchors it).
///
/// When it is drawn, focus goes to the first ordinary item that is not disabled, never to a row's:
/// a row's items act at once, and a stray Enter must not choose one. With no such item focus stays
/// on the menu itself, and the arrows lead in. Up and Down move between items and wrap; Home and
/// End jump; typing jumps by prefix; Enter or Space (or a press) chooses, a held one nothing.
/// Escape and Tab ask to close ([`Menu::on_close`]), and so does a choice, after the item's own
/// action. In a window with a behaviour host the menu is a layer of its overlay stack: Escape, a
/// press outside and the closing of the layer it is in come from there, and focus goes back to
/// what had it when the menu opened once the menu is gone.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    label: SharedString,
    entries: Vec<MenuEntry>,
    on_close: Option<ValueAction<MenuCloseReason>>,
    inline: bool,
    /// A child after the items, for the surface tests.
    #[cfg(test)]
    probe: Option<AnyElement>,
}

impl Menu {
    /// A child after the items, for the surface tests.
    #[cfg(test)]
    pub(crate) fn probe(mut self, element: impl IntoElement) -> Self {
        self.probe = Some(element.into_any_element());
        self
    }

    pub fn new(
        label: impl Into<SharedString>,
        entries: impl IntoIterator<Item = impl Into<MenuEntry>>,
    ) -> Self {
        Self {
            id: "menu".into(),
            label: label.into(),
            entries: entries.into_iter().map(Into::into).collect(),
            on_close: None,
            inline: false,
            #[cfg(test)]
            probe: None,
        }
    }

    /// The menu's element id (default `menu`), for two menus in one view.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(MenuCloseReason, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// A menu drawn as part of another surface (a dialog's body), not floating over the page: it
    /// is not a layer of its own. Escape is reported to [`Menu::on_close`] as today, and Tab moves
    /// on to the surface's other controls.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }
}

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        bind_menu_keys(cx);
        let sem = cx.sem().clone();
        let keys = window.use_keyed_state(self.id.clone(), cx, |_, cx| MenuKeys {
            own: cx.focus_handle(),
            list: ListFocusHost::new(MENU_PARAMS, MENU_KEYS),
            focused_once: false,
            cursors: HashMap::new(),
            rows: Vec::new(),
            opener: None,
        });
        let rows: Vec<list_focus::Row> = self
            .entries
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item(item) => Some(list_focus::Row {
                    id: item.id.to_string(),
                    label: item.typeahead_label(),
                    disabled: item.disabled,
                }),
                // A row is one stop; it is off when every item in it is.
                MenuEntry::Row { id, label, items } if !items.is_empty() => Some(list_focus::Row {
                    id: id.to_string(),
                    label: label.to_string(),
                    disabled: items.iter().all(|item| item.disabled),
                }),
                MenuEntry::Row { .. } | MenuEntry::Divider(_) => None,
            })
            .collect();
        let handles: Vec<(String, FocusHandle)> = keys.update(cx, |keys, cx| {
            keys.list.sync(rows.clone(), None, window, cx).handles
        });
        // Each row's cursor, kept across frames, and the handle its item holds.
        let row_cursors: Vec<(String, usize, FocusHandle)> = keys.update(cx, |keys, _| {
            let mut drawn = Vec::new();
            let mut found = Vec::new();
            for entry in &self.entries {
                let MenuEntry::Row { id, items, .. } = entry else {
                    continue;
                };
                let Some((_, handle)) = handles.iter().find(|(known, _)| known.as_str() == &**id)
                else {
                    continue;
                };
                let ids: Vec<String> = items.iter().map(|item| item.id.to_string()).collect();
                let disabled: Vec<bool> = items.iter().map(|item| item.disabled).collect();
                let cursor =
                    settle_cursor(keys.cursors.get(&**id).map(String::as_str), &ids, &disabled);
                keys.cursors.insert(id.to_string(), ids[cursor].clone());
                found.push((id.to_string(), cursor, handle.clone()));
                drawn.push(RowKeys {
                    id: id.to_string(),
                    ids,
                    disabled,
                    cursor,
                    handle: handle.clone(),
                });
            }
            keys.rows = drawn;
            found
        });
        // The first enabled ordinary item. Without one, the menu's own handle, which the list
        // then tracks, and goes on tracking while it has the focus: items that come on while
        // the menu is open do not take it.
        let start = self.entries.iter().find_map(|entry| match entry {
            MenuEntry::Item(item) if !item.disabled => handles
                .iter()
                .find(|(id, _)| id.as_str() == item.id.as_ref())
                .map(|(_, handle)| handle.clone()),
            _ => None,
        });
        let own_handle = keys.read(cx).own.clone();
        let own = (start.is_none() || own_handle.is_focused(window)).then_some(own_handle);
        let start = start.or_else(|| own.clone());
        let on_close = self.on_close.clone();
        // A layer of the window's overlay stack, opened before focus moves into the menu, so the
        // element that has focus now is its opener.
        let layer = if self.inline {
            None
        } else {
            on_close.clone().and_then(|close| {
                let roots: Vec<FocusHandle> = handles
                    .iter()
                    .map(|(_, handle)| handle.clone())
                    .chain(own.clone())
                    .collect();
                let first = start.clone();
                use_layer(
                    ElementId::NamedChild(Arc::new(self.id.clone()), "layer".into()),
                    LayerSpec {
                        kind: LayerKind::Menu,
                        roots,
                        on_request_close: Rc::new(move |reason, window, cx| {
                            close(MenuCloseReason::from_stack(reason), window, cx)
                        }),
                        focus_layer: first.map(|first| {
                            Rc::new(move |window: &mut Window, cx: &mut App| {
                                window.focus(&first, cx)
                            }) as FocusLayer
                        }),
                        opener: None,
                        fallback_opener: None,
                    },
                    window,
                    cx,
                )
            })
        };
        let hosted = layer.is_some();
        // Focus goes to where the menu starts, once the items are in the frame.
        if !keys.read(cx).focused_once {
            let opener = window.focused(cx);
            keys.update(cx, |keys, _| {
                keys.focused_once = true;
                keys.opener = opener;
            });
            if let Some(start) = start {
                window.focus(&start, cx);
            }
        }

        let after_select: Option<Action> = on_close.clone().map(|close| {
            let keys = keys.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                if !hosted {
                    return_focus(&keys, window, cx);
                }
                close(MenuCloseReason::Selected, window, cx)
            }) as Action
        });
        let key_state = keys.clone();
        let cursor_keys = keys.clone();
        let hairline = sem.role.hairline;
        let items = self
            .entries
            .into_iter()
            .filter_map(move |entry| match entry {
                MenuEntry::Item(mut item) => {
                    item.focus = handles
                        .iter()
                        .find(|(id, _)| id.as_str() == item.id.as_ref())
                        .map(|(_, handle)| handle.clone());
                    item.after_select = after_select.clone();
                    Some(item.into_any_element())
                }
                MenuEntry::Row { id, label, items } => {
                    let (_, cursor, handle) = row_cursors
                        .iter()
                        .find(|(known, _, _)| known.as_str() == &*id)?;
                    let (cursor, handle) = (*cursor, handle.clone());
                    let after_select = after_select.clone();
                    let row_id = id.to_string();
                    let row_keys = cursor_keys.clone();
                    Some(
                        div()
                            .id(ElementId::Name(id))
                            .test_support()
                            .role(Role::Group)
                            .aria_label(label)
                            .flex()
                            .flex_nowrap()
                            .gap(px(SPACE_2XS))
                            .children(items.into_iter().enumerate().map(move |(at, mut item)| {
                                let item_id = item.id.to_string();
                                let item_handle = handle.clone();
                                item.compact = true;
                                item.focus = (at == cursor).then(|| item_handle.clone());
                                item.make_cursor = Some(row_press(
                                    &row_keys,
                                    row_id.clone(),
                                    item_id,
                                    item_handle,
                                ));
                                item.after_select = after_select.clone();
                                item.into_any_element()
                            }))
                            .into_any_element(),
                    )
                }
                MenuEntry::Divider(id) => Some(
                    div()
                        .id(ElementId::Name(id))
                        .role(Role::Splitter)
                        .h(px(BORDER_HAIRLINE))
                        .my(px(SPACE_XS))
                        .bg(hairline)
                        .into_any_element(),
                ),
            });
        let list = div()
            .id(self.id)
            .test_support()
            .role(Role::Menu)
            .aria_label(self.label)
            // Four controls wide at least, so a short menu is not a sliver.
            .min_w(px(4. * CONTROL_MD))
            .p(px(SPACE_XS))
            .relative()
            .flex()
            .flex_col()
            .key_context(if hosted {
                MENU_LAYER_CONTEXT
            } else {
                MENU_CONTEXT
            })
            .map(|list| if hosted { layer_keys(list, cx) } else { list })
            .when_some(own, |list, own| list.track_focus(&own))
            .on_action({
                let on_close = on_close.clone();
                // Tab is reported, then moves focus as anywhere else: a menu that is a dialog's
                // body stays open and Tab reaches the dialog's buttons. On the stack, a Tab that
                // closes the menu is consumed; focus goes back to the opener as it closes.
                move |_: &MenuTab, window, cx| {
                    if hosted && let Some(host) = BehaviourHost::of(window, cx) {
                        if !behaviour::overlay::tab(&host, window, cx) {
                            cx.propagate();
                        }
                        return;
                    }
                    if let Some(close) = &on_close {
                        close(MenuCloseReason::Tab, window, cx);
                    }
                    cx.propagate();
                }
            })
            .on_key_down(move |event, window, cx| {
                // Left and Right move inside the row that has focus; elsewhere they are not the
                // menu's.
                if let Some(forward) = row_arrow(&event.keystroke) {
                    if row_move(&key_state, forward, window, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                let typing = !key_state.read(cx).list.state().typeahead.is_empty();
                let Some(key) = menu_key(&event.keystroke, typing) else {
                    return;
                };
                match key {
                    // Escape is the menu's only when it has an owner to ask; otherwise it goes on
                    // to what holds the menu (a dialog closes). On the stack it goes on to the
                    // window, which asks the topmost layer.
                    MenuKey::Close(reason) => {
                        if !hosted && let Some(close) = &on_close {
                            cx.stop_propagation();
                            return_focus(&key_state, window, cx);
                            close(reason, window, cx);
                        }
                    }
                    MenuKey::Move(event) => {
                        if list_key(&key_state, menu_list, event.clone(), window, cx).is_some()
                            || lead_in(&key_state, &event, window, cx)
                        {
                            cx.stop_propagation();
                        }
                    }
                }
            })
            .children(items)
            .children(layer.as_ref().map(LayerHandle::panel_probe));
        #[cfg(test)]
        let list = list.children(self.probe);
        let menu = SurfaceScope::new(Surface::Surface, overlay_surface(list, &sem));
        match layer {
            Some(layer) => LayerScope::new(layer.id, menu).into_any_element(),
            None => menu.into_any_element(),
        }
    }
}

/// From the menu's own focus, into its stops: Down and Home to the first that is on, Up and End to
/// the last. True when it moved.
fn lead_in(
    keys: &Entity<MenuKeys>,
    event: &list_focus::Event,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let target = keys.update(cx, |keys, cx| {
        if !keys.own.is_focused(window) {
            return None;
        }
        let mut on = keys.list.state().rows.iter().filter(|row| !row.disabled);
        let row = match event {
            list_focus::Event::Down | list_focus::Event::Home => on.next(),
            list_focus::Event::Up | list_focus::Event::End => on.next_back(),
            _ => None,
        }?;
        let id = row.id.clone();
        Some(keys.list.handle(&id, cx))
    });
    if let Some(target) = &target {
        window.focus(target, cx);
    }
    target.is_some()
}

/// Focus back to what had it when the menu opened (the menu's button), while it is still on an
/// item: the owner may move it elsewhere in its close handler. Only without a behaviour host:
/// the overlay stack does it otherwise.
fn return_focus(keys: &Entity<MenuKeys>, window: &mut Window, cx: &mut App) {
    let keys = keys.read(cx);
    let inside = window
        .focused(cx)
        .is_some_and(|focused| focused == keys.own || keys.list.has_handle(&focused));
    if inside && let Some(opener) = keys.opener.clone() {
        window.focus(&opener, cx);
    }
}

// ---------------------------------------------------------------------------------------------
// Popover

/// Which side of the anchor a Menu or Popover opens on, and which edge it lines up with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Placement {
    #[default]
    BottomStart,
    BottomEnd,
    TopStart,
    TopEnd,
}

impl Placement {
    pub const ALL: [Placement; 4] = [
        Placement::BottomStart,
        Placement::BottomEnd,
        Placement::TopStart,
        Placement::TopEnd,
    ];

    /// The panel's corner that meets the anchor.
    pub fn anchor(self) -> Anchor {
        match self {
            Placement::BottomStart => Anchor::TopLeft,
            Placement::BottomEnd => Anchor::TopRight,
            Placement::TopStart => Anchor::BottomLeft,
            Placement::TopEnd => Anchor::BottomRight,
        }
    }
}

/// The gap between an anchor and the panel that opens from it: `space.xs`, as the web's
/// `ANCHOR_GAP`.
pub const ANCHOR_GAP: f32 = SPACE_XS;

/// A panel that opens from a trigger and floats beside it, as the web's Popover: a non-modal
/// dialog. Give it a [`PopoverPanel`] as content and a [`Placement`]. A press on the trigger
/// opens and closes it; when it opens, focus moves into it.
///
/// It is the kit's own, on gpui-kit's `Popup` positioner (anchored and deferred). In a window
/// with a behaviour host it is a layer of the overlay stack: Escape, a press outside (a press on
/// the trigger is inside) and the closing of the layer it is in close it, and focus goes back to
/// what had it when it opened. Without a host it closes on Escape and a press outside itself.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    placement: Placement,
    default_open: bool,
    open: Option<bool>,
    on_open_change: Option<ValueAction<bool>>,
    trigger: Option<AnyElement>,
    content: Option<PopoverContent>,
}

/// What a popover draws while open.
type PopoverContent = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;

/// An open or closed popover's own state.
struct PopoverState {
    open: bool,
    /// The panel's focus: taken when the popover opens.
    focus: FocusHandle,
    /// Focus was moved into this opening.
    placed: bool,
    /// What had focus as it opened, for a window without a behaviour host.
    opener: Option<FocusHandle>,
    /// The owner passes `open`: the popover only asks to open or close.
    controlled: bool,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            placement: Placement::default(),
            default_open: false,
            open: None,
            on_open_change: None,
            trigger: None,
            content: None,
        }
    }

    /// Places the panel on a side of its trigger, `ANCHOR_GAP` away.
    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Opens on its first frame (a story; a screen that opens it at once).
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Makes the popover controlled: it shows while `open`, and asks [`Popover::on_open_change`].
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Called when the popover opens or closes (a press on the trigger, Escape, a press outside).
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// The element it opens from (a kit Button).
    pub fn trigger_element(mut self, trigger: impl IntoElement) -> Self {
        self.trigger = Some(trigger.into_any_element());
        self
    }

    /// What it shows while open: a [`PopoverPanel`].
    pub fn content<E: IntoElement>(
        mut self,
        content: impl FnOnce(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |window, cx| {
            content(window, cx).into_any_element()
        }));
        self
    }
}

/// Opens or closes `state`, telling the owner; on a close without a host, focus that was inside
/// goes back to the opener.
fn set_popover_open(
    state: &Entity<PopoverState>,
    open: bool,
    on_change: &Option<ValueAction<bool>>,
    hosted: bool,
    window: &mut Window,
    cx: &mut App,
) {
    // A controlled popover only asks: it opens or closes when its owner changes `open` (the
    // owner may refuse, and focus stays where it is).
    if state.read(cx).controlled {
        if state.read(cx).open != open
            && let Some(on_change) = on_change
        {
            on_change(open, window, cx);
        }
        return;
    }
    let (was, focus, opener) = state.update(cx, |state, _| {
        let was = state.open;
        state.open = open;
        if !open {
            state.placed = false;
        }
        (was, state.focus.clone(), state.opener.take())
    });
    if was == open {
        return;
    }
    if !open
        && !hosted
        && focus.contains_focused(window, cx)
        && let Some(opener) = opener
    {
        window.focus(&opener, cx);
    }
    if let Some(on_change) = on_change {
        on_change(open, window, cx);
    }
    window.refresh();
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let default_open = self.default_open;
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| PopoverState {
            open: default_open,
            focus: cx.focus_handle(),
            placed: false,
            opener: None,
            controlled: false,
        });
        let controlled = self.open;
        state.update(cx, |state, _| {
            state.controlled = controlled.is_some();
            // Only a change of the prop opens or closes a controlled popover.
            if let Some(open) = controlled
                && state.open != open
            {
                state.open = open;
                state.placed = false;
            }
        });
        let (open, focus) = {
            let state = state.read(cx);
            (state.open, state.focus.clone())
        };
        let on_change = self.on_open_change.clone();
        let layer = if open {
            let (state, on_change) = (state.clone(), on_change.clone());
            use_layer(
                ElementId::NamedChild(Arc::new(self.id.clone()), "layer".into()),
                LayerSpec {
                    kind: LayerKind::Popover,
                    roots: vec![focus.clone()],
                    on_request_close: Rc::new(move |_, window, cx| {
                        set_popover_open(&state, false, &on_change, true, window, cx)
                    }),
                    focus_layer: Some({
                        let focus = focus.clone();
                        Rc::new(move |window: &mut Window, cx: &mut App| window.focus(&focus, cx))
                            as FocusLayer
                    }),
                    opener: None,
                    fallback_opener: None,
                },
                window,
                cx,
            )
        } else {
            None
        };
        let hosted = layer.is_some();
        if open && !state.read(cx).placed {
            let opener = window.focused(cx);
            state.update(cx, |state, _| {
                state.placed = true;
                state.opener = opener;
            });
            let focus = focus.clone();
            // After this frame is drawn, when the panel is in it.
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let trigger = div()
            .relative()
            .children(self.trigger)
            .children(layer.as_ref().map(LayerHandle::anchor_probe));
        let popup = base::Popup::new(self.id, trigger)
            .anchor(self.placement.anchor())
            .offset(px(ANCHOR_GAP))
            // On the click (the press coming up), after the stack has seen the press: a press on
            // this trigger while another popover is open closes that one first (rule 7).
            .on_click({
                let (state, on_change) = (state.clone(), on_change.clone());
                move |_, window, cx| {
                    cx.stop_propagation();
                    set_popover_open(&state, !open, &on_change, hosted, window, cx);
                }
            });
        if !open {
            return popup.into_any_element();
        }
        let content = self
            .content
            .map(|content| content(window, cx))
            .unwrap_or_else(|| div().into_any_element());
        let panel = div()
            .id("popover-content")
            .when(hosted, |panel| {
                layer_keys(panel.key_context(LAYER_CONTEXT), cx)
            })
            .relative()
            .occlude()
            .tab_group()
            .track_focus(&focus)
            .child(content)
            .children(layer.as_ref().map(LayerHandle::panel_probe))
            .when(!hosted, |panel| {
                let (escape, outside) = (state.clone(), state.clone());
                let (on_escape, on_outside) = (on_change.clone(), on_change.clone());
                panel
                    .on_key_down(move |event, window, cx| {
                        if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified()
                        {
                            cx.stop_propagation();
                            set_popover_open(&escape, false, &on_escape, false, window, cx);
                        }
                    })
                    .on_mouse_down_out(move |_, window, cx| {
                        set_popover_open(&outside, false, &on_outside, false, window, cx);
                    })
            });
        let panel = match &layer {
            Some(layer) => LayerScope::new(layer.id.clone(), panel).into_any_element(),
            None => panel.into_any_element(),
        };
        popup.content(panel).into_any_element()
    }
}

/// The space inside a [`PopoverPanel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverPadding {
    /// For content that brings its own, such as a list of rows.
    None,
    #[default]
    Md,
    Lg,
}

impl PopoverPadding {
    pub fn px(self) -> f32 {
        match self {
            PopoverPadding::None => 0.,
            PopoverPadding::Md => SPACE_MD,
            PopoverPadding::Lg => SPACE_LG,
        }
    }
}

/// The web Popover's panel: the overlay surface, named for assistive technology, never wider than
/// the window less a gutter each side.
#[derive(IntoElement)]
pub struct PopoverPanel {
    label: SharedString,
    padding: PopoverPadding,
    children: Vec<AnyElement>,
}

impl PopoverPanel {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            padding: PopoverPadding::Md,
            children: Vec::new(),
        }
    }

    pub fn padding(mut self, padding: PopoverPadding) -> Self {
        self.padding = padding;
        self
    }
}

impl ParentElement for PopoverPanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for PopoverPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem();
        let most = window.viewport_size().width - px(2. * LAYOUT_GUTTER);
        // An overlay panel is the surface, whatever it was opened from (a card).
        SurfaceScope::new(
            Surface::Surface,
            overlay_surface(
                div()
                    .id("popover-panel")
                    .test_support()
                    .role(Role::Dialog)
                    .aria_label(self.label)
                    .max_w(most)
                    .p(px(self.padding.px())),
                sem,
            )
            .children(self.children),
        )
    }
}

// ---------------------------------------------------------------------------------------------
// Dialog

/// Why a [`Dialog`] asks to close, as the web's `DialogCloseReason`. The owner may refuse
/// `Escape` and `Scrim` (unsaved changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogCloseReason {
    Escape,
    /// A left press that started and ended on the dimmed page: a drag out of the panel does not
    /// count.
    Scrim,
    /// The layer the dialog was opened in has closed (the window's overlay stack): the owner must
    /// close it.
    ParentClosed,
}

/// The dialog's width: `layout.dialogSm` (400) or `layout.dialogMd` (560).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialogSize {
    #[default]
    Sm,
    Md,
}

impl DialogSize {
    pub fn width(self) -> f32 {
        match self {
            DialogSize::Sm => LAYOUT_DIALOG_SM,
            DialogSize::Md => LAYOUT_DIALOG_MD,
        }
    }
}

/// A modal dialog on gpui-kit's focus trap, Escape and backdrop handling, as the web's Dialog: the
/// `surface` role, `radius.island`, the overlay shadow, a title, an optional description, the
/// body, and the actions (safe action first). Focus starts on the first action, unless something
/// in the dialog already took it (a field the screen focuses). Escape and a press on the scrim
/// call [`Dialog::on_request_close`] (and [`Dialog::on_close`]); the owner removes the dialog.
/// Below the phone breakpoint the actions stack, one to a row, safe action on top.
#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    description: Option<SharedString>,
    body: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    width: f32,
    on_close: Option<ValueAction<DialogCloseReason>>,
    note: Option<SharedString>,
    focus_body: bool,
}

impl Dialog {
    /// `id` keys the dialog's focus state: unique among the dialogs a screen can show at once.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            body: Vec::new(),
            actions: Vec::new(),
            width: DialogSize::Sm.width(),
            on_close: None,
            note: None,
            focus_body: false,
        }
    }

    pub fn size(mut self, size: DialogSize) -> Self {
        self.width = size.width();
        self
    }

    /// A width of its own, for the screens not yet converted; new screens use [`Dialog::size`].
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// A line under the title that says more.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Words drawn in the body that describe the dialog too: read after the description by a
    /// screen reader.
    pub fn aria_note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// First focus on the first control of the body (a field to type in), not of the actions.
    pub fn focus_body(mut self) -> Self {
        self.focus_body = true;
        self
    }

    pub fn body(mut self, element: impl IntoElement) -> Self {
        self.body.push(element.into_any_element());
        self
    }

    pub fn action(mut self, element: impl IntoElement) -> Self {
        self.actions.push(element.into_any_element());
        self
    }

    /// Called on Escape or a press on the scrim, with which.
    pub fn on_request_close(
        mut self,
        handler: impl Fn(DialogCloseReason, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// [`Dialog::on_request_close`] for an owner that treats both reasons alike.
    pub fn on_close(self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_request_close(move |_, window, cx| handler(window, cx))
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let phone = window.viewport_size().width < px(t::BREAKPOINT_PHONE);
        let on_close: Option<ModalClose> = self.on_close.clone().map(|close| {
            Rc::new(
                move |reason: ModalReason, window: &mut Window, cx: &mut App| {
                    let reason = match reason {
                        ModalReason::Escape => DialogCloseReason::Escape,
                        ModalReason::Scrim => DialogCloseReason::Scrim,
                        ModalReason::ParentClosed => DialogCloseReason::ParentClosed,
                    };
                    close(reason, window, cx)
                },
            ) as ModalClose
        });
        let place_focus = !self.actions.is_empty();
        let focus_body = self.focus_body;
        let described: Option<SharedString> = match (&self.description, self.note) {
            (Some(description), Some(note)) => Some(format!("{description} {note}").into()),
            (description, note) => description.clone().or(note),
        };
        let (title, description, body, actions, width) = (
            self.title,
            self.description,
            self.body,
            self.actions,
            self.width,
        );
        modal(
            self.id,
            title.clone(),
            LayerKind::Dialog,
            ModalAlign::Centre,
            place_focus,
            on_close,
            window,
            cx,
            move |first| {
                div()
                    .id("dialog-panel")
                    .test_support()
                    .when_some(described.clone(), |panel, described| {
                        panel.aria_description(described)
                    })
                    .occlude()
                    .w(px(width))
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .p(px(SPACE_XL))
                    .bg(sem.role.surface)
                    .text_color(sem.role.text)
                    .border(px(BORDER_HAIRLINE))
                    .border_color(sem.role.hairline)
                    .rounded(px(RADIUS_ISLAND))
                    .shadow(shadow(&sem, ShadowKind::Overlay))
                    .child(
                        type_text(t::TEXT_TITLE, title)
                            .id("dialog-title")
                            .role(Role::Heading),
                    )
                    .children(description.map(|description| {
                        type_text(t::TEXT_BODY, description)
                            .mt(px(SPACE_SM))
                            .text_color(sem.role.text_secondary)
                    }))
                    .when(!body.is_empty(), |panel| {
                        panel.child(
                            div()
                                .when(focus_body, |body| body.track_focus(first).tab_group())
                                .mt(px(SPACE_LG))
                                .children(body),
                        )
                    })
                    .when(!actions.is_empty(), |panel| {
                        panel.child(
                            div()
                                .when(!focus_body, |row| row.track_focus(first))
                                .tab_group()
                                .mt(px(SPACE_XL))
                                .flex()
                                .gap(px(SPACE_SM))
                                .map(|row| {
                                    if phone {
                                        row.flex_col().items_stretch()
                                    } else {
                                        row.flex_row().flex_wrap().justify_end().items_center()
                                    }
                                })
                                .children(actions),
                        )
                    })
                    .into_any_element()
            },
        )
    }
}

// ---------------------------------------------------------------------------------------------
// Tooltip

/// The tooltip's box, as the web kit's Tooltip: the `text` role as the fill and `ground` as the
/// ink (inverted, so it reads on any surface), `radius.sm`, `text.small`, never wider than the
/// window less a gutter each side. Attach it with [`with_tip`].
pub struct Tip(pub SharedString);

impl Tip {
    /// The box itself, for a story or a screen that shows a tip without a pointer.
    pub fn panel(label: impl Into<SharedString>, window: &Window, cx: &App) -> impl IntoElement {
        let sem = cx.sem();
        let most = window.viewport_size().width - px(2. * LAYOUT_GUTTER);
        // A tooltip often quotes a name someone else chose: no bidi controls, as elsewhere.
        let label: SharedString = strip_bidi(&label.into()).into();
        type_text(t::TEXT_SMALL, label.clone())
            .id("tooltip")
            .test_support()
            .aria_label(label)
            .max_w(most)
            .px(px(SPACE_SM))
            .py(px(SPACE_XS))
            .rounded(px(RADIUS_SM))
            .bg(sem.role.text)
            .text_color(sem.role.ground)
    }
}

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Tip::panel(self.0.clone(), window, cx)
    }
}

/// An icon that carries meaning on its own (muted, pinned, private), with `words` as its hover
/// text. Its accessible name is the caller's: what is around it already says it, or give the
/// element a label.
pub fn tipped_mark(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    words: impl Into<SharedString>,
) -> Stateful<Div> {
    with_tip(div().id(id).flex().flex_shrink_0().child(icon), words)
}

/// Adds a tooltip to anything with an id. A tooltip that is up, or waiting to show, says the
/// words the element was last drawn with: a toggle pressed under the pointer changes its own.
pub fn with_tip<E: StatefulInteractiveElement + ParentElement>(
    element: E,
    tip: impl Into<SharedString>,
) -> E {
    let slot = TipSlot::default();
    let shown = slot.clone();
    element
        .child(TipWords {
            words: tip.into(),
            slot,
        })
        .tooltip(move |_, cx| {
            let words = shown.get().cloned().unwrap_or_default();
            cx.new(|_| LiveTip(words)).into()
        })
}

/// An element's current tooltip words, kept between frames.
type LiveWords = Rc<RefCell<SharedString>>;

/// Where a frame's [`TipWords`] leaves them for the tooltip built from that frame.
type TipSlot = Rc<OnceCell<LiveWords>>;

struct LiveTip(LiveWords);

impl Render for LiveTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = self.0.borrow().clone();
        Tip::panel(words, window, cx)
    }
}

/// Draws nothing and takes no room: it holds the words in the tipped element's state.
struct TipWords {
    words: SharedString,
    slot: TipSlot,
}

impl IntoElement for TipWords {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TipWords {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("tip-words".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let Some(id) = id else { return };
        window.with_element_state(id, |state: Option<LiveWords>, _| {
            let live = state.unwrap_or_default();
            *live.borrow_mut() = self.words.clone();
            // A new slot each frame, so this is its one `set`.
            let _ = self.slot.set(live.clone());
            ((), live)
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
