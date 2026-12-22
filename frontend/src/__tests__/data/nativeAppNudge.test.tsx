/**
 * data/nativeAppNudge.ts: when the web app offers the native app (never in Electron, never during a call or without a
 * server, 30 days off after "Not now"), and the settings' download.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { setElectronAPIOverride } from '../../utils/electronBridge';
import { createFakeElectronAPI } from '../test-utils/fakeElectronAPI';

const m = vi.hoisted(() => ({
  voice: { isConnected: false, isConnecting: false },
  connection: 'connected',
  online: true,
}));
vi.mock('../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => ({ state: m.voice }) }));
vi.mock('../../data/connection', () => ({ useConnectionState: () => m.connection }));
vi.mock('../../data/pwa', () => ({ useBrowserOnline: () => m.online }));

import {
  NATIVE_NUDGE_DISMISS_KEY,
  resetNativeAppNudgeMemory,
  useNativeAppDownload,
  useNativeAppNudge,
} from '../../data/nativeAppNudge';

const WINDOWS = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/140.0.0.0 Safari/537.36';
const DAY = 24 * 60 * 60 * 1000;

beforeEach(() => {
  localStorage.clear();
  resetNativeAppNudgeMemory();
  Object.assign(m.voice, { isConnected: false, isConnecting: false });
  m.connection = 'connected';
  m.online = true;
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(WINDOWS);
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const nudge = () => renderHook(() => useNativeAppNudge());

describe('useNativeAppNudge', () => {
  it('offers this device\'s app', () => {
    expect(nudge().result.current?.download.platform).toBe('windows');
  });

  it('offers it to an installed (standalone) web app too', () => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query.includes('standalone'),
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
    expect(nudge().result.current).not.toBeNull();
    vi.unstubAllGlobals();
  });

  it('never in Electron', () => {
    setElectronAPIOverride(createFakeElectronAPI());
    expect(nudge().result.current).toBeNull();
    expect(renderHook(() => useNativeAppDownload()).result.current).toBeNull();
  });

  it('not on a device with no native app', () => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)');
    expect(nudge().result.current).toBeNull();
  });

  it.each(['isConnected', 'isConnecting'] as const)('not while a call %s', (flag) => {
    m.voice[flag] = true;
    expect(nudge().result.current).toBeNull();
  });

  it('not while offline or without the server', () => {
    m.online = false;
    expect(nudge().result.current).toBeNull();
    m.online = true;
    m.connection = 'reconnecting';
    expect(nudge().result.current).toBeNull();
  });

  it('"Not now" hides it for 30 days, in every caller, while the settings keep the download', () => {
    vi.useFakeTimers({ now: new Date('2026-12-22T12:00:00Z') });
    const first = nudge();
    const second = nudge();
    act(() => first.result.current!.dismiss());
    expect(first.result.current).toBeNull();
    expect(second.result.current).toBeNull();
    expect(renderHook(() => useNativeAppDownload()).result.current).not.toBeNull();

    vi.setSystemTime(Date.now() + 29 * DAY);
    expect(nudge().result.current).toBeNull();
    vi.setSystemTime(Date.now() + 2 * DAY);
    expect(nudge().result.current).not.toBeNull();
  });

  it('holds "Not now" for the page when storage cannot be written', () => {
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    const { result } = nudge();
    act(() => result.current!.dismiss());
    expect(result.current).toBeNull();
    expect(localStorage.getItem(NATIVE_NUDGE_DISMISS_KEY)).toBeNull();
  });
});
