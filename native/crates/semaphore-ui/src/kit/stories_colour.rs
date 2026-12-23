//! `ColourField`, `ColourDot` and `NameColourPreview` in their states: the web kit's
//! `kit-colour-field--*`, in dark, light and tinted colour.

use super::{ColourDot, ColourField, NameColourPreview, people_swatches, spacing};
use crate::stories::Story;
use crate::theme::{DEFAULT_BASE, SemTheme, ThemeInput};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::{Intensity, Mode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    /// A chosen swatch.
    Default,
    /// A hex no swatch has.
    Custom,
    /// No colour chosen.
    NoColour,
    /// Text that is not a colour.
    Invalid,
    Disabled,
    Narrow,
    Dots,
    Preview,
}

struct Stage {
    which: Which,
    field: Option<Entity<ColourField>>,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .w(px(if self.which == Which::Narrow {
                200.
            } else {
                480.
            }))
            .max_w_full()
            .children(self.field.clone());
        let body = match self.which {
            Which::Dots => body.children(
                [
                    ("#000080", "Navy"),
                    ("#ffff66", "Pale yellow"),
                    ("#e25d9f", "Pink"),
                    ("#000000", "Black"),
                ]
                .map(|(colour, name)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(spacing(1.))
                        .text_color(sem.role.text)
                        .child(ColourDot::new(colour))
                        .child(name)
                }),
            ),
            Which::Preview => body
                .child(NameColourPreview::new("Stream Team", Some("#000080")))
                .child(NameColourPreview::new("Stream Team", Some("#ffff66")))
                .child(NameColourPreview::new(
                    "No colour chosen",
                    None::<SharedString>,
                ))
                .child(NameColourPreview::new(
                    "A role name far too long to fit in half of the preview box",
                    Some("#e25d9f"),
                )),
            _ => body,
        };
        div()
            .size_full()
            .p(spacing(2.))
            .bg(sem.role.ground)
            .child(body)
    }
}

fn theme(name: &str) -> ThemeInput {
    if name.ends_with("-light") {
        ThemeInput::new(DEFAULT_BASE, Mode::Light, Intensity::Minimal)
    } else if name.ends_with("-tinted") {
        ThemeInput::new(DEFAULT_BASE, Mode::Dark, Intensity::Vibrant)
    } else {
        ThemeInput::default()
    }
}

fn stage(name: &str, which: Which, window: &mut Window, cx: &mut App) -> AnyView {
    crate::theme::apply(theme(name), cx);
    let field = (!matches!(which, Which::Dots | Which::Preview)).then(|| {
        let field = cx.new(|cx| {
            ColourField::new("story-colour", "Name colour", people_swatches(), window, cx)
                .none_label("No colour")
                .helper("Adjusted where needed so it stays readable on each theme.")
        });
        let value = match which {
            Which::NoColour => None,
            Which::Custom | Which::Invalid => Some("#000080".to_owned()),
            _ => Some(people_swatches()[6].value.to_string()),
        };
        field.update(cx, |field, cx| {
            field.set_value(value.as_deref(), window, cx);
            field.set_disabled(which == Which::Disabled, cx);
            if which == Which::Invalid {
                field.type_text("#12345g", window, cx);
            }
        });
        field
    });
    cx.new(|_| Stage { which, field }).into()
}

macro_rules! story {
    ($name:literal, $which:ident) => {
        Story::new($name, |_, window, cx| {
            stage($name, Which::$which, window, cx)
        })
    };
}

pub(super) fn stories() -> Vec<Story> {
    vec![
        story!("kit-colour-field--default", Default),
        story!("kit-colour-field--light", Default),
        story!("kit-colour-field--tinted", Default),
        story!("kit-colour-field--custom", Custom),
        story!("kit-colour-field--none", NoColour),
        story!("kit-colour-field--invalid", Invalid),
        story!("kit-colour-field--disabled", Disabled),
        story!("kit-colour-field--narrow", Narrow),
        story!("kit-colour-field--dots", Dots),
        story!("kit-colour-field--dots-light", Dots),
        story!("kit-colour-field--preview", Preview),
        story!("kit-colour-field--preview-light", Preview),
    ]
}
