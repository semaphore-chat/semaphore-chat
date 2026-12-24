/**
 * A complete, harmless fake of the Electron bridge (`ElectronAPI`), for the
 * sign-in and token tests. The app itself never imports it.
 *
 * Every method exists: queries resolve to neutral values and actions do
 * nothing. Override what the test cares about:
 *
 *   const api = createFakeElectronAPI({ getRefreshToken: vi.fn().mockResolvedValue('rt') });
 *   setElectronAPIOverride(api);          // undo: setElectronAPIOverride(undefined)
 *   expect(api.getRefreshToken).toHaveBeenCalled();
 *
 * `src/__tests__/setup.ts` clears the override after every test.
 */

import type { BrowserLoginResult, ElectronAPI, SecureStorageStoreResult } from '../../types/electron-api';

/** `ElectronAPI` with every member present (and no index signature). */
export type CompleteElectronAPI = {
  [K in keyof ElectronAPI as string extends K ? never : K]-?: Exclude<ElectronAPI[K], undefined>;
};

/**
 * A fake Electron bridge (`isElectron: true`). Overrides replace the defaults
 * and keep their own types, so `vi.fn()` overrides can be asserted on through
 * the returned object.
 */
export function createFakeElectronAPI<O extends Partial<ElectronAPI> = Record<never, never>>(
  overrides?: O,
): CompleteElectronAPI & O {
  const defaults: CompleteElectronAPI = {
    isElectron: true,
    storeRefreshToken: () =>
      Promise.resolve<SecureStorageStoreResult>({ stored: true, availability: 'available' }),
    getRefreshToken: () => Promise.resolve(null),
    deleteRefreshToken: () => Promise.resolve(),
    // Waits for the browser forever unless a test says otherwise
    startBrowserLogin: () => new Promise<BrowserLoginResult>(() => {}),
    cancelBrowserLogin: () => Promise.resolve(),
  };
  return { ...defaults, ...overrides } as CompleteElectronAPI & O;
}
