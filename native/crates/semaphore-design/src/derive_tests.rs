//! Tests for the palette derivation.
//!
//! `design/vectors/colour.json`, generated from `design/gen/colour_ref.py`, is
//! the definition of the algorithm: these tests hold the port to it.

use crate::colour_params::ACCENT_TEXT_CONTRAST;
use crate::colour_vectors::VECTORS;
use crate::custom_colour_vectors::VECTORS as CUSTOM_VECTORS;
use crate::derive::{contrast_ratio, derive_custom, derive_palette, parse_base};
use crate::{Intensity, Mode, Moved, Palette, Rgba, Shade, THEMES};

#[test]
fn derive_reproduces_every_shared_vector() {
    assert_eq!(VECTORS.len(), 96);
    for (base, mode, intensity, roles) in VECTORS {
        let got = derive_palette(parse_base(base).unwrap(), *mode, *intensity)
            .roles()
            .map(|c| c.0);
        assert_eq!(&got, roles, "{base} {mode:?} {intensity:?}");
    }
}

#[test]
fn derive_default_is_the_approved_palette() {
    let p = derive_palette(Rgba(0x8E75FFFF), Mode::Dark, Intensity::Minimal);
    assert_eq!(
        (
            p.ground.0,
            p.surface.0,
            p.accent.0,
            p.accent_text.0,
            p.scrim.0
        ),
        (0x121214FF, 0x1B1B1FFF, 0x8E75FFFF, 0xAFA5FEFF, 0x09081199)
    );
}

#[test]
fn derive_parse_base_accepts_only_rrggbb() {
    assert_eq!(parse_base("#8e75ff"), Some(Rgba(0x8E75FFFF)));
    assert_eq!(parse_base("#8E75FF"), Some(Rgba(0x8E75FFFF)));
    for bad in [
        "",
        "#fff",
        "red",
        "#8E75FF00",
        "8E75FF",
        "#8E75FG",
        "#8E75FF ",
        " #8E75FF",
        "#8E75Fé",
        "#€5FF",
    ] {
        assert_eq!(parse_base(bad), None, "{bad}");
    }
}

#[test]
fn derive_ignores_base_alpha() {
    assert_eq!(
        derive_palette(Rgba(0x8E75FF00), Mode::Light, Intensity::Vibrant),
        derive_palette(Rgba(0x8E75FFFF), Mode::Light, Intensity::Vibrant)
    );
}

