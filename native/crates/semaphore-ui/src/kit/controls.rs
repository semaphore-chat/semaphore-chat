//! Button, IconButton, KeyCap, Switch, Checkbox, Radio, RadioGroup and Slider: gpui-kit's unstyled
//! controls in the design system's look (`frontend/src/kit/controls/`, `design/guide/components.md`).
//!
//! The colours are [`super::look`]'s, the sizes the generated tokens. Behaviour follows the guide:
//! disabled takes a control out of the tab order and dims it; loading keeps it focusable, ignores
//! presses and shows a spinner; focus is drawn only for keyboard focus.

use super::look::{
    ButtonLook, ButtonVariant, ControlSize, Surface, button_look, c, focus_handle,
    outer_focus_ring, shows_focus, stand_out_fill, styled_text, tint_base,
};
use super::overlays::with_tip;
use super::{Action, Icon, IconSize, Spinner, ValueAction};
use crate::theme::SemTheme;
use gpui_kit::base;
use gpui_kit::component::slider as kit_slider;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{
    BORDER_HAIRLINE, BORDER_SELECTED, CONTROL_MD, ICON_LG, ICON_MD, ICON_SM, ICON_XL, ICON_XS,
    RADIUS_FULL, RADIUS_SM, SPACE_2XS, SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS, STATE_DISABLED,
    STATE_HOVER, STATE_HOVER_ON_FILL, STATE_PRESSED, STATE_PRESSED_ON_FILL, TEXT_BODY,
    TEXT_BODY_STRONG, TEXT_META, TEXT_TAG,
};
use semaphore_design::{LoungeIcon, Palette};
use std::rc::Rc;
use std::sync::Arc;

/// A button's size: `sm`, `md` (the default) or `lg`.
pub type ButtonSize = ControlSize;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type StateHandler = Rc<dyn Fn(CheckState, &mut Window, &mut App)>;

/// What a control's busy and unavailable flags come to, with `disabled` winning over both and
/// `loading` over `unavailable` (the guide's rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    /// Out of the tab order, dimmed.
    pub disabled: bool,
    /// Focusable, shows a spinner, ignores presses.
    pub busy: bool,
    /// Focusable, dimmed, ignores presses.
    pub unavailable: bool,
}

impl Availability {
    pub fn of(disabled: bool, loading: bool, unavailable: bool) -> Self {
        let busy = loading && !disabled;
        Self {
            disabled,
            busy,
            unavailable: unavailable && !disabled && !busy,
        }
    }

    /// Whether a press runs the action.
    pub fn acts(self) -> bool {
        !self.disabled && !self.busy && !self.unavailable
    }

    /// Whether the control is still a Tab stop.
    pub fn focusable(self) -> bool {
        !self.disabled
    }

    /// What assistive technology hears after the name: "busy" or "unavailable".
    pub fn announcement(self) -> Option<&'static str> {
        if self.busy {
            Some("busy")
        } else if self.unavailable {
            Some("unavailable")
        } else {
            None
        }
    }

    /// The opacity the control draws at.
    pub fn opacity(self) -> f32 {
        if self.disabled || self.unavailable {
            STATE_DISABLED
        } else {
            1.
        }
    }
}

/// A pill button with a text label (`Button`). `variant` defaults to `soft`, `size` to `md`.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    focus: Option<FocusHandle>,
    label: SharedString,
    variant: ButtonVariant,
    size: ControlSize,
    start_icon: Option<LoungeIcon>,
    full_width: bool,
    disabled: bool,
    loading: bool,
    unavailable: bool,
    on: Option<Surface>,
    on_click: Option<ClickHandler>,
    on_press_start: Option<PressStartHandler>,
    name: Option<SharedString>,
}

/// `true` for a key held down: its press began before this control had it.
type PressStartHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            focus: None,
            label: label.into(),
            variant: ButtonVariant::default(),
            size: ControlSize::default(),
            start_icon: None,
            full_width: false,
            disabled: false,
            loading: false,
            unavailable: false,
            on: None,
            on_click: None,
            on_press_start: None,
            name: None,
        }
    }

    /// The accessible name, when the visible label alone doesn't say it ("Join Squad Up" on a
    /// button that shows "Join"). Default: the label.
    pub fn accessibility_label(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// `variant="primary"`: the one main action on a surface.
    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    /// `variant="soft"` (the default): ordinary actions.
    pub fn soft(self) -> Self {
        self.variant(ButtonVariant::Soft)
    }

    /// `variant="ghost"`: low-emphasis actions in toolbars and rows.
    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// `variant="positive"`: accepting what is happening now (answering a call).
    pub fn positive(self) -> Self {
        self.variant(ButtonVariant::Positive)
    }

    /// `variant="danger"`: the destructive main action of a confirmation.
    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    /// `variant="quietDanger"`: a destructive action among other actions.
    pub fn quiet_danger(self) -> Self {
        self.variant(ButtonVariant::QuietDanger)
    }

    /// `variant="text"`: an inline action that reads like a link.
    pub fn text(self) -> Self {
        self.variant(ButtonVariant::Text)
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn start_icon(mut self, icon: LoungeIcon) -> Self {
        self.start_icon = Some(icon);
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// The action is not available: out of the tab order, dimmed.
    /// Tracks focus with `handle`, so a view can focus the control.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Busy: still focusable, ignores presses, a spinner in the icon's place or over the label (so
    /// the width never changes). `disabled` wins: a disabled button shows no spinner.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// `aria-disabled`: not available right now, but still focusable. Dimmed, ignores presses.
    pub fn unavailable(mut self, unavailable: bool) -> Self {
        self.unavailable = unavailable;
        self
    }

    /// The layer the button sits on, for a kit composite that knows it (a card is `Fill`).
    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Called as a press begins, ahead of the [`Self::on_click`] it may end in: the left button
    /// going down on the control, or Enter or Space with it focused (`true` for a key held down,
    /// which did not begin here). For an owner that must know what stood there when the press
    /// began. A click from assistive technology has no beginning.
    pub fn on_press_start(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_press_start = Some(Rc::new(handler));
        self
    }
}

/// The interactive part every button shares: the pill, its states, its ring and its handler.
fn pill(
    id: ElementId,
    focus: Option<FocusHandle>,
    look: ButtonLook,
    p: &Palette,
    state: Availability,
    window: &mut Window,
    cx: &mut App,
) -> base::Button {
    let focus = focus.unwrap_or_else(|| focus_handle(&id, window, cx));
    let ring = state.focusable() && shows_focus(&focus, window);
    let (hover, pressed) = (c(look.hover(p)), c(look.pressed(p)));
    base::Button::new(id)
        .track_focus(&focus)
        // In a message row that is not the list's Tab stop, Tab skips it (`RowTabScope`).
        .when(!super::chat::RowTabScope::active(cx), |pill| {
            pill.tab_stop(false)
        })
        .disabled(state.disabled)
        .relative()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_FULL))
        .text_color(c(look.label))
        .opacity(state.opacity())
        .when_some(look.background, |pill, background| pill.bg(c(background)))
        .when(state.acts(), |pill| {
            pill.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .active(move |style| style.bg(pressed))
        })
        .when(ring, |pill| pill.child(outer_focus_ring(p, RADIUS_FULL)))
        // GPUI has no busy state and its disabled state also takes focus away, so a busy or
        // unavailable control says so in its accessible description.
        .when_some(state.announcement(), |pill, said| {
            pill.aria_description(said)
        })
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let state = Availability::of(self.disabled, self.loading, self.unavailable);
        let look = button_look(&p, self.variant, Surface::or_current(self.on, cx));
        let label_color = c(look.label);
        let mut button = pill(self.id, self.focus, look, &p, state, window, cx)
            .accessibility_label(self.name.clone().unwrap_or_else(|| self.label.clone()))
            .h(px(self.size.height()))
            .max_w_full()
            .px(px(self.size.padding()))
            .gap(px(SPACE_SM))
            .when(self.full_width, |button| button.w_full());
        if let Some(handler) = self.on_click.filter(|_| state.acts()) {
            button = button.on_click(move |event, window, cx| handler(event, window, cx));
        }
        if let Some(handler) = self.on_press_start.filter(|_| state.acts()) {
            let by_key = handler.clone();
            button = button
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    handler(false, window, cx)
                })
                .on_key_down(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        by_key(event.is_held, window, cx)
                    }
                });
        }
        let spinner = || {
            Spinner::new("button-spinner")
                .size(IconSize::Sm)
                .color(label_color)
        };
        let over_label = state.busy && self.start_icon.is_none();
        button
            .children(self.start_icon.map(|icon| {
                div()
                    .size(px(ICON_SM))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|slot| {
                        if state.busy {
                            slot.child(spinner())
                        } else {
                            slot.child(Icon::new(icon).size(ICON_SM).color(label_color))
                        }
                    })
            }))
            .child(
                styled_text(self.size.label_type(), self.label)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when(over_label, |label| label.opacity(0.)),
            )
            .when(over_label, |button| {
                button.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(spinner()),
                )
            })
    }
}

