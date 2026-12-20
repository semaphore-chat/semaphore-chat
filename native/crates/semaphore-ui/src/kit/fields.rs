//! TextField and SelectField in the design system's look (`frontend/src/kit/fields/`): the label
//! above, never floating; a fill box that stands out from its layer, with a focus ring; the helper
//! or the error under it. gpui-kit's editor and select supply the behaviour.
//!
//! [`notched`] and [`floating_label`] are the old outlined frame, for the hand-built multiline
//! fields of screens not yet on the design system (epic #848).

use super::controls::field_label;
use super::look::{Surface, c, focus_ring, stand_out_fill, styled_text};
use super::{Icon, IconButton, ValueAction};
use crate::theme::SemTheme;
use gpui_kit::component::IndexPath;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{
    BORDER_FOCUS_OFFSET, BORDER_SELECTED, CONTROL_LG, ICON_MD, ICON_XS, RADIUS_FIELD, RADIUS_FULL,
    SPACE_LG, SPACE_SM, SPACE_XS, STATE_DISABLED, TEXT_BODY, TEXT_META,
};
use semaphore_design::{LoungeIcon, Palette};

/// A text state for [`TextField`]. Hold it in your view: it is the field's value and focus.
pub fn text_state(window: &mut Window, cx: &mut App, masked: bool) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).masked(masked))
}

/// Enter in any of these fields calls `submit`: the view's own button method, so its busy check
/// is the one a click meets. A plain Enter only: not with Shift or the secondary key, and not
/// while an input method has marked text in the field (that Enter commits the composition).
/// Hold the subscriptions in the view.
pub fn submit_on_enter<V: 'static>(
    fields: &[Entity<InputState>],
    window: &mut Window,
    cx: &mut Context<V>,
    submit: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Vec<Subscription> {
    fields
        .iter()
        .map(|field| {
            let submit = submit.clone();
            cx.subscribe_in(
                field,
                window,
                move |view, field, event: &InputEvent, window, cx| {
                    let InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    } = event
                    else {
                        return;
                    };
                    let composing = field
                        .update(cx, |field, cx| field.marked_text_range(window, cx))
                        .is_some();
                    if !composing {
                        submit(view, window, cx);
                    }
                },
            )
        })
        .collect()
}

/// A state for [`SelectField`] over a fixed list of labels.
pub fn select_state(
    items: Vec<SharedString>,
    selected: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SelectState<Vec<SharedString>>> {
    let selected = selected.map(|index| IndexPath::default().row(index));
    cx.new(|cx| SelectState::new(items, selected, window, cx))
}

/// A field's shape: the standard rounded box, or fully round (a search).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldShape {
    #[default]
    Field,
    Round,
}

impl FieldShape {
    pub fn radius(self) -> f32 {
        match self {
            FieldShape::Field => RADIUS_FIELD,
            FieldShape::Round => RADIUS_FULL,
        }
    }
}

/// The field box's paint (`FieldBox`): the fill that stands out from `on`, and a border that is
/// clear at rest (it holds the room an error takes) and danger when invalid.
pub fn field_box_paint(
    p: &Palette,
    on: Surface,
    error: bool,
) -> (semaphore_design::Rgba, Option<semaphore_design::Rgba>) {
    (stand_out_fill(p, on), error.then_some(p.danger))
}

/// The label above a field, with "required" beside it when it is.
pub(crate) fn label_row(label: SharedString, required: bool, p: &Palette) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(px(SPACE_SM))
        .min_w_0()
        .child(field_label(label, p))
        .when(required, |row| {
            row.child(styled_text(TEXT_META, "required").text_color(c(p.text_dim)))
        })
}

