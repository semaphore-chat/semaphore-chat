import { useEffect, useLayoutEffect } from 'react';

/** The colour the app theme asks for (the last one `useThemeColorMeta` saw). */
let themeColor: string | null = null;
/** Set while the shell is shown: it wins over the app theme's colour. */
let override: string | null = null;

function writeThemeColor(color: string): void {
  if (typeof document === 'undefined') return;
  let meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (!meta) {
    meta = document.createElement('meta');
    meta.name = 'theme-color';
    document.head.appendChild(meta);
  }
  meta.setAttribute('content', color);
}

/**
 * Keeps `<meta name="theme-color">` in sync with the active theme so the
 * browser/OS chrome (mobile status bar, PWA title bar) matches the app.
 *
 * Pass a solid colour (e.g. `theme.palette.background.paper`) — never a
 * gradient (`background.ground`) or `background.canvas` (may be transparent).
 * Creates the tag if the document doesn't have one.
 *
 * While `setThemeColorOverride` holds a colour, that colour stays on the tag and a
 * change of this one is only remembered for when the override is lifted.
 */
export function useThemeColorMeta(color: string): void {
  useEffect(() => {
    if (typeof document === 'undefined' || !color) return;
    themeColor = color;
    if (override === null) writeThemeColor(color);
  }, [color]);
}

/**
 * The shell sets its frame colour here while it is shown and `null` when it goes:
 * the app theme's colour (which keeps following its palette meanwhile) comes back.
 */
export function setThemeColorOverride(color: string | null): void {
  override = color;
  const next = override ?? themeColor;
  if (next) writeThemeColor(next);
}

/** The shell's and the sign-in screens' frame colour on the tag, for as long as they show. */
export function useThemeColorOverride(color: string): void {
  useLayoutEffect(() => {
    setThemeColorOverride(color);
  }, [color]);
  useLayoutEffect(() => () => setThemeColorOverride(null), []);
}
