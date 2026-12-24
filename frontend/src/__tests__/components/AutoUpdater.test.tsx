import { describe, it, expect, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { AutoUpdater } from '../../components/Electron/AutoUpdater';
import { useAppUpdate } from '../../data/appUpdate';
import { renderWithProviders } from '../test-utils';
import { createFakeElectronAPI, emitOnSubscribe } from '../test-utils/fakeElectronAPI';

vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

describe('AutoUpdater', () => {
  it('renders nothing outside Electron', () => {
    const { container } = renderWithProviders(<AutoUpdater />, { electronAPI: null });
    expect(container).toBeEmptyDOMElement();
  });

  it('feeds the update store from the updater, and renders nothing', () => {
    const electronAPI = createFakeElectronAPI({ onUpdateDownloaded: emitOnSubscribe({ version: '1.4.0' }) });

    const { container } = renderWithProviders(<AutoUpdater />, { electronAPI });

    expect(container).toBeEmptyDOMElement();
    expect(renderHook(() => useAppUpdate()).result.current).toMatchObject({ state: 'ready', version: '1.4.0' });
  });

  it('unsubscribes from every update event on unmount', () => {
    const unsubscribes = [vi.fn(), vi.fn(), vi.fn(), vi.fn()];
    const electronAPI = createFakeElectronAPI({
      onUpdateAvailable: () => unsubscribes[0],
      onDownloadProgress: () => unsubscribes[1],
      onUpdateDownloaded: () => unsubscribes[2],
      onUpdateError: () => unsubscribes[3],
    });

    const { unmount } = renderWithProviders(<AutoUpdater />, { electronAPI });
    unmount();
    unsubscribes.forEach((unsubscribe) => expect(unsubscribe).toHaveBeenCalledTimes(1));
  });
});
