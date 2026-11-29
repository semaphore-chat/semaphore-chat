//! The fonts a message list picks: the bundled body font, then what's likely on the machine.

use gpui_kit::*;

/// The bundled body font first (the theme registers it), then what's likely on the machine. Picked
/// from installed fonts rather than left to GPUI's fallback, because that fallback drops the weight:
/// with the font missing, bold draws as regular DejaVu.
const BODY_FONTS: [&str; 5] = [
    crate::theme::FONT_FAMILY,
    "Noto Sans",
    "Segoe UI",
    "Cantarell",
    "DejaVu Sans",
];
const CODE_FONTS: [&str; 6] = [
    "SF Mono",
    "Menlo",
    "Consolas",
    "Liberation Mono",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
];

#[derive(Clone, Debug)]
pub struct Fonts {
    pub body: SharedString,
    pub code: SharedString,
}

impl Fonts {
    pub fn pick(cx: &App) -> Self {
        let installed = cx.text_system().all_font_names();
        let first_of = |wanted: &[&'static str], last_resort: &'static str| -> SharedString {
            wanted
                .iter()
                .find(|name| installed.iter().any(|font| font == *name))
                .copied()
                .unwrap_or(last_resort)
                .into()
        };
        Self {
            body: first_of(&BODY_FONTS, ".SystemUIFont"),
            code: first_of(&CODE_FONTS, ".SystemUIFont"),
        }
    }
}
