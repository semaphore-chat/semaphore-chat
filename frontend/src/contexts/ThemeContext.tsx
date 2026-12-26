/**
 * Theme Context
 *
 * Provides theme state management for the application.
 * Types and constants are in ../theme/constants.ts to comply with React Fast Refresh.
 */

import {
  createContext,
  useContext,
  useState,
  useEffect,
  useMemo,
  useCallback,
  useRef,
  useSyncExternalStore,
  ReactNode,
} from 'react';
import { ACCENT_PRIMARY, nearestAccent } from '@semaphore-chat/shared';
import { logger } from '../utils/logger';
import { ThemeProvider as MuiThemeProvider } from '@mui/material/styles';
import { generateTheme } from '../theme/themeConfig';
import { useThemeColorMeta } from '../hooks/useThemeColorMeta';
import {
  type ThemeMode,
  type AccentColor,
  type ThemeIntensity,
  type ThemeSettings,
  STORAGE_KEY,
  defaultSettings,
  isAccentColor,
  isThemeIntensity,
  isThemeMode,
  normalizeBaseColor,
  type CustomLook,
} from '../theme/constants';
import { normalizeCustomLook, normalizeThemeId, olderLook } from '../theme/looks';

// Re-export types for backward compatibility (constants such as
// accentColors are imported from ../theme/constants directly).
export type { ThemeMode, AccentColor, ThemeIntensity, ThemeSettings };

// Callback type for server sync
type OnSettingsChangeCallback = (settings: ThemeSettings) => void;

export interface ThemeContextValue {
  settings: ThemeSettings;
  /** The base colour the kit derives its palette from. */
  baseColor: string;
  /** Whether the mode follows the operating system. */
  matchSystem: boolean;
  /** `mode`, unless `matchSystem` is on, in which case the OS preference wins. */
  effectiveMode: ThemeMode;
  setMode: (mode: ThemeMode) => void;
  setAccentColor: (color: AccentColor) => void;
  setIntensity: (intensity: ThemeIntensity) => void;
  /** Sets the base colour; false (and no change) when `hex` isn't `#rrggbb`. */
  setBaseColor: (hex: string) => boolean;
  setMatchSystem: (matchSystem: boolean) => void;
  toggleMode: () => void;
  /** Picks a named theme for `mode`, or Custom (null). Without "match system" it also switches to that mode. */
  pickTheme: (mode: ThemeMode, id: string | null) => void;
  /** Sets and picks `mode`'s custom look; null goes back to the one color and intensity. */
  setCustomLook: (mode: ThemeMode, look: CustomLook | null) => void;
  /** Sends the settings again, after a save that failed. */
  resync: () => void;
  /** `settings` with the preview over them: what the themed screens draw. */
  drawn: ThemeSettings;
  /** Draws `patch` over the settings without keeping or saving it (a color being dragged); null ends it. */
  preview: (patch: Partial<ThemeSettings> | null) => void;
  // Server sync methods
  applyServerSettings: (settings: ThemeSettings) => void;
  registerOnChange: (callback: OnSettingsChangeCallback) => () => void;
}

const ThemeContext = createContext<ThemeContextValue | undefined>(undefined);

/** The theme fields of stored or served settings, each one checked. */
function lookFields(source: Record<string, unknown> | ThemeSettings): Partial<ThemeSettings> {
  const s = source as Partial<Record<keyof ThemeSettings, unknown>>;
  if (s.themed !== true) return {};
  const served = s.served as Record<string, unknown> | null | undefined;
  const servedColor = normalizeBaseColor(served?.baseColor);
  return {
    themed: true,
    darkTheme: normalizeThemeId(s.darkTheme),
    lightTheme: normalizeThemeId(s.lightTheme),
    customDark: normalizeCustomLook(s.customDark, 'dark'),
    customLight: normalizeCustomLook(s.customLight, 'light'),
    served:
      served && servedColor && isThemeMode(served.mode) && isThemeIntensity(served.intensity)
        ? { mode: served.mode, baseColor: servedColor, intensity: served.intensity }
        : null,
  };
}

/**
 * Stored JSON into current settings. An object written before `baseColor`
 * existed gets the primary of its stored accent, so the first paint matches.
 * Unknown or malformed values fall back to the defaults one field at a time
 * (a bad colour to the stored accent's primary). Never throws.
 */
function migrateSettings(stored: Record<string, unknown>): ThemeSettings {
  const accentColor = isAccentColor(stored.accentColor) ? stored.accentColor : defaultSettings.accentColor;
  return {
    mode: isThemeMode(stored.mode) ? stored.mode : defaultSettings.mode,
    accentColor,
    intensity: isThemeIntensity(stored.intensity) ? stored.intensity : defaultSettings.intensity,
    baseColor: normalizeBaseColor(stored.baseColor) ?? ACCENT_PRIMARY[accentColor],
    matchSystem: typeof stored.matchSystem === 'boolean' ? stored.matchSystem : defaultSettings.matchSystem,
    ...lookFields(stored),
  };
}

