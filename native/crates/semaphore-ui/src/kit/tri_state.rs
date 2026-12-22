//! TriState: deny, inherit or allow one permission (`frontend/src/kit/controls/TriState.tsx`).

use super::ValueAction;
use super::look::{
    Surface, c, focus_handle, mix, outer_focus_ring, shows_focus, stand_out_fill, styled_text,
};
use super::overlays::with_tip;
use super::{Icon, IconSize};
use crate::theme::SemTheme;
use gpui_kit::base;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{
    BORDER_HAIRLINE, CONTROL_LG, CONTROL_MD, CONTROL_SM, RADIUS_FULL, SPACE_MD, SPACE_XS,
    STATE_DISABLED, STATE_HOVER, STATE_HOVER_ON_FILL, STATE_PRESSED, STATE_PRESSED_ON_FILL,
    TEXT_BODY, TEXT_META,
};
use semaphore_design::{LoungeIcon, Palette, Rgba as Token};
use std::rc::Rc;

/// The three settings, in the order the segments are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriStateValue {
    Deny,
    Inherit,
    Allow,
}

impl TriStateValue {
    pub const ALL: [TriStateValue; 3] = [Self::Deny, Self::Inherit, Self::Allow];

    /// The segment's accessible name and tooltip.
    pub fn name(self) -> &'static str {
        match self {
            Self::Deny => "Deny",
            Self::Inherit => "Inherit",
            Self::Allow => "Allow",
        }
    }

    pub fn icon(self) -> LoungeIcon {
        match self {
            Self::Deny => LoungeIcon::X,
            Self::Inherit => LoungeIcon::Minus,
            Self::Allow => LoungeIcon::Check,
        }
    }
}

/// A segment's paint: its fill, its icon, and its hover and pressed fills.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentPaint {
    pub background: Token,
    pub icon: Token,
    pub hover: Token,
    pub pressed: Token,
}

/// The chosen segment is filled with the danger, neutral or positive role; the others stand out
/// quietly from `on`. `ground` reads on the neutral and positive fills: both promise contrast
/// with it.
pub fn segment_paint(
    p: &Palette,
    value: TriStateValue,
    selected: bool,
    on: Surface,
) -> SegmentPaint {
    let (background, icon) = match (selected, value) {
        (false, _) => (stand_out_fill(p, on), p.text_secondary),
        (true, TriStateValue::Deny) => (p.danger, p.on_danger),
        (true, TriStateValue::Inherit) => (p.text_secondary, p.ground),
        (true, TriStateValue::Allow) => (p.positive, p.ground),
    };
    let (hover, pressed) = if selected {
        (STATE_HOVER_ON_FILL, STATE_PRESSED_ON_FILL)
    } else {
        (STATE_HOVER, STATE_PRESSED)
    };
    SegmentPaint {
        background,
        icon,
        hover: mix(p.text, background, hover),
        pressed: mix(p.text, background, pressed),
    }
}

/// Deny, inherit or allow: three joined segments that work as a radio group (one Tab stop, the
/// selected segment; the arrows move and select, wrapping round). A blocked segment takes focus
/// but cannot be chosen; its reason shows on hover, and under the control while it has keyboard
/// focus or after it is pressed. A disabled control shows its reason all the time.
///
/// Each segment's id is `<id>-deny`, `<id>-inherit` or `<id>-allow`.
#[derive(IntoElement)]
pub struct TriState {
    id: SharedString,
    label: SharedString,
    label_hidden: bool,
    description: Option<SharedString>,
    hint: Option<SharedString>,
    value: TriStateValue,
    disabled: bool,
    blocked: Vec<TriStateValue>,
    reason: Option<SharedString>,
    on: Option<Surface>,
    on_change: Option<ValueAction<TriStateValue>>,
}

