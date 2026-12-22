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
  ringing: null as object | null,
}));
vi.mock('../../contexts/IncomingCallContext', () => ({ useIncomingCall: () => ({ incomingCall: m.ringing }) }));
vi.mock('../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => ({ state: m.voice }) }));
vi.mock('../../data/connection', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../data/connection')>()),
  useConnectionState: () => m.connection,
}));
vi.mock('../../data/pwa', () => ({ useBrowserOnline: () => m.online }));

import { CONNECTION_GRACE_MS } from '../../data/connection';
import {
  NATIVE_NUDGE_DELAY_MS,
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
  m.ringing = null;
  vi.useFakeTimers({ now: new Date('2026-12-22T12:00:00Z') });
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(WINDOWS);
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const elapse = (ms: number) => act(() => vi.advanceTimersByTime(ms));
/** The hook after the delay its conditions have to hold for. */
function nudge() {
  const hook = renderHook(() => useNativeAppNudge());
  elapse(NATIVE_NUDGE_DELAY_MS);
  return hook;
}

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

  it('shows only once its conditions have held for the whole delay', () => {
    const { result } = renderHook(() => useNativeAppNudge());
    expect(result.current).toBeNull();
    elapse(NATIVE_NUDGE_DELAY_MS - 1);
    expect(result.current).toBeNull();
    elapse(1);
    expect(result.current).not.toBeNull();
  });

  it('does not flash between the two calls of a voice channel switch', () => {
    const { result, rerender } = renderHook(() => useNativeAppNudge());
    const step = (voice: Partial<typeof m.voice>, ms: number) => {
      Object.assign(m.voice, { isConnected: false, isConnecting: false, ...voice });
      rerender();
      expect(result.current).toBeNull();
      elapse(ms);
      expect(result.current).toBeNull();
    };
    step({ isConnected: true }, 10_000);
    step({}, NATIVE_NUDGE_DELAY_MS - 1);
    step({ isConnecting: true }, 10_000);
    step({ isConnected: true }, 10_000);
    // Left for good: only after the delay, counted anew.
    step({}, NATIVE_NUDGE_DELAY_MS - 1);
    elapse(1);
    expect(result.current).not.toBeNull();
  });

  it('once shown, a call or a ringing call hides it at once', () => {
    const { result, rerender } = nudge();
    m.voice.isConnecting = true;
    rerender();
    expect(result.current).toBeNull();
    m.voice.isConnecting = false;
    rerender();
    expect(result.current).toBeNull();
    elapse(NATIVE_NUDGE_DELAY_MS);
    expect(result.current).not.toBeNull();
    m.ringing = {};
    rerender();
    expect(result.current).toBeNull();
    m.ringing = null;
    rerender();
    expect(result.current).toBeNull();
  });

  it('once shown, stays through a socket drop shorter than the connection banner\'s grace period', () => {
    const { result, rerender } = nudge();
    m.connection = 'reconnecting';
    rerender();
    elapse(CONNECTION_GRACE_MS - 1);
    expect(result.current).not.toBeNull();
    m.connection = 'connected';
    rerender();
    elapse(CONNECTION_GRACE_MS);
    expect(result.current).not.toBeNull();

    m.connection = 'reconnecting';
    rerender();
    elapse(CONNECTION_GRACE_MS);
    expect(result.current).toBeNull();
    m.connection = 'connected';
    rerender();
    expect(result.current).toBeNull();
    elapse(NATIVE_NUDGE_DELAY_MS);
    expect(result.current).not.toBeNull();
  });

  it('a socket drop before it showed starts the delay again', () => {
    const { result, rerender } = renderHook(() => useNativeAppNudge());
    elapse(NATIVE_NUDGE_DELAY_MS - 1);
    m.connection = 'reconnecting';
    rerender();
    m.connection = 'connected';
    rerender();
    elapse(NATIVE_NUDGE_DELAY_MS - 1);
    expect(result.current).toBeNull();
    elapse(1);
    expect(result.current).not.toBeNull();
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
