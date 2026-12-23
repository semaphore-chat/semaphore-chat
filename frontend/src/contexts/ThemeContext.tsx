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
import { onForgetNewDesignSetting } from './newDesignCache';
import {
  type ThemeMode,
  type AccentColor,
  type ThemeIntensity,
  type ThemeSettings,
  STORAGE_KEY,
  NEW_DESIGN_CACHE_VERSION,
  defaultSettings,
  storedNewDesign,
  isAccentColor,
  isThemeIntensity,
  isThemeMode,
  normalizeBaseColor,
} from '../theme/constants';

// Re-export types for backward compatibility (constants such as
// accentColors are imported from ../theme/constants directly).
export type { ThemeMode, AccentColor, ThemeIntensity, ThemeSettings };

// Callback type for server sync
type OnSettingsChangeCallback = (settings: ThemeSettings) => void;

export interface ThemeContextValue {
  settings: ThemeSettings;
  /** The base colour the new design derives its palette from. */
  baseColor: string;
  /** Whether the mode follows the operating system. */
  matchSystem: boolean;
  /** Whether the new design is on. */
  newDesign: boolean;
  /** `mode`, unless `matchSystem` is on, in which case the OS preference wins. */
  effectiveMode: ThemeMode;
  setMode: (mode: ThemeMode) => void;
  setAccentColor: (color: AccentColor) => void;
  setIntensity: (intensity: ThemeIntensity) => void;
  /** Sets the base colour; false (and no change) when `hex` isn't `#rrggbb`. */
  setBaseColor: (hex: string) => boolean;
  setMatchSystem: (matchSystem: boolean) => void;
  setNewDesign: (newDesign: boolean) => void;
  toggleMode: () => void;
  // Server sync methods
  applyServerSettings: (settings: ThemeSettings) => void;
  registerOnChange: (callback: OnSettingsChangeCallback) => () => void;
}

const ThemeContext = createContext<ThemeContextValue | undefined>(undefined);

/**
 * True once the account's appearance settings have been applied (`applyServerSettings`); false again after a local
 * forget (sign-out). Its own context, so the one flip never re-renders every `useTheme()` consumer.
 */
const ServerSettingsAppliedContext = createContext(false);

/**
 * True once this browser holds the signed-in account's "new design" choice: the server's settings were applied here,
 * now or on an earlier load (cached with the settings). False again after a local forget (sign-out). True outside a
 * ThemeProvider, where there is nothing to wait for.
 */
const NewDesignKnownContext = createContext(true);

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
    newDesign: storedNewDesign(stored),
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
    newDesign: typeof candidate.newDesign === 'boolean' ? candidate.newDesign : fallback.newDesign,
  };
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

function loadNewDesignKnown(): boolean {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null');
    if (!parsed || typeof parsed !== 'object') return false;
    const stored = parsed as Record<string, unknown>;
    return stored.newDesignKnown === true && stored.newDesignVersion === NEW_DESIGN_CACHE_VERSION;
  } catch (e) {
    logger.warn('Failed to load theme settings:', e);
    return false;
  }
}

function saveSettings(settings: ThemeSettings, newDesignKnown: boolean): void {
  try {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ ...settings, newDesignVersion: NEW_DESIGN_CACHE_VERSION, newDesignKnown }),
    );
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
}