impl TriState {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: TriStateValue,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            label_hidden: false,
            description: None,
            hint: None,
            value,
            disabled: false,
            blocked: Vec::new(),
            reason: None,
            on: None,
            on_change: None,
        }
    }

    pub fn label_hidden(mut self) -> Self {
        self.label_hidden = true;
        self
    }

    /// What the setting does.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// What Inherit comes to here ("Inherit: allowed").
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Segments that can be focused but not chosen. Inherit is never blocked.
    pub fn blocked(mut self, blocked: &[TriStateValue]) -> Self {
        self.blocked = blocked.to_vec();
        self
    }

    /// Why segments are blocked, or why the control is disabled.
    pub fn reason(mut self, reason: impl Into<SharedString>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn on_surface(mut self, on: Surface) -> Self {
        self.on = Some(on);
        self
    }

    pub fn on_change(
        mut self,
        handler: impl Fn(TriStateValue, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    fn is_blocked(&self, value: TriStateValue) -> bool {
        !self.disabled && value != TriStateValue::Inherit && self.blocked.contains(&value)
    }

    /// The name a screen reader reads for a segment: a blocked one says so, and why.
    pub fn segment_name(&self, value: TriStateValue) -> SharedString {
        match (self.is_blocked(value), &self.reason) {
            (true, Some(reason)) => format!("{}, unavailable: {reason}", value.name()).into(),
            (true, None) => format!("{}, unavailable", value.name()).into(),
            (false, _) if value == TriStateValue::Inherit => match &self.hint {
                Some(hint) => format!("{}, {hint}", value.name()).into(),
                None => value.name().into(),
            },
            (false, _) => value.name().into(),
        }
    }
}

impl RenderOnce for TriState {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let on = Surface::or_current(self.on, cx);
        let id = self.id.clone();
        let keyed = |name: &str| -> ElementId { ElementId::Name(format!("{id}-{name}").into()) };
        // Set by a press on a blocked segment.
        let told = window.use_keyed_state(keyed("told"), cx, |_, _| false);
        let handles: Vec<FocusHandle> = TriStateValue::ALL
            .iter()
            .map(|value| focus_handle(&keyed(value.name()), window, cx))
            .collect();
        let focused = TriStateValue::ALL
            .iter()
            .zip(&handles)
            .find(|(_, handle)| shows_focus(handle, window))
            .map(|(value, _)| *value);
        let asked = *told.read(cx) || focused.is_some_and(|value| self.is_blocked(value));
        let any_blocked = TriStateValue::ALL
            .iter()
            .any(|value| self.is_blocked(*value));
        let reason = self
            .reason
            .clone()
            .filter(|_| self.disabled || (any_blocked && asked));
        let disabled = self.disabled;

        let choose: ValueAction<TriStateValue> = {
            let told = told.clone();
            let on_change = self.on_change.clone();
            let blocked: Vec<TriStateValue> = TriStateValue::ALL
                .into_iter()
                .filter(|value| self.is_blocked(*value))
                .collect();
            let selected = self.value;
            Rc::new(move |value, window, cx| {
                let refused = blocked.contains(&value);
                told.update(cx, |told, cx| {
                    *told = refused;
                    cx.notify();
                });
                if !refused
                    && value != selected
                    && let Some(on_change) = &on_change
                {
                    on_change(value, window, cx);
                }
            })
        };

        let segments: Vec<AnyElement> = TriStateValue::ALL
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                let selected = value == self.value;
                let blocked = self.is_blocked(value);
                let paint = segment_paint(&p, value, selected, on);
                let (hover, pressed) = (c(paint.hover), c(paint.pressed));
                let choose = choose.clone();
                let first = index == 0;
                let last = index == TriStateValue::ALL.len() - 1;
                let glyph = Icon::new(value.icon())
                    .size(IconSize::Sm.px())
                    .color(c(paint.icon));
                let mut segment = base::Radio::new(keyed(&value.name().to_lowercase()))
                    .track_focus(&handles[index])
                    .tab_stop(selected && !disabled)
                    .checked(selected)
                    .disabled(disabled)
                    .set_position(index + 1, TriStateValue::ALL.len())
                    .accessibility_label(self.segment_name(value))
                    .relative()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .w(px(CONTROL_MD))
                    .h(px(CONTROL_SM))
                    .bg(c(paint.background))
                    .when(first, |s| s.rounded_l(px(RADIUS_FULL)))
                    .when(last, |s| s.rounded_r(px(RADIUS_FULL)))
                    .when(!disabled && !blocked, |s| {
                        s.cursor_pointer()
                            .hover(move |style| style.bg(hover))
                            .active(move |style| style.bg(pressed))
                    })
                    .child(
                        div()
                            .flex()
                            .when(blocked, |glyph| glyph.opacity(STATE_DISABLED))
                            .child(glyph),
                    )
                    .when(focused == Some(value), |s| {
                        // Deferred: the neighbour is painted after this segment, and over it.
                        s.child(deferred(
                            outer_focus_ring(&p, 0.)
                                .when(first, |ring| ring.rounded_l(px(RADIUS_FULL)))
                                .when(last, |ring| ring.rounded_r(px(RADIUS_FULL))),
                        ))
                    });
                segment = segment.on_change(move |_, _, window, cx| choose(value, window, cx));
                match (blocked, &self.reason) {
                    (true, Some(reason)) => with_tip(segment, reason.clone()).into_any_element(),
                    _ if !disabled => with_tip(segment, value.name()).into_any_element(),
                    _ => segment.into_any_element(),
                }
            })
            .collect();

        let mut group = base::RadioGroup::new(keyed("group"))
            .axis(Axis::Horizontal)
            .aria_label(self.label.clone())
            .flex()
            .flex_shrink_0()
            .gap(px(BORDER_HAIRLINE))
            .rounded(px(RADIUS_FULL))
            // The gaps show this through as the dividers between segments.
            .bg(c(p.hairline))
            .when(disabled, |group| group.opacity(STATE_DISABLED))
            .children(segments);
        if !disabled {
            let keys = handles.clone();
            let choose = choose.clone();
            group = group.on_key_down(move |event: &KeyDownEvent, window, cx| {
                let step = match event.keystroke.key.as_str() {
                    "right" | "down" => 1,
                    "left" | "up" => TriStateValue::ALL.len() - 1,
                    _ => return,
                };
                let Some(current) = keys.iter().position(|handle| handle.is_focused(window)) else {
                    return;
                };
                cx.stop_propagation();
                let next = (current + step) % TriStateValue::ALL.len();
                keys[next].focus(window, cx);
                // A blocked segment takes the focus (to say why), and the value stays.
                choose(TriStateValue::ALL[next], window, cx);
            });
        }

        let text =
            |content: SharedString| styled_text(TEXT_META, content).text_color(c(p.text_secondary));
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_XS))
            .w_full()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_x(px(SPACE_MD))
                    .gap_y(px(SPACE_XS))
                    .when(!self.label_hidden, |row| {
                        row.child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                // The least width the text takes before the segments wrap under it.
                                .min_w(px(CONTROL_LG * 3.))
                                .child(
                                    styled_text(TEXT_BODY, self.label.clone())
                                        .text_color(c(p.text)),
                                )
                                .children(self.description.clone().map(text))
                                .children(self.hint.clone().map(text)),
                        )
                    })
                    .child(group),
            )
            .children(reason.map(|reason| text(reason).text_right()))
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
    fn each_value_has_its_own_name_and_icon() {
        let names: Vec<_> = TriStateValue::ALL.map(TriStateValue::name).to_vec();
        assert_eq!(names, ["Deny", "Inherit", "Allow"]);
        let icons = TriStateValue::ALL.map(TriStateValue::icon);
        assert!(icons[0] != icons[1] && icons[1] != icons[2] && icons[0] != icons[2]);
    }

    #[test]
    fn a_blocked_segment_is_named_with_its_reason_and_inherit_with_its_hint() {
        let control = TriState::new("t", "Speak", TriStateValue::Inherit)
            .blocked(&[TriStateValue::Allow, TriStateValue::Inherit])
            .hint("Inherit: allowed")
            .reason("You need Speak to change this.");
        assert_eq!(
            control.segment_name(TriStateValue::Allow),
            "Allow, unavailable: You need Speak to change this."
        );
        assert_eq!(control.segment_name(TriStateValue::Deny), "Deny");
        // Inherit is never blocked.
        assert_eq!(
            control.segment_name(TriStateValue::Inherit),
            "Inherit, Inherit: allowed"
        );
    }

    #[test]
    fn the_selected_segments_read_on_every_theme() {
        for input in inputs() {
            let p = Sem::new(input).roles;
            for value in TriStateValue::ALL {
                for selected in [false, true] {
                    let paint = segment_paint(&p, value, selected, Surface::Surface);
                    let ratio = contrast_ratio(paint.icon, paint.background);
                    // An icon needs 3:1; the selected fills keep text contrast.
                    let least = if selected { 4.5 } else { 3. };
                    assert!(
                        ratio >= least,
                        "{} {value:?} selected={selected}: {ratio:.2}:1",
                        input.name()
                    );
                }
            }
        }
    }
}