/// A small clickable pill: the size and type of a small [`super::Pill`] (`Live`, a role), but a
/// control. At rest it wears the pill's own look; hovered and pressed it tints like every button;
/// `pressed(true)` (a toggle that is on) fills it. Give it a `text`, an `icon`, or both; with only
/// an icon it is a round toggle the pill's height. `name` is the accessible name, and an
/// icon-only pill's tooltip on hover.
#[derive(IntoElement)]
pub struct PillButton {
    id: ElementId,
    name: SharedString,
    text: Option<SharedString>,
    icon: Option<LoungeIcon>,
    tone: super::PillTone,
    /// `Some` once the caller says it is a toggle (`pressed`): on or off.
    pressed: Option<bool>,
    on: Option<Surface>,
    focus: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
    tip: Option<SharedString>,
}

impl PillButton {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            text: None,
            icon: None,
            tone: super::PillTone::Neutral,
            pressed: None,
            on: None,
            focus: None,
            on_click: None,
            tip: None,
        }
    }

    /// A tooltip in place of the default: give one to a pill with a word when the word alone
    /// does not say what a press does.
    pub fn tip(mut self, tip: Option<impl Into<SharedString>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }

    /// What hovering shows: the given words, else the name of an icon-only pill.
    pub fn tooltip_text(&self) -> Option<&SharedString> {
        self.tip
            .as_ref()
            .or_else(|| self.text.is_none().then_some(&self.name))
    }

    /// The visible word.
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn icon(mut self, icon: LoungeIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// `Danger` or `Neutral` (the default); other tones read as neutral.
    pub fn tone(mut self, tone: super::PillTone) -> Self {
        self.tone = tone;
        self
    }

    /// A toggle, on or off: when on the pill fills (danger, or accent for neutral), and assistive
    /// tech hears its state either way.
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = Some(pressed);
        self
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// The toggle state a pill button tells assistive tech: none for a plain button.
fn pill_toggled(pressed: Option<bool>) -> Option<gpui_kit::accesskit::Toggled> {
    pressed.map(|on| {
        if on {
            gpui_kit::accesskit::Toggled::True
        } else {
            gpui_kit::accesskit::Toggled::False
        }
    })
}

/// A pill button's paint: the pill's chip and tone colour at rest, the tone filled when pressed.
fn pill_button_look(p: &Palette, tone: super::PillTone, pressed: bool, on: Surface) -> ButtonLook {
    let chip = stand_out_fill(p, on);
    let (background, label, hover_amount, pressed_amount) = match (tone, pressed) {
        (super::PillTone::Danger, true) => (
            p.danger,
            p.on_danger,
            STATE_HOVER_ON_FILL,
            STATE_PRESSED_ON_FILL,
        ),
        (_, true) => (
            p.accent,
            p.on_accent,
            STATE_HOVER_ON_FILL,
            STATE_PRESSED_ON_FILL,
        ),
        (super::PillTone::Danger, false) => (chip, p.danger, STATE_HOVER, STATE_PRESSED),
        (_, false) => (chip, p.text_secondary, STATE_HOVER, STATE_PRESSED),
    };
    ButtonLook {
        background: Some(background),
        label,
        state_base: background,
        hover_amount,
        pressed_amount,
    }
}

impl RenderOnce for PillButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let on = Surface::or_current(self.on, cx);
        let look = pill_button_look(&p, self.tone, self.pressed.unwrap_or(false), on);
        let ink = c(look.label);
        let round = self.text.is_none();
        let tip = self.tooltip_text().cloned();
        let mut button = pill(
            self.id,
            self.focus,
            look,
            &p,
            Availability::of(false, false, false),
            window,
            cx,
        )
        .when_some(pill_toggled(self.pressed), |button, state| {
            button.aria_toggled(state)
        })
        .accessibility_label(self.name)
        .h(px(ICON_LG))
        .gap(px(SPACE_XS))
        .when(round, |button| button.w(px(ICON_LG)))
        .when(!round, |button| button.px(px(SPACE_SM)))
        .when_some(tip, with_tip);
        if let Some(handler) = self.on_click {
            button = button.on_click(move |event, window, cx| handler(event, window, cx));
        }
        button
            .children(
                self.icon
                    .map(|icon| Icon::new(icon).size(ICON_XS).color(ink)),
            )
            .children(self.text.map(|text| {
                styled_text(TEXT_TAG, text)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
            }))
    }
}

/// The variants an icon button takes: the Button looks of those names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconButtonVariant {
    #[default]
    Ghost,
    Soft,
    Primary,
    Danger,
}

impl IconButtonVariant {
    pub const ALL: [IconButtonVariant; 4] = [
        IconButtonVariant::Ghost,
        IconButtonVariant::Soft,
        IconButtonVariant::Primary,
        IconButtonVariant::Danger,
    ];

    fn button(self) -> ButtonVariant {
        match self {
            IconButtonVariant::Ghost => ButtonVariant::Ghost,
            IconButtonVariant::Soft => ButtonVariant::Soft,
            IconButtonVariant::Primary => ButtonVariant::Primary,
            IconButtonVariant::Danger => ButtonVariant::Danger,
        }
    }
}

