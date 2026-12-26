//! What lies outside a rounded corner, for a video clipped to a square tile: GPUI clips the
//! texture to its rectangle, so the tile draws its corners back on top. The icons in the voice UI
//! are the design system's (`LoungeIcon`), not this module's business any more.

use crate::kit::{Icon, with_tip};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;

/// A person's mark in a voice list or grid (muted, deafened, …): the icon, with `label` as its
/// hover text and accessible name.
pub(crate) fn voice_mark(
    id: String,
    icon: LoungeIcon,
    color: Hsla,
    label: impl Into<SharedString>,
) -> AnyElement {
    let label: SharedString = label.into();
    with_tip(
        div()
            .id(SharedString::from(id))
            .test_support()
            .role(Role::Image)
            .aria_label(label.clone()),
        label,
    )
    .flex()
    .flex_shrink_0()
    .child(
        Icon::new(icon)
            .size(semaphore_design::lounge::ICON_SM)
            .color(color),
    )
    .into_any_element()
}

/// What lies outside a rounded corner, one per corner, for a video clipped to a square tile.
const CORNERS: [(&str, &str); 4] = [
    (
        "voice-corner/tl",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path fill="#fff" d="M0 0H8A8 8 0 0 0 0 8Z"/></svg>"##,
    ),
    (
        "voice-corner/tr",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path fill="#fff" d="M8 0H0A8 8 0 0 1 8 8Z"/></svg>"##,
    ),
    (
        "voice-corner/br",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path fill="#fff" d="M8 8H0A8 8 0 0 0 8 0Z"/></svg>"##,
    ),
    (
        "voice-corner/bl",
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path fill="#fff" d="M0 8H8A8 8 0 0 1 0 0Z"/></svg>"##,
    ),
];

pub fn paint_corners(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    color: Hsla,
    window: &mut Window,
    cx: &App,
) {
    let (left, top) = (bounds.origin.x, bounds.origin.y);
    let right = left + bounds.size.width - radius;
    let bottom = top + bounds.size.height - radius;
    let origins = [
        point(left, top),
        point(right, top),
        point(right, bottom),
        point(left, bottom),
    ];
    for ((key, svg), origin) in CORNERS.iter().zip(origins) {
        let _ = window.paint_svg(
            Bounds {
                origin,
                size: size(radius, radius),
            },
            (*key).into(),
            Some(svg.as_bytes()),
            TransformationMatrix::default(),
            color,
            cx,
        );
    }
}
