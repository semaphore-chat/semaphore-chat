//! CallStack and the three-islands call slot (`frontend/src/kit/layout/CallStack.tsx`).

use crate::theme::Sem;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::lounge::{CONTROL_MD, LAYOUT_GUTTER, RADIUS_CARD, SPACE_LG, SPACE_SM};
use std::cell::Cell;
use std::rc::Rc;

/// The share of the layout's height the call surface may take.
pub(crate) const SURFACE_SHARE: f32 = 0.4;

/// The least a phone's shown pane keeps while a call bar is there: a composer (`control.md`,
/// with the space screens draw above it, `space.sm`, and below it, `space.lg`). The call's
/// surface gives way first.
pub const PANE_MIN: f32 = CONTROL_MD + SPACE_SM + SPACE_LG;

/// What the three-islands call slot holds while a call has video: the bounded `surface` above the
/// `bar`. The bar never gives up height; the surface takes at most two fifths of the layout's
/// height, less when the frame is too short for that and the pane's minimum, and scrolls inside
/// itself. Layout only: no surface colour, no padding, no landmark.
///
/// `summary` stands in for the surface on the web while an on-screen keyboard is up. A desktop
/// window has none, so it is accepted and never drawn.
pub struct CallStack {
    bar: AnyElement,
    surface: Option<AnyElement>,
    summary: Option<AnyElement>,
    top: Option<Rc<Cell<Option<f32>>>>,
}

impl CallStack {
    pub fn new(bar: impl IntoElement) -> Self {
        Self {
            bar: bar.into_any_element(),
            surface: None,
            summary: None,
            top: None,
        }
    }

    /// Where the slot's top (the surface's, else the bar's) was last laid out, in window
    /// coordinates: for what floats over the window to keep clear of it.
    pub fn measure_top(mut self, top: Rc<Cell<Option<f32>>>) -> Self {
        self.top = Some(top);
        self
    }

    /// The call's video and what it offers, above the bar.
    pub fn surface(mut self, surface: impl IntoElement) -> Self {
        self.surface = Some(surface.into_any_element());
        self
    }

    /// One line for the surface while an on-screen keyboard is up: never drawn here.
    pub fn summary(mut self, summary: impl IntoElement) -> Self {
        self.summary = Some(summary.into_any_element());
        self
    }

    pub fn has_summary(&self) -> bool {
        self.summary.is_some()
    }
}

/// [`corner_mask`] on the frame: its colour, or with a gradient frame the colour at the height
/// of each pair of corners.
fn frame_mask(sem: &Sem) -> AnyElement {
    if sem.roles.frame == sem.roles.frame_end {
        return corner_mask(sem.role.frame).into_any_element();
    }
    let sem = sem.clone();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let height = window.viewport_size().height;
            let width = px(mask_width());
            let half = size(bounds.size.width, bounds.size.height / 2.);
            let lower = point(bounds.origin.x, bounds.origin.y + half.height);
            for (origin, corner) in [(bounds.origin, bounds.top()), (lower, bounds.bottom())] {
                let colour = sem.frame_at(corner / height);
                let clip = ContentMask {
                    bounds: Bounds::new(origin, half),
                };
                window.with_content_mask(Some(clip), |window| {
                    window.paint_quad(quad(
                        bounds.dilate(width),
                        px(RADIUS_CARD) + width,
                        transparent_black(),
                        width,
                        colour,
                        BorderStyle::default(),
                    ));
                });
            }
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

fn mask_width() -> f32 {
    (RADIUS_CARD * (std::f32::consts::SQRT_2 - 1.)).ceil() + 1.
}

/// Paints `behind` outside a `RADIUS_CARD` outline over its parent's whole box: a border whose
/// inner edge is the rounded outline, wide enough to reach the corners, clipped to the box by the
/// parent. Draws nothing over the inside, and takes no input.
fn corner_mask(behind: Hsla) -> Div {
    let width = mask_width();
    div()
        .absolute()
        .top(px(-width))
        .left(px(-width))
        .right(px(-width))
        .bottom(px(-width))
        .rounded(px(RADIUS_CARD + width))
        .border(px(width))
        .border_color(behind)
}

/// What a template's call slot holds: the bar on its own, or a [`CallStack`].
pub enum CallSlot {
    Bar(AnyElement),
    Stack(CallStack),
}

impl<E: IntoElement> From<E> for CallSlot {
    fn from(bar: E) -> Self {
        CallSlot::Bar(bar.into_any_element())
    }
}

impl From<CallStack> for CallSlot {
    fn from(stack: CallStack) -> Self {
        CallSlot::Stack(stack)
    }
}

impl CallSlot {
    /// The slot's pieces, each a direct child of the template's column (a flex column of definite
    /// height), so the surface's share resolves against the column: the web's `40cqh` of the grid.
    /// The first piece is a gutter below what is above it.
    pub(crate) fn into_parts(self, sem: &Sem) -> Vec<AnyElement> {
        let top = match &self {
            CallSlot::Stack(stack) => stack.top.clone(),
            CallSlot::Bar(_) => None,
        };
        // Reports the first piece's top, when asked.
        let measure = move || {
            top.clone().map(|top| {
                canvas(
                    move |bounds, window, _| {
                        let now = Some(f32::from(bounds.top()));
                        if top.get() != now {
                            top.set(now);
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full()
            })
        };
        let bar = |bar: AnyElement, gap: f32, first: bool| {
            div()
                .id("kit-call-bar")
                .test_support()
                .relative()
                .flex_none()
                .min_w_0()
                .mt(px(gap))
                .child(bar)
                .children(first.then(&measure).flatten())
                .into_any_element()
        };
        match self {
            CallSlot::Bar(element) => vec![bar(element, LAYOUT_GUTTER, false)],
            CallSlot::Stack(CallStack {
                bar: element,
                surface: None,
                ..
            }) => {
                vec![bar(element, LAYOUT_GUTTER, true)]
            }
            CallSlot::Stack(CallStack {
                bar: element,
                surface: Some(surface),
                ..
            }) => vec![
                div()
                    .id("kit-call-surface")
                    .test_support()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_shrink(1.)
                    .min_w_0()
                    .min_h_0()
                    .max_h(relative(SURFACE_SHARE))
                    .mt(px(LAYOUT_GUTTER))
                    .overflow_hidden()
                    .rounded(px(RADIUS_CARD))
                    .child(
                        div()
                            .id("kit-call-surface-scroll")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .overflow_x_hidden()
                            .child(surface),
                    )
                    // The card inside has rounded corners; the scroll box keeps them. GPUI clips
                    // to rectangles only, so the corners are painted over in the colour behind.
                    .child(frame_mask(sem))
                    .children(measure())
                    .into_any_element(),
                bar(element, SPACE_SM, false),
            ],
        }
    }
}
