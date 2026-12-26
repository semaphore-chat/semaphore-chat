//! A community role's name colour: a port of `role_colour` in `design/gen/colour_ref.py`, pinned
//! by `design/vectors/role-colour.json`. See "Role colours" in `design/guide/tokens-and-colour.md`.

use crate::derive::{channels, ensure, rgba, to_oklch};
use crate::{Mode, Palette, Rgba, parse_base};

/// The stored colour `hex` with at least 4.5:1 on the palette's ground, surface and fill: lighter
/// in dark mode, darker in light mode, same hue. `None` for anything but `#rrggbb`: the caller
/// uses `text`. For text and dots only, never a background.
pub fn role_colour(hex: &str, palette: &Palette, mode: Mode) -> Option<Rgba> {
    let (lightness, chroma, hue) = to_oklch(channels(parse_base(hex)?));
    let surfaces = [palette.ground, palette.surface, palette.fill].map(channels);
    let direction = if mode == Mode::Dark { 1.0 } else { -1.0 };
    let rgb = ensure(lightness, chroma, hue, &surfaces, 4.5, direction, None, &[]);
    Some(rgba(rgb, 0xff))
}