/// `hsv(hue / 360, 1, 1)` as `#rrggbb`: the six-sector formula at full saturation
/// and value, in integer arithmetic (the two non-maximal channels are `0` and a
/// 0-to-255 ramp).
fn full_hue_hex(hue: u32) -> String {
    let sector = (hue / 60) % 6;
    let step = hue % 60;
    let up = (step * 255 + 30) / 60;
    let down = ((60 - step) * 255 + 30) / 60;
    let (r, g, b) = match sector {
        0 => (255, up, 0),
        1 => (down, 255, 0),
        2 => (0, 255, up),
        3 => (0, down, 255),
        4 => (up, 0, 255),
        _ => (255, 0, down),
    };
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[test]
fn derive_keeps_text_readable_for_every_hue() {
    // 36 hues at full saturation built with integer maths (the six-sector HSV formula),
    // both modes, all intensities: the Review Focus item 3 rules with contrast_ratio.
    for base in (0..360).step_by(10).map(full_hue_hex) {
        let parsed = parse_base(&base).unwrap();
        for mode in [Mode::Dark, Mode::Light] {
            for intensity in [Intensity::Minimal, Intensity::Balanced, Intensity::Vibrant] {
                let palette = derive_palette(parsed, mode, intensity);
                let surfaces = [
                    ("ground", palette.ground),
                    ("surface", palette.surface),
                    ("fill", palette.fill),
                ];
                let check = |role: &str, value: Rgba, background: &str, bg: Rgba, target: f64| {
                    let got = contrast_ratio(value, bg);
                    assert!(
                        got >= target,
                        "{base} {mode:?} {intensity:?}: {role} {value:?} on \
                         {background} {bg:?} is {got:.3}:1, need {target}:1"
                    );
                };
                for (role, value) in [
                    ("text", palette.text),
                    ("textSecondary", palette.text_secondary),
                    ("accentText", palette.accent_text),
                    ("positive", palette.positive),
                    ("warning", palette.warning),
                    ("danger", palette.danger),
                ] {
                    for (background, bg) in surfaces {
                        check(role, value, background, bg, 4.5);
                    }
                }
                for (background, bg) in &surfaces[..2] {
                    check("textDim", palette.text_dim, background, *bg, 4.5);
                    check("accent", palette.accent, background, *bg, 3.0);
                }
                check("onAccent", palette.on_accent, "accent", palette.accent, 4.5);
                check("onDanger", palette.on_danger, "danger", palette.danger, 4.5);
                check(
                    "onPositive",
                    palette.on_positive,
                    "positive",
                    palette.positive,
                    4.5,
                );
            }
        }
    }
}

#[test]
fn custom_reproduces_every_shared_vector() {
    assert!(CUSTOM_VECTORS.len() > 200);
    for (base, accent, mode, tint, shade, moved, roles) in CUSTOM_VECTORS {
        let got = derive_custom(
            parse_base(base).unwrap(),
            parse_base(accent).unwrap(),
            *mode,
            *tint,
            *shade,
        );
        let what = format!("{base} {accent} {mode:?} {tint} {shade:?}");
        assert_eq!(&got.palette.roles().map(|c| c.0), roles, "{what}");
        assert_eq!(got.accent_moved, *moved, "{what}");
    }
}

/// `alpha` of the accent over the surface, as the kits tint a message row.
fn tinted(p: &Palette, alpha: f64) -> Rgba {
    let channel = |shift: u32| {
        let over = f64::from((p.accent.0 >> shift) & 0xff);
        let under = f64::from((p.surface.0 >> shift) & 0xff);
        ((under + (over - under) * alpha + 0.5) as u32) << shift
    };
    Rgba(channel(24) | channel(16) | channel(8) | 0xff)
}

/// The promises of `colour_ref.promises`, without a gradient: a custom palette has no frame.
fn assert_promises(p: &Palette, what: &str) {
    let check = |role: &str, value: Rgba, on: Rgba, target: f64| {
        let got = contrast_ratio(value, on);
        assert!(
            got >= target,
            "{what}: {role} on {on:?} is {got:.3}:1, need {target}:1"
        );
    };
    for (i, under) in [p.ground, p.surface, p.fill].into_iter().enumerate() {
        for (role, value) in [
            ("text", p.text),
            ("textSecondary", p.text_secondary),
            ("positive", p.positive),
            ("warning", p.warning),
            ("danger", p.danger),
        ] {
            check(role, value, under, 4.5);
        }
        check("accentText", p.accent_text, under, ACCENT_TEXT_CONTRAST);
        check("focus", p.focus, under, 3.0);
        if i < 2 {
            check("textDim", p.text_dim, under, 4.5);
            check("accent", p.accent, under, 3.0);
        }
    }
    check("onAccent", p.on_accent, p.accent, 4.5);
    check("onDanger", p.on_danger, p.danger, 4.5);
    check("onPositive", p.on_positive, p.positive, 4.5);
    for (role, value) in [("text", p.text), ("textSecondary", p.text_secondary)] {
        check(&format!("{role} on a mention"), value, tinted(p, 0.08), 4.5);
        check(
            &format!("{role} on a highlight"),
            value,
            tinted(p, 0.16),
            4.5,
        );
    }
}

#[test]
fn custom_keeps_every_promise_whatever_the_look_is() {
    // xorshift64, seeded: the same looks on every run.
    let mut seed = 20_261_225_u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    for _ in 0..4000 {
        let base = Rgba((random(1 << 24) as u32) << 8 | 0xff);
        let accent = Rgba((random(1 << 24) as u32) << 8 | 0xff);
        let mode = Mode::ALL[random(2) as usize];
        let tint = random(7_000_000) as f64 / 1_000_000.0;
        // A shade the mode does not have draws as normal, so every one is fair.
        let shade = Shade::ALL[random(Shade::ALL.len() as u64) as usize];
        let got = derive_custom(base, accent, mode, tint, shade);
        let what = format!("{base:?} {accent:?} {mode:?} {tint} {shade:?}");
        assert_promises(&got.palette, &what);
    }
}

#[test]
fn custom_copied_from_a_named_theme_is_that_theme_but_for_the_frame() {
    // A framed theme's focus ring also reads on its frame, so it sits further from the background.
    let focus_differs = [
        "deep-sea",
        "arcade",
        "fire-truck",
        "beach-day",
        "sherbet",
        "pool-party",
    ];
    for theme in THEMES.iter().filter(|theme| !theme.high_contrast) {
        let got = derive_custom(
            theme.base,
            theme.accent,
            theme.mode,
            theme.tint,
            theme.shade,
        );
        let mut want = Palette {
            frame: got.palette.frame,
            frame_end: got.palette.frame_end,
            edge: got.palette.edge,
            ..theme.palette
        };
        if focus_differs.contains(&theme.id) {
            assert_ne!(got.palette.focus, want.focus, "{}", theme.id);
            want.focus = got.palette.focus;
        }
        assert_eq!(got.palette, want, "{}", theme.id);
        // These recipes' accents do not reach 3:1 on their islands: the theme draws them darker.
        let moved = ["peach", "pool-party"]
            .contains(&theme.id)
            .then_some(Moved::Darker);
        assert_eq!(got.accent_moved, moved, "{}", theme.id);
    }
}

#[test]
fn custom_clamps_the_tint() {
    let look = |tint| {
        derive_custom(
            Rgba(0x3b82f6ff),
            Rgba(0xffb547ff),
            Mode::Dark,
            tint,
            Shade::Normal,
        )
    };
    assert_eq!(look(0.0), look(1.0));
    assert_eq!(look(9.0), look(6.0));
    assert_ne!(look(3.3), look(2.5));
}

#[test]
fn custom_draws_a_shade_of_the_other_mode_as_normal() {
    let light = |shade| derive_custom(Rgba(0x3b82f6ff), Rgba(0xffb547ff), Mode::Light, 2.5, shade);
    assert_eq!(light(Shade::Deep), light(Shade::Normal));
    assert_ne!(light(Shade::Paper), light(Shade::Normal));
}

#[test]
fn custom_says_which_way_the_accent_moved() {
    let moved =
        |accent, mode| derive_custom(Rgba(0xff), accent, mode, 1.0, Shade::Normal).accent_moved;
    assert_eq!(moved(Rgba(0x000000ff), Mode::Dark), Some(Moved::Lighter));
    assert_eq!(moved(Rgba(0xffffffff), Mode::Light), Some(Moved::Darker));
    assert_eq!(moved(Rgba(0x8e75ffff), Mode::Dark), None);
}

#[test]
fn every_named_theme_is_there_once() {
    let mut ids: Vec<&str> = THEMES.iter().map(|theme| theme.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 33);
}

#[test]
fn custom_takes_a_non_finite_tint_as_an_end_of_the_range() {
    let look = |tint: f64| {
        derive_custom(
            Rgba(0x3B82F6FF),
            Rgba(0xFFB547FF),
            Mode::Dark,
            tint,
            Shade::Normal,
        )
    };
    assert_eq!(look(f64::NAN), look(1.0));
    assert_eq!(look(f64::NEG_INFINITY), look(1.0));
    assert_eq!(look(f64::INFINITY), look(6.0));
}

#[test]
fn shade_from_name_knows_every_shade_and_takes_the_rest_as_normal() {
    for shade in Shade::ALL {
        assert_eq!(Shade::from_name(shade.name()), shade);
    }
    for unknown in ["", "Deep", "deep ", "neon"] {
        assert_eq!(Shade::from_name(unknown), Shade::Normal, "{unknown:?}");
    }
}

#[test]
fn every_named_theme_labels_its_positive_fill_readably() {
    for theme in THEMES {
        let p = theme.palette;
        let got = contrast_ratio(p.on_positive, p.positive);
        assert!(got >= 4.5, "{}: onPositive is {got:.3}:1", theme.id);
    }
}