/// An icon button's paint (`IconButton`'s `Root`): the variant's look, or for `selected` a fill that
/// stands out with an accent icon; on the accent pill a ghost or soft button takes the on-accent ink.
pub fn icon_button_look(
    p: &Palette,
    variant: IconButtonVariant,
    selected: bool,
    on: Surface,
) -> ButtonLook {
    let look = button_look(p, variant.button(), on);
    let quiet = matches!(variant, IconButtonVariant::Ghost | IconButtonVariant::Soft);
    let on_accent = on == Surface::Accent && !selected && quiet;
    let tint = stand_out_fill(p, Surface::Accent);
    let selected_fill = if on == Surface::Accent {
        p.fill
    } else {
        stand_out_fill(p, on)
    };
    let soft = variant == IconButtonVariant::Soft;
    let (background, label, state_base) = if selected {
        (Some(selected_fill), p.accent_text, selected_fill)
    } else if on_accent {
        let background = soft.then_some(tint);
        (background, p.on_accent, if soft { tint } else { p.accent })
    } else {
        (look.background, look.label, look.state_base)
    };
    let on_fill = on_accent || (!selected && !quiet);
    ButtonLook {
        background,
        label,
        state_base,
        hover_amount: if on_fill {
            STATE_HOVER_ON_FILL
        } else {
            STATE_HOVER
        },
        pressed_amount: if on_fill {
            STATE_PRESSED_ON_FILL
        } else {
            STATE_PRESSED
        },
    }
}

/// The icon an icon button of `size` draws: `icon.sm`, `md` or `lg`.
pub fn icon_size(size: ControlSize) -> f32 {
    match size {
        ControlSize::Sm => ICON_SM,
        ControlSize::Md => ICON_MD,
        ControlSize::Lg => ICON_LG,
    }
}

/// A round button that shows only an icon (`IconButton`). Its label is not drawn: it names the
/// button for screen readers and is its tooltip on hover ([`IconButton::tip`] changes the words).
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    focus: Option<FocusHandle>,
    icon: LoungeIcon,
    label: SharedString,
    size: ControlSize,
    variant: IconButtonVariant,
    color: Option<Hsla>,
    selected: bool,
    toggle: bool,
    disabled: bool,
    loading: bool,
    unavailable: bool,
    on: Option<Surface>,
    tab_stop: Option<bool>,
    on_click: Option<ClickHandler>,
    on_unavailable_press: Option<ClickHandler>,
    badge: Option<(u32, SharedString)>,
    current: bool,
    danger_when_hot: bool,
    fill: bool,
    transmitting: bool,
    tip: Option<SharedString>,
    popup_open: bool,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: LoungeIcon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            focus: None,
            icon,
            label: label.into(),
            size: ControlSize::default(),
            variant: IconButtonVariant::default(),
            color: None,
            selected: false,
            toggle: false,
            disabled: false,
            loading: false,
            unavailable: false,
            on: None,
            tab_stop: None,
            on_click: None,
            on_unavailable_press: None,
            badge: None,
            current: false,
            danger_when_hot: false,
            fill: false,
            transmitting: false,
            tip: None,
            popup_open: false,
        }
    }

    /// The tooltip's words in place of the label (why it is off, a shorter name); `None` keeps
    /// the label. Never wrap the button in a second tooltip.
    pub fn tip(mut self, tip: Option<impl Into<SharedString>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }

    /// The menu or panel this button opens is showing: no tooltip, so none covers it.
    pub fn popup_open(mut self, open: bool) -> Self {
        self.popup_open = open;
        self
    }

    /// What hovering shows; `None` while its popup is open.
    pub fn tooltip_text(&self) -> Option<&SharedString> {
        (!self.popup_open).then(|| self.tip.as_ref().unwrap_or(&self.label))
    }

    /// As wide as its parent (a row of equal buttons), still its size's height.
    pub fn fill_width(mut self) -> Self {
        self.fill = true;
        self
    }

    /// A destructive action among quiet ones (a message's Delete in its toolbar): a ghost button at
    /// rest, the danger colour only while hovered or focused, as the web's quiet danger.
    pub fn danger_when_hot(mut self) -> Self {
        self.danger_when_hot = true;
        self
    }

    /// The place you are in (the web kit's `current`, `aria-current`): an accent ring, and
    /// ", current" in the name after the label. Not a toggle: that is [`IconButton::selected`].
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    pub fn is_current(&self) -> bool {
        self.current
    }

    /// The glyph the button draws.
    #[cfg(test)]
    pub(crate) fn glyph(&self) -> LoungeIcon {
        self.icon
    }

    /// The visible-less label, the button's name before its state.
    pub fn label(&self) -> &SharedString {
        &self.label
    }

    /// A danger count at the top-right corner, as the web kit's `badge`; nothing for 0. `words`
    /// say it ("9 unread") and are added to the button's name.
    pub fn badge(mut self, count: u32, words: impl Into<SharedString>) -> Self {
        self.badge = (count > 0).then(|| (count, words.into()));
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// `size="sm"`.
    pub fn small(self) -> Self {
        self.size(ControlSize::Sm)
    }

    pub fn variant(mut self, variant: IconButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// The icon's colour, only for the player's controls, which draw over a picture or take the
    /// player's own ink. Everything else uses `variant`.
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// A toggle that is on: the fill, with an accent icon.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// A button that is pressed or not, for assistive tech (the web's `aria-pressed`): looks as
    /// [`IconButton::selected`] and says so in its state. Keep the label the same either way.
    pub fn toggle(mut self, pressed: bool) -> Self {
        self.selected = pressed;
        self.toggle = true;
        self
    }

    /// Your voice is going out through this button's mic: a ring in the positive colour. Looks
    /// only; say it elsewhere too where it matters.
    pub fn transmitting(mut self, transmitting: bool) -> Self {
        self.transmitting = transmitting;
        self
    }

    /// Tracks focus with `handle`, so a view can focus the control.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    /// Whether Tab reaches it: off for all but one control of a keyboard list (the Dock).
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = Some(tab_stop);
        self
    }

    /// Disabled: a keyboard list (the Dock) skips it.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Busy: focusable, ignores presses, a spinner in the icon's place.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// `aria-disabled`: focusable and named, dimmed, ignores presses.
    pub fn unavailable(mut self, unavailable: bool) -> Self {
        self.unavailable = unavailable;
        self
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// What a press does while the button is [`IconButton::unavailable`] (the web's
    /// `onUnavailablePress`): say why it can do nothing. The action itself never runs.
    pub fn on_unavailable_press(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_unavailable_press = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let state = Availability::of(self.disabled, self.loading, self.unavailable);
        let on = Surface::or_current(self.on, cx);
        // Hovered or focused, for `danger_when_hot`: kept per button, as the pointer leaves it.
        let hot = self.danger_when_hot.then(|| {
            window.use_keyed_state(
                ElementId::NamedChild(Arc::new(self.id.clone()), "hot".into()),
                cx,
                |_, _| false,
            )
        });
        let focus = self
            .focus
            .clone()
            .unwrap_or_else(|| focus_handle(&self.id, window, cx));
        let is_hot = hot.as_ref().is_some_and(|hot| *hot.read(cx)) || {
            self.danger_when_hot && focus.is_focused(window)
        };
        let look = if is_hot && !self.selected {
            button_look(&p, ButtonVariant::QuietDanger, on)
        } else {
            icon_button_look(&p, self.variant, self.selected, on)
        };
        let ink = self
            .color
            .filter(|_| !self.selected)
            .unwrap_or(c(look.label));
        let icon_size = icon_size(self.size);
        debug_assert!(
            !self.label.trim().is_empty(),
            "an icon button needs a label: it is its name and tooltip ({:?})",
            self.id
        );
        let tip = self.tooltip_text().cloned();
        let label = icon_button_name(
            &self.label,
            self.current,
            self.badge.as_ref().map(|(_, words)| words.as_ref()),
        );
        let mut button = pill(self.id, Some(focus), look, &p, state, window, cx)
            .when_some(hot, |button, hot| {
                button.on_hover(move |hovered, _, cx| {
                    hot.update(cx, |hot, cx| {
                        if *hot != *hovered {
                            *hot = *hovered;
                            cx.notify();
                        }
                    });
                })
            })
            .selected(self.selected)
            .when(self.toggle, |button| {
                button.aria_toggled(if self.selected {
                    gpui_kit::accesskit::Toggled::True
                } else {
                    gpui_kit::accesskit::Toggled::False
                })
            })
            .accessibility_label(label)
            .when_some(self.tab_stop, |button, stop| button.tab_stop(stop))
            .size(px(self.size.height()))
            .when(self.fill, |button| button.w_full())
            .when_some(tip, with_tip);
        if let Some(handler) = self.on_click.filter(|_| state.acts()) {
            button = button.on_click(move |event, window, cx| handler(event, window, cx));
        } else if let Some(handler) = self.on_unavailable_press.filter(|_| state.unavailable) {
            button = button.on_click(move |event, window, cx| handler(event, window, cx));
        }
        if self.current {
            let accent = cx.sem().role.accent;
            let gap = semaphore_design::lounge::BORDER_SELECTED;
            button = button.relative().child(
                div()
                    .absolute()
                    .top(px(-2. * gap))
                    .left(px(-2. * gap))
                    .right(px(-2. * gap))
                    .bottom(px(-2. * gap))
                    .rounded_full()
                    .border(px(gap))
                    .border_color(accent),
            );
        }
        if self.transmitting {
            button = button.relative().child(
                div()
                    .id("icon-button-transmitting")
                    .test_support()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .rounded_full()
                    .border(px(semaphore_design::lounge::BORDER_SELECTED))
                    .border_color(cx.sem().role.positive),
            );
        }
        if let Some((count, words)) = self.badge {
            let ring = cx.sem().role.surface;
            button = button.relative().child(
                div()
                    .absolute()
                    .top(px(-semaphore_design::lounge::SPACE_XS))
                    .right(px(-semaphore_design::lounge::SPACE_XS))
                    .flex()
                    .rounded_full()
                    .border(px(semaphore_design::lounge::BORDER_SELECTED))
                    .border_color(ring)
                    .child(
                        super::Badge::new(words)
                            .count(count)
                            .tone(super::BadgeTone::Danger)
                            .decorative(true),
                    ),
            );
        }
        let glyph = Icon::new(self.icon);
        if state.busy {
            button.child(
                Spinner::new("icon-button-spinner")
                    .size(match icon_size {
                        ICON_SM => IconSize::Sm,
                        ICON_MD => IconSize::Md,
                        _ => IconSize::Lg,
                    })
                    .color(ink),
            )
        } else {
            button.child(glyph.size(icon_size).color(ink))
        }
    }
}

/// An icon button's accessible name: the label, ", current", then the badge's words.
pub fn icon_button_name(label: &str, current: bool, badge: Option<&str>) -> SharedString {
    let mut name = label.to_owned();
    if current {
        name.push_str(", current");
    }
    if let Some(words) = badge {
        name.push_str(", ");
        name.push_str(words);
    }
    name.into()
}

/// One keyboard key as a small outlined tag (`KeyCap`): "Ctrl", "K", "Esc".
#[derive(IntoElement)]
pub struct KeyCap {
    key: SharedString,
    on: Option<Surface>,
}

impl KeyCap {
    pub fn new(key: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            on: None,
        }
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }
}

