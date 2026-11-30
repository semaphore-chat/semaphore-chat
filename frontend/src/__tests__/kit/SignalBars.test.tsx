import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { screen } from '@testing-library/react';
import { SignalBars } from '../../kit';
import { derivePalette } from '../../theme/derive/derivePalette';
import { contrastRatio, parseHex } from '../../theme/derive/oklch';
import { renderWithKit } from '../test-utils/renderWithKit';
import { expectNoAxeViolations, runAxe } from '../test-utils/a11y';

/** `rgb(r, g, b)` as it is painted, to channels. */
function channels(value: string): [number, number, number] {
  const match = /rgb\((\d+), (\d+), (\d+)\)/.exec(value);
  if (match === null) {
    throw new Error(`not an rgb colour: ${value}`);
  }
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

const bars = (container: HTMLElement) => [...container.querySelectorAll<HTMLElement>('[data-kit-signal-bar]')];

let consoleError: MockInstance;
beforeEach(() => {
  consoleError = vi.spyOn(console, 'error');
});
afterEach(() => {
  expect(consoleError).not.toHaveBeenCalled();
  consoleError.mockRestore();
});

describe('SignalBars', () => {
  it('is an image named by its label', () => {
    renderWithKit(<SignalBars bars={2} tone="positive" label="Connection" />);
    expect(screen.getByRole('img', { name: 'Connection' })).toBeInTheDocument();
  });

  it('draws three bars, 6, 10 and 14 px tall and bottom-aligned', () => {
    const { container } = renderWithKit(<SignalBars bars={1} tone="positive" label="Connection" />);
    const drawn = bars(container);
    expect(drawn.map((bar) => getComputedStyle(bar).height)).toEqual(['6px', '10px', '14px']);
    expect(getComputedStyle(screen.getByRole('img')).alignItems).toBe('flex-end');
  });

  it.each([
    [0, 0],
    [1, 1],
    [2, 2],
    [3, 3],
  ] as const)('lights %i bars of three', (lit, expected) => {
    const { container } = renderWithKit(<SignalBars bars={lit} tone="positive" label="Connection" />);
    const palette = derivePalette('#8E75FF', 'dark', 'minimal');
    const unlit = `rgb(${parseHex(palette.hairline).join(', ')})`;
    expect(bars(container).map((bar) => getComputedStyle(bar).backgroundColor !== unlit)).toEqual(
      [0, 1, 2].map((index) => index < expected),
    );
  });

  it.each([
    ['positive', 'positive'],
    ['warning', 'warning'],
    ['negative', 'danger'],
    ['unknown', 'textSecondary'],
  ] as const)('paints %s from the palette role %s', (tone, role) => {
    const palette = derivePalette('#8E75FF', 'dark', 'minimal');
    const { container } = renderWithKit(<SignalBars bars={3} tone={tone} label="Connection" />);
    for (const bar of bars(container)) {
      expect(getComputedStyle(bar).backgroundColor).toBe(`rgb(${parseHex(palette[role]).join(', ')})`);
    }
  });

  it.each([
    ['dark', 'minimal'],
    ['light', 'minimal'],
    ['dark', 'vibrant'],
  ] as const)('every lit tone reaches 3:1 against the surface (%s, %s)', (mode, intensity) => {
    const palette = derivePalette('#8E75FF', mode, intensity);
    for (const tone of ['positive', 'warning', 'negative', 'unknown'] as const) {
      const { container, unmount } = renderWithKit(<SignalBars bars={3} tone={tone} label="Connection" />, {
        mode,
        intensity,
      });
      for (const bar of bars(container)) {
        expect(
          contrastRatio(channels(getComputedStyle(bar).backgroundColor), parseHex(palette.surface)),
          `${tone} on ${mode}/${intensity}`,
        ).toBeGreaterThanOrEqual(3);
      }
      unmount();
    }
  });

  it('has no axe violations', async () => {
    const { container } = renderWithKit(<SignalBars bars={2} tone="warning" label="Connection" />);
    expectNoAxeViolations(await runAxe(container));
  });
});
