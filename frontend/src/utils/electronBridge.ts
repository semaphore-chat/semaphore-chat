/**
 * Electron bridge adapter
 *
 * The ONLY module that reads `window.electronAPI`, the API the old Electron
 * desktop app's preload script exposed. Only sign-in and token code still uses
 * it, through `getElectronAPI()`, `useElectronAPI()`
 * (`contexts/ElectronContext.ts`) and `isElectron()` (`utils/platform.ts`).
 *
 * Tests swap the bridge with `setElectronAPIOverride()` (see
 * `__tests__/test-utils/fakeElectronAPI.ts`) instead of assigning
 * `window.electronAPI`. ESLint rejects `.electronAPI` member access anywhere
 * else (eslint.config.js).
 */

import type { ElectronAPI } from '../types/electron-api';

/** `undefined`: no override, read `window.electronAPI`. */
let override: ElectronAPI | null | undefined;

/**
 * An API object counts as the Electron bridge only when it says so
 * (`isElectron: true`, which the preload script always sets). So a non-null
 * result from `getElectronAPI()` always means "running
 * in Electron".
 */
function asElectronAPI(api: ElectronAPI | null | undefined): ElectronAPI | null {
  return api?.isElectron === true ? api : null;
}

/**
 * The Electron bridge, or `null` outside Electron (a web browser, SSR, or a
 * test that hasn't installed a fake).
 */
export function getElectronAPI(): ElectronAPI | null {
  if (override !== undefined) return asElectronAPI(override);
  if (typeof window === 'undefined') return null;
  return asElectronAPI(window.electronAPI);
}

/**
 * Replace the bridge that `getElectronAPI()` (and so `isElectron()`) returns,
 * for tests:
 *
 * - an `ElectronAPI` (e.g. `createFakeElectronAPI()`): behave as Electron
 *   with that API;
 * - `null`: behave as a web browser, even if `window.electronAPI` is set;
 * - `undefined`: remove the override and read `window.electronAPI` again.
 */
export function setElectronAPIOverride(api: ElectronAPI | null | undefined): void {
  override = api;
}