/// The helper, or the error in its place in danger with a warning icon.
pub(crate) fn message(
    id: ElementId,
    helper: Option<SharedString>,
    error: bool,
    p: &Palette,
) -> Option<impl IntoElement> {
    let helper = helper.filter(|helper| !helper.is_empty())?;
    let tone = if error { p.danger } else { p.text_secondary };
    Some(
        div()
            .id(id)
            .flex()
            .items_start()
            .gap(px(SPACE_XS))
            .min_w_0()
            .text_color(c(tone))
            .aria_label(helper.clone())
            .test_support()
            .when(error, |row| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(TEXT_META.line_height))
                        .child(
                            Icon::new(LoungeIcon::TriangleAlert)
                                .size(ICON_XS)
                                .color(c(p.danger)),
                        ),
                )
            })
            .child(styled_text(TEXT_META, helper).min_w_0()),
    )
}

/// The label, the box and the message around a field (`FieldShell`), dimmed as a whole when
/// disabled.
fn shell(
    id: ElementId,
    label: Option<Div>,
    field: impl IntoElement,
    message: Option<impl IntoElement>,
    disabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(SPACE_XS))
        .when(disabled, |root| root.opacity(STATE_DISABLED))
        .children(label)
        .child(field)
        .children(message)
}

/// The box itself: fill, clear or danger border, the ring while focused (on any focus, as a
/// browser field shows it). A multiline field's box grows with its text and starts at the top.
fn field_box(
    p: &Palette,
    on: Surface,
    error: bool,
    shape: FieldShape,
    focused: bool,
    multiline: bool,
) -> Div {
    let (fill, border) = field_box_paint(p, on, error);
    div()
        .relative()
        .w_full()
        .min_w_0()
        .min_h(px(CONTROL_LG))
        .flex()
        .gap(px(SPACE_SM))
        .px(px(SPACE_LG - BORDER_SELECTED))
        .when(multiline, |frame| frame.items_start().py(px(SPACE_SM)))
        .when(!multiline, |frame| frame.items_center())
        .rounded(px(shape.radius()))
        .border(px(BORDER_SELECTED))
        .border_color(border.map(c).unwrap_or(transparent_black()))
        .bg(c(fill))
        .text_color(c(p.text))
        .when(focused, |frame| {
            frame.child(focus_ring(p, shape.radius(), BORDER_FOCUS_OFFSET))
        })
}

/// Whether the field draws its own hint over the text: an empty single line does. A multiline box's
/// textarea paints its hint itself, so a second one would show twice, offset. Pure.
pub(crate) fn overlay_placeholder(multiline: bool, empty: bool) -> bool {
    empty && !multiline
}

/// What a [`TextField`] edits: one line, or a multiline box (the web `TextField`'s `multiline`).
#[derive(Clone)]
enum FieldText {
    Line(Entity<InputState>),
    Multiline(Entity<TextareaState>),
}

/// A field where the user types text (`TextField`): one line, or multiline for long text. The
/// label sits above it unless hidden; `error` marks it invalid and shows the helper as the error
/// in its place.
#[derive(IntoElement)]
pub struct TextField {
    id: ElementId,
    text: FieldText,
    label: SharedString,
    label_hidden: bool,
    placeholder: Option<SharedString>,
    helper: Option<SharedString>,
    error: bool,
    required: bool,
    disabled: bool,
    shape: FieldShape,
    start_icon: Option<LoungeIcon>,
    /// A control drawn after the input (a [`PasswordField`]'s reveal toggle).
    end: Option<AnyElement>,
    on: Option<Surface>,
}

