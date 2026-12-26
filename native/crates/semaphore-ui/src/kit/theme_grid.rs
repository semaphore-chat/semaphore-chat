//! `ThemeGrid`: the named themes (and the custom look) as tiles to pick from, one radio group.
//! Each tile is a small drawing of the app in that theme's real colours, with its name below; the
//! chosen one has a ring in `text`, a gap, and a check, so it is never colour alone.

use super::controls::{radio_tab_stop, roving_target};
use super::look::{focus_handle, outer_focus_ring, shows_focus, styled_text};
use super::{Icon, with_tip};
use crate::theme::{Sem, SemTheme, ThemeInput};
use gpui_kit::base::{self, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    BORDER_HAIRLINE, BORDER_SELECTED, ICON_SM, RADIUS_CARD, RADIUS_SM, SPACE_2XS, SPACE_SM,
    SPACE_XS, TEXT_META,
};
use std::rc::Rc;

/// The drawing's width, so three tiles fit a narrow settings pane.
const TILE_WIDTH: f32 = 132.;
const DRAWING_HEIGHT: f32 = 76.;
/// The drawing's frame around its islands. The name keeps the same inset, so it stays clear of
/// the chosen tile's ring.
const DRAWING_PAD: f32 = 5.;

/// One choice in a [`ThemeGrid`].
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeTile {
    /// Stable, for the element's id: the theme's id, or `custom`.
    pub key: SharedString,
    pub name: SharedString,
    /// Read after the name, and shown in the tooltip.
    pub description: SharedString,
    pub input: ThemeInput,
}

type OnPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ThemeGrid {
    id: SharedString,
    label: SharedString,
    tiles: Vec<ThemeTile>,
    selected: Option<usize>,
    on_pick: OnPick,
}

impl ThemeGrid {
    /// `selected`: `None` when the choice is none of these (a theme this app doesn't have).
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        tiles: Vec<ThemeTile>,
        selected: Option<usize>,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tiles,
            selected,
            on_pick: Rc::new(on_pick),
        }
    }
}

/// The app in small: the frame, two islands, the accent bar, lines of text and the composer.
fn drawing(sem: &Sem) -> Div {
    let line = |width: f32, colour: Hsla| {
        div()
            .h(px(4.))
            .w(relative(width))
            .rounded(px(2.))
            .bg(colour)
    };
    let island = || {
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .p(px(6.))
            .rounded(px(RADIUS_SM))
            .bg(sem.role.surface)
            .when(sem.role.edge != sem.role.surface, |island| {
                island
                    .border(px(BORDER_HAIRLINE))
                    .border_color(sem.role.edge)
            })
    };
    let (top, bottom) = (sem.role.frame, sem.role.frame_end);
    div()
        .w_full()
        .h(px(DRAWING_HEIGHT))
        .flex()
        .gap(px(4.))
        .p(px(DRAWING_PAD))
        .rounded(px(RADIUS_SM))
        .map(|frame| {
            if top == bottom {
                frame.bg(top)
            } else {
                frame.bg(linear_gradient(
                    180.,
                    linear_color_stop(top, 0.),
                    linear_color_stop(bottom, 1.),
                ))
            }
        })
        .child(
            island()
                .w(px(34.))
                .flex_shrink_0()
                .child(line(1., sem.role.accent))
                .child(line(0.8, sem.role.text_dim))
                .child(line(0.6, sem.role.text_dim)),
        )
        .child(
            island()
                .flex_1()
                .min_w_0()
                .child(line(0.5, sem.role.text))
                .child(line(0.9, sem.role.text_secondary))
                .child(line(0.7, sem.role.text_secondary))
                .child(div().flex_1())
                .child(
                    div()
                        .h(px(10.))
                        .flex()
                        .items_center()
                        .justify_end()
                        .px(px(2.))
                        .rounded(px(3.))
                        .bg(sem.role.fill)
                        .child(div().size(px(6.)).rounded(px(3.)).bg(sem.role.accent)),
                ),
        )
}

impl RenderOnce for ThemeGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.sem().roles;
        let ink = cx.sem().role;
        let count = self.tiles.len();
        let disabled = vec![false; count];
        let stop = radio_tab_stop(&disabled, self.selected);
        let ids: Vec<ElementId> = self
            .tiles
            .iter()
            .map(|tile| ElementId::Name(format!("{}-{}", self.id, tile.key).into()))
            .collect();
        let handles: Vec<FocusHandle> = ids.iter().map(|id| focus_handle(id, window, cx)).collect();
        let keys = handles.clone();
        let on_key = self.on_pick.clone();
        let group = base::RadioGroup::new(ElementId::Name(format!("{}-tiles", self.id).into()))
            .axis(Axis::Horizontal)
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(SPACE_SM))
            .min_w_0()
            .max_w_full()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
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
                on_key(next, window, cx);
            });
        let radios = self.tiles.into_iter().enumerate().map(|(index, tile)| {
            let checked = self.selected == Some(index);
            let ring = shows_focus(&handles[index], window);
            let sem = Sem::new(tile.input);
            let on_pick = self.on_pick.clone();
            let spoken = format!("{}. {}", tile.name, tile.description);
            let radio = base::Radio::new(ids[index].clone())
                .track_focus(&handles[index])
                .tab_stop(stop == Some(index))
                .checked(checked)
                .accessibility_label(spoken)
                .set_position(index, count)
                .on_change(move |_, _, window, cx| on_pick(index, window, cx))
                .relative()
                .w(px(TILE_WIDTH))
                .flex()
                .flex_col()
                .gap(px(SPACE_2XS))
                .p(px(SPACE_2XS))
                .rounded(px(RADIUS_CARD))
                .border(px(BORDER_SELECTED))
                .border_color(if checked {
                    ink.text
                } else {
                    transparent_black()
                })
                .cursor_pointer()
                // The check lies on the drawing, as on the web, so a pick takes no room from the
                // name.
                .child(div().relative().child(drawing(&sem)).when(checked, |art| {
                    art.child(
                        div()
                            .absolute()
                            .top(px(SPACE_XS))
                            .right(px(SPACE_XS))
                            .flex()
                            .p(px(SPACE_2XS))
                            .rounded_full()
                            .bg(ink.text)
                            .child(
                                Icon::new(LoungeIcon::Check)
                                    .size(ICON_SM)
                                    .color(ink.surface),
                            ),
                    )
                }))
                .child(
                    styled_text(TEXT_META, tile.name.clone())
                        .min_w_0()
                        .px(px(DRAWING_PAD))
                        .pb(px(SPACE_2XS))
                        .truncate()
                        .text_color(ink.text),
                )
                .when(ring, |radio| radio.child(outer_focus_ring(&p, RADIUS_CARD)));
            with_tip(
                div()
                    .id(ElementId::Name(format!("{}-tip-{index}", self.id).into()))
                    .child(radio),
                tile.description,
            )
        });
        let radios: Vec<_> = radios.collect();
        div()
            .id(ElementId::Name(self.id.clone()))
            .test_support()
            .role(Role::Group)
            .aria_label(self.label)
            .min_w_0()
            .child(group.children(radios))
    }
}