impl RenderOnce for KeyCap {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        styled_text(TEXT_TAG, self.key)
            .flex_shrink_0()
            .whitespace_nowrap()
            .px(px(SPACE_SM))
            .py(px(SPACE_2XS))
            .border(px(BORDER_HAIRLINE))
            .border_color(c(p.hairline))
            .rounded(px(RADIUS_SM))
            .bg(c(stand_out_fill(&p, Surface::or_current(self.on, cx))))
            .text_color(c(p.text_secondary))
    }
}

/// Vertical room that lifts a one-line choice row to the touch minimum (`ROW_PADDING`).
const ROW_PADDING: f32 = (CONTROL_MD - TEXT_BODY.line_height) / 2.;

/// The offset that centres a control of `height` on the first text line.
fn first_line_offset(height: f32) -> f32 {
    (TEXT_BODY.line_height - height) / 2.
}

/// A choice's label and its optional description (`ChoiceText`).
fn choice_text(
    label: SharedString,
    description: Option<SharedString>,
    disabled: bool,
    p: &Palette,
) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .text_color(c(p.text))
        .when(disabled, |column| column.opacity(STATE_DISABLED))
        .child(styled_text(TEXT_BODY, label))
        .children(
            description.map(|description| {
                styled_text(TEXT_META, description).text_color(c(p.text_secondary))
            }),
        )
}

/// The top margin that puts an icon of `height` beside a choice row on its label's first line.
pub(crate) fn beside_label(height: f32) -> f32 {
    ROW_PADDING + first_line_offset(height)
}

/// The clickable row around a choice: the whole row, text included, activates the control.
fn choice_row<E: Styled + IntoElement>(row: E, disabled: bool) -> E {
    row.flex()
        .items_start()
        .gap(px(SPACE_MD))
        .max_w_full()
        .min_w_0()
        .py(px(ROW_PADDING))
        .when(!disabled, |row| row.cursor_pointer())
}

/// The track's padding and the thumb's travel (`Switch`).
const SWITCH_PAD: f32 = (ICON_XL - ICON_MD) / 2.;
const SWITCH_TRAVEL: f32 = CONTROL_MD - 2. * SWITCH_PAD - ICON_MD;

/// A switch's track and thumb colours: accent and on-accent when on, dim and surface when off.
pub fn switch_paint(p: &Palette, checked: bool) -> ButtonLook {
    let (track, thumb) = if checked {
        (p.accent, p.on_accent)
    } else {
        (p.text_dim, p.surface)
    };
    ButtonLook {
        background: Some(track),
        label: thumb,
        state_base: track,
        hover_amount: if checked {
            STATE_HOVER_ON_FILL
        } else {
            STATE_HOVER
        },
        pressed_amount: if checked {
            STATE_PRESSED_ON_FILL
        } else {
            STATE_PRESSED
        },
    }
}