/**
 * `candidate` with every field it got wrong taken from `fallback`, so a server
 * reply (or any caller) can never put an invalid colour into the theme.
 */
function sanitizeSettings(candidate: ThemeSettings, fallback: ThemeSettings): ThemeSettings {
  const baseColor = normalizeBaseColor(candidate.baseColor) ?? fallback.baseColor;
  return {
    mode: isThemeMode(candidate.mode) ? candidate.mode : fallback.mode,
    accentColor: isAccentColor(candidate.accentColor) ? candidate.accentColor : nearestAccent(baseColor),
    intensity: isThemeIntensity(candidate.intensity) ? candidate.intensity : fallback.intensity,
    baseColor,
    matchSystem: typeof candidate.matchSystem === 'boolean' ? candidate.matchSystem : fallback.matchSystem,
    ...lookFields(candidate),
  };
}

/** Equal values, whatever the order of their keys. */
function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;
  const one = a as Record<string, unknown>;
  const other = b as Record<string, unknown>;
  const keys = Object.keys(one);
  return keys.length === Object.keys(other).length && keys.every((key) => key in other && sameValue(one[key], other[key]));
}

function loadSettings(): ThemeSettings {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (stored) {
      const parsed: unknown = JSON.parse(stored);
      if (parsed && typeof parsed === 'object') return migrateSettings(parsed as Record<string, unknown>);
    }
  } catch (e) {
    logger.warn('Failed to load theme settings:', e);
  }
  return defaultSettings;
}

function saveSettings(settings: ThemeSettings): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
  } catch (e) {
    logger.warn('Failed to save theme settings:', e);
  }
}

const DARK_SCHEME_QUERY = '(prefers-color-scheme: dark)';

/** The OS preference right now; `false` (light) where `matchMedia` is missing. */
function systemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
  return window.matchMedia(DARK_SCHEME_QUERY).matches;
}

/**
 * The OS light/dark preference, followed only while `enabled`: the listener
 * exists exactly as long as "match system" is on, and updates live.
 *
 * Read with `useSyncExternalStore` so the answer is right in the same render
 * in which "match system" turns on (for example when the server's settings
 * arrive): a state updated from an effect would paint one frame in the wrong
 * mode first.
 */
function useSystemPrefersDark(enabled: boolean): boolean {
  const subscribe = useCallback(
    (onChange: () => void) => {
      if (!enabled || typeof window === 'undefined' || typeof window.matchMedia !== 'function') return () => {};
      const query = window.matchMedia(DARK_SCHEME_QUERY);
      // Safari before 14 has no `addEventListener` on a MediaQueryList.
      if (typeof query.addEventListener === 'function') {
        query.addEventListener('change', onChange);
        return () => query.removeEventListener('change', onChange);
      }
      query.addListener(onChange);
      return () => query.removeListener(onChange);
    },
    [enabled]
  );
  const getSnapshot = useCallback(() => enabled && systemPrefersDark(), [enabled]);
  return useSyncExternalStore(subscribe, getSnapshot, () => false);
}

interface ThemeProviderProps {
  children: ReactNode;
  /** Fixed starting settings for a story: nothing is read from or written to this browser. */
  initialSettings?: ThemeSettings;
}