impl TextField {
    pub fn new(
        id: impl Into<ElementId>,
        state: &Entity<InputState>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            text: FieldText::Line(state.clone()),
            label: label.into(),
            label_hidden: false,
            placeholder: None,
            helper: None,
            error: false,
            required: false,
            disabled: false,
            shape: FieldShape::default(),
            start_icon: None,
            end: None,
            on: None,
        }
    }

    /// The web's `TextField` with `multiline`: a field that grows with its text (`rows` in the
    /// state's `auto_grow`), in the same filled box and with the same label above.
    pub fn multiline(
        id: impl Into<ElementId>,
        state: &Entity<TextareaState>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            text: FieldText::Multiline(state.clone()),
            label: label.into(),
            label_hidden: false,
            placeholder: None,
            helper: None,
            error: false,
            required: false,
            disabled: false,
            shape: FieldShape::default(),
            start_icon: None,
            end: None,
            on: None,
        }
    }

    /// A hint inside the empty field. It does not replace the label.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// A line of help under the field; with [`TextField::error`], the error message.
    pub fn helper(mut self, helper: impl Into<SharedString>) -> Self {
        self.helper = Some(helper.into());
        self
    }

    /// Marks the field invalid: a danger border, and the helper drawn as the error.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Hides the label from the eye. It still names the field.
    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }

    pub fn shape(mut self, shape: FieldShape) -> Self {
        self.shape = shape;
        self
    }

    /// An icon at the start of the field.
    pub fn start_icon(mut self, icon: LoungeIcon) -> Self {
        self.start_icon = Some(icon);
        self
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    /// A control after the input, inside the box.
    fn end(mut self, end: impl IntoElement) -> Self {
        self.end = Some(end.into_any_element());
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (focused, empty) = match &self.text {
            FieldText::Line(state) => {
                let state = state.read(cx);
                (
                    state.focus_handle(cx).is_focused(window),
                    state.value().is_empty(),
                )
            }
            FieldText::Multiline(state) => {
                let state = state.read(cx);
                (
                    state.focus_handle(cx).is_focused(window),
                    state.value().is_empty(),
                )
            }
        };
        let multiline = matches!(&self.text, FieldText::Multiline(_));
        let message_id =
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "message".into());
        let p = cx.sem().roles;
        let field = field_box(
            &p,
            Surface::or_current(self.on, cx),
            self.error,
            self.shape,
            focused,
            multiline,
        )
        .children(
            self.start_icon
                .map(|icon| Icon::new(icon).size(ICON_MD).color(c(p.text_secondary))),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .child(match &self.text {
                    FieldText::Line(state) => Input::new(state)
                        .id(self.id.clone())
                        .aria_label(self.label.clone())
                        .appearance(false)
                        .disabled(self.disabled)
                        .px_0()
                        .text_size(px(TEXT_BODY.size))
                        .into_any_element(),
                    // The textarea takes no element id of its own: a wrapper carries the field's,
                    // as the single line's input does.
                    FieldText::Multiline(state) => div()
                        .id(self.id.clone())
                        .test_support()
                        .w_full()
                        .child(
                            Textarea::new(state)
                                .aria_label(self.label.clone())
                                .appearance(false)
                                .bordered(false)
                                .with_size(gpui_kit::component::Size::XSmall)
                                .disabled(self.disabled)
                                .text_size(px(TEXT_BODY.size))
                                .line_height(px(TEXT_BODY.line_height))
                                .font_family(TEXT_BODY.family),
                        )
                        .into_any_element(),
                })
                .children(
                    self.placeholder
                        .filter(|_| overlay_placeholder(multiline, empty))
                        .map(|shown| {
                            // A multiline box paints its own hint (the textarea's); only a single line
                            // needs this one.
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .flex()
                                .items_center()
                                .text_color(c(p.text_dim))
                                .child(styled_text(TEXT_BODY, shown))
                        }),
                ),
        )
        .children(self.end);
        shell(
            ElementId::NamedChild(std::sync::Arc::new(self.id), "shell".into()),
            (!self.label_hidden).then(|| label_row(self.label, self.required, &p)),
            field,
            message(message_id, self.helper, self.error, &p),
            self.disabled,
        )
    }
}

/// A password field (`PasswordField`): a [`TextField`] with a reveal toggle at its end. The toggle
/// is a pressed button, "Show password", that switches the state between masked and plain text; the
/// text and caret stay. Hold the state from [`text_state`] as for a `TextField` (any `masked`: the
/// field sets it from the visibility). Without [`PasswordField::visible`] the field keeps its own
/// visibility; pass it to show a value a dialog generated, and hear the toggle with
/// [`PasswordField::on_visibility`].
#[derive(IntoElement)]
pub struct PasswordField {
    id: ElementId,
    state: Entity<InputState>,
    label: SharedString,
    helper: Option<SharedString>,
    error: bool,
    required: bool,
    disabled: bool,
    visible: Option<bool>,
    on_visibility: Option<ValueAction<bool>>,
    on: Option<Surface>,
}

