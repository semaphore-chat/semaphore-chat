/**
 * A community role's name colour: a port of `role_colour` in `design/gen/colour_ref.py`, pinned by
 * `design/vectors/role-colour.json`. See "Role colours" in `design/guide/tokens-and-colour.md`.
 */

import { ensure } from './derivePalette';
import type { ModeName, Palette } from './derivePalette';
import { parseHex, toOklch } from './oklch';

const HEX = /^#[0-9a-fA-F]{6}$/;

/**
 * The stored colour as `#rrggbb` with at least 4.5:1 on the palette's ground, surface and fill:
 * lighter in dark mode, darker in light mode, same hue. `null` for anything but `#rrggbb`: the
 * caller uses `text`. For text and dots only, never a background.
 */
export function roleColour(
  colour: string | null | undefined,
  palette: Pick<Palette, 'ground' | 'surface' | 'fill'>,
  mode: ModeName,
): string | null {
  if (typeof colour !== 'string' || !HEX.test(colour)) {
    return null;
  }
  const [L, C, h] = toOklch(parseHex(colour));
  const surfaces = [palette.ground, palette.surface, palette.fill].map(parseHex);
  const rgb = ensure(L, C, h, surfaces, 4.5, mode === 'dark' ? 1 : -1);
  return `#${rgb.map((c) => c.toString(16).padStart(2, '0')).join('')}`;
}
