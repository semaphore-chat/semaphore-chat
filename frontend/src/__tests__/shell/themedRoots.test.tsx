/**
 * The app draws the picked theme: both shell roots paint its frame and put the frame's color on the browser's bar.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { waitFor } from '@testing-library/react';
import { namedThemes } from '@semaphore-chat/shared';
import { renderWithProviders } from '../test-utils';
import { ThemeProvider } from '../../contexts/ThemeContext';
import { defaultSettings, STORAGE_KEY } from '../../theme/constants';
import LoungeRoot from '../../shell/lounge/LoungeRoot';
import LoungeAuthRoot from '../../shell/lounge/auth/LoungeAuthRoot';
import { LOUNGE_ROUTES } from '../../shell/loungeRoutes';

vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn(), log: vi.fn() },
}));
// The shell's frame, down to what the theme shows on: the kit's AppFrame and the shell's own page effects.
vi.mock('../../shell/lounge/frame/LoungeFrame', async () => {
  const { AppFrame } = await import('../../kit');
  const { ShellEffects } = await import('../../shell/lounge/frame/ShellEffects');
  return {
    LoungeFrame: () => (
      <AppFrame>
        <ShellEffects />
      </AppFrame>
    ),
  };
});
vi.mock('../../shell/lounge/pieces/profile/LoungeProfileProvider', () => ({
  LoungeProfileProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

// A theme whose frame is a gradient of its own, so neither the ground nor a derived palette matches it.
const theme = namedThemes.find((one) => one.id === 'northern-lights')!.palette;

const rgb = (hex: string) => `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(', ')})`;
const frame = () => getComputedStyle(document.querySelector('[data-kit-toast-frame]')!).background;
const barColor = () => document.querySelector('meta[name="theme-color"]')?.getAttribute('content');

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem(
    STORAGE_KEY,
    JSON.stringify({ ...defaultSettings, mode: 'dark', matchSystem: false, themed: true, darkTheme: 'northern-lights' }),
  );
});

describe.each([
  ['the shell', () => <LoungeRoot choice={{ route: LOUNGE_ROUTES[0], params: {} }} />],
  ['the sign-in screens', () => <LoungeAuthRoot screen="login" />],
])('%s in a theme', (_name, root) => {
  it('paints the frame and gives the browser bar its color', async () => {
    expect(theme.frame).not.toBe(theme.ground);
    renderWithProviders(<ThemeProvider>{root()}</ThemeProvider>);
    await waitFor(() => expect(document.querySelector('[data-kit-toast-frame]')).not.toBeNull());
    expect(frame()).toContain(`linear-gradient(180deg, ${rgb(theme.frame)}, ${rgb(theme.frameEnd)})`);
    await waitFor(() => expect(barColor()).toBe(theme.frame));
  });
});