impl PasswordField {
    pub fn new(
        id: impl Into<ElementId>,
        state: &Entity<InputState>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            label: label.into(),
            helper: None,
            error: false,
            required: false,
            disabled: false,
            visible: None,
            on_visibility: None,
            on: None,
        }
    }

    /// A line of help under the field; with [`PasswordField::error`], the error message.
    pub fn helper(mut self, helper: impl Into<SharedString>) -> Self {
        self.helper = Some(helper.into());
        self
    }

    /// Marks the field invalid: a danger border, and the helper drawn as the error.
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Disabled: the field and its toggle.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Whether the password shows as text. Controlled: the caller owns it.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = Some(visible);
        self
    }

    /// Hears the toggle, with the new visibility. The state's mask is already set.
    pub fn on_visibility(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_visibility = Some(std::rc::Rc::new(handler));
        self
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }
}

impl RenderOnce for PasswordField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let own = window.use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "visible".into()),
            cx,
            |_, _| false,
        );
        // The mask last put on the state, as the state has no getter. `None` before the first frame.
        let applied = window.use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "masked".into()),
            cx,
            |_, _| None::<bool>,
        );
        let visible = self.visible.unwrap_or_else(|| *own.read(cx));
        // The mask follows the visibility, so a caller that shows a generated value needs nothing else.
        if *applied.read(cx) != Some(!visible) {
            applied.update(cx, |applied, _| *applied = Some(!visible));
            self.state
                .update(cx, |state, cx| state.set_masked(!visible, window, cx));
        }
        let toggle = {
            let state = self.state.clone();
            let handler = self.on_visibility;
            IconButton::new(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "toggle".into()),
                if visible {
                    LoungeIcon::EyeOff
                } else {
                    LoungeIcon::Eye
                },
                "Show password",
            )
            .small()
            .toggle(visible)
            .disabled(self.disabled)
            .on_click(move |_, window, cx| {
                let next = !visible;
                state.update(cx, |state, cx| state.set_masked(!next, window, cx));
                applied.update(cx, |applied, _| *applied = Some(!next));
                own.update(cx, |own, cx| {
                    *own = next;
                    cx.notify();
                });
                if let Some(handler) = &handler {
                    handler(next, window, cx);
                }
            })
        };
        let mut field = TextField::new(self.id, &self.state, self.label)
            .error(self.error)
            .required(self.required)
            .disabled(self.disabled)
            .end(toggle);
        if let Some(helper) = self.helper {
            field = field.helper(helper);
        }
        if let Some(on) = self.on {
            field = field.on_surface(on);
        }
        field
    }
}

/// A field where the user picks one option from a list that opens on demand (`SelectField`):
/// gpui-kit's list and keyboard handling in the field box.
#[derive(IntoElement)]
pub struct SelectField {
    id: ElementId,
    state: Entity<SelectState<Vec<SharedString>>>,
    label: SharedString,
    label_hidden: bool,
    placeholder: Option<SharedString>,
    helper: Option<SharedString>,
    error: bool,
    disabled: bool,
    on: Option<Surface>,
}

impl SelectField {
    pub fn new(
        id: impl Into<ElementId>,
        state: &Entity<SelectState<Vec<SharedString>>>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            label: label.into(),
            label_hidden: false,
            placeholder: None,
            helper: None,
            error: false,
            disabled: false,
            on: None,
        }
    }

    /// Shown while nothing is chosen.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    pub fn helper(mut self, helper: impl Into<SharedString>) -> Self {
        self.helper = Some(helper.into());
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }
}

