import { useSyncExternalStore } from 'react';

/** Screen pixels missing from a zoomed page's height before that counts as a keyboard, not a toolbar. */
const KEYBOARD_MIN = 150;

function subscribe(onChange: () => void): () => void {
  const viewport = typeof window === 'undefined' ? null : window.visualViewport;
  if (!viewport) {
    return () => undefined;
  }
  viewport.addEventListener('resize', onChange);
  viewport.addEventListener('scroll', onChange);
  return () => {
    viewport.removeEventListener('resize', onChange);
    viewport.removeEventListener('scroll', onChange);
  };
}

/**
 * The height, in CSS pixels, that the window's bottom part is covered by: the on-screen keyboard. It is
 * the gap between the bottom of the window and the bottom of the visual viewport. 0 where there is no visual
 * viewport and while the keyboard is down. A zoomed page also has a smaller visual viewport: that alone is not a
 * keyboard, but with a keyboard up the bottom of what is visible still counts.
 */
function read(): number {
  const viewport = typeof window === 'undefined' ? null : window.visualViewport;
  if (!viewport) {
    return 0;
  }
  if (viewport.scale > 1) {
    // Zoomed: the visual viewport is smaller with no keyboard too. There is one only if, in screen terms
    // (height times scale), much more is covered than a browser's own bars take.
    const layout = Math.max(window.innerHeight, document.documentElement.clientHeight);
    if (layout - viewport.height * viewport.scale < KEYBOARD_MIN) {
      return 0;
    }
    return Math.max(0, Math.round(layout - viewport.height - viewport.offsetTop));
  }
  return Math.max(0, Math.round(window.innerHeight - viewport.height - viewport.offsetTop));
}

/**
 * How much of the window's bottom the on-screen keyboard covers, in CSS pixels (0 when none, or when the
 * browser has no `visualViewport`). It follows the visual viewport's `resize` and `scroll` events and lets go of
 * them on unmount. `AppFrame` uses it to end the frame where the keyboard starts.
 */
export function useKeyboardInset(): number {
  return useSyncExternalStore(subscribe, read, () => 0);
}

/** At this height or less there is no room for anything tall: a phone on its side, or a keyboard up. */
const SHORT_WINDOW = '(max-height: 520px)';

function subscribeShort(onChange: () => void): () => void {
  const query = window.matchMedia?.(SHORT_WINDOW);
  query?.addEventListener?.('change', onChange);
  return () => query?.removeEventListener?.('change', onChange);
}

/** Whether the window is short (some keyboards shrink the window itself, so `useKeyboardInset` stays 0). */
export function useShortWindow(): boolean {
  return useSyncExternalStore(
    subscribeShort,
    () => window.matchMedia?.(SHORT_WINDOW).matches ?? false,
    () => false,
  );
}
