//! Colours a user chooses (`ColourField`), and how a role's colour shows (`ColourDot`,
//! `NameColourPreview`), after the web kit's components of the same names.
//!
//! A chosen colour is stored as chosen and never drawn as is: the dot and the preview pass it
//! through the role-colour rule. The swatches are the one exception: they are the choice itself.

use super::controls::{field_label, radio_tab_stop, roving_target};
use super::look::{c, focus_handle, outer_focus_ring, shows_focus, styled_text};
use super::{Icon, TextField, with_tip};
use crate::theme::color::hsla_of;
use crate::theme::{SemTheme, ThemeInput};
use gpui_kit::base::{self, TestSupportExt as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::colour_params::PEOPLE;
use semaphore_design::lounge::{
    BORDER_HAIRLINE, BORDER_SELECTED, CONTROL_MD, ICON_MD, RADIUS_CARD, RADIUS_FULL, SPACE_2XS,
    SPACE_MD, SPACE_SM, STATE_DISABLED, TEXT_BODY_STRONG, TEXT_META,
};
use semaphore_design::{LoungeIcon, Mode, Rgba, derive_palette, readable_background, role_colour};

/// The names of the nine people colours, in the table's order.
const PEOPLE_NAMES: [&str; 9] = [
    "Pink",
    "Orange",
    "Gold",
    "Lime",
    "Green",
    "Teal",
    "Blue",
    "Periwinkle",
    "Purple",
];

/// What the hex field says while it holds something that is not a colour.
pub const COLOUR_INVALID: &str = "Enter a colour like #8e75ff.";

/// A ready-made colour: `#rrggbb` and the name a screen reader and the tooltip say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColourSwatch {
    pub value: SharedString,
    pub label: SharedString,
}

/// The nine people colours as swatches: the role editor's presets.
pub fn people_swatches() -> Vec<ColourSwatch> {
    PEOPLE
        .iter()
        .zip(PEOPLE_NAMES)
        .map(|(colour, label)| ColourSwatch {
            value: format!("#{colour:06x}").into(),
            label: label.into(),
        })
        .collect()
}

/// `#rgb` or `#rrggbb` (the `#` optional, any case) as lower-case `#rrggbb`; `None` for
/// anything else.
pub fn parse_hex(text: &str) -> Option<String> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !matches!(digits.len(), 3 | 6) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digits = digits.to_ascii_lowercase();
    Some(if digits.len() == 3 {
        format!(
            "#{}",
            digits.chars().flat_map(|d| [d, d]).collect::<String>()
        )
    } else {
        format!("#{digits}")
    })
}

