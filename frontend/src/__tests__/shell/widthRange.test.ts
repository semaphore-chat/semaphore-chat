/**
 * The eager shell's width reader agrees with the kit's: the same breakpoint
 * numbers as the tokens, and the same range at every size either side of them.
 */
import { describe, it, expect, afterEach, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { tokens } from '../../theme/generated/tokens';
import { useWidthRange } from '../../kit/layout/breakpoints';
import { SHELL_BREAKPOINTS, useShellWidthRange } from '../../shell/widthRange';
import { matches } from '../kit/layout/matchMedia';

/** matchMedia for a viewport, through the kit's media query fake (which throws on a query shape it does not know). */
function stubSize(width: number, height: number) {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => ({
      matches: matches(query, width, height),
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  );
}

afterEach(() => vi.unstubAllGlobals());

describe('useShellWidthRange', () => {
  it('uses the breakpoint tokens', () => {
    expect(SHELL_BREAKPOINTS).toEqual({
      phone: tokens.breakpoint.phone,
      phoneHeight: tokens.breakpoint.phoneHeight,
      docked: tokens.breakpoint.docked,
    });
  });

  it.each([
    [320, 800],
    [599, 800],
    [600, 800],
    [768, 1024],
    [1199, 800],
    [1200, 800],
    [1440, 900],
    [800, 360],
    [1280, 479],
    [1280, 480],
    [600, 480],
  ])('agrees with the kit at %d x %d', (width, height) => {
    stubSize(width, height);
    const shell = renderHook(() => useShellWidthRange()).result.current;
    const kit = renderHook(() => useWidthRange()).result.current;
    expect(shell).toBe(kit);
    expect(shell).toBe(width < 600 || height < 480 ? 'phone' : width < 1200 ? 'compact' : 'wide');
  });
});
