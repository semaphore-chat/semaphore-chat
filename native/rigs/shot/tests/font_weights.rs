//! Each font weight the text styles use draws as itself through the real Linux text system (the
//! one `rig-shot` renders stories with). GPUI registers a variable font as one face at its default
//! instance and never sets the weight axis, so with design/fonts' variable files every weight drew
//! the same (PR #1055). The app bundles static cuts instead (native/scripts/gen-fonts.sh).

use gpui_kit::{
    Font, FontId, FontRun, FontStyle, FontWeight, PlatformTextSystem, RenderGlyphParams, font,
    point, px,
};
use std::borrow::Cow;
use std::sync::Arc;

const SAMPLE: &str = "Hamburgefonstiv Semaphore";

/// The total coverage of the sample's glyphs, rasterized at 32 px: more for a heavier weight.
fn ink(text_system: &Arc<dyn PlatformTextSystem>, font_id: FontId) -> u64 {
    let mut total = 0;
    for ch in SAMPLE.chars().filter(|ch| !ch.is_whitespace()) {
        let glyph_id = text_system
            .glyph_for_char(font_id, ch)
            .unwrap_or_else(|| panic!("no glyph for {ch:?}"));
        let params = RenderGlyphParams {
            font_id,
            glyph_id,
            font_size: px(32.),
            subpixel_variant: point(0, 0),
            scale_factor: 1.0,
            is_emoji: false,
            subpixel_rendering: false,
            dilation: 0,
        };
        let bounds = text_system.glyph_raster_bounds(&params).unwrap();
        let (_, coverage) = text_system.rasterize_glyph(&params, bounds).unwrap();
        total += coverage.iter().map(|&alpha| u64::from(alpha)).sum::<u64>();
    }
    total
}

struct Face {
    font_id: FontId,
    width: f32,
    ink: u64,
}

/// Registers `fonts` with a fresh real text system and checks that every weight and style the
/// text styles use resolves to a face of its own, and that heavier weights draw heavier and wider.
fn check_weights(fonts: &[&'static [u8]]) -> Result<(), String> {
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    text_system
        .add_fonts(fonts.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
        .map_err(|error| error.to_string())?;
    let face = |family: &str, weight: f32, style: FontStyle| -> Result<Face, String> {
        let requested = Font {
            weight: FontWeight(weight),
            style,
            ..font(family.to_string())
        };
        let font_id = text_system
            .font_id(&requested)
            .map_err(|error| format!("{family} {weight}: {error}"))?;
        let layout = text_system.layout_line(
            SAMPLE,
            px(16.),
            &[FontRun {
                len: SAMPLE.len(),
                font_id,
            }],
        );
        Ok(Face {
            font_id,
            width: f32::from(layout.width),
            ink: ink(&text_system, font_id),
        })
    };

    let body = semaphore_ui::theme::FONT_FAMILY;
    let heading = semaphore_ui::theme::HEADING_FONT_FAMILY;
    let regular = face(body, 400., FontStyle::Normal)?;
    let italic = face(body, 400., FontStyle::Italic)?;
    let medium = face(body, 500., FontStyle::Normal)?;
    let semibold = face(body, 600., FontStyle::Normal)?;
    let heading_semibold = face(heading, 600., FontStyle::Normal)?;
    let heading_bold = face(heading, 700., FontStyle::Normal)?;

    let ids = [
        regular.font_id,
        italic.font_id,
        medium.font_id,
        semibold.font_id,
        heading_semibold.font_id,
        heading_bold.font_id,
    ];
    for (i, a) in ids.iter().enumerate() {
        for b in &ids[i + 1..] {
            if a == b {
                return Err(format!("two styles resolve to one face: {ids:?}"));
            }
        }
    }
    for (name, lighter, heavier) in [
        ("Figtree 400 < 500", &regular, &medium),
        ("Figtree 500 < 600", &medium, &semibold),
        (
            "Bricolage Grotesque 600 < 700",
            &heading_semibold,
            &heading_bold,
        ),
    ] {
        if heavier.ink <= lighter.ink || heavier.width <= lighter.width {
            return Err(format!(
                "{name}: ink {} -> {}, width {} -> {}",
                lighter.ink, heavier.ink, lighter.width, heavier.width
            ));
        }
    }
    // The italic is its own slanted face, about as heavy as the regular.
    if italic.ink.abs_diff(regular.ink) * 10 > regular.ink {
        return Err(format!(
            "italic ink {} is not near regular {}",
            italic.ink, regular.ink
        ));
    }
    Ok(())
}

#[test]
fn every_bundled_weight_draws_as_itself() {
    check_weights(&semaphore_ui::theme::FONTS).unwrap();
}

/// The reason for the static cuts. If this starts passing, GPUI applies the weight axis and the
/// app could load design/fonts directly.
#[test]
fn the_shared_variable_fonts_draw_every_weight_the_same() {
    let error = check_weights(&[
        include_bytes!("../../../../design/fonts/figtree_wght.ttf"),
        include_bytes!("../../../../design/fonts/figtree_italic_wght.ttf"),
        include_bytes!("../../../../design/fonts/bricolage_grotesque_wght.ttf"),
    ])
    .expect_err("the variable fonts now draw each weight: drop the static cuts");
    eprintln!("variable fonts: {error}");
    assert!(error.contains("one face"), "{error}");
}
