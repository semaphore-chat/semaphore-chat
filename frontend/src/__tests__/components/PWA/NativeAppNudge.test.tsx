/**
 * The classic shell's offer of the native app (components/PWA/NativeAppNudge.tsx) and the settings card: the links
 * open in a new tab with noopener, "Not now" puts the offer away, and it waits behind other banners.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { BottomChromeProvider, createBottomChromeStore } from '../../../contexts/BottomChromeContext';
import { NATIVE_NUDGE_DELAY_MS, resetNativeAppNudgeMemory } from '../../../data/nativeAppNudge';

const m = vi.hoisted(() => ({
  ringing: null as object | null,
  webUpdate: null as object | null,
  design: null as null | { serverSettingsApplied: boolean; newDesign?: boolean },
}));
vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: { isConnected: false, isConnecting: false } }),
}));
vi.mock('../../../data/connection', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../data/connection')>()),
  useConnectionState: () => 'connected',
}));
vi.mock('../../../data/pwa', () => ({ useBrowserOnline: () => true, useWebUpdate: () => m.webUpdate }));
vi.mock('../../../contexts/IncomingCallContext', () => ({ useIncomingCall: () => ({ incomingCall: m.ringing }) }));
vi.mock('../../../contexts/ThemeContext', () => ({ useNewDesignSwitch: () => m.design }));
vi.mock('../../../hooks/useAppearance', () => ({
  useAppearance: () => ({ baseColor: '#8E75FF', mode: 'dark', intensity: 'minimal' }),
}));

import { NativeAppNudge } from '../../../components/PWA/NativeAppNudge';
import NativeAppSettings from '../../../components/Settings/NativeAppSettings';

const LINUX = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/140.0.0.0 Safari/537.36';

beforeEach(() => {
  localStorage.clear();
  resetNativeAppNudgeMemory();
  Object.assign(m, { ringing: null, webUpdate: null, design: null });
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(LINUX);
  vi.spyOn(navigator, 'platform', 'get').mockReturnValue('Linux x86_64');
  // Time passes by itself, and the offer's delay can be skipped.
  vi.useFakeTimers({ shouldAdvanceTime: true });
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function renderNudge(store = createBottomChromeStore()) {
  const view = render(
    <BottomChromeProvider store={store}>
      <NativeAppNudge />
    </BottomChromeProvider>,
  );
  act(() => vi.advanceTimersByTime(NATIVE_NUDGE_DELAY_MS));
  return view;
}

const RELEASES = 'https://github.com/semaphore-chat/semaphore-chat/releases/latest';

async function expectNewTab(name: string, url: string) {
  const open = vi.spyOn(window, 'open').mockReturnValue(null);
  await userEvent.click(await screen.findByRole('button', { name }));
  expect(open).toHaveBeenCalledWith(url, '_blank', 'noopener,noreferrer');
  open.mockRestore();
}

describe('NativeAppNudge (classic shell)', () => {
  it('offers the download and the other packages, and dismissing puts it away', async () => {
    renderNudge();
    await expectNewTab('Download', `${RELEASES}/download/Semaphore-Chat-Linux.AppImage`);
    await expectNewTab('Other packages', RELEASES);
    expect(screen.getByText('Get the desktop app')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    expect(screen.queryByText('Get the desktop app')).toBeNull();
    expect(localStorage.getItem('native-app-nudge-dismissed')).not.toBeNull();
  });

  it.each([
    ['a call rings', () => (m.ringing = {})],
    ['a web update waits', () => (m.webUpdate = {})],
    ['the account settings are still loading', () => (m.design = { serverSettingsApplied: false })],
    ['the account has the new design on (the shell is switching)', () => (m.design = { serverSettingsApplied: true, newDesign: true })],
  ])('waits while %s', (_name, arrange) => {
    arrange();
    renderNudge();
    expect(screen.queryByTestId('native-app-offer')).toBeNull();
  });

  it('waits while the "new design" strip is on screen, and behind another snackbar', () => {
    const strip = createBottomChromeStore();
    strip.setItem({ id: 'new-design-strip', edge: 'top', order: 1, height: 40 });
    renderNudge(strip).unmount();
    expect(screen.queryByTestId('native-app-offer')).toBeNull();

    const busy = createBottomChromeStore();
    busy.requestToast('update', 0);
    renderNudge(busy);
    expect(screen.queryByTestId('native-app-offer')).toBeNull();
  });
});

describe('NativeAppSettings', () => {
  it('keeps the download after "Not now"', async () => {
    localStorage.setItem('native-app-nudge-dismissed', Date.now().toString());
    render(<NativeAppSettings />);
    await expectNewTab('Download', `${RELEASES}/download/Semaphore-Chat-Linux.AppImage`);
  });

  it('is absent where there is no native app', () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)');
    const { container } = render(<NativeAppSettings />);
    expect(container).toBeEmptyDOMElement();
  });
});
