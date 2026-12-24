/**
 * The app-wide notices on the sign-in screens: the browser offline, a waiting web update, the install offer and
 * the desktop app's update, in the banner row of the screen's frame. Rendered through LoungeAuthRoot, so the
 * wiring into the real screens is covered.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, screen } from '@testing-library/react';
import LoungeAuthRoot from '../../shell/lounge/auth/LoungeAuthRoot';
import { ThemeProvider } from '../../contexts/ThemeContext';
import { connectAppUpdates } from '../../data/appUpdate';
import { forgetAllAnnouncements } from '../../shell/bannerMemory';
import { setUpdateAvailable, setUpdateDeferred, startServiceWorker, _resetSwUpdateForTests } from '../../utils/swUpdate';
import { renderWithProviders } from '../test-utils';
import { createFakeElectronAPI, emitOnSubscribe } from '../test-utils/fakeElectronAPI';

vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

const installPrompt = vi.hoisted(() => ({ installable: false, dismiss: vi.fn() }));
vi.mock('../../hooks/useInstallPrompt', () => ({
  useInstallPrompt: () => ({
    isInstallable: installPrompt.installable,
    isIOS: false,
    install: async () => false,
    dismiss: installPrompt.dismiss,
  }),
}));

const banner = () => document.querySelector('[data-slot="banner"]');
const render = () =>
  renderWithProviders(
    <ThemeProvider>
      <LoungeAuthRoot screen="forgotPassword" />
    </ThemeProvider>,
  );

function setOnline(online: boolean): void {
  Object.defineProperty(navigator, 'onLine', { value: online, configurable: true });
  act(() => void window.dispatchEvent(new Event(online ? 'online' : 'offline')));
}

beforeEach(() => {
  forgetAllAnnouncements();
  _resetSwUpdateForTests();
  installPrompt.installable = false;
  installPrompt.dismiss.mockClear();
});

afterEach(() => {
  Object.defineProperty(navigator, 'onLine', { value: true, configurable: true });
});

describe('the sign-in screens banner row', () => {
  it('is absent when there is nothing to say', () => {
    render();
    expect(banner()).toBeNull();
  });

  it('says the browser is offline, and takes it back when it is online again', () => {
    render();
    setOnline(false);
    expect(banner()).toHaveTextContent("You're offline.");
    setOnline(true);
    expect(banner()).toBeNull();
  });

  it('starts with the offline banner when the page loads offline', () => {
    Object.defineProperty(navigator, 'onLine', { value: false, configurable: true });
    render();
    expect(banner()).toHaveTextContent("You're offline.");
  });

  it('offers a waiting web update, and Reload applies it', async () => {
    const updateSW = vi.fn().mockResolvedValue(undefined);
    startServiceWorker(() => updateSW);
    const { user } = render();
    act(() => setUpdateAvailable(true));
    expect(banner()).toHaveTextContent('Update available');
    await user.click(screen.getByRole('button', { name: 'Reload' }));
    await vi.waitFor(() => expect(updateSW).toHaveBeenCalledWith(true));
  });

  it('hides the web update while it is deferred', () => {
    render();
    act(() => setUpdateAvailable(true));
    act(() => setUpdateDeferred(true));
    expect(banner()).toBeNull();
    act(() => setUpdateDeferred(false));
    expect(banner()).toHaveTextContent('Update available');
  });

  it('offers to install the app, with Dismiss', async () => {
    installPrompt.installable = true;
    const { user } = render();
    expect(banner()).toHaveTextContent('Install Semaphore Chat');
    await user.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(installPrompt.dismiss).toHaveBeenCalled();
  });

  it("offers to restart into the desktop app's downloaded update", async () => {
    const quitAndInstall = vi.fn();
    const disconnect = connectAppUpdates(
      createFakeElectronAPI({ onUpdateDownloaded: emitOnSubscribe({ version: '1.4.0' }), quitAndInstall }),
    );
    const { user } = render();
    expect(banner()).toHaveTextContent('Version 1.4.0 is ready.');
    await user.click(screen.getByRole('button', { name: 'Restart now' }));
    expect(quitAndInstall).toHaveBeenCalledTimes(1);
    act(() => disconnect());
  });
});
