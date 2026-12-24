import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { getElectronAPI, setElectronAPIOverride } from '../../utils/electronBridge';
import { isElectron } from '../../utils/platform';
import { createFakeElectronAPI } from '../test-utils/fakeElectronAPI';

// The one test (with electronBridge.ts itself) that touches window.electronAPI:
// it checks the adapter reads the real preload bridge. Everything else fakes
// the bridge with setElectronAPIOverride().
describe('electronBridge', () => {
  beforeEach(() => {
    delete window.electronAPI;
  });

  afterEach(() => {
    delete window.electronAPI;
  });

  describe('getElectronAPI (no override)', () => {
    it('returns null when the preload bridge is absent (web browser)', () => {
      expect(getElectronAPI()).toBeNull();
      expect(isElectron()).toBe(false);
    });

    it("returns window.electronAPI when it's the Electron bridge", () => {
      const api = { isElectron: true, platform: 'darwin' };
      window.electronAPI = api;
      expect(getElectronAPI()).toBe(api);
      expect(isElectron()).toBe(true);
    });

    it('returns null for an object that does not say isElectron: true', () => {
      window.electronAPI = { platform: 'linux' };
      expect(getElectronAPI()).toBeNull();
    });
  });

  describe('setElectronAPIOverride', () => {
    it('replaces the bridge with the given API', () => {
      window.electronAPI = { isElectron: true };
      const fake = createFakeElectronAPI();
      setElectronAPIOverride(fake);
      expect(getElectronAPI()).toBe(fake);
    });

    it('null behaves as a web browser even when window.electronAPI is set', () => {
      window.electronAPI = { isElectron: true };
      setElectronAPIOverride(null);
      expect(getElectronAPI()).toBeNull();
      expect(isElectron()).toBe(false);
    });

    it('undefined removes the override and reads window.electronAPI again', () => {
      const real = { isElectron: true };
      window.electronAPI = real;
      setElectronAPIOverride(createFakeElectronAPI());
      setElectronAPIOverride(undefined);
      expect(getElectronAPI()).toBe(real);
    });

    it('an override without isElectron: true counts as no bridge', () => {
      setElectronAPIOverride({ platform: 'win32' });
      expect(getElectronAPI()).toBeNull();
    });
  });

  describe('createFakeElectronAPI', () => {
    it('implements every bridge method with harmless defaults', async () => {
      const api = createFakeElectronAPI();
      expect(api.isElectron).toBe(true);
      await expect(api.getRefreshToken()).resolves.toBeNull();
      await expect(api.storeRefreshToken('t')).resolves.toEqual({ stored: true, availability: 'available' });
      await expect(api.deleteRefreshToken()).resolves.toBeUndefined();
      await expect(api.cancelBrowserLogin()).resolves.toBeUndefined();
    });

    it('applies overrides', () => {
      const getRefreshToken = () => Promise.resolve('rt');
      expect(createFakeElectronAPI({ getRefreshToken }).getRefreshToken).toBe(getRefreshToken);
    });
  });
});