/// Six digits: what is taken while typing ("#abc" may be on its way to "#abcdef").
fn is_full_hex(text: &str) -> bool {
    let text = text.trim();
    text.strip_prefix('#').unwrap_or(text).len() == 6 && parse_hex(text).is_some()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColourFieldEvent {
    /// The user chose a colour (lower-case `#rrggbb`), or none.
    Changed(Option<String>),
}

/// A colour: a row of ready-made swatches (one Tab stop; the arrows move and choose) and a hex
/// field for any other. With [`ColourField::none_label`] there is one more radio, for no colour.
/// The field keeps what is typed until it is a colour: six digits are taken at once, the
/// three-digit shorthand on Enter or when focus leaves; emptied, it chooses no colour.
pub struct ColourField {
    id: SharedString,
    label: SharedString,
    swatches: Vec<ColourSwatch>,
    none_label: Option<SharedString>,
    helper: Option<SharedString>,
    disabled: bool,
    value: Option<String>,
    input: Entity<InputState>,
    _input: Subscription,
}

impl EventEmitter<ColourFieldEvent> for ColourField {}

impl ColourField {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        swatches: Vec<ColourSwatch>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |field, input, event, window, cx| match event {
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        if is_full_hex(&text) {
                            field.choose(parse_hex(&text), cx);
                        }
                        cx.notify();
                    }
                    InputEvent::Blur | InputEvent::PressEnter { .. } => field.commit(window, cx),
                    _ => {}
                },
            );
        Self {
            id: id.into(),
            label: label.into(),
            swatches,
            none_label: None,
            helper: None,
            disabled: false,
            value: None,
            input,
            _input: subscription,
        }
    }

    /// Offers "no colour" as one more choice after the swatches, named this.
    pub fn none_label(mut self, label: impl Into<SharedString>) -> Self {
        self.none_label = Some(label.into());
        self
    }

    /// A line of help under the hex field.
    pub fn helper(mut self, helper: impl Into<SharedString>) -> Self {
        self.helper = Some(helper.into());
        self
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    pub fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }

    /// What the field as it reads chooses, ahead of Enter or blur: a form saves this.
    pub fn typed_value(&self, cx: &App) -> Option<String> {
        let text = self.input.read(cx).value();
        parse_hex(&text).or_else(|| {
            if text.trim().is_empty() && self.none_label.is_some() {
                None
            } else {
                self.value.clone()
            }
        })
    }

    /// The hex field holds something that is not a colour: a form holds its save.
    pub fn is_invalid(&self, cx: &App) -> bool {
        let text = self.input.read(cx).value();
        !text.trim().is_empty() && parse_hex(&text).is_none()
    }

    /// A value from outside (the role read again, a reset): it replaces the typed text unless
    /// that already names it. Emits nothing.
    pub fn set_value(&mut self, value: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let value = value.map(|v| parse_hex(v).unwrap_or_else(|| v.to_ascii_lowercase()));
        if self.value == value {
            return;
        }
        self.value = value;
        if parse_hex(&self.input.read(cx).value()) != self.value {
            self.write_text(window, cx);
        }
        cx.notify();
    }

    /// As [`ColourField::set_value`], but whatever is typed goes too.
    pub fn reset(&mut self, value: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_value(value, window, cx);
        self.write_text(window, cx);
        cx.notify();
    }

    /// For stories: text in the field as if typed.
    #[cfg(feature = "stories")]
    pub(crate) fn type_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        cx.notify();
    }

    fn write_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.value.clone().unwrap_or_default();
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn choose(&mut self, value: Option<String>, cx: &mut Context<Self>) {
        if self.disabled || self.value == value {
            return;
        }
        self.value = value.clone();
        cx.emit(ColourFieldEvent::Changed(value));
        cx.notify();
    }

    /// A swatch pressed (or reached with the arrows): it also replaces whatever the field holds.
    fn pick(&mut self, value: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        self.choose(value, cx);
        self.write_text(window, cx);
        cx.notify();
    }

    /// Enter, or focus leaving the field.
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if let Some(colour) = parse_hex(&text) {
            self.choose(Some(colour), cx);
        } else if text.trim().is_empty() {
            if self.none_label.is_some() {
                self.choose(None, cx);
            } else {
                self.write_text(window, cx);
            }
        }
        cx.notify();
    }

    fn swatch_row(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.sem().roles;
        let mut choices: Vec<(Option<String>, SharedString)> = self
            .swatches
            .iter()
            .map(|s| (parse_hex(&s.value), s.label.clone()))
            .collect();
        if let Some(label) = &self.none_label {
            choices.push((None, label.clone()));
        }
        let count = choices.len();
        let selected = choices.iter().position(|(value, _)| *value == self.value);
        let disabled = vec![self.disabled; count];
        let stop = radio_tab_stop(&disabled, selected);
        let ids: Vec<ElementId> = choices
            .iter()
            .map(|(value, _)| {
                let key = value.as_deref().map_or("none", |v| &v[1..]);
                ElementId::Name(format!("{}-swatch-{key}", self.id).into())
            })
            .collect();
        let handles: Vec<FocusHandle> = ids.iter().map(|id| focus_handle(id, window, cx)).collect();
        let keys = handles.clone();
        let values: Vec<Option<String>> = choices.iter().map(|(v, _)| v.clone()).collect();
        let field = cx.weak_entity();
        let mut group =
            base::RadioGroup::new(ElementId::Name(format!("{}-swatches", self.id).into()))
                .axis(Axis::Horizontal)
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(SPACE_2XS))
                .min_w_0()
                .max_w_full();
        if !self.disabled {
            group = group.on_key_down(move |event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if !matches!(key, "down" | "right" | "up" | "left") {
                    return;
                }
                let Some(current) = keys.iter().position(|h| h.is_focused(window)) else {
                    return;
                };
                let Some(next) = roving_target(&vec![false; count], current, key) else {
                    return;
                };
                cx.stop_propagation();
                keys[next].focus(window, cx);
                let value = values[next].clone();
                field
                    .update(cx, |field, cx| field.pick(value, window, cx))
                    .ok();
            });
        }
        let radios = choices
            .into_iter()
            .enumerate()
            .map(|(index, (value, label))| {
                let checked = selected == Some(index);
                let ring = !self.disabled && shows_focus(&handles[index], window);
                let fill = value
                    .as_deref()
                    .and_then(|v| u32::from_str_radix(&v[1..], 16).ok())
                    .map(|rgb| Rgba(rgb << 8 | 0xff));
                // The check reads in black or white, whichever the colour takes; on "no colour"
                // the struck circle stays, chosen or not: the ring marks the choice.
                let mark = match fill {
                    Some(fill) => checked.then(|| {
                        let inks = [Rgba(0x0000_00ff), Rgba(0xffff_ffff)];
                        let ink = readable_background(fill, inks).map_or(inks[1], |r| r.ink);
                        Icon::new(LoungeIcon::Check).size(ICON_MD).color(c(ink))
                    }),
                    None => Some(Icon::new(LoungeIcon::Ban).size(ICON_MD).color(c(p.text))),
                };
                let (pick, value_for_click) = (cx.weak_entity(), value.clone());
                let radio = base::Radio::new(ids[index].clone())
                    .track_focus(&handles[index])
                    .tab_stop(stop == Some(index))
                    .checked(checked)
                    .disabled(self.disabled)
                    .accessibility_label(label.clone())
                    .set_position(index, count)
                    .on_change(move |_, _, window, cx| {
                        let value = value_for_click.clone();
                        pick.update(cx, |field, cx| field.pick(value, window, cx))
                            .ok();
                    })
                    .relative()
                    .size(px(CONTROL_MD))
                    .rounded(px(RADIUS_FULL))
                    .p(px(BORDER_SELECTED))
                    .border(px(BORDER_SELECTED))
                    .border_color(if checked {
                        c(p.text)
                    } else {
                        transparent_black()
                    })
                    .when(!self.disabled, |radio| radio.cursor_pointer())
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_FULL))
                            .bg(c(fill.unwrap_or(p.fill)))
                            .border(px(BORDER_HAIRLINE))
                            .border_color(c(p.hairline))
                            .when(self.disabled, |mark| mark.opacity(STATE_DISABLED))
                            .children(mark),
                    )
                    .when(ring, |radio| radio.child(outer_focus_ring(&p, RADIUS_FULL)));
                // A press on the chosen swatch changes no radio: it still drops what was typed.
                let again = cx.weak_entity();
                with_tip(
                    div()
                        .id(ElementId::Name(format!("{}-tip-{index}", self.id).into()))
                        .on_click(move |_, window, cx| {
                            let value = value.clone();
                            again
                                .update(cx, |field, cx| field.pick(value, window, cx))
                                .ok();
                        })
                        .child(radio),
                    label,
                )
            })
            .collect::<Vec<_>>();
        group.children(radios).into_any_element()
    }
}

