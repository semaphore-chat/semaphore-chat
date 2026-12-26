//! The colour palette derivation: a direct port of `design/gen/colour_ref.py`,
//! the definition of the algorithm.
//!
//! `colour_params` holds the numbers. Decisions (gamut, contrast) are taken on the
//! rounded 8-bit colour and on fixed step grids, exactly as the reference does, so
//! the Rust client, the web client and the shared vectors cannot drift on a
//! floating-point rounding difference.

use crate::Rgba;
use crate::colour_params::{
    ACCENT_MOVED_L, ACCENT_TEXT_CONTRAST, CHROMA_REFERENCE, CUSTOM_TINT, DARK, DARK_SHADES,
    DARK_THEME_ACCENT_L, INK, INTENSITY, LIGHT, LIGHT_SHADES, LIGHT_THEME_ACCENT_L, ModeParams,
    PAPER, STATUS,
};

/// Light or dark: which end of the lightness scale the grounds sit at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Light, Mode::Dark];
}

/// How much of the base colour's hue reaches the neutral roles (`colour.intensity`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Intensity {
    Minimal,
    Balanced,
    Vibrant,
}

impl Intensity {
    /// Weakest first.
    pub const ALL: [Intensity; 3] = [Intensity::Minimal, Intensity::Balanced, Intensity::Vibrant];
}

/// A named set of background lightnesses (`colour.shades`). Each mode has some of them; one it
/// does not have draws as `Normal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shade {
    Normal,
    Black,
    Soft,
    Deep,
    Rich,
    Paper,
    Candy,
    Cloud,
    Sorbet,
    White,
}

impl Shade {
    pub const ALL: [Shade; 10] = [
        Shade::Normal,
        Shade::Black,
        Shade::Soft,
        Shade::Deep,
        Shade::Rich,
        Shade::Paper,
        Shade::Candy,
        Shade::Cloud,
        Shade::Sorbet,
        Shade::White,
    ];

    /// The name in `design/colour.json`.
    pub fn name(self) -> &'static str {
        match self {
            Shade::Normal => "normal",
            Shade::Black => "black",
            Shade::Soft => "soft",
            Shade::Deep => "deep",
            Shade::Rich => "rich",
            Shade::Paper => "paper",
            Shade::Candy => "candy",
            Shade::Cloud => "cloud",
            Shade::Sorbet => "sorbet",
            Shade::White => "white",
        }
    }

    /// The shade called `name`; an unknown name is `Normal`.
    pub fn from_name(name: &str) -> Shade {
        Shade::ALL
            .into_iter()
            .find(|shade| shade.name() == name)
            .unwrap_or(Shade::Normal)
    }
}

/// Which way a picked accent's lightness was moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Moved {
    Lighter,
    Darker,
}

/// A person's custom look for one mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomPalette {
    pub palette: Palette,
    /// Set when the drawn `accent` differs visibly from the picked one, so a picker can say so.
    pub accent_moved: Option<Moved>,
}

/// One mode's 20 colour roles, packed `0xRRGGBBAA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub ground: Rgba,
    pub surface: Rgba,
    pub fill: Rgba,
    pub hairline: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub text_dim: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub accent_text: Rgba,
    pub focus: Rgba,
    pub positive: Rgba,
    pub warning: Rgba,
    pub danger: Rgba,
    pub on_danger: Rgba,
    pub on_positive: Rgba,
    pub scrim: Rgba,
    /// The top of the app frame, behind the islands; `ground` except in a named theme.
    pub frame: Rgba,
    /// The bottom of the app frame.
    pub frame_end: Rgba,
    /// The island outline; `surface` (not drawn) except in a high-contrast theme.
    pub edge: Rgba,
}

impl Palette {
    /// The roles in `design/gen/colour_ref.py`'s `ROLES` order.
    pub fn roles(&self) -> [Rgba; 19] {
        [
            self.ground,
            self.surface,
            self.fill,
            self.hairline,
            self.text,
            self.text_secondary,
            self.text_dim,
            self.accent,
            self.on_accent,
            self.accent_text,
            self.focus,
            self.positive,
            self.warning,
            self.danger,
            self.on_danger,
            self.on_positive,
            self.scrim,
            self.frame,
            self.frame_end,
            self.edge,
        ]
    }
}

/// `#rrggbb` (either case) to an opaque colour; anything else is `None`.
pub fn parse_base(hex: &str) -> Option<Rgba> {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return None;
    }
    let mut value = 0u32;
    for byte in &bytes[1..] {
        value = value << 4 | char::from(*byte).to_digit(16)?;
    }
    Some(Rgba(value << 8 | 0xff))
}

/// The WCAG contrast ratio between two colours; their alpha bytes are ignored.
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f64 {
    contrast(channels(a), channels(b))
}

/// The 8-bit `[r, g, b]` channels of a colour; the alpha byte is ignored.
pub(crate) fn channels(colour: Rgba) -> [u8; 3] {
    [
        (colour.0 >> 24) as u8,
        (colour.0 >> 16) as u8,
        (colour.0 >> 8) as u8,
    ]
}

