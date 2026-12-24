/**
 * The sign-in screens (shell/AuthRoute.tsx): each loads lazily, and one that will not load shows Retry and Reload,
 * so a failing deploy never locks anyone out.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { fireEvent, screen } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import { renewLoungeAuth } from '../../shell/loungeAuthLazy';

/** `failLoads`: how many of the next loads fail. */
const authChunk = vi.hoisted(() => ({ failLoads: 0 }));
vi.mock('../../shell/loungeAuthChunk', () => {
  const StubAuth = ({ screen: which }: { screen: string }) => <div data-testid="lounge-auth">{which}</div>;
  return {
    loadLoungeAuth: () => {
      if (authChunk.failLoads > 0) {
        authChunk.failLoads -= 1;
        return Promise.reject(new TypeError('Failed to fetch dynamically imported module: /assets/LoungeAuthRoot-x.js'));
      }
      return Promise.resolve({ default: StubAuth });
    },
  };
});

import { AuthRoute } from '../../shell/AuthRoute';

const FAILED = 'Semaphore Chat could not load';
const renderRoute = () => renderWithProviders(<AuthRoute screen="login" />);
let reload: ReturnType<typeof vi.fn>;

beforeEach(() => {
  authChunk.failLoads = 0;
  renewLoungeAuth();
  reload = vi.fn();
  vi.spyOn(window, 'location', 'get').mockReturnValue({ ...window.location, reload } as Location);
  vi.spyOn(console, 'error').mockImplementation(() => {});
  vi.spyOn(console, 'warn').mockImplementation(() => {});
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('AuthRoute', () => {
  it('shows the screen', async () => {
    renderRoute();
    expect(await screen.findByTestId('lounge-auth')).toHaveTextContent('login');
  });

  it('a chunk that will not load shows Retry and Reload; Retry loads it', async () => {
    authChunk.failLoads = 1;
    renderRoute();
    expect(await screen.findByRole('heading', { name: FAILED })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reload' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByTestId('lounge-auth')).toHaveTextContent('login');
    expect(reload).not.toHaveBeenCalled();
  });

  it('a chunk the browser will not load again: Retry reloads the page', async () => {
    authChunk.failLoads = Number.POSITIVE_INFINITY;
    renderRoute();
    fireEvent.click(await screen.findByRole('button', { name: 'Retry' }));
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
  });

  it('Reload reloads the page', async () => {
    authChunk.failLoads = 1;
    renderRoute();
    fireEvent.click(await screen.findByRole('button', { name: 'Reload' }));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('a later visit tries again after a failed load', async () => {
    authChunk.failLoads = 1;
    const first = renderRoute();
    expect(await screen.findByRole('heading', { name: FAILED })).toBeInTheDocument();
    first.unmount();
    renderRoute();
    expect(await screen.findByTestId('lounge-auth')).toHaveTextContent('login');
  });
});
