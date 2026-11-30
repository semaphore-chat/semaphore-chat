/**
 * The auth screens' switch (shell/AuthRoute.tsx): the classic page unless the Lounge is on, the
 * Lounge's lazy screen when it is, and the classic page again if that chunk will not load so a
 * failing deploy never locks anyone out.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { renderWithProviders } from '../test-utils';
import { clearDesignPreview, setDesignPreview } from '../../shell/designPreview';
import { renewLoungeAuth } from '../../shell/loungeAuthLazy';

const authChunk = vi.hoisted(() => ({ fail: false }));
vi.mock('../../shell/loungeAuthChunk', () => {
  const StubAuth = ({ screen: which }: { screen: string }) => (
    <div data-testid="lounge-auth">{which}</div>
  );
  return {
    loadLoungeAuth: () =>
      authChunk.fail
        ? Promise.reject(new TypeError('Failed to fetch dynamically imported module: /assets/LoungeAuthRoot-x.js'))
        : Promise.resolve({ default: StubAuth }),
  };
});

import { AuthRoute } from '../../shell/AuthRoute';

function routeUi() {
  return (
    <MemoryRouter initialEntries={['/login']}>
      <AuthRoute screen="login" classic={<div data-testid="classic" />} />
    </MemoryRouter>
  );
}

function renderRoute() {
  return renderWithProviders(routeUi(), { withRouter: false });
}

beforeEach(() => {
  authChunk.fail = false;
  renewLoungeAuth();
});

afterEach(() => {
  clearDesignPreview();
  vi.restoreAllMocks();
});

describe('AuthRoute', () => {
  it('shows the classic page with the design off', () => {
    renderRoute();
    expect(screen.getByTestId('classic')).toBeInTheDocument();
    expect(screen.queryByTestId('lounge-auth')).toBeNull();
  });

  it("shows the Lounge's screen with this tab's preview on", async () => {
    setDesignPreview('lounge');
    renderRoute();
    expect(await screen.findByTestId('lounge-auth')).toHaveTextContent('login');
    expect(screen.queryByTestId('classic')).toBeNull();
  });

  it('falls back to the classic page when the Lounge chunk will not load', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    authChunk.fail = true;
    setDesignPreview('lounge');
    renderRoute();
    expect(await screen.findByTestId('classic')).toBeInTheDocument();
    expect(warn).toHaveBeenCalledWith(
      'The Lounge sign-in screen failed to load; showing the classic sign-in.',
    );
  });

  it('tries the Lounge again on a later visit after a failed load', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    authChunk.fail = true;
    setDesignPreview('lounge');

    const first = renderRoute();
    expect(await screen.findByTestId('classic')).toBeInTheDocument();
    first.unmount();

    authChunk.fail = false;
    renderRoute();
    expect(await screen.findByTestId('lounge-auth')).toHaveTextContent('login');
    expect(screen.queryByTestId('classic')).toBeNull();
  });

  it('warns once even if it re-renders after the failure', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    authChunk.fail = true;
    setDesignPreview('lounge');

    const { rerender } = renderRoute();
    expect(await screen.findByTestId('classic')).toBeInTheDocument();

    rerender(routeUi());
    expect(screen.getByTestId('classic')).toBeInTheDocument();
    expect(warn).toHaveBeenCalledTimes(1);
  });
});
