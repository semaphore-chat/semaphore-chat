import { act } from '@testing-library/react';
import { afterEach } from 'vitest';
import { tokens } from '../../../theme/generated/tokens';

/** A viewport width inside each range. */
export const WIDTH = {
  phone: tokens.breakpoint.phone - 1,
  compact: tokens.breakpoint.docked - 1,
  wide: tokens.breakpoint.docked,
} as const;

type Listener = (event: MediaQueryListEvent) => void;

interface Fake {
  query: string;
  listeners: Set<Listener>;
}

/**
 * Evaluates a media query against a width and height. It understands every shape `media` builds:
 * `(min-width: W) and (min-height: H)`, `not all and (min-width: W) and (min-height: H)` and
 * `(min-width: A) and (not (min-width: B)) and (min-height: H)`. Anything else throws, so a new
 * query form cannot slip through unchecked.
 */
export function matches(query: string, width: number, height = 800): boolean {
  // The touch-device query (`data/touchFirst`): the fake is a mouse-and-keyboard device.
  if (query === '(hover: none) and (pointer: coarse)') return false;
  // The primary pointer (`kit/lists/useCoarsePointer`): a mouse.
  if (query === '(pointer: coarse)') return false;
  // The OS colour scheme ("match system" in Settings > Appearance): the fake's device prefers dark.
  if (query === '(prefers-color-scheme: dark)') return true;
  // Installed web app (`utils/installPrompt`): the fake is a browser tab.
  if (query === '(display-mode: standalone)') return false;
  // The fake's device does not ask for reduced motion.
  if (query === '(prefers-reduced-motion: reduce)') return false;
  const px = '(\\d+(?:\\.\\d+)?)px';
  const notAll = new RegExp(`^not all and \\(min-width: ${px}\\) and \\(min-height: ${px}\\)$`).exec(query);
  if (notAll) {
    return !(width >= Number(notAll[1]) && height >= Number(notAll[2]));
  }
  const between = new RegExp(
    `^\\(min-width: ${px}\\) and \\(not \\(min-width: ${px}\\)\\) and \\(min-height: ${px}\\)$`,
  ).exec(query);
  if (between) {
    return width >= Number(between[1]) && width < Number(between[2]) && height >= Number(between[3]);
  }
  const above = new RegExp(`^\\(min-width: ${px}\\) and \\(min-height: ${px}\\)$`).exec(query);
  if (above) {
    return width >= Number(above[1]) && height >= Number(above[2]);
  }
  throw new Error(`The matchMedia fake does not understand "${query}"`);
}

const original = window.matchMedia;

afterEach(() => {
  window.matchMedia = original;
});

/**
 * Installs a `window.matchMedia` for a viewport of `width` and `height` (tall by default). `await setWidth(n)`
 * moves the width and `await setHeight(n)` the height, firing the change events inside `act`.
 */
export function mockViewport(
  width: number,
  height = 800,
): { setWidth: (next: number) => Promise<void>; setHeight: (next: number) => Promise<void> } {
  let currentWidth = width;
  let currentHeight = height;
  const fakes: Fake[] = [];
  window.matchMedia = ((query: string) => {
    const fake: Fake = { query, listeners: new Set() };
    fakes.push(fake);
    return {
      get matches() {
        return matches(query, currentWidth, currentHeight);
      },
      media: query,
      onchange: null,
      addEventListener: (_: string, listener: Listener) => fake.listeners.add(listener),
      removeEventListener: (_: string, listener: Listener) => fake.listeners.delete(listener),
      addListener: () => undefined,
      removeListener: () => undefined,
      dispatchEvent: () => true,
    } as unknown as MediaQueryList;
  }) as typeof window.matchMedia;
  // Async, because a layout may move focus when the size changes, and the blur it causes updates state.
  const notify = async () => {
    await act(async () => {
      for (const fake of fakes) {
        for (const listener of fake.listeners) {
          listener({
            matches: matches(fake.query, currentWidth, currentHeight),
            media: fake.query,
          } as MediaQueryListEvent);
        }
      }
    });
  };
  return {
    setWidth: async (next) => {
      currentWidth = next;
      await notify();
    },
    setHeight: async (next) => {
      currentHeight = next;
      await notify();
    },
  };
}

/** Removes `window.matchMedia`, as in an environment without it. */
export function removeMatchMedia(): void {
  // @ts-expect-error the property is deleted on purpose
  delete window.matchMedia;
}