impl Render for ColourField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.sem().roles;
        let invalid = self.is_invalid(cx);
        let swatches = self.swatch_row(window, cx);
        let mut hex = TextField::new(
            ElementId::Name(format!("{}-hex", self.id).into()),
            &self.input,
            format!("{} (hex)", self.label),
        )
        .placeholder("#8e75ff")
        .error(invalid)
        .disabled(self.disabled);
        if invalid {
            hex = hex.helper(COLOUR_INVALID);
        } else if let Some(helper) = &self.helper {
            hex = hex.helper(helper.clone());
        }
        div()
            .id(ElementId::Name(self.id.clone()))
            .test_support()
            .role(Role::Group)
            .aria_label(self.label.clone())
            .flex()
            .flex_col()
            .gap(px(SPACE_SM))
            .min_w_0()
            .max_w_full()
            .child(field_label(self.label.clone(), &p))
            .child(swatches)
            .child(hex)
    }
}

/// The mark of a role's colour, beside the role's name (which carries the meaning).
#[derive(IntoElement)]
pub struct ColourDot {
    colour: SharedString,
}

impl ColourDot {
    /// `colour`: the stored `#rrggbb`, drawn through the role-colour rule.
    pub fn new(colour: impl Into<SharedString>) -> Self {
        Self {
            colour: colour.into(),
        }
    }
}

impl RenderOnce for ColourDot {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem();
        let drawn = sem.role_colour(Some(&self.colour)).unwrap_or(sem.role.text);
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(ICON_MD))
            .child(div().size(px(SPACE_SM)).rounded(px(RADIUS_FULL)).bg(drawn))
    }
}

/// A name in its role colour as it will look on the dark and on the light theme, whichever is on
/// now, both derived from the colour and intensity in use.
#[derive(IntoElement)]
pub struct NameColourPreview {
    name: SharedString,
    colour: Option<SharedString>,
}

impl NameColourPreview {
    pub fn new(name: impl Into<SharedString>, colour: Option<impl Into<SharedString>>) -> Self {
        Self {
            name: name.into(),
            colour: colour.map(Into::into),
        }
    }
}

/// The ink the preview draws the name in on one theme.
pub(crate) fn preview_ink(input: ThemeInput, mode: Mode, colour: Option<&str>) -> Hsla {
    let palette = derive_palette(input.base, mode, input.intensity);
    colour
        .and_then(|hex| role_colour(hex, &palette, mode))
        .map_or_else(|| hsla_of(palette.text), hsla_of)
}

impl RenderOnce for NameColourPreview {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let input = cx.sem().input;
        let halves =
            [(Mode::Dark, "Dark theme"), (Mode::Light, "Light theme")].map(|(mode, label)| {
                let palette = derive_palette(input.base, mode, input.intensity);
                let ink = preview_ink(input, mode, self.colour.as_deref());
                div()
                    .id(SharedString::from(format!("name-preview-{label}")))
                    .test_support()
                    .role(Role::Group)
                    .aria_label(format!("{label}: {}", self.name))
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w(px(CONTROL_MD * 3.))
                    .p(px(SPACE_MD))
                    .rounded(px(RADIUS_CARD))
                    .border(px(BORDER_HAIRLINE))
                    .border_color(c(palette.hairline))
                    .bg(c(palette.surface))
                    .child(styled_text(TEXT_META, label).text_color(c(palette.text_secondary)))
                    .child(
                        styled_text(TEXT_BODY_STRONG, self.name.clone())
                            .text_color(ink)
                            .min_w_0()
                            .truncate(),
                    )
            });
        div()
            .id("name-preview")
            .test_support()
            .role(Role::Group)
            .aria_label("Name preview")
            .flex()
            .flex_wrap()
            .gap(px(SPACE_SM))
            .min_w_0()
            .children(halves)
    }
}
