/**
 * The touch-first rule of the Lounge call bar: a touch device, or a width below wide.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { renderHook } from '@testing-library/react';

import { useTouchFirst } from '../../data/touchFirst';

const original = window.matchMedia;
function touchDevice(on: boolean) {
  window.matchMedia = ((query: string) => ({
    matches: on && query === '(hover: none) and (pointer: coarse)',
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
}
beforeEach(() => {
  touchDevice(false);
});
afterEach(() => {
  window.matchMedia = original;
});

describe('useTouchFirst', () => {
  it.each([
    ['phone, mouse', 'phone', false, true],
    ['compact, mouse', 'compact', false, true],
    ['wide, mouse', 'wide', false, false],
    ['wide, touch device', 'wide', true, true],
  ] as const)('%s', (_name, range, touch, expected) => {
    touchDevice(touch);
    expect(renderHook(() => useTouchFirst(range)).result.current).toBe(expected);
  });
});
