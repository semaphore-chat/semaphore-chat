import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest';
import { screen } from '@testing-library/react';
import { SignalBars } from '../../kit';
import { tintBase, SurfaceContext, type Surface } from '../../kit/theme/onSurface';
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

  it('speaks the level with the label when given valueText', () => {
    renderWithKit(<SignalBars bars={1} tone="negative" label="Connection" valueText="Poor" />);
    expect(screen.getByRole('img', { name: 'Connection: Poor' })).toBeInTheDocument();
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
    ['#8E75FF', 'dark', 'minimal'],
    ['#8E75FF', 'light', 'minimal'],
    ['#8E75FF', 'dark', 'vibrant'],
    ['#0d9488', 'dark', 'minimal'],
  ] as const)('every lit tone reaches 3:1 against the layer it sits on (%s, %s, %s)', (base, mode, intensity) => {
    const palette = derivePalette(base, mode, intensity);
    // The bars sit on the layer `on`, the same one the unlit rail reads; text is guaranteed on these three.
    const layers: Surface[] = ['ground', 'surface', 'fill'];
    for (const layer of layers) {
      for (const tone of ['positive', 'warning', 'negative', 'unknown'] as const) {
        const { container, unmount } = renderWithKit(
          <SurfaceContext value={layer}>
            <SignalBars bars={3} tone={tone} label="Connection" />
          </SurfaceContext>,
          { base, mode, intensity },
        );
        for (const bar of bars(container)) {
          expect(
            contrastRatio(channels(getComputedStyle(bar).backgroundColor), parseHex(tintBase(palette, layer))),
            `${tone} on ${layer}, ${base} ${mode}/${intensity}`,
          ).toBeGreaterThanOrEqual(3);
        }
        unmount();
      }
    }
  });

  it('has no axe violations', async () => {
    const { container } = renderWithKit(<SignalBars bars={2} tone="warning" label="Connection" />);
    expectNoAxeViolations(await runAxe(container));
  });
});
