/**
 * useAppearance Hook
 *
 * The appearance the shell needs, in kit-independent names:
 * `KitProvider` takes `base`, `mode`, `intensity` and the palette of each mode.
 */

import { useMemo } from 'react';
import { useTheme } from '../contexts/ThemeContext';
import type { AccentMoved, IntensityName, ModeName, Palette } from '../theme/derive/derivePalette';
import type { CustomLook } from '../theme/constants';
import { customLookOf, themeIdOf } from '../theme/looks';
import { accentNote, customPalette, editableLook, lookPalette } from '../theme/lookPalette';

export interface Appearance {
  /** Any lower-case `#rrggbb`. */
  baseColor: string;
  /** The OS preference when "match system" is on, the chosen mode otherwise. */
  mode: ModeName;
  intensity: IntensityName;
  /** What each mode is drawn in: its named theme or the person's own colors. */
  palettes: Record<ModeName, Palette>;
}

export function useAppearance(): Appearance {
  const { baseColor, effectiveMode, settings } = useTheme();
  const palettes = useMemo(
    () => ({ dark: lookPalette(settings, 'dark'), light: lookPalette(settings, 'light') }),
    [settings],
  );
  return { baseColor, mode: effectiveMode, intensity: settings.intensity, palettes };
}

export interface ModeThemes {
  /** The picked theme's id, or null for Custom. */
  id: string | null;
  /** The custom look that is set; null while Custom is the one color and intensity. */
  custom: CustomLook | null;
  /** What the Custom controls show. */
  look: CustomLook;
  customPalette: Palette;
  /** Set when the picker should say the accent was moved. */
  accentNote: AccentMoved | null;
}

export interface AppearanceSettings {
  /** The chosen mode (what "Light" / "Dark" shows), whether or not "match system" overrides it. */
  mode: ModeName;
  matchSystem: boolean;
  /** The mode in effect: the OS preference while "match system" is on, the chosen mode otherwise. */
  effectiveMode: ModeName;
  /** Lower-case `#rrggbb`. */
  baseColor: string;
  intensity: IntensityName;
  /** Sets the mode and turns "match system" off. */
  setMode(mode: ModeName): void;
  setMatchSystem(matchSystem: boolean): void;
  /** Sets the base colour. False for anything not `#rrggbb`. */
  setBaseColor(hex: string): boolean;
  setIntensity(intensity: IntensityName): void;
  /** Per mode: what is picked there and what its Custom is. */
  themes: Record<ModeName, ModeThemes>;
  pickTheme(mode: ModeName, id: string | null): void;
  setCustomLook(mode: ModeName, look: CustomLook | null): void;
  /** Sends the settings again, after a save that failed. */
  resync(): void;
}

/**
 * The appearance settings and their setters, for Settings > Appearance. Every write goes through the
 * app's ThemeProvider, so `useThemeSync` stays the one path to the server.
 */
export function useAppearanceSettings(): AppearanceSettings {
  const { settings, baseColor, effectiveMode, matchSystem, setMode, setMatchSystem, setBaseColor, setIntensity, pickTheme, setCustomLook, resync } =
    useTheme();
  const of = (mode: ModeName): ModeThemes => ({
    id: themeIdOf(settings, mode),
    custom: customLookOf(settings, mode),
    look: editableLook(settings, mode),
    customPalette: customPalette(settings, mode),
    accentNote: accentNote(settings, mode),
  });
  return {
    mode: settings.mode,
    matchSystem,
    effectiveMode,
    baseColor,
    intensity: settings.intensity,
    setMode,
    setMatchSystem,
    setBaseColor: (hex: string) => setBaseColor(hex.toLowerCase()),
    setIntensity,
    themes: { dark: of('dark'), light: of('light') },
    pickTheme,
    setCustomLook,
    resync,
  };
}
