import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useLocation } from 'react-router-dom';
import { act, screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { useThemeSync } from '../../hooks/useThemeSync';
import { clearDesignPreview, setDesignPreview } from '../../shell/designPreview';
import { ThemeProvider, useTheme } from '../../contexts/ThemeContext';
import { NewDesignBanner } from '../../components/PWA/NewDesignBanner';
import { TOAST_PRIORITY, useToastQueue, useTopChromeHeight } from '../../contexts/BottomChromeContext';
import {
  NEW_DESIGN_BANNER_DISMISSED_KEY,
  resetNewDesignBannerMemory,
} from '../../shell/newDesignBanner';
import { createAppearanceSettings, createFakeElectronAPI, renderWithProviders } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const SETTINGS_URL = 'http://localhost:3000/api/appearance-settings';

/** The app shell's sync: applies the account's settings once they arrive. */
function Sync(): null {
  useThemeSync();
  return null;
}

const TEXT = /a cleaner, denser look/;

function Setting(): React.JSX.Element {
  const { newDesign, setNewDesign } = useTheme();
  return (
    <>
      <p data-testid="setting">{String(newDesign)}</p>
      <button type="button" onClick={() => setNewDesign(true)}>
        turn on elsewhere
      </button>
    </>
  );
}

function Where(): React.JSX.Element {
  return <p data-testid="where">{useLocation().pathname}</p>;
}

function tree() {
  return (
    <ThemeProvider>
      <Sync />
      <NewDesignBanner />
      <Where />
      <Setting />
    </ThemeProvider>
  );
}

/** Lets the settings request answer and be applied. */
const settled = () => waitFor(() => expect(document.body).toBeTruthy()).then(() => new Promise((resolve) => setTimeout(resolve, 100)));

beforeEach(() => {
  localStorage.clear();
  resetNewDesignBannerMemory();
  clearDesignPreview();
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('NewDesignBanner', () => {
  it('shows on the web while the setting is off and the offer is not dismissed', async () => {
    renderWithProviders(tree());
    expect(await screen.findByText('Try the new design:')).toBeInTheDocument();
    expect(screen.getByText(TEXT)).toHaveTextContent('You can switch back any time in Settings > Appearance.');
    expect(screen.getByRole('region', { name: 'New design' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try it' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'No thanks' })).toBeInTheDocument();
  });

  it('is hidden in the desktop app', async () => {
    renderWithProviders(tree(), { electronAPI: createFakeElectronAPI() });
    await settled();
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('is hidden once the new design is on', async () => {
    const { user } = renderWithProviders(tree());
    await screen.findByText(TEXT);
    await user.click(screen.getByRole('button', { name: 'turn on elsewhere' }));
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('"Try it" turns the setting on, and the banner goes', async () => {
    const { user } = renderWithProviders(tree());
    expect(screen.getByTestId('setting')).toHaveTextContent('false');
    await user.click(await screen.findByRole('button', { name: 'Try it' }));
    expect(screen.getByTestId('setting')).toHaveTextContent('true');
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('"Try it" on a page the new shell does not show (a debug page) lands on the inbox', async () => {
    const { user } = renderWithProviders(tree(), { routerProps: { initialEntries: ['/debug/notifications'] } });
    await user.click(await screen.findByRole('button', { name: 'Try it' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages');
  });

  it('"Try it" on a page the new shell shows stays where it is', async () => {
    const { user } = renderWithProviders(tree(), { routerProps: { initialEntries: ['/settings/appearance'] } });
    await user.click(await screen.findByRole('button', { name: 'Try it' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/settings/appearance');
  });

  it('"No thanks" hides it, leaves the setting off and stays away after a remount', async () => {
    const first = renderWithProviders(tree());
    await first.user.click(await screen.findByRole('button', { name: 'No thanks' }));
    expect(screen.queryByText(TEXT)).toBeNull();
    expect(screen.getByTestId('setting')).toHaveTextContent('false');
    expect(localStorage.getItem(NEW_DESIGN_BANNER_DISMISSED_KEY)).toBe('true');
    first.unmount();
    // A fresh page: only localStorage remembers.
    resetNewDesignBannerMemory();
    renderWithProviders(tree());
    await settled();
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('does not crash when storage throws; "No thanks" still hides it for this page', async () => {
    const real = Storage.prototype;
    vi.spyOn(real, 'getItem').mockImplementation(function (this: Storage, key: string) {
      if (key === NEW_DESIGN_BANNER_DISMISSED_KEY) throw new Error('blocked');
      return null;
    });
    vi.spyOn(real, 'setItem').mockImplementation(function (this: Storage, key: string) {
      if (key === NEW_DESIGN_BANNER_DISMISSED_KEY) throw new Error('full');
    });
    const first = renderWithProviders(tree());
    expect(await screen.findByText(TEXT)).toBeInTheDocument();
    await first.user.click(screen.getByRole('button', { name: 'No thanks' }));
    expect(screen.queryByText(TEXT)).toBeNull();
    first.unmount();
    renderWithProviders(tree());
    await settled();
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('"Try it" is remembered too: the offer stays away after switching back', async () => {
    const first = renderWithProviders(tree());
    await first.user.click(await screen.findByRole('button', { name: 'Try it' }));
    expect(localStorage.getItem(NEW_DESIGN_BANNER_DISMISSED_KEY)).toBe('true');
    first.unmount();
    resetNewDesignBannerMemory();
    renderWithProviders(tree());
    await settled();
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('waits for the account settings: pending, then on, then off', async () => {
    let release!: (newDesign: boolean) => void;
    const answer = new Promise<boolean>((resolve) => (release = resolve));
    server.use(
      http.get(SETTINGS_URL, async () => HttpResponse.json(createAppearanceSettings({ newDesign: await answer }))),
    );
    renderWithProviders(tree());
    // The request is pending: the cached setting (off) is not trusted yet.
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.queryByText(TEXT)).toBeNull();
    release(true);
    await waitFor(() => expect(screen.getByTestId('setting')).toHaveTextContent('true'));
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('waits for the account settings: a pending request resolved with off shows it', async () => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => (release = resolve));
    server.use(
      http.get(SETTINGS_URL, async () => {
        await gate;
        return HttpResponse.json(createAppearanceSettings({ newDesign: false }));
      }),
    );
    renderWithProviders(tree());
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.queryByText(TEXT)).toBeNull();
    release();
    expect(await screen.findByText(TEXT)).toBeInTheDocument();
  });

  it('is hidden while a per-tab design preview is set, and returns when it is cleared', async () => {
    setDesignPreview('classic');
    renderWithProviders(tree());
    await settled();
    expect(screen.queryByText(TEXT)).toBeNull();
    act(() => clearDesignPreview());
    expect(await screen.findByText(TEXT)).toBeInTheDocument();
  });

  it('is hidden while a ?design= parameter is in the URL', async () => {
    renderWithProviders(tree(), { routerProps: { initialEntries: ['/?design=lounge'] } });
    await settled();
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  describe('the strip', () => {
    function TopChrome(): React.JSX.Element {
      return <p data-testid="top-chrome">{useTopChromeHeight()}</p>;
    }
    function InstallToast(): React.JSX.Element {
      return <p data-testid="install-turn">{String(useToastQueue('install', TOAST_PRIORITY.INSTALL, true))}</p>;
    }

    it('is one line across the top of the window: the full text in its title, "Try it" and a × named "No thanks"', async () => {
      renderWithProviders(tree());
      const strip = await screen.findByRole('region', { name: 'New design' });
      await screen.findByText(TEXT);
      expect(strip.style.position).toBe('fixed');
      expect(strip.style.height).toBe('40px');
      expect(
        await screen.findByTitle('Try the new design: a cleaner, denser look. You can switch back any time in Settings > Appearance.'),
      ).toHaveTextContent('Try the new design: a cleaner, denser look.');
      expect(within(strip).getByRole('button', { name: 'Try it' })).toBeInTheDocument();
      expect(within(strip).getByRole('button', { name: 'No thanks' })).toBeInTheDocument();
    });

    it('takes room at the top (top chrome the layouts start below) while it shows, and gives it back when dismissed', async () => {
      const { user } = renderWithProviders(
        <>
          {tree()}
          <TopChrome />
        </>,
      );
      await screen.findByText(TEXT);
      expect(screen.getByTestId('top-chrome')).toHaveTextContent('40');
      await user.click(screen.getByRole('button', { name: 'No thanks' }));
      expect(screen.getByTestId('top-chrome')).toHaveTextContent('0');
    });

    it('takes no room while hidden', async () => {
      renderWithProviders(
        <>
          {tree()}
          <TopChrome />
        </>,
        { electronAPI: createFakeElectronAPI() },
      );
      await settled();
      expect(screen.getByTestId('top-chrome')).toHaveTextContent('0');
    });

    it('is not a toast: the install toast keeps its turn while the strip shows', async () => {
      renderWithProviders(
        <>
          {tree()}
          <InstallToast />
        </>,
      );
      await screen.findByText(TEXT);
      expect(screen.getByTestId('install-turn')).toHaveTextContent('true');
    });
  });
});
