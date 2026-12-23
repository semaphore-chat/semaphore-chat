/**
 * useAppearance Hook
 *
 * The appearance the new design shell needs, in kit-independent names:
 * `KitProvider` takes `base`, `mode` and `intensity`, and `newDesign` decides
 * whether that shell is shown at all.
 */

import { ACCENT_NAMES, ACCENT_PRIMARY } from '@semaphore-chat/shared';
import { clearDesignPreview } from '../shell/designPreview';
import { useTheme } from '../contexts/ThemeContext';
import type { IntensityName, ModeName } from '../theme/derive/derivePalette';

export interface Appearance {
  /** Any lower-case `#rrggbb`. */
  baseColor: string;
  /** The OS preference when "match system" is on, the chosen mode otherwise. */
  mode: ModeName;
  intensity: IntensityName;
  newDesign: boolean;
}

export function useAppearance(): Appearance {
  const { baseColor, effectiveMode, settings, newDesign } = useTheme();
  return { baseColor, mode: effectiveMode, intensity: settings.intensity, newDesign };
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
  /** Sets the mode and turns "match system" off, as the old shell's switch does. */
  setMode(mode: ModeName): void;
  setMatchSystem(matchSystem: boolean): void;
  /**
   * Sets the base colour. A named accent's own primary goes out as that accent, which an older server understands too;
   * any other colour as the base colour (the old shell shows its nearest accent). False for anything not `#rrggbb`.
   */
  setBaseColor(hex: string): boolean;
  setIntensity(intensity: IntensityName): void;
  /** Whether the new design is on (the account setting), and its switch. */
  newDesign: boolean;
  setNewDesign(newDesign: boolean): void;
}

/**
 * The appearance settings and their setters, for the new design's Settings > Appearance. Every write goes through the
 * app's ThemeProvider, so `useThemeSync` stays the one path to the server and both shells see one set of settings.
 */
export function useAppearanceSettings(): AppearanceSettings {
  const { settings, baseColor, effectiveMode, matchSystem, newDesign, setNewDesign, setMode, setMatchSystem, setBaseColor, setAccentColor, setIntensity } =
    useTheme();
  return {
    mode: settings.mode,
    matchSystem,
    effectiveMode,
    baseColor,
    intensity: settings.intensity,
    setMode,
    setMatchSystem,
    setBaseColor: (hex: string) => {
      const lower = hex.toLowerCase();
      const named = ACCENT_NAMES.find((name) => ACCENT_PRIMARY[name] === lower);
      if (named) {
        setAccentColor(named);
        return true;
      }
      return setBaseColor(lower);
    },
    setIntensity,
    newDesign,
    setNewDesign: (next: boolean) => {
      // The switch says what this tab shows: a preview or "Use the old design" must not outrank it.
      clearDesignPreview();
      setNewDesign(next);
    },
  };
}