impl RenderOnce for SelectField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self
            .state
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx);
        let message_id =
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "message".into());
        let p = cx.sem().roles;
        let field = field_box(
            &p,
            Surface::or_current(self.on, cx),
            self.error,
            FieldShape::Field,
            focused,
            false,
        )
        .px_0()
        .child(
            div().size_full().flex().items_center().child(
                Select::new(&self.state)
                    .id(self.id.clone())
                    .accessibility_label(self.label.clone())
                    .placeholder(self.placeholder.unwrap_or_default())
                    .appearance(false)
                    .disabled(self.disabled)
                    .h(px(CONTROL_LG - 2. * BORDER_SELECTED))
                    .pl(px(SPACE_LG - BORDER_SELECTED))
                    .pr(px(SPACE_SM))
                    .text_size(px(TEXT_BODY.size)),
            ),
        );
        shell(
            ElementId::NamedChild(std::sync::Arc::new(self.id), "shell".into()),
            (!self.label_hidden).then(|| label_row(self.label, false, &p)),
            field,
            message(message_id, self.helper, self.error, &p),
            self.disabled,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::look::tests::inputs;
    use crate::theme::Sem;
    use crate::theme::color::contrast_ratio;
    use core::prelude::v1::test;

    #[test]
    fn only_an_empty_single_line_draws_its_own_hint() {
        assert!(overlay_placeholder(false, true));
        assert!(!overlay_placeholder(false, false), "typed text hides it");
        // The textarea paints a multiline box's hint: a second copy would show twice, offset.
        assert!(!overlay_placeholder(true, true));
        assert!(!overlay_placeholder(true, false));
    }

    #[test]
    fn the_box_stands_out_and_an_error_draws_the_border() {
        let p = Sem::default().roles;
        assert_eq!(field_box_paint(&p, Surface::Surface, false), (p.fill, None));
        assert_eq!(
            field_box_paint(&p, Surface::Fill, true),
            (p.surface, Some(p.danger))
        );
        assert_eq!(FieldShape::Field.radius(), RADIUS_FIELD);
        assert_eq!(FieldShape::Round.radius(), RADIUS_FULL);
    }

    /// The lowest placeholder contrast the palette gives today: `text_dim` on a field's fill is
    /// under the 4.5:1 text target (about 4.2 to 4.4 on the default base, in both clients). The
    /// palette promises `text_dim` only on the ground and the surface; the placeholder question is
    /// issue #873. Until it is settled this holds the level where it is, so it can only go up.
    const PLACEHOLDER_FLOOR: f32 = 4.1;

    #[test]
    fn text_dim_pairings_on_every_theme() {
        for input in inputs() {
            let p = Sem::new(input).roles;
            let name = input.name();
            for on in [Surface::Ground, Surface::Surface] {
                let (fill, _) = field_box_paint(&p, on, false);
                let ratio = contrast_ratio(p.text_dim, fill);
                assert!(
                    ratio >= PLACEHOLDER_FLOOR,
                    "{name} on {on:?}: placeholder {ratio:.2}:1"
                );
                // "required", the off switch track and the unchecked checkbox and radio borders
                // all draw `text_dim` on the layer itself.
                let under = crate::kit::look::tint_base(&p, on);
                let ratio = contrast_ratio(p.text_dim, under);
                assert!(
                    ratio >= 4.5,
                    "{name} on {on:?}: text_dim on the layer {ratio:.2}:1"
                );
            }
        }
    }

    #[test]
    fn field_text_reads_on_every_theme() {
        for input in inputs() {
            let p = Sem::new(input).roles;
            for on in [Surface::Ground, Surface::Surface] {
                let (fill, _) = field_box_paint(&p, on, false);
                let name = input.name();
                let check = |what: &str, ink, target: f32| {
                    let ratio = contrast_ratio(ink, fill);
                    assert!(ratio >= target, "{name} on {on:?}: {what} {ratio:.2}:1");
                };
                check("value", p.text, 4.5);
                check("start icon", p.text_secondary, 3.);
                // The danger border is a non-text mark beside the fill.
                check("error border", p.danger, 3.);
                let under = crate::kit::look::tint_base(&p, on);
                for (what, ink) in [
                    ("helper", p.text_secondary),
                    ("error", p.danger),
                    ("label", p.text_secondary),
                ] {
                    let ratio = contrast_ratio(ink, under);
                    assert!(ratio >= 4.5, "{name} on {on:?}: {what} {ratio:.2}:1");
                }
            }
        }
    }
}
