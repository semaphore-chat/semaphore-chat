/** The palettes of a person's looks. Apart from `looks.ts` so the derivation stays out of the first page load. */
import { namedThemes } from '@semaphore-chat/shared';
import type { CustomLook, ThemeMode, ThemeSettings } from './constants';
import { deriveCustomPalette, derivePalette, type AccentMoved, type Palette } from './derive/derivePalette';
import { colourParams } from './generated/colourParams';
import { customLookOf, namedTheme, olderLook, themeIdOf } from './looks';

/** What Custom draws in `mode`: the mode's custom look, or else the person's one color and intensity. */
export function customPalette(settings: ThemeSettings, mode: ThemeMode): Palette {
  const look = customLookOf(settings, mode);
  return look
    ? deriveCustomPalette(look.base, look.accent, mode, look.tint, look.shade).palette
    : derivePalette(settings.baseColor, mode, settings.intensity);
}

/** The palette `mode` is drawn in. */
export function lookPalette(settings: ThemeSettings, mode: ThemeMode): Palette {
  const id = themeIdOf(settings, mode);
  if (id === null) return customPalette(settings, mode);
  const theme = namedTheme(id, mode);
  if (theme) return theme.palette;
  // A theme newer than this app: the served color if there is one for this mode, else Custom.
  if (settings.served?.mode !== mode) return customPalette(settings, mode);
  const { baseColor, intensity } = olderLook(settings, mode);
  return derivePalette(baseColor, mode, intensity);
}

/** What the Custom controls show for `mode`: its custom look, or the one color and intensity spelled out as one. */
export function editableLook(settings: ThemeSettings, mode: ThemeMode): CustomLook {
  return (
    customLookOf(settings, mode) ?? {
      base: settings.baseColor,
      accent: settings.baseColor,
      tint: colourParams.intensity[settings.intensity],
      shade: 'normal',
    }
  );
}

/**
 * Whether the picker says the accent was made lighter or darker: only for an accent the person chose themselves, so not
 * for one that is still a named theme's (a copy, "Start from this theme") or still the one color it started as.
 */
export function accentNote(settings: ThemeSettings, mode: ThemeMode): AccentMoved | null {
  const look = customLookOf(settings, mode);
  if (!look || look.accent === settings.baseColor || namedThemes.some((theme) => theme.mode === mode && theme.accent === look.accent)) return null;
  return deriveCustomPalette(look.base, look.accent, mode, look.tint, look.shade).accentMoved;
}
