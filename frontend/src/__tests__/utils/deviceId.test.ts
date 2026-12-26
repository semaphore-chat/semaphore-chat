import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const mockApiBase = vi.fn(() => '/api');
vi.mock('../../config/env', () => ({
  getApiBaseUrl: () => mockApiBase(),
}));

import {
  DEVICE_ID_HEADER,
  clearOwnSessionNeeded,
  deviceIdHeaders,
  getDeviceId,
  isOwnSessionNeeded,
} from '../../utils/deviceId';
import { ANDROID_UA, MAC_CHROME_UA, MAC_UA, fakeHomeScreenApp, type FakeDevice } from '../test-utils/fakeHomeScreenApp';

const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

describe('getDeviceId (#563)', () => {
  beforeEach(() => {
    localStorage.clear();
    mockApiBase.mockReturnValue('/api');
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('generates a UUID once and keeps it in localStorage', () => {
    const randomUUID = vi.spyOn(crypto, 'randomUUID');

    const first = getDeviceId();
    const second = getDeviceId();

    expect(first).toMatch(UUID_V4);
    expect(second).toBe(first);
    expect(randomUUID).toHaveBeenCalledTimes(1);
    expect(localStorage.getItem('semaphore:deviceId:/api')).toBe(first);
  });

  it('reuses the stored id, as after a reload', () => {
    localStorage.setItem('semaphore:deviceId:/api', 'stored-id');

    expect(getDeviceId()).toBe('stored-id');
  });

  it('keeps one id per server (desktop app with several servers)', () => {
    mockApiBase.mockReturnValue('https://a.example/api');
    const a = getDeviceId();
    mockApiBase.mockReturnValue('https://b.example/api');
    const b = getDeviceId();

    expect(a).not.toBe(b);
    mockApiBase.mockReturnValue('https://a.example/api');
    expect(getDeviceId()).toBe(a);
  });

  it('works without crypto.randomUUID (plain HTTP)', () => {
    const own = Object.getOwnPropertyDescriptor(crypto, 'randomUUID');
    Object.defineProperty(crypto, 'randomUUID', { value: undefined, configurable: true });
    try {
      expect(getDeviceId()).toMatch(UUID_V4);
    } finally {
      if (own) Object.defineProperty(crypto, 'randomUUID', own);
      else delete (crypto as { randomUUID?: unknown }).randomUUID;
    }
  });

  it('falls back to an id for the page when storage is blocked', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('denied', 'SecurityError');
    });

    const first = getDeviceId();

    expect(first).toMatch(UUID_V4);
    expect(getDeviceId()).toBe(first);
  });

  it('builds the header the backend reads', () => {
    expect(deviceIdHeaders()).toEqual({ [DEVICE_ID_HEADER]: getDeviceId() });
    expect(DEVICE_ID_HEADER).toBe('X-Device-Id');
  });
});

describe("the first start of an app made by Safari", () => {
  let restore = () => {};

  beforeEach(() => {
    localStorage.clear();
    mockApiBase.mockReturnValue('/api');
  });

  afterEach(() => {
    restore();
    restore = () => {};
    vi.restoreAllMocks();
  });

  it.each<[string, FakeDevice]>([
    ['an iPhone', {}],
    ['an iPad that calls itself a Mac', { userAgent: MAC_UA }],
    ['a Mac, from Safari to the Dock', { userAgent: MAC_UA, maxTouchPoints: 0 }],
  ])('needs its own session on %s, until it has signed in', (_name, device) => {
    restore = fakeHomeScreenApp(device);

    expect(isOwnSessionNeeded()).toBe(true);
    // Still so on the next start, although the id is stored by now
    expect(localStorage.getItem('semaphore:deviceId:/api')).not.toBeNull();
    expect(isOwnSessionNeeded()).toBe(true);

    clearOwnSessionNeeded();
    expect(isOwnSessionNeeded()).toBe(false);
  });

  it('is marked even when something else asks for the id first', () => {
    restore = fakeHomeScreenApp();

    getDeviceId();

    expect(isOwnSessionNeeded()).toBe(true);
  });

  it('is marked before the id is stored, so a page killed in between starts over', () => {
    restore = fakeHomeScreenApp();
    const setItem = vi.spyOn(Storage.prototype, 'setItem');

    getDeviceId();

    expect(setItem.mock.calls.map(([key]) => key)).toEqual([
      'semaphore:ownSessionNeeded',
      'semaphore:deviceId:/api',
    ]);
  });

  it('is not marked when the id cannot be stored, or every page load would ask to sign in', () => {
    restore = fakeHomeScreenApp();
    const real = Storage.prototype.setItem;
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(function (this: Storage, key, value) {
      if (key.startsWith('semaphore:deviceId:')) throw new DOMException('full', 'QuotaExceededError');
      real.call(this, key, value);
    });

    expect(isOwnSessionNeeded()).toBe(false);
  });

  it('leaves an app that already has an id alone', () => {
    restore = fakeHomeScreenApp();
    localStorage.setItem('semaphore:deviceId:/api', 'from-before-the-update');

    expect(isOwnSessionNeeded()).toBe(false);
  });

  it.each<[string, FakeDevice]>([
    ['Safari on an iPhone', { installed: false }],
    ['an installed app on Android', { userAgent: ANDROID_UA }],
    ['Safari on a Mac', { userAgent: MAC_UA, maxTouchPoints: 0, installed: false }],
    ['an app installed by Chrome on a Mac', { userAgent: MAC_CHROME_UA, maxTouchPoints: 0 }],
  ])('changes nothing for %s', (_name, device) => {
    restore = fakeHomeScreenApp(device);

    expect(isOwnSessionNeeded()).toBe(false);
  });
});