export function ThemeProvider({ children }: ThemeProviderProps) {
  const [settings, setSettings] = useState<ThemeSettings>(loadSettings);
  const onChangeCallbacksRef = useRef<Set<OnSettingsChangeCallback>>(new Set());
  const isApplyingServerSettingsRef = useRef(false);
  const unsyncedSettingsRef = useRef<ThemeSettings | null>(null);
  const [serverSettingsApplied, setServerSettingsApplied] = useState(false);

  const [newDesignKnown, setNewDesignKnown] = useState(loadNewDesignKnown);

  // Save to localStorage whenever settings change
  useEffect(() => {
    saveSettings(settings, newDesignKnown);
  }, [settings, newDesignKnown]);

  // Notify callbacks when settings change (but not when applying server settings,
  // nor for the settings forgetNewDesignSetting() made: those are local only)
  useEffect(() => {
    if (!isApplyingServerSettingsRef.current && settings !== unsyncedSettingsRef.current) {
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

  const setNewDesign = useCallback((newDesign: boolean) => {
    setSettings((prev) => ({ ...prev, newDesign }));
  }, []);

  const toggleMode = useCallback(() => {
    // The sun/moon switch picks a mode explicitly too, so it stops following the OS.
    setSettings((prev) => ({
      ...prev,
      mode: prev.mode === 'dark' ? 'light' : 'dark',
      matchSystem: false,
    }));
  }, []);

  // Apply settings from server (doesn't trigger onChange callbacks)
  const applyServerSettings = useCallback((serverSettings: ThemeSettings) => {
    isApplyingServerSettingsRef.current = true;
    setServerSettingsApplied(true);
    setNewDesignKnown(true);
    setSettings((previous) => sanitizeSettings(serverSettings, previous));
    // Reset flag after state update
    setTimeout(() => {
      isApplyingServerSettingsRef.current = false;
    }, 0);
  }, []);

  // forgetNewDesignSetting(): local only. The settings object it makes is marked, and the
  // notify effect above skips exactly that object, so nothing reaches the server.
  const latestSettingsRef = useRef(settings);
  latestSettingsRef.current = settings;
  useEffect(() => {
    const forget = () => {
      setServerSettingsApplied(false);
      setNewDesignKnown(false);
      const current = latestSettingsRef.current;
      if (current.newDesign === defaultSettings.newDesign) return;
      const next = { ...current, newDesign: defaultSettings.newDesign };
      unsyncedSettingsRef.current = next;
      setSettings(next);
    };
    return onForgetNewDesignSetting(forget);
  }, []);

  // Register a callback to be called when settings change
  const registerOnChange = useCallback((callback: OnSettingsChangeCallback) => {
    onChangeCallbacksRef.current.add(callback);
    return () => {
      onChangeCallbacksRef.current.delete(callback);
    };
  }, []);

  const prefersDark = useSystemPrefersDark(settings.matchSystem);
  const effectiveMode: ThemeMode = settings.matchSystem ? (prefersDark ? 'dark' : 'light') : settings.mode;

  // Generate MUI theme based on current settings. The old shell shows the
  // named accent nearest the base colour; for each accent's own primary that
  // is the accent itself, so every existing theme is unchanged.
  const theme = useMemo(
    () => generateTheme(effectiveMode, nearestAccent(settings.baseColor), settings.intensity),
    [effectiveMode, settings.baseColor, settings.intensity]
  );

  // Browser/OS chrome colour follows the app bar surface (always a solid colour).
  useThemeColorMeta(theme.palette.background.paper);

  const contextValue = useMemo(
    () => ({
      settings,
      baseColor: settings.baseColor,
      matchSystem: settings.matchSystem,
      newDesign: settings.newDesign,
      effectiveMode,
      setMode,
      setAccentColor,
      setIntensity,
      setBaseColor,
      setMatchSystem,
      setNewDesign,
      toggleMode,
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
      setNewDesign,
      toggleMode,
      applyServerSettings,
      registerOnChange,
    ]
  );

  return (
    <ThemeContext.Provider value={contextValue}>
      <ServerSettingsAppliedContext.Provider value={serverSettingsApplied}>
        <NewDesignKnownContext.Provider value={newDesignKnown}>
          <MuiThemeProvider theme={theme}>{children}</MuiThemeProvider>
        </NewDesignKnownContext.Provider>
      </ServerSettingsAppliedContext.Provider>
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

/**
 * The "new design" setting, or false outside a ThemeProvider. For the shell
 * switch (shell/useShellChoice.ts), which must never be the thing that breaks a
 * tree rendered without the app's theme: without one, the old shell shows.
 */
// eslint-disable-next-line react-refresh/only-export-components
export function useNewDesignSetting(): boolean {
  return useContext(ThemeContext)?.newDesign ?? false;
}

/** Whether the account's "new design" choice is known in this browser; see `NewDesignKnownContext`. */
// eslint-disable-next-line react-refresh/only-export-components
export function useNewDesignKnown(): boolean {
  return useContext(NewDesignKnownContext);
}

/**
 * The "new design" setting and whether the account's copy has arrived, or null outside a ThemeProvider: for the
 * classic shell's native app offer, which must never break a tree rendered without the app's theme.
 */
// eslint-disable-next-line react-refresh/only-export-components
export function useNewDesignSwitch(): {
  newDesign: boolean;
  serverSettingsApplied: boolean;
} | null {
  const context = useContext(ThemeContext);
  const serverSettingsApplied = useContext(ServerSettingsAppliedContext);
  return context ? { newDesign: context.newDesign, serverSettingsApplied } : null;
}