/// An on/off switch that takes effect at once (`Switch`). The label and an optional description
/// sit at the left, the track at the right; the whole row toggles it.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    focus: Option<FocusHandle>,
    label: SharedString,
    description: Option<SharedString>,
    label_hidden: bool,
    checked: bool,
    disabled: bool,
    on_change: Option<ValueAction<bool>>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            focus: None,
            label: label.into(),
            description: None,
            label_hidden: false,
            checked,
            disabled: false,
            on_change: None,
        }
    }

    /// A line of help under the label.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Hides the text from the eye. It still names the switch.
    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }

    /// Tracks focus with `handle`, so a view can focus the control.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let paint = switch_paint(&p, self.checked);
        let hover = c(paint.hover(&p));
        let focus = self
            .focus
            .clone()
            .unwrap_or_else(|| focus_handle(&self.id, window, cx));
        let ring = !self.disabled && shows_focus(&focus, window);
        let interactive = !self.disabled;
        let group: SharedString = format!("switch-{}", self.id).into();
        let mut element = base::Switch::new(self.id)
            .track_focus(&focus)
            .checked(self.checked)
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .group(group.clone());
        element = choice_row(element, self.disabled);
        if let Some(handler) = self.on_change {
            element = element.on_change(move |checked, _, window, cx| handler(checked, window, cx));
        }
        // Why a switch can't be used is its description, also when spoken.
        if let Some(why) = self.description.clone().filter(|_| self.disabled) {
            element = element.aria_description(why);
        }
        let track = div()
            .relative()
            .flex_shrink_0()
            .w(px(CONTROL_MD))
            .h(px(ICON_XL))
            .mt(px(first_line_offset(ICON_XL)))
            .p(px(SWITCH_PAD))
            .rounded(px(RADIUS_FULL))
            .bg(c(paint.resting()))
            .when(self.disabled, |track| track.opacity(STATE_DISABLED))
            .when(interactive, |track| {
                track.group_hover(group.clone(), move |style| style.bg(hover))
            })
            .child(
                div()
                    .size(px(ICON_MD))
                    .ml(px(if self.checked { SWITCH_TRAVEL } else { 0. }))
                    .rounded(px(RADIUS_FULL))
                    .bg(c(paint.label)),
            )
            .when(ring, |track| track.child(outer_focus_ring(&p, RADIUS_FULL)));
        element
            .when(!self.label_hidden, |row| {
                row.child(choice_text(self.label, self.description, self.disabled, &p))
            })
            .child(track)
    }
}

/// A checkbox's three states: `Indeterminate` is the dash a parent shows when only some of its
/// children are ticked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckState {
    #[default]
    Unchecked,
    Checked,
    Indeterminate,
}

impl CheckState {
    pub fn is_checked(self) -> bool {
        matches!(self, CheckState::Checked)
    }

    /// What a press gives: a partly ticked box becomes checked, a checked one clears.
    pub fn toggled(self) -> Self {
        match self {
            CheckState::Checked => CheckState::Unchecked,
            CheckState::Unchecked | CheckState::Indeterminate => CheckState::Checked,
        }
    }

    /// Drawn filled with the accent: checked or the dash.
    pub fn is_on(self) -> bool {
        !matches!(self, CheckState::Unchecked)
    }

    fn of(state: base::CheckboxState) -> Self {
        match state {
            base::CheckboxState::Unchecked => CheckState::Unchecked,
            base::CheckboxState::Checked => CheckState::Checked,
            base::CheckboxState::Indeterminate => CheckState::Indeterminate,
        }
    }

    fn base(self) -> base::CheckboxState {
        match self {
            CheckState::Unchecked => base::CheckboxState::Unchecked,
            CheckState::Checked => base::CheckboxState::Checked,
            CheckState::Indeterminate => base::CheckboxState::Indeterminate,
        }
    }
}

impl From<bool> for CheckState {
    fn from(checked: bool) -> Self {
        if checked {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        }
    }
}

/// A choice mark's paint (`Mark`, `Ring`): the border, the fill (`None` is clear) and the tint base.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkPaint {
    pub border: semaphore_design::Rgba,
    pub fill: Option<semaphore_design::Rgba>,
    pub ink: semaphore_design::Rgba,
    pub look: ButtonLook,
}

/// A checkbox mark: accent filled with an on-accent tick when on, a dim outline when off.
pub fn checkbox_paint(p: &Palette, on: bool, layer: Surface) -> MarkPaint {
    let under = if on { p.accent } else { tint_base(p, layer) };
    MarkPaint {
        border: if on { p.accent } else { p.text_dim },
        fill: on.then_some(p.accent),
        ink: p.on_accent,
        look: ButtonLook {
            background: on.then_some(p.accent),
            label: p.on_accent,
            state_base: under,
            hover_amount: if on { STATE_HOVER_ON_FILL } else { STATE_HOVER },
            pressed_amount: if on {
                STATE_PRESSED_ON_FILL
            } else {
                STATE_PRESSED
            },
        },
    }
}

/// A radio ring: an accent ring and dot when chosen, a dim ring when not.
pub fn radio_paint(p: &Palette, on: bool, layer: Surface) -> MarkPaint {
    let under = tint_base(p, layer);
    MarkPaint {
        border: if on { p.accent } else { p.text_dim },
        fill: None,
        ink: p.accent,
        look: ButtonLook {
            background: None,
            label: p.accent,
            state_base: under,
            hover_amount: STATE_HOVER,
            pressed_amount: STATE_PRESSED,
        },
    }
}

/// The slot that holds a drawn mark, centred on the first text line, with its focus ring.
fn mark_slot(mark: Div, ring: bool, radius: f32, p: &Palette) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .size(px(ICON_LG))
        .mt(px(first_line_offset(ICON_LG)))
        .child(mark)
        .when(ring, |slot| slot.child(outer_focus_ring(p, radius)))
}

/// A box the user ticks to include or exclude an item (`Checkbox`). The whole row toggles it.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    focus: Option<FocusHandle>,
    label: SharedString,
    state: CheckState,
    description: Option<SharedString>,
    label_hidden: bool,
    disabled: bool,
    on: Option<Surface>,
    on_change: Option<StateHandler>,
    base: Div,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            focus: None,
            label: label.into(),
            state: checked.into(),
            description: None,
            label_hidden: false,
            disabled: false,
            on: None,
            on_change: None,
            base: div(),
        }
    }

    /// `indeterminate`: the dash instead of the tick.
    pub fn state(mut self, state: CheckState) -> Self {
        self.state = state;
        self
    }

    /// A line of help under the label.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Hides the text from the eye. It still names the checkbox.
    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }

    /// Tracks focus with `handle`, so a view can focus the control.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    /// The new checked value. A partly ticked box reports `true`, as a press checks it.
    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(move |state, window, cx| {
            handler(state.is_checked(), window, cx);
        }));
        self
    }

    /// The new state, for a box that has a partly ticked state or a handler that decides its own.
    pub fn on_toggle(
        mut self,
        handler: impl Fn(CheckState, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for Checkbox {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Checkbox {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let paint = checkbox_paint(&p, self.state.is_on(), Surface::or_current(self.on, cx));
        let hover = c(paint.look.hover(&p));
        let focus = self
            .focus
            .clone()
            .unwrap_or_else(|| focus_handle(&self.id, window, cx));
        let ring = !self.disabled && shows_focus(&focus, window);
        let group: SharedString = format!("checkbox-{}", self.id).into();
        let mut element = base::Checkbox::new(self.id);
        *element.style() = self.base.style().clone();
        element = element
            .track_focus(&focus)
            .state(self.state.base())
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .group(group.clone());
        element = choice_row(element, self.disabled);
        if let Some(handler) = self.on_change {
            element = element.on_change(move |state, _, window, cx| {
                handler(CheckState::of(state), window, cx);
            });
        }
        let tick = match self.state {
            CheckState::Unchecked => None,
            CheckState::Checked => Some(LoungeIcon::Check),
            CheckState::Indeterminate => Some(LoungeIcon::Minus),
        };
        let mark = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_SM))
            .border(px(BORDER_SELECTED))
            .border_color(c(paint.border))
            .when_some(paint.fill, |mark, fill| mark.bg(c(fill)))
            .when(self.disabled, |mark| mark.opacity(STATE_DISABLED))
            .when(!self.disabled, |mark| {
                mark.group_hover(group.clone(), move |style| style.bg(hover))
            })
            .children(tick.map(|tick| Icon::new(tick).size(ICON_XS).color(c(paint.ink))));
        element
            .child(mark_slot(mark, ring, RADIUS_SM, &p))
            .when(!self.label_hidden, |row| {
                row.child(choice_text(self.label, self.description, self.disabled, &p))
            })
    }
}

