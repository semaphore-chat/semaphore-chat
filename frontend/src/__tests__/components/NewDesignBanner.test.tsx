import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useLocation } from 'react-router-dom';
import { act, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { useThemeSync } from '../../hooks/useThemeSync';
import { clearDesignPreview, setDesignPreview } from '../../shell/designPreview';
import { ThemeProvider, useTheme } from '../../contexts/ThemeContext';
import { NewDesignBanner } from '../../components/PWA/NewDesignBanner';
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

// The chat column above the composer (null: no chat column on the page) and the snackbar gap (8: phone, 24: wider).
let mockRegion: { left: number; top: number; width: number; height: number } | null = null;
let mockGap = 8;
vi.mock('../../hooks/useFloatDockRegion', () => ({
  useFloatDockRegion: (enabled = true) => (enabled ? mockRegion : null),
}));
vi.mock('../../contexts/BottomChromeContext', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useSnackbarGap: () => mockGap,
}));

const SETTINGS_URL = 'http://localhost:3000/api/appearance-settings';

/** The app shell's sync: applies the account's settings once they arrive. */
function Sync(): null {
  useThemeSync();
  return null;
}

const TEXT = /A cleaner, denser look/;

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
  mockRegion = null;
  mockGap = 8;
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
    expect(await screen.findByText('Try the new design?')).toBeInTheDocument();
    expect(screen.getByText(TEXT)).toHaveTextContent('You can switch back any time in Settings > Appearance.');
    expect(screen.getByRole('status')).toBeInTheDocument();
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

  it('"Try it" on a page the new shell does not show yet (Home) lands on the inbox', async () => {
    const { user } = renderWithProviders(tree(), { routerProps: { initialEntries: ['/'] } });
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

  describe('placement', () => {
    const card = async () => (await screen.findByText('Try the new design?')).closest<HTMLElement>('[role="status"]')!;

    it('phone: full width less 8px, whatever the chat column', async () => {
      mockRegion = { left: 0, top: 0, width: 400, height: 600 };
      renderWithProviders(tree());
      const el = await card();
      expect(el).toHaveAttribute('data-anchor', 'phone');
      expect(el.style.left).toBe('8px');
      expect(el.style.right).toBe('8px');
    });

    it('wider: the bottom-right of the chat column, just above the composer, never past its width', async () => {
      mockGap = 24;
      vi.spyOn(document.documentElement, 'clientWidth', 'get').mockReturnValue(1440);
      vi.spyOn(document.documentElement, 'clientHeight', 'get').mockReturnValue(900);
      // The chat column runs from x=312 to x=1200 (the members list is to its right); the composer starts at y=820.
      mockRegion = { left: 312, top: 48, width: 888, height: 772 };
      renderWithProviders(tree());
      const el = await card();
      expect(el).toHaveAttribute('data-anchor', 'chat-column');
      expect(el.style.right).toBe(`${1440 - 1200 + 24}px`);
      expect(el.style.bottom).toBe(`${900 - 820 + 24}px`);
      expect(el.style.maxWidth).toBe('360px');
      expect(el.style.left).toBe('');
    });

    it('wider, narrow chat column: the card shrinks to fit inside it', async () => {
      mockGap = 24;
      vi.spyOn(document.documentElement, 'clientWidth', 'get').mockReturnValue(1024);
      vi.spyOn(document.documentElement, 'clientHeight', 'get').mockReturnValue(768);
      mockRegion = { left: 600, top: 0, width: 300, height: 700 };
      renderWithProviders(tree());
      const el = await card();
      expect(el.style.right).toBe(`${1024 - 900 + 24}px`);
      expect(el.style.maxWidth).toBe(`${300 - 48}px`);
    });

    it('wider, no chat column on the page: the bottom-right of the page, above the bottom chrome', async () => {
      mockGap = 24;
      renderWithProviders(tree());
      const el = await card();
      expect(el).toHaveAttribute('data-anchor', 'page');
      expect(el.style.right).toBe('24px');
      expect(el.style.maxWidth).toBe('360px');
      expect(el.style.bottom).toContain('24px');
    });
  });
});