/// One 8-bit sRGB channel to linear light.
fn lin(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light back to the sRGB scale, for a value from 0 to 1.
fn unlin(v: f64) -> f64 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// 8-bit sRGB to OKLab: `(L, C, h)`, with the hue in radians.
pub(crate) fn to_oklch(rgb: [u8; 3]) -> (f64, f64, f64) {
    let [r, g, b] = rgb.map(lin);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let lightness = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    (lightness, a.hypot(bb), bb.atan2(a))
}

/// OKLCH to linear sRGB; the values may fall outside 0 to 1.
fn to_linear(lightness: f64, chroma: f64, hue: f64) -> [f64; 3] {
    let a = chroma * hue.cos();
    let b = chroma * hue.sin();
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lightness - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

/// OKLCH to an 8-bit sRGB colour; chroma is cut in 1% steps until it is in gamut.
pub(crate) fn to_rgb(lightness: f64, chroma: f64, hue: f64) -> [u8; 3] {
    let lightness = lightness.clamp(0.0, 1.0);
    let mut rgb = [0.0; 3];
    for k in 0..=100 {
        rgb = to_linear(lightness, chroma * f64::from(100 - k) / 100.0, hue);
        if rgb.iter().all(|v| (-0.0005..=1.0005).contains(v)) {
            break;
        }
    }
    rgb.map(|v| (unlin(v.clamp(0.0, 1.0)) * 255.0 + 0.5).floor() as u8)
}

/// The relative luminance of an 8-bit sRGB colour.
fn luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
}

/// The WCAG contrast ratio between two 8-bit sRGB colours.
pub(crate) fn contrast(x: [u8; 3], y: [u8; 3]) -> f64 {
    let (first, second) = (luminance(x), luminance(y));
    let (lighter, darker) = if first < second {
        (second, first)
    } else {
        (first, second)
    };
    (lighter + 0.05) / (darker + 0.05)
}

/// Move lightness in steps of 0.002 until the 8-bit colour reaches `target` on
/// every background and 4.5 on every one of `rows` and, when inks are given, until
/// one of them reaches 4.5 on it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ensure(
    lightness: f64,
    chroma: f64,
    hue: f64,
    against: &[[u8; 3]],
    target: f64,
    direction: f64,
    inks: Option<&[[u8; 3]]>,
    rows: &[[u8; 3]],
) -> [u8; 3] {
    let mut rgb = [0; 3];
    for i in 0..=500 {
        rgb = to_rgb(lightness + direction * 0.002 * f64::from(i), chroma, hue);
        if against.iter().all(|bg| contrast(rgb, *bg) >= target)
            && rows.iter().all(|bg| contrast(rgb, *bg) >= 4.5)
            && inks.is_none_or(|inks| inks.iter().any(|ink| contrast(*ink, rgb) >= 4.5))
        {
            return rgb;
        }
    }
    rgb
}

/// A colour as `0xRRGGBBAA`.
pub(crate) fn rgba(rgb: [u8; 3], alpha: u8) -> Rgba {
    Rgba(
        u32::from(rgb[0]) << 24
            | u32::from(rgb[1]) << 16
            | u32::from(rgb[2]) << 8
            | u32::from(alpha),
    )
}

/// Today's palette of one colour, for a person with no accent of their own: accent = base, the
/// mode's own lightnesses and its narrow accent range. The alpha byte of `base` is ignored.
pub fn derive_palette(base: Rgba, mode: Mode, intensity: Intensity) -> Palette {
    let tint = match intensity {
        Intensity::Minimal => INTENSITY[0],
        Intensity::Balanced => INTENSITY[1],
        Intensity::Vibrant => INTENSITY[2],
    };
    let accent_range = match mode {
        Mode::Dark => DARK.accent_l,
        Mode::Light => LIGHT.accent_l,
    };
    build(mode, base, base, tint, Shade::Normal, accent_range, false)
}

/// A person's custom look for one mode: the themes' accent range, any `tint` (clamped to
/// `colour.customTint`) and any shade of the mode. Alpha bytes are ignored.
pub fn derive_custom(
    base: Rgba,
    accent_picked: Rgba,
    mode: Mode,
    tint: f64,
    shade: Shade,
) -> CustomPalette {
    let [low, high] = CUSTOM_TINT;
    let accent_range = match mode {
        Mode::Dark => DARK_THEME_ACCENT_L,
        Mode::Light => LIGHT_THEME_ACCENT_L,
    };
    // `max` then `min`, not `clamp`: a NaN tint is the low end.
    let tint = tint.max(low).min(high);
    let palette = build(mode, base, accent_picked, tint, shade, accent_range, true);
    let delta = to_oklch(channels(palette.accent)).0 - to_oklch(channels(accent_picked)).0;
    let accent_moved = if delta.abs() < ACCENT_MOVED_L {
        None
    } else if delta > 0.0 {
        Some(Moved::Lighter)
    } else {
        Some(Moved::Darker)
    };
    CustomPalette {
        palette,
        accent_moved,
    }
}

/// How strongly the kits mix the accent into the surface on a mentioned and a highlighted row.
const ROW_TINTS: [f64; 2] = [0.08, 0.16];

