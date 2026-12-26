import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { render } from '@testing-library/react';
import { ACCENT_PRIMARY, namedThemes } from '@semaphore-chat/shared';
import { ThemeProvider } from '../../contexts/ThemeContext';
import { useAppearance, type Appearance } from '../../hooks/useAppearance';
import { STORAGE_KEY } from '../../theme/constants';
import { derivePalette } from '../../theme/derive/derivePalette';

let appearance: Appearance;

function Probe() {
  appearance = useAppearance();
  return null;
}

describe('useAppearance', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('reports the stored base colour, mode, intensity', () => {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({
        mode: 'light',
        accentColor: 'purple',
        intensity: 'vibrant',
        baseColor: ACCENT_PRIMARY.purple,
      }),
    );
    render(
      <ThemeProvider>
        <Probe />
      </ThemeProvider>,
    );
    // No theme and no custom look: today's palette of the one color, in both modes.
    expect(appearance.palettes).toEqual({
      dark: derivePalette(ACCENT_PRIMARY.purple, 'dark', 'vibrant'),
      light: derivePalette(ACCENT_PRIMARY.purple, 'light', 'vibrant'),
    });
    expect(appearance).toMatchObject({
      baseColor: ACCENT_PRIMARY.purple,
      mode: 'light',
      intensity: 'vibrant',
    });
  });

  it('draws the stored themes on the first paint', () => {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ mode: 'dark', themed: true, darkTheme: 'midnight', lightTheme: 'lemonade' }),
    );
    render(
      <ThemeProvider>
        <Probe />
      </ThemeProvider>,
    );
    expect(appearance.palettes.dark).toEqual(namedThemes.find((t) => t.id === 'midnight')!.palette);
    expect(appearance.palettes.light).toEqual(namedThemes.find((t) => t.id === 'lemonade')!.palette);
  });

  it('a theme it does not know draws the served color in the server mode, and Custom in the other', () => {
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({
        mode: 'dark',
        baseColor: ACCENT_PRIMARY.teal,
        themed: true,
        darkTheme: 'from-the-future',
        lightTheme: 'from-the-future-too',
        served: { mode: 'dark', baseColor: '#ff0000', intensity: 'vibrant' },
      }),
    );
    render(
      <ThemeProvider>
        <Probe />
      </ThemeProvider>,
    );
    expect(appearance.palettes.dark).toEqual(derivePalette('#ff0000', 'dark', 'vibrant'));
    expect(appearance.palettes.light).toEqual(derivePalette(ACCENT_PRIMARY.teal, 'light', 'minimal'));
  });

  it('reports the OS mode while match-system is on', () => {
    vi.stubGlobal(
      'matchMedia',
      vi.fn(() => ({
        matches: true,
        media: '(prefers-color-scheme: dark)',
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      })),
    );
    localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ mode: 'light', accentColor: 'teal', intensity: 'minimal', matchSystem: true }),
    );
    render(
      <ThemeProvider>
        <Probe />
      </ThemeProvider>,
    );
    expect(appearance.mode).toBe('dark');
  });
});
