import { useTheme } from '@mui/material/styles';
import { roleColour } from '../../theme/derive/roleColour';
import type { Palette } from '../../theme/derive/derivePalette';
import { kitTheme } from './KitProvider';

/** Every row asks for the same few colours: one derivation each per palette. */
const drawn = new WeakMap<Palette, Map<string, string | null>>();

/**
 * A role's stored colour as the name colour of the theme above (`roleColour`: at least 4.5:1 on ground, surface and
 * fill). Undefined without one, so the caller keeps its own ink. Pass the result to `authorColour`, `primaryColour`
 * or `dotColour`; never draw the stored hex.
 */
export function useRoleColour(colour: string | null | undefined): string | undefined {
  const { palette, mode } = kitTheme(useTheme());
  if (!colour) return undefined;
  let known = drawn.get(palette);
  if (!known) drawn.set(palette, (known = new Map()));
  let result = known.get(colour);
  if (result === undefined) known.set(colour, (result = roleColour(colour, palette, mode)));
  return result ?? undefined;
}
