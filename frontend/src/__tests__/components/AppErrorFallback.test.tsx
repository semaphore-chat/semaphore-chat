import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { renderWithProviders } from '../test-utils';
import { ErrorBoundary } from '../../components/ErrorBoundary';
import { AppErrorFallback, LoadFailedScreen } from '../../components/AppErrorFallback';
import {
  setUpdateAvailable,
  setUpdateDeferred,
  startServiceWorker,
  UPDATE_HELD_TEXT,
  _resetSwUpdateForTests,
} from '../../utils/swUpdate';

function Bomb(): never {
  throw new Error('Catastrophic failure');
}

describe('AppErrorFallback (app-level ErrorBoundary usage)', () => {
  beforeEach(() => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('shows the full-page fallback with the error message and a Reload button when a child throws', () => {
    // Mirrors how App.tsx wires the app-level boundary:
    // <ErrorBoundary fallback={(error) => <AppErrorFallback error={error} />}>
    renderWithProviders(
      <ErrorBoundary fallback={(error) => <AppErrorFallback error={error} />}>
        <Bomb />
      </ErrorBoundary>,
    );

    expect(screen.getByText(/something went wrong/i)).toBeInTheDocument();
    expect(screen.getByText('Catastrophic failure')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /reload/i })).toBeInTheDocument();
  });

  it('calls window.location.reload when the Reload button is clicked', async () => {
    const reloadSpy = vi.fn();
    const originalLocation = window.location;
    // jsdom's window.location.reload is not implemented; stub it out.
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    const { user } = renderWithProviders(
      <ErrorBoundary fallback={(error) => <AppErrorFallback error={error} />}>
        <Bomb />
      </ErrorBoundary>,
    );

    await user.click(screen.getByRole('button', { name: /reload/i }));

    expect(reloadSpy).toHaveBeenCalledTimes(1);

    Object.defineProperty(window, 'location', {
      configurable: true,
      value: originalLocation,
    });
  });
});

describe('LoadFailedScreen reloading with a web update waiting', () => {
  const reload = vi.fn();
  const originalLocation = window.location;

  beforeEach(() => {
    reload.mockClear();
    _resetSwUpdateForTests();
    Object.defineProperty(window, 'location', { configurable: true, value: { ...originalLocation, reload } });
  });

  afterEach(() => {
    Object.defineProperty(window, 'location', { configurable: true, value: originalLocation });
    _resetSwUpdateForTests();
  });

  function waiting(updateSW = vi.fn().mockResolvedValue(undefined)) {
    startServiceWorker(() => updateSW);
    setUpdateAvailable(true);
    return updateSW;
  }

  const show = (load: () => Promise<unknown> = async () => undefined) =>
    renderWithProviders(<LoadFailedScreen load={load} onLoaded={() => undefined} />);
  const failingLoad = () => Promise.reject(new Error('gone'));

  it.each(['Reload', 'Retry'])('%s applies the update instead of reloading the old version', async (name) => {
    const updateSW = waiting();
    const { user } = show(failingLoad);
    await user.click(screen.getByRole('button', { name }));
    await waitFor(() => expect(updateSW).toHaveBeenCalledWith(true));
    expect(reload).not.toHaveBeenCalled();
  });

  it.each(['Reload', 'Retry'])('%s reloads the page when applying fails', async (name) => {
    waiting(vi.fn().mockRejectedValue(new Error('no worker')));
    const { user } = show(failingLoad);
    await user.click(screen.getByRole('button', { name }));
    await waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
  });

  it.each(['Reload', 'Retry'])('%s says when another tab holds the update back', async (name) => {
    const updateSW = waiting();
    const other = new BroadcastChannel('semaphore-update');
    other.onmessage = () => other.postMessage('in-a-call');
    const { user } = show(failingLoad);
    await user.click(screen.getByRole('button', { name }));
    expect(await screen.findByText(UPDATE_HELD_TEXT, { exact: false })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeEnabled();
    expect(updateSW).not.toHaveBeenCalled();
    expect(reload).not.toHaveBeenCalled();
    other.close();
  });

  it('Reload reloads the page while this tab is busy, which the new worker would not', async () => {
    const updateSW = waiting();
    setUpdateDeferred(true);
    const { user } = show();
    await user.click(screen.getByRole('button', { name: 'Reload' }));
    expect(reload).toHaveBeenCalledTimes(1);
    expect(updateSW).not.toHaveBeenCalled();
  });
});

describe('AppErrorFallback reloading with a web update waiting', () => {
  const reload = vi.fn();
  const originalLocation = window.location;

  beforeEach(() => {
    reload.mockClear();
    _resetSwUpdateForTests();
    Object.defineProperty(window, 'location', { configurable: true, value: { ...originalLocation, reload } });
  });

  afterEach(() => {
    Object.defineProperty(window, 'location', { configurable: true, value: originalLocation });
    _resetSwUpdateForTests();
  });

  function waiting() {
    const updateSW = vi.fn().mockResolvedValue(undefined);
    startServiceWorker(() => updateSW);
    setUpdateAvailable(true);
    return updateSW;
  }

  it('Reload applies the update instead of reloading the old version', async () => {
    const updateSW = waiting();
    const { user } = renderWithProviders(<AppErrorFallback />);
    await user.click(screen.getByRole('button', { name: 'Reload' }));
    await waitFor(() => expect(updateSW).toHaveBeenCalledWith(true));
    expect(reload).not.toHaveBeenCalled();
  });

  it('Reload says when another tab holds the update back', async () => {
    const updateSW = waiting();
    const other = new BroadcastChannel('semaphore-update');
    other.onmessage = () => other.postMessage('in-a-call');
    const { user } = renderWithProviders(<AppErrorFallback />);
    await user.click(screen.getByRole('button', { name: 'Reload' }));
    expect(await screen.findByText(UPDATE_HELD_TEXT, { exact: false })).toBeInTheDocument();
    expect(updateSW).not.toHaveBeenCalled();
    expect(reload).not.toHaveBeenCalled();
    other.close();
  });
});
