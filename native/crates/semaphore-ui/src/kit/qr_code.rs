//! QrCode: a text as a QR code, as the web kit draws it (`frontend/src/kit/display/QrCode.tsx`).
//! Black on white in every theme, four modules of margin, and every module a whole number of device
//! pixels, so no edge is blurred at a fractional scale. The text can be a secret: it is only drawn,
//! and `Debug` leaves it out.

use super::display::Spinner;
use super::live::LiveElement as _;
use super::surface::{Surface, stand_out_fill};
use super::{IconSize, Variant, text};
use crate::theme::SemTheme;
use crate::theme::color::hsla_of;
use gpui_kit::accesskit::Live;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::qr::{self, Pattern};
use semaphore_design::Rgba as Token;
use semaphore_design::colour_params::{CODE_INK, CODE_PAPER};
use semaphore_design::lounge::{LAYOUT_CODE_MD, LAYOUT_CODE_SM, RADIUS_MD, SPACE_MD};

/// The margin a scanner needs round the code, in modules.
pub(super) const QUIET_ZONE: usize = 4;

const FAILED: &str = "Can\u{2019}t show the code.";

/// `layout.codeSm` or `layout.codeMd`: 160 or 200 px square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QrCodeSize {
    Sm,
    #[default]
    Md,
}

impl QrCodeSize {
    pub fn px(self) -> f32 {
        match self {
            QrCodeSize::Sm => LAYOUT_CODE_SM,
            QrCodeSize::Md => LAYOUT_CODE_MD,
        }
    }
}

/// How a pattern sits in a square of device pixels: the size of one module, and how far in from the
/// square's edge the first module starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fit {
    pub module: u32,
    pub offset: u32,
}

/// The largest whole module that leaves the quiet zone, the code centred. `None` when the square is
/// too small for a pixel a module.
pub(super) fn fit(square: u32, modules: usize) -> Option<Fit> {
    let modules = u32::try_from(modules).ok()?;
    let module = square / (modules + 2 * QUIET_ZONE as u32);
    (module > 0).then(|| Fit {
        module,
        offset: (square - module * modules) / 2,
    })
}

/// The dark modules as `(x, y, width, height)` in device pixels from the square's corner, one
/// rectangle for each run in a row.
pub(super) fn runs(pattern: &Pattern, fit: Fit) -> Vec<(u32, u32, u32, u32)> {
    let mut runs = Vec::new();
    let at = |module: usize| fit.offset + module as u32 * fit.module;
    for y in 0..pattern.side() {
        let mut x = 0;
        while x < pattern.side() {
            if !pattern.dark(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            while pattern.dark(x, y) {
                x += 1;
            }
            runs.push((
                at(start),
                at(y),
                (x - start) as u32 * fit.module,
                fit.module,
            ));
        }
    }
    runs
}

/// A text as a QR code. Without a text it holds the same space with a spinner.
#[derive(IntoElement)]
pub struct QrCode {
    id: ElementId,
    text: Option<SharedString>,
    label: SharedString,
    size: QrCodeSize,
}

impl QrCode {
    /// `label` is the accessible name of the code and of the wait for it: what to do with it, never
    /// what it holds.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: None,
            label: label.into(),
            size: QrCodeSize::default(),
        }
    }

    /// What the code holds. Leave it out while it is not known yet.
    pub fn content(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn size(mut self, size: QrCodeSize) -> Self {
        self.size = size;
        self
    }
}

impl std::fmt::Debug for QrCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrCode")
            .field("label", &self.label)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl RenderOnce for QrCode {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let side = self.size.px();
        let box_ = div()
            .id(self.id.clone())
            .test_support()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(side))
            .rounded(px(RADIUS_MD));
        let waiting_fill = stand_out_fill(cx.sem(), Surface::or_current(None, cx));

        let Some(content) = self.text else {
            return box_
                .bg(waiting_fill)
                .child(
                    Spinner::new(ElementId::NamedChild(
                        std::sync::Arc::new(self.id),
                        "wait".into(),
                    ))
                    .size(IconSize::Lg)
                    .label(self.label),
                )
                .into_any_element();
        };
        // A pixel a module is the least that can be painted.
        let square = (side * window.scale_factor()).round() as u32;
        let pattern = qr::encode(&content).filter(|p| fit(square, p.side()).is_some());
        let Some(pattern) = pattern else {
            return box_
                .bg(waiting_fill)
                .p(px(SPACE_MD))
                .role(Role::Status)
                .aria_label(FAILED)
                .aria_live(Live::Polite)
                .text_center()
                .child(text(Variant::Meta, FAILED).whitespace_normal())
                .into_any_element();
        };
        let ink = hsla_of(Token(CODE_INK << 8 | 0xff));
        box_.role(Role::Image)
            .aria_label(self.label)
            .bg(hsla_of(Token(CODE_PAPER << 8 | 0xff)))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        let scale = window.scale_factor();
                        let square = (bounds.size.width.as_f32() * scale).round() as u32;
                        let Some(fit) = fit(square, pattern.side()) else {
                            return;
                        };
                        // Onto the pixel grid, then back to logical pixels.
                        let left = (bounds.origin.x.as_f32() * scale).round();
                        let top = (bounds.origin.y.as_f32() * scale).round();
                        let logical = |device: f32| px(device / scale);
                        for (x, y, width, height) in runs(&pattern, fit) {
                            window.paint_quad(gpui_kit::fill(
                                Bounds::new(
                                    point(logical(left + x as f32), logical(top + y as f32)),
                                    size(logical(width as f32), logical(height as f32)),
                                ),
                                ink,
                            ));
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}
