import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useLocation } from 'react-router-dom';
import { screen } from '@testing-library/react';
import { ThemeProvider, useTheme } from '../../contexts/ThemeContext';
import { NewDesignBanner } from '../../components/PWA/NewDesignBanner';
import {
  NEW_DESIGN_BANNER_DISMISSED_KEY,
  resetNewDesignBannerMemory,
} from '../../shell/newDesignBanner';
import { createFakeElectronAPI, renderWithProviders } from '../test-utils';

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
      <NewDesignBanner />
      <Where />
      <Setting />
    </ThemeProvider>
  );
}

beforeEach(() => {
  localStorage.clear();
  resetNewDesignBannerMemory();
});
afterEach(() => {
  vi.restoreAllMocks();
});

describe('NewDesignBanner', () => {
  it('shows on the web while the setting is off and the offer is not dismissed', () => {
    renderWithProviders(tree());
    expect(screen.getByText('Try the new design?')).toBeInTheDocument();
    expect(screen.getByText(TEXT)).toHaveTextContent('You can switch back any time in Settings > Appearance.');
    expect(screen.getByRole('status')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try it' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'No thanks' })).toBeInTheDocument();
  });

  it('is hidden in the desktop app', () => {
    renderWithProviders(tree(), { electronAPI: createFakeElectronAPI() });
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('is hidden once the new design is on', async () => {
    const { user } = renderWithProviders(tree());
    await user.click(screen.getByRole('button', { name: 'turn on elsewhere' }));
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('"Try it" turns the setting on, and the banner goes', async () => {
    const { user } = renderWithProviders(tree());
    expect(screen.getByTestId('setting')).toHaveTextContent('false');
    await user.click(screen.getByRole('button', { name: 'Try it' }));
    expect(screen.getByTestId('setting')).toHaveTextContent('true');
    expect(screen.queryByText(TEXT)).toBeNull();
  });

  it('"Try it" on a page the new shell does not show yet (Home) lands on the inbox', async () => {
    const { user } = renderWithProviders(tree(), { routerProps: { initialEntries: ['/'] } });
    await user.click(screen.getByRole('button', { name: 'Try it' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages');
  });

  it('"Try it" on a page the new shell shows stays where it is', async () => {
    const { user } = renderWithProviders(tree(), { routerProps: { initialEntries: ['/settings/appearance'] } });
    await user.click(screen.getByRole('button', { name: 'Try it' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/settings/appearance');
  });

  it('"No thanks" hides it, leaves the setting off and stays away after a remount', async () => {
    const first = renderWithProviders(tree());
    await first.user.click(screen.getByRole('button', { name: 'No thanks' }));
    expect(screen.queryByText(TEXT)).toBeNull();
    expect(screen.getByTestId('setting')).toHaveTextContent('false');
    expect(localStorage.getItem(NEW_DESIGN_BANNER_DISMISSED_KEY)).toBe('true');
    first.unmount();
    // A fresh page: only localStorage remembers.
    resetNewDesignBannerMemory();
    renderWithProviders(tree());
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
    expect(screen.getByText(TEXT)).toBeInTheDocument();
    await first.user.click(screen.getByRole('button', { name: 'No thanks' }));
    expect(screen.queryByText(TEXT)).toBeNull();
    first.unmount();
    renderWithProviders(tree());
    expect(screen.queryByText(TEXT)).toBeNull();
  });
});
