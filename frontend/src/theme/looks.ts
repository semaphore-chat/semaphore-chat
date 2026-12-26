/**
 * Which look a mode draws (design 2026-12-25-themes, sections 3, 9 and 10): a named theme, the person's custom look for
 * that mode, or their one color and intensity. No palette derivation here: ThemeContext (the first page load) needs
 * the older-app colors only.
 */
import { namedThemes, themeShades, customTintRange, type NamedTheme } from '@semaphore-chat/shared';
import { colourParams } from './generated/colourParams';
import {
  isThemeIntensity,
  normalizeBaseColor,
  type CustomLook,
  type ThemeIntensity,
  type ThemeMode,
  type ThemeSettings,
} from './constants';

const THEME_ID = /^[a-z][a-z0-9-]{0,31}$/;

export function normalizeThemeId(value: unknown): string | null {
  return typeof value === 'string' && THEME_ID.test(value) ? value : null;
}

/** `value` as a custom look of `mode` with lower-case colors, or null when any part is wrong. */
export function normalizeCustomLook(value: unknown, mode: ThemeMode): CustomLook | null {
  if (typeof value !== 'object' || value === null) return null;
  const look = value as Record<string, unknown>;
  const base = normalizeBaseColor(look.base);
  const accent = normalizeBaseColor(look.accent);
  const { tint } = look;
  const shade = (themeShades[mode] as readonly string[]).find((name) => name === look.shade) as
    | CustomLook['shade']
    | undefined;
  if (!base || !accent || !shade || typeof tint !== 'number') return null;
  if (!(tint >= customTintRange[0] && tint <= customTintRange[1])) return null;
  return { base, accent, tint, shade };
}

export const themeIdOf = (settings: ThemeSettings, mode: ThemeMode): string | null =>
  (mode === 'dark' ? settings.darkTheme : settings.lightTheme) ?? null;

export const customLookOf = (settings: ThemeSettings, mode: ThemeMode): CustomLook | null =>
  (mode === 'dark' ? settings.customDark : settings.customLight) ?? null;

/** The named theme of `id` for `mode`; undefined for none, an unknown one or one of the other mode. */
export function namedTheme(id: string | null, mode: ThemeMode): NamedTheme | undefined {
  return namedThemes.find((theme) => theme.id === id && theme.mode === mode);
}

/** The intensity nearest a tint, as the server picks it for older apps. */
export function nearestIntensity(tint: number): ThemeIntensity {
  const names = Object.keys(colourParams.intensity).filter(isThemeIntensity);
  return names.reduce((best, next) =>
    Math.abs(colourParams.intensity[next] - tint) < Math.abs(colourParams.intensity[best] - tint) ? next : best,
  );
}

/**
 * The one color and intensity a look comes to, as an app without themes draws it. The MUI theme shows it. A theme this
 * app does not know draws what the server serves, if it is the server's mode, else the person's own color.
 */
export function olderLook(settings: ThemeSettings, mode: ThemeMode): { baseColor: string; intensity: ThemeIntensity } {
  const id = themeIdOf(settings, mode);
  const own = { baseColor: settings.baseColor, intensity: settings.intensity };
  if (id !== null) {
    const theme = namedTheme(id, mode);
    if (theme) return theme.older;
    return settings.served?.mode === mode ? settings.served : own;
  }
  const look = customLookOf(settings, mode);
  return look ? { baseColor: look.base, intensity: nearestIntensity(look.tint) } : own;
}