/// Every role. `accent_range` is the lightness range the picked accent is held to, `on_rows`
/// that `text_secondary` also reads on tinted message rows (themes and custom looks).
fn build(
    mode: Mode,
    base: Rgba,
    accent_picked: Rgba,
    tint: f64,
    shade: Shade,
    accent_range: [f64; 2],
    on_rows: bool,
) -> Palette {
    let (mut params, shades): (ModeParams, &[_]) = match mode {
        Mode::Dark => (DARK, &DARK_SHADES),
        Mode::Light => (LIGHT, &LIGHT_SHADES),
    };
    if let Some((_, ladder)) = shades.iter().find(|(name, _)| *name == shade.name()) {
        [params.ground, params.surface, params.fill, params.hairline] = *ladder;
    }
    let direction = if mode == Mode::Dark { 1.0 } else { -1.0 };
    let (_, base_c, hue) = to_oklch(channels(base));
    let (picked_l, picked_c, picked_hue) = to_oklch(channels(accent_picked));
    let scale = (base_c / CHROMA_REFERENCE).min(1.0);
    let tinted = |pair: [f64; 2]| to_rgb(pair[0], pair[1] * scale * tint, hue);
    let ground = tinted(params.ground);
    let surface = tinted(params.surface);
    let fill = tinted(params.fill);
    let hairline = tinted(params.hairline);
    let surfaces = [ground, surface, fill];

    let ensure_neutral =
        |pair: [f64; 2], against: &[[u8; 3]], target: f64, inks: Option<&[[u8; 3]]>| {
            ensure(
                pair[0],
                pair[1] * scale,
                hue,
                against,
                target,
                direction,
                inks,
                &[],
            )
        };
    let text = ensure_neutral(params.text, &surfaces, 4.5, None);
    let text_dim = ensure_neutral(params.text_dim, &surfaces[..2], 4.5, None);

    let [low, high] = accent_range;
    let accent_l = picked_l.clamp(low, high);
    let ink = to_rgb(INK[0], INK[1] * scale, hue);
    let paper = to_rgb(PAPER[0], PAPER[1] * scale, hue);
    let accent = ensure(
        accent_l,
        picked_c,
        picked_hue,
        &surfaces[..2],
        3.0,
        direction,
        Some(&[ink, paper]),
        &[],
    );
    let rows = ROW_TINTS.map(|alpha| {
        std::array::from_fn(|i| {
            let (over, under) = (f64::from(accent[i]), f64::from(surface[i]));
            (under + (over - under) * alpha + 0.5) as u8
        })
    });
    let text_secondary = ensure(
        params.text_secondary[0],
        params.text_secondary[1] * scale,
        hue,
        &surfaces,
        4.5,
        direction,
        None,
        if on_rows { &rows } else { &[] },
    );
    let focus = ensure(
        accent_l,
        picked_c,
        picked_hue,
        &surfaces,
        3.0,
        direction,
        None,
        &[],
    );
    let accent_text = ensure(
        accent_l,
        picked_c,
        picked_hue,
        &surfaces,
        ACCENT_TEXT_CONTRAST,
        direction,
        None,
        &[],
    );
    let on = |background: [u8; 3]| {
        if contrast(ink, background) >= contrast(paper, background) {
            ink
        } else {
            paper
        }
    };
    let on_accent = on(accent);

    let status = |value: u32| {
        let rgb = [(value >> 16) as u8, (value >> 8) as u8, value as u8];
        let (lightness, chroma, hue) = to_oklch(rgb);
        ensure(
            lightness,
            chroma,
            hue,
            &surfaces,
            4.5,
            direction,
            Some(&[ink, paper]),
            &[],
        )
    };
    let positive = status(STATUS[0]);
    let warning = status(STATUS[1]);
    let danger = status(STATUS[2]);
    let on_danger = on(danger);
    let on_positive = on(positive);

    let [scrim_l, scrim_c, scrim_alpha] = params.scrim;
    let scrim_alpha = (scrim_alpha * 255.0 + 0.5).floor() as u8;

    Palette {
        ground: rgba(ground, 0xff),
        surface: rgba(surface, 0xff),
        fill: rgba(fill, 0xff),
        hairline: rgba(hairline, 0xff),
        text: rgba(text, 0xff),
        text_secondary: rgba(text_secondary, 0xff),
        text_dim: rgba(text_dim, 0xff),
        accent: rgba(accent, 0xff),
        on_accent: rgba(on_accent, 0xff),
        accent_text: rgba(accent_text, 0xff),
        focus: rgba(focus, 0xff),
        positive: rgba(positive, 0xff),
        warning: rgba(warning, 0xff),
        danger: rgba(danger, 0xff),
        on_danger: rgba(on_danger, 0xff),
        on_positive: rgba(on_positive, 0xff),
        scrim: rgba(to_rgb(scrim_l, scrim_c * scale, hue), scrim_alpha),
        frame: rgba(ground, 0xff),
        frame_end: rgba(ground, 0xff),
        edge: rgba(surface, 0xff),
    }
}