export function ThemeProvider({ children, initialSettings }: ThemeProviderProps) {
  const [settings, setSettings] = useState<ThemeSettings>(() => initialSettings ?? loadSettings());
  const stored = initialSettings === undefined;
  const onChangeCallbacksRef = useRef<Set<OnSettingsChangeCallback>>(new Set());
  // What the server last put here: it is not a change to save back.
  const appliedRef = useRef<ThemeSettings | null>(null);
  const notifiedRef = useRef(settings);
  const [previewed, setPreviewed] = useState<Partial<ThemeSettings> | null>(null);

  // Save to localStorage whenever settings change
  useEffect(() => {
    if (stored) saveSettings(settings);
  }, [settings, stored]);

  // Notify callbacks when settings change (but not when applying server settings)
  useEffect(() => {
    if (settings === notifiedRef.current) return;
    notifiedRef.current = settings;
    if (settings !== appliedRef.current) {
      onChangeCallbacksRef.current.forEach((callback) => callback(settings));
    }
  }, [settings]);

  const setMode = useCallback((mode: ThemeMode) => {
    // Choosing a mode is explicit: it overrides "follow the system".
    setSettings((prev) => ({ ...prev, mode, matchSystem: false }));
  }, []);

  const setAccentColor = useCallback((accentColor: AccentColor) => {
    // The base colour follows the picker, so the two never disagree locally.
    setSettings((prev) => ({ ...prev, accentColor, baseColor: ACCENT_PRIMARY[accentColor] }));
  }, []);

  const setIntensity = useCallback((intensity: ThemeIntensity) => {
    setSettings((prev) => ({ ...prev, intensity }));
  }, []);

  const setBaseColor = useCallback((hex: string): boolean => {
    const baseColor = normalizeBaseColor(hex);
    if (!baseColor) return false;
    setSettings((prev) => ({ ...prev, baseColor, accentColor: nearestAccent(baseColor) }));
    return true;
  }, []);

  const setMatchSystem = useCallback((matchSystem: boolean) => {
    setSettings((prev) => ({ ...prev, matchSystem }));
  }, []);

  const toggleMode = useCallback(() => {
    // The sun/moon switch picks a mode explicitly too, so it stops following the OS.
    setSettings((prev) => ({
      ...prev,
      mode: prev.mode === 'dark' ? 'light' : 'dark',
      matchSystem: false,
    }));
  }, []);

  const pickTheme = useCallback((mode: ThemeMode, id: string | null) => {
    setSettings((prev) => ({
      ...prev,
      ...(mode === 'dark' ? { darkTheme: id } : { lightTheme: id }),
      ...(!prev.matchSystem && { mode }),
    }));
  }, []);

  const setCustomLook = useCallback((mode: ThemeMode, look: CustomLook | null) => {
    setSettings((prev) => ({
      ...prev,
      ...(mode === 'dark' ? { darkTheme: null, customDark: look } : { lightTheme: null, customLight: look }),
      ...(!prev.matchSystem && { mode }),
    }));
  }, []);

  const latestRef = useRef(settings);
  latestRef.current = settings;
  const resync = useCallback(() => {
    onChangeCallbacksRef.current.forEach((callback) => callback(latestRef.current));
  }, []);

  // Apply settings from server (doesn't trigger onChange callbacks)
  const applyServerSettings = useCallback((serverSettings: ThemeSettings) => {
    setSettings((previous) => {
      const next = sanitizeSettings(serverSettings, previous);
      // The same settings keep their object, so nothing is derived or drawn again.
      appliedRef.current = sameValue(previous, next) ? previous : next;
      return appliedRef.current;
    });
  }, []);

  // Register a callback to be called when settings change
  const registerOnChange = useCallback((callback: OnSettingsChangeCallback) => {
    onChangeCallbacksRef.current.add(callback);
    return () => {
      onChangeCallbacksRef.current.delete(callback);
    };
  }, []);

  const drawn = useMemo(() => (previewed ? { ...settings, ...previewed } : settings), [settings, previewed]);

  const prefersDark = useSystemPrefersDark(settings.matchSystem);
  const effectiveMode: ThemeMode = settings.matchSystem ? (prefersDark ? 'dark' : 'light') : settings.mode;

  // Generate MUI theme based on current settings. It shows the
  // named accent nearest the base colour of the look in effect (a theme's older-app color); for each accent's own primary that
  // is the accent itself, so every existing theme is unchanged.
  const { baseColor: shownColor, intensity: shownIntensity } = olderLook(settings, effectiveMode);
  const theme = useMemo(
    () => generateTheme(effectiveMode, nearestAccent(shownColor), shownIntensity),
    [effectiveMode, shownColor, shownIntensity]
  );

  // Browser/OS chrome colour follows the app bar surface (always a solid colour).
  useThemeColorMeta(theme.palette.background.paper);

  const contextValue = useMemo(
    () => ({
      settings,
      baseColor: settings.baseColor,
      matchSystem: settings.matchSystem,
      effectiveMode,
      setMode,
      setAccentColor,
      setIntensity,
      setBaseColor,
      setMatchSystem,
      toggleMode,
      pickTheme,
      setCustomLook,
      resync,
      drawn,
      preview: setPreviewed,
      applyServerSettings,
      registerOnChange,
    }),
    [
      settings,
      effectiveMode,
      setMode,
      setAccentColor,
      setIntensity,
      setBaseColor,
      setMatchSystem,
      toggleMode,
      pickTheme,
      setCustomLook,
      resync,
      drawn,
      applyServerSettings,
      registerOnChange,
    ]
  );

  return (
    <ThemeContext.Provider value={contextValue}>
      <MuiThemeProvider theme={theme}>{children}</MuiThemeProvider>
    </ThemeContext.Provider>
  );
}

// eslint-disable-next-line react-refresh/only-export-components
export function useTheme(): ThemeContextValue {
  const context = useContext(ThemeContext);
  if (!context) {
    throw new Error('useTheme must be used within a ThemeProvider');
  }
  return context;
}
