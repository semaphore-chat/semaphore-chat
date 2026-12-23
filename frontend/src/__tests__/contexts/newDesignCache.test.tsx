/**
 * forgetNewDesignSetting (M4): the browser's copy of the "new design" account setting is dropped
 * on logout and when the server ends the session, in the mounted ThemeProvider too, without
 * telling the server (the account keeps its value).
 */
import { describe, it, expect, beforeEach } from 'vitest';
import { act, render, screen } from '@testing-library/react';
import { useEffect } from 'react';
import { ThemeProvider, useNewDesignSetting, useTheme } from '../../contexts/ThemeContext';
import { forgetNewDesignSetting } from '../../contexts/newDesignCache';
import { NEW_DESIGN_CACHE_VERSION, STORAGE_KEY } from '../../theme/constants';
import { readCachedNewDesign } from '../../contexts/newDesignCache';
import { createTestQueryClient } from '../test-utils';

const changes: unknown[] = [];

function Probe() {
  const { registerOnChange } = useTheme();
  useEffect(() => registerOnChange((settings) => changes.push(settings)), [registerOnChange]);
  return <span data-testid="new-design">{String(useNewDesignSetting())}</span>;
}

beforeEach(() => {
  localStorage.clear();
  changes.length = 0;
});

/** A cached entry as the app writes it now. */
const stored = (entry: object) =>
  localStorage.setItem(STORAGE_KEY, JSON.stringify({ ...entry, newDesignVersion: NEW_DESIGN_CACHE_VERSION }));

describe('forgetNewDesignSetting', () => {
  it('puts the setting back on in the provider and in storage, and sends nothing to the server', async () => {
    stored({ mode: 'dark', newDesign: false });
    render(
      <ThemeProvider>
        <Probe />
      </ThemeProvider>,
    );
    expect(screen.getByTestId('new-design')).toHaveTextContent('false');
    // Let the provider's own first effects run (they notify listeners once, as on any mount).
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    changes.length = 0;

    await act(async () => {
      forgetNewDesignSetting(createTestQueryClient());
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(screen.getByTestId('new-design')).toHaveTextContent('true');
    expect(readCachedNewDesign()).toBe(true);
    // useThemeSync sends a change to the server from these callbacks: none may fire.
    expect(changes).toEqual([]);
  });

  it("does not leave one account's choice for the next, and keeps the other settings", () => {
    stored({ mode: 'light', newDesign: false });
    forgetNewDesignSetting(createTestQueryClient());
    expect(readCachedNewDesign()).toBe(true);
    expect(JSON.parse(localStorage.getItem(STORAGE_KEY)!)).toMatchObject({ mode: 'light', newDesign: true });
  });
});

describe('readCachedNewDesign', () => {
  it('is on with nothing stored, with an unreadable entry, and with a false from before the default changed', () => {
    expect(readCachedNewDesign()).toBe(true);
    localStorage.setItem(STORAGE_KEY, '{nope');
    expect(readCachedNewDesign()).toBe(true);
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ newDesign: false }));
    expect(readCachedNewDesign()).toBe(true);
  });

  it('respects a false written since', () => {
    stored({ newDesign: false });
    expect(readCachedNewDesign()).toBe(false);
  });
});