/// One option of a [`RadioGroup`], or a radio a screen lays out itself.
#[derive(IntoElement)]
pub struct Radio {
    id: ElementId,
    label: SharedString,
    description: Option<SharedString>,
    checked: bool,
    disabled: bool,
    on: Option<Surface>,
    focus: Option<FocusHandle>,
    tab_stop: bool,
    position: Option<(usize, usize)>,
    on_select: Option<Action>,
    tip: Option<SharedString>,
}

impl Radio {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: None,
            checked,
            disabled: false,
            on: None,
            focus: None,
            tab_stop: true,
            position: None,
            on_select: None,
            tip: None,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A tooltip on hover, also when disabled: why it can't be chosen.
    pub fn tip(mut self, tip: Option<impl Into<SharedString>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Radio {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let paint = radio_paint(&p, self.checked, Surface::or_current(self.on, cx));
        let hover = c(paint.look.hover(&p));
        let focus = self
            .focus
            .clone()
            .unwrap_or_else(|| focus_handle(&self.id, window, cx));
        let ring = !self.disabled && shows_focus(&focus, window);
        let group: SharedString = format!("radio-{}", self.id).into();
        let tip_id = ElementId::Name(format!("{}-tip", self.id).into());
        let mut element = base::Radio::new(self.id)
            .track_focus(&focus)
            .tab_stop(self.tab_stop)
            .checked(self.checked)
            .disabled(self.disabled)
            .accessibility_label(self.label.clone())
            .group(group.clone());
        if let Some((index, count)) = self.position {
            element = element.set_position(index, count);
        }
        element = choice_row(element, self.disabled);
        if let Some(handler) = self.on_select {
            element = element.on_change(move |_, _, window, cx| handler(window, cx));
        }
        let mark = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_FULL))
            .border(px(BORDER_SELECTED))
            .border_color(c(paint.border))
            .when(self.disabled, |mark| mark.opacity(STATE_DISABLED))
            .when(!self.disabled, |mark| {
                mark.group_hover(group.clone(), move |style| style.bg(hover))
            })
            .when(self.checked, |mark| {
                mark.child(
                    div()
                        .size(px(SPACE_SM))
                        .rounded(px(RADIUS_FULL))
                        .bg(c(paint.ink)),
                )
            });
        let radio = element
            .child(mark_slot(mark, ring, RADIUS_FULL, &p))
            .child(choice_text(self.label, self.description, self.disabled, &p));
        // A disabled control takes no hover, so the tip hangs on a wrapper round it.
        match self.tip {
            Some(tip) => with_tip(div().id(tip_id).child(radio), tip).into_any_element(),
            None => radio.into_any_element(),
        }
    }
}

/// One choice of a [`RadioGroup`].
#[derive(Debug, Clone, PartialEq)]
pub struct RadioOption {
    pub label: SharedString,
    pub description: Option<SharedString>,
    pub disabled: bool,
    /// A tooltip on hover: why a disabled option can't be chosen.
    pub tip: Option<SharedString>,
}

impl RadioOption {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            description: None,
            disabled: false,
            tip: None,
        }
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn tip(mut self, tip: Option<impl Into<SharedString>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }
}

/// How a radio group lays its options out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    #[default]
    Vertical,
    Horizontal,
}

/// The option an arrow key moves to from `current`: the next (`step` 1) or previous (-1) enabled
/// one, wrapping round. `None` when no option is enabled or `current` is not one of them.
pub fn radio_step(disabled: &[bool], current: usize, step: isize) -> Option<usize> {
    let enabled: Vec<usize> = (0..disabled.len()).filter(|&i| !disabled[i]).collect();
    let at = enabled.iter().position(|&i| i == current)?;
    let count = enabled.len() as isize;
    let next = (at as isize + step).rem_euclid(count) as usize;
    enabled.get(next).copied()
}

/// Where a key moves the focus of a roving list (a radio group, a tab row): the arrows step one
/// enabled item, wrapping round; Home and End go to the first and last enabled item.
pub fn roving_target(disabled: &[bool], current: usize, key: &str) -> Option<usize> {
    match key {
        "down" | "right" => radio_step(disabled, current, 1),
        "up" | "left" => radio_step(disabled, current, -1),
        "home" => disabled.iter().position(|&off| !off),
        "end" => disabled.iter().rposition(|&off| !off),
        _ => None,
    }
}

/// The option that is the group's one Tab stop: the selected one, or the first enabled one.
pub fn radio_tab_stop(disabled: &[bool], selected: Option<usize>) -> Option<usize> {
    selected
        .filter(|&i| disabled.get(i) == Some(&false))
        .or_else(|| disabled.iter().position(|&off| !off))
}

/// A set of options where exactly one is chosen (`RadioGroup`). The group is one Tab stop (the
/// selected option); the arrows move focus and selection together, skipping disabled options and
/// wrapping round.
#[derive(IntoElement)]
pub struct RadioGroup {
    id: ElementId,
    label: SharedString,
    label_hidden: bool,
    options: Vec<RadioOption>,
    selected: Option<usize>,
    orientation: Orientation,
    disabled: bool,
    on: Option<Surface>,
    focus: Option<FocusHandle>,
    on_change: Option<ValueAction<usize>>,
}

impl RadioGroup {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        options: Vec<RadioOption>,
        selected: Option<usize>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            label_hidden: false,
            options,
            selected,
            orientation: Orientation::default(),
            disabled: false,
            on: None,
            focus: None,
            on_change: None,
        }
    }

    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }

    /// Tracks the group's Tab stop with `handle`, so a view can focus the group.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for RadioGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let disabled: Vec<bool> = self
            .options
            .iter()
            .map(|option| self.disabled || option.disabled)
            .collect();
        let stop = radio_tab_stop(&disabled, self.selected);
        let name = self.id.to_string();
        let handles: Vec<FocusHandle> = (0..self.options.len())
            .map(|index| {
                let id = ElementId::named_usize(format!("{name}-option"), index);
                focus_handle(&id, window, cx)
            })
            .collect();
        // A caller's handle stands for the whole group: focusing it hands focus to the Tab stop.
        if let (Some(caller), Some(stop)) = (&self.focus, stop)
            && caller.is_focused(window)
        {
            let target = handles[stop].clone();
            window.defer(cx, move |window, cx| target.focus(window, cx));
        }
        let count = self.options.len();
        let horizontal = self.orientation == Orientation::Horizontal;
        let on_change = self.on_change.clone();
        let keys = handles.clone();
        let mut group = base::RadioGroup::new(self.id.clone())
            .axis(if horizontal {
                Axis::Horizontal
            } else {
                Axis::Vertical
            })
            .flex()
            .min_w_0()
            .max_w_full()
            .when(horizontal, |group| {
                group.flex_row().flex_wrap().gap_x(px(SPACE_XL))
            })
            .when(!horizontal, |group| group.flex_col())
            .when_some(self.focus.clone(), |group, caller| {
                group.track_focus(&caller.tab_stop(false))
            });
        if !self.disabled {
            let disabled = disabled.clone();
            group = group.on_key_down(move |event: &KeyDownEvent, window, cx| {
                // A radio group moves with the arrows only (Home and End are a tab row's).
                let key = event.keystroke.key.as_str();
                if !matches!(key, "down" | "right" | "up" | "left") {
                    return;
                }
                let Some(current) = keys.iter().position(|handle| handle.is_focused(window)) else {
                    return;
                };
                let Some(next) = roving_target(&disabled, current, key) else {
                    return;
                };
                cx.stop_propagation();
                keys[next].focus(window, cx);
                if let Some(on_change) = &on_change {
                    on_change(next, window, cx);
                }
            });
        }
        let options = self.options.into_iter().enumerate().map(|(index, option)| {
            let on_change = self.on_change.clone();
            let mut radio = Radio::new(
                ElementId::named_usize(format!("{name}-radio"), index),
                option.label,
                self.selected == Some(index),
            )
            .disabled(disabled[index]);
            radio.description = option.description;
            radio.tip = option.tip;
            radio.on = self.on;
            radio.focus = Some(handles[index].clone());
            radio.tab_stop = stop == Some(index);
            radio.position = Some((index, count));
            radio.on_select(move |window, cx| {
                if let Some(on_change) = &on_change {
                    on_change(index, window, cx);
                }
            })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_XS))
            .min_w_0()
            .max_w_full()
            .when(!self.label_hidden, |root| {
                root.child(field_label(self.label.clone(), &p))
            })
            .child(group.children(options))
    }
}

