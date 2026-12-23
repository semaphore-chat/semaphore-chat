/**
 * Which design the auth screens show (shell/authDesign.ts): the same precedence the signed-in
 * shell uses — a `?design=` parameter, then this tab's preview, then the account setting — with
 * the desktop app always on the classic screens.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import type { ReactNode } from 'react';
import { renderHook } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { ThemeProvider } from '../../contexts/ThemeContext';
import { NEW_DESIGN_CACHE_VERSION, STORAGE_KEY } from '../../theme/constants';
import { clearDesignPreview, setDesignPreview } from '../../shell/designPreview';
import { useAuthDesignEnabled } from '../../shell/authDesign';

const platform = vi.hoisted(() => ({ electron: false }));
vi.mock('../../utils/platform', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  isElectron: () => platform.electron,
  isWeb: () => !platform.electron,
}));

function renderAuthDesign(search = '', withTheme = false) {
  return renderHook(() => useAuthDesignEnabled(), {
    wrapper: ({ children }: { children: ReactNode }) => (
      <MemoryRouter initialEntries={[`/login${search}`]}>
        {withTheme ? <ThemeProvider>{children}</ThemeProvider> : children}
      </MemoryRouter>
    ),
  });
}

function setAccountSetting(newDesign: boolean): void {
  localStorage.setItem(STORAGE_KEY, JSON.stringify({ newDesign, newDesignVersion: NEW_DESIGN_CACHE_VERSION }));
}

beforeEach(() => {
  localStorage.clear();
  sessionStorage.clear();
  platform.electron = false;
});

afterEach(() => {
  clearDesignPreview();
  vi.restoreAllMocks();
});

describe('useAuthDesignEnabled', () => {
  it('a ?design=lounge link turns it on, and ?design=classic off', () => {
    expect(renderAuthDesign('?design=lounge').result.current).toBe(true);
    expect(renderAuthDesign('?design=classic').result.current).toBe(false);
    expect(renderAuthDesign('?design=reset').result.current).toBe(false);
  });

  it("this tab's preview applies when no parameter is in the URL", () => {
    setDesignPreview('lounge');
    expect(renderAuthDesign().result.current).toBe(true);
    setDesignPreview('classic');
    expect(renderAuthDesign().result.current).toBe(false);
  });

  it("the account setting applies when there is neither a parameter nor a preview", () => {
    setAccountSetting(true);
    expect(renderAuthDesign('', true).result.current).toBe(true);
    setAccountSetting(false);
    expect(renderAuthDesign('', true).result.current).toBe(false);
  });

  it('the parameter beats the preview, and the preview beats the setting', () => {
    setAccountSetting(true);
    setDesignPreview('lounge');
    expect(renderAuthDesign('?design=classic', true).result.current).toBe(false);
    setDesignPreview('classic');
    expect(renderAuthDesign('?design=lounge', true).result.current).toBe(true);
    expect(renderAuthDesign('', true).result.current).toBe(false);
  });

  it('?design=reset drops back to the account setting', () => {
    setDesignPreview('lounge');
    setAccountSetting(true);
    expect(renderAuthDesign('?design=reset', true).result.current).toBe(true);
  });

  it('a signed-out browser that has nothing stored gets the new design', () => {
    expect(renderAuthDesign('', true).result.current).toBe(true);
  });

  it('the desktop app is classic with nothing stored too', () => {
    platform.electron = true;
    expect(renderAuthDesign('', true).result.current).toBe(false);
  });

  it('the desktop app is always classic', () => {
    platform.electron = true;
    setAccountSetting(true);
    setDesignPreview('lounge');
    expect(renderAuthDesign('?design=lounge', true).result.current).toBe(false);
    expect(renderAuthDesign('', true).result.current).toBe(false);
  });
});