/// The label every field and group label shares: meta size, semibold, secondary (`FieldLabelText`).
pub(crate) fn field_label(label: impl Into<SharedString>, p: &Palette) -> Div {
    styled_text(
        semaphore_design::lounge::TextStyle {
            weight: TEXT_BODY_STRONG.weight,
            ..TEXT_META
        },
        label,
    )
    .text_color(c(p.text_secondary))
}

/// How tall a [`Slider::tick`] is.
const TICK_HEIGHT: f32 = 12.;

/// A number in a range by dragging (`Slider`), on gpui-kit's own: dragging and the role come with
/// it, keys don't. It has no focus or key handling, and assistive technology's increment and
/// decrement move the thumb without a `SliderEvent`, so a view that needs keys handles them itself
/// and sets the value (as the call view's screen-share volume does). Hold a `kit_slider::SliderState` entity in your view. The label row (the label, and
/// the formatted value at the right) shows unless `label_hidden`.
#[derive(IntoElement)]
pub struct Slider {
    state: Entity<kit_slider::SliderState>,
    label: SharedString,
    label_hidden: bool,
    format_value: Option<Rc<dyn Fn(f32) -> SharedString>>,
    disabled: bool,
    tick: Option<f32>,
}

impl Slider {
    pub fn new(state: &Entity<kit_slider::SliderState>, label: impl Into<SharedString>) -> Self {
        Self {
            state: state.clone(),
            label: label.into(),
            label_hidden: false,
            format_value: None,
            disabled: false,
            tick: None,
        }
    }

    /// A small mark across the rail at `fraction` (0 to 1) of its length, for a value worth finding
    /// again: 100% on a 0 to 200% volume.
    pub fn tick(mut self, fraction: f32) -> Self {
        self.tick = Some(fraction.clamp(0., 1.));
        self
    }

    /// The value as text beside the label: "80%".
    pub fn format_value(mut self, format: impl Fn(f32) -> SharedString + 'static) -> Self {
        self.format_value = Some(Rc::new(format));
        self
    }

    /// Hides the label row from the eye. It still names the slider.
    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let value = self.state.read(cx).value().start();
        let shown = self.format_value.as_ref().map(|format| format(value));
        // The fill and thumb are the accent, which the theme mapping hands to gpui-kit. Its rail
        // takes no colour of ours, so the web's `railFill` (the surface colour on a card) is not
        // drawn here yet.
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_XS))
            .w_full()
            .min_w_0()
            .when(self.disabled, |root| root.opacity(STATE_DISABLED))
            .when(!self.label_hidden, |root| {
                root.child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .gap(px(SPACE_MD))
                        .min_w_0()
                        .child(field_label(self.label.clone(), &p))
                        .children(shown.map(|shown| field_label(shown, &p).flex_shrink_0())),
                )
            })
            .child(
                div()
                    .relative()
                    .h(px(CONTROL_MD))
                    .flex()
                    .items_center()
                    // Under the rail and thumb, and taller than the rail so it shows either side.
                    // The rail spans the whole width, the thumb centred on its value.
                    .children(self.tick.map(|fraction| {
                        div()
                            .absolute()
                            .left(relative(fraction))
                            .ml(px(-1.))
                            .top(px((CONTROL_MD - TICK_HEIGHT) / 2.))
                            .w(px(2.))
                            .h(px(TICK_HEIGHT))
                            .rounded(px(1.))
                            .bg(c(p.text_secondary))
                    }))
                    .child(
                        kit_slider::Slider::new(&self.state)
                            .horizontal()
                            .disabled(self.disabled)
                            .accessibility_label(self.label),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui_kit::*` brings GPUI's `test` attribute in too, and it would win.
    use crate::kit::look::mix;
    use crate::kit::look::tests::inputs;
    use crate::theme::Sem;
    use crate::theme::color::contrast_ratio;
    use core::prelude::v1::test;

    #[test]
    fn disabled_wins_over_loading_and_unavailable() {
        let state = Availability::of(true, true, true);
        assert!(state.disabled && !state.busy && !state.unavailable);
        assert!(!state.acts() && !state.focusable());
        assert_eq!(state.opacity(), STATE_DISABLED);
        // Disabled is the base control's own state; nothing extra is said.
        assert_eq!(state.announcement(), None);
        assert_eq!(
            Availability::of(false, true, false).announcement(),
            Some("busy")
        );
        assert_eq!(
            Availability::of(false, false, true).announcement(),
            Some("unavailable")
        );
    }

    #[test]
    fn loading_stays_focusable_and_ignores_presses() {
        let state = Availability::of(false, true, true);
        assert!(state.busy && !state.unavailable);
        assert!(!state.acts());
        assert!(state.focusable());
        // Busy is not dimmed: it shows a spinner instead.
        assert_eq!(state.opacity(), 1.);
    }

    #[test]
    fn unavailable_is_focusable_dimmed_and_inert() {
        let state = Availability::of(false, false, true);
        assert!(state.unavailable && state.focusable() && !state.acts());
        assert_eq!(state.opacity(), STATE_DISABLED);
        let ready = Availability::of(false, false, false);
        assert!(ready.acts() && ready.focusable());
        assert_eq!(ready.opacity(), 1.);
    }

    #[test]
    fn pill_buttons_rest_as_the_pill_and_fill_when_pressed() {
        use crate::kit::PillTone;
        for input in inputs() {
            let p = Sem::new(input).roles;
            let name = input.name();
            let rest = pill_button_look(&p, PillTone::Danger, false, Surface::Surface);
            assert_eq!(rest.background, Some(stand_out_fill(&p, Surface::Surface)));
            assert_eq!(rest.label, p.danger);
            assert_eq!(rest.hover_amount, STATE_HOVER);
            let on = pill_button_look(&p, PillTone::Danger, true, Surface::Surface);
            assert_eq!((on.background, on.label), (Some(p.danger), p.on_danger));
            assert_eq!(on.hover_amount, STATE_HOVER_ON_FILL);
            let camera = pill_button_look(&p, PillTone::Neutral, true, Surface::Surface);
            assert_eq!(
                (camera.background, camera.label),
                (Some(p.accent), p.on_accent)
            );
            // Pressed or not, the word reads on its fill.
            for look in [rest, on, camera] {
                let ratio = contrast_ratio(look.label, look.background.unwrap_or(p.surface));
                assert!(ratio >= 3., "{name}: {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn icon_buttons_follow_the_web_look() {
        for input in inputs() {
            let p = Sem::new(input).roles;
            let ghost = icon_button_look(&p, IconButtonVariant::Ghost, false, Surface::Surface);
            assert_eq!(ghost.background, None);
            assert_eq!(ghost.label, p.text_secondary);
            assert_eq!(ghost.hover_amount, STATE_HOVER);
            let primary = icon_button_look(&p, IconButtonVariant::Primary, false, Surface::Surface);
            assert_eq!(primary.background, Some(p.accent));
            assert_eq!(primary.hover_amount, STATE_HOVER_ON_FILL);
            let selected = icon_button_look(&p, IconButtonVariant::Primary, true, Surface::Surface);
            assert_eq!(selected.background, Some(p.fill));
            assert_eq!(selected.label, p.accent_text);
            assert_eq!(selected.hover_amount, STATE_HOVER);
            let on_card = icon_button_look(&p, IconButtonVariant::Ghost, true, Surface::Fill);
            assert_eq!(on_card.background, Some(p.surface));
            let on_accent = icon_button_look(&p, IconButtonVariant::Ghost, false, Surface::Accent);
            assert_eq!(on_accent.background, None);
            assert_eq!(on_accent.label, p.on_accent);
            assert_eq!(on_accent.state_base, p.accent);
            assert_eq!(on_accent.hover_amount, STATE_HOVER_ON_FILL);
            let soft_on_accent =
                icon_button_look(&p, IconButtonVariant::Soft, false, Surface::Accent);
            assert_eq!(
                soft_on_accent.background,
                Some(mix(p.on_accent, p.accent, STATE_PRESSED_ON_FILL))
            );
        }
        assert_eq!(icon_size(ControlSize::Sm), ICON_SM);
        assert_eq!(icon_size(ControlSize::Md), ICON_MD);
        assert_eq!(icon_size(ControlSize::Lg), ICON_LG);
    }

    #[test]
    fn switches_checkboxes_and_radios_paint_their_roles() {
        let p = Sem::default().roles;
        let on = switch_paint(&p, true);
        assert_eq!((on.resting(), on.label), (p.accent, p.on_accent));
        assert_eq!(on.hover_amount, STATE_HOVER_ON_FILL);
        let off = switch_paint(&p, false);
        assert_eq!((off.resting(), off.label), (p.text_dim, p.surface));
        assert_eq!(off.hover_amount, STATE_HOVER);
        assert_eq!(SWITCH_PAD, 3.);
        assert_eq!(SWITCH_TRAVEL, 16.);
        assert_eq!(ROW_PADDING, 9.);

        let ticked = checkbox_paint(&p, true, Surface::Surface);
        assert_eq!((ticked.border, ticked.fill), (p.accent, Some(p.accent)));
        assert_eq!(ticked.look.state_base, p.accent);
        let clear = checkbox_paint(&p, false, Surface::Fill);
        assert_eq!((clear.border, clear.fill), (p.text_dim, None));
        assert_eq!(clear.look.state_base, p.fill);

        let chosen = radio_paint(&p, true, Surface::Ground);
        assert_eq!((chosen.border, chosen.ink), (p.accent, p.accent));
        assert_eq!(chosen.look.state_base, p.ground);
        assert_eq!(radio_paint(&p, false, Surface::Surface).border, p.text_dim);
    }

    #[test]
    fn arrows_skip_disabled_radios_and_wrap() {
        let disabled = [false, true, false, false];
        assert_eq!(radio_step(&disabled, 0, 1), Some(2));
        assert_eq!(radio_step(&disabled, 3, 1), Some(0));
        assert_eq!(radio_step(&disabled, 0, -1), Some(3));
        assert_eq!(radio_step(&disabled, 2, -1), Some(0));
        // Focus on a disabled one (never happens) or no enabled options: nothing moves.
        assert_eq!(radio_step(&disabled, 1, 1), None);
        assert_eq!(radio_step(&[true, true], 0, 1), None);
        assert_eq!(radio_step(&[false], 0, 1), Some(0));
    }

    #[test]
    fn the_tab_stop_is_the_selected_radio_or_the_first_enabled() {
        assert_eq!(radio_tab_stop(&[false, false], Some(1)), Some(1));
        assert_eq!(radio_tab_stop(&[true, false, false], None), Some(1));
        assert_eq!(radio_tab_stop(&[false, true], Some(1)), Some(0));
        assert_eq!(radio_tab_stop(&[true, true], None), None);
    }

    #[test]
    fn a_pill_toggle_tells_assistive_tech_its_state_either_way() {
        use gpui_kit::accesskit::Toggled;
        assert_eq!(pill_toggled(Some(true)), Some(Toggled::True));
        assert_eq!(pill_toggled(Some(false)), Some(Toggled::False));
        assert_eq!(pill_toggled(None), None, "a plain pill is not a toggle");
    }

    #[test]
    fn a_press_checks_a_partly_selected_box() {
        assert_eq!(CheckState::Unchecked.toggled(), CheckState::Checked);
        assert_eq!(CheckState::Checked.toggled(), CheckState::Unchecked);
        assert_eq!(CheckState::Indeterminate.toggled(), CheckState::Checked);
        assert!(CheckState::Checked.is_checked());
        assert!(!CheckState::Indeterminate.is_checked());
        assert!(CheckState::Indeterminate.is_on());
        assert!(!CheckState::Unchecked.is_on());
    }

    #[test]
    fn control_marks_read_on_every_theme() {
        // The new pairings, swept as the theme tests sweep theirs: non-text marks and the
        // switch's thumb need 3:1 against what they sit on; the tick and the key cap's text 4.5:1
        // and 3:1.
        for input in inputs() {
            let p = Sem::new(input).roles;
            let name = input.name();
            let check = |what: &str, ink, on, target: f32| {
                let ratio = contrast_ratio(ink, on);
                assert!(
                    ratio >= target,
                    "{name}: {what} is {ratio:.2}:1, need {target}:1"
                );
            };
            check("tick on the accent", p.on_accent, p.accent, 4.5);
            check("thumb on the on-track", p.on_accent, p.accent, 3.);
            for layer in [Surface::Ground, Surface::Surface, Surface::Fill] {
                let under = tint_base(&p, layer);
                // The palette promises the accent 3:1 on the ground and the surface, not on fill.
                if layer != Surface::Fill {
                    check("accent mark on its layer", p.accent, under, 3.);
                }
                let fill = stand_out_fill(&p, layer);
                check("key cap text", p.text_secondary, fill, 4.5);
                check("field label", p.text_secondary, under, 4.5);
                check("choice text", p.text, under, 4.5);
            }
        }
    }
}
