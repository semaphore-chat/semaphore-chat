import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import {
  isElectron,
  isMobile,
  isDesktopBrowser,
  supportsMediaDevices,
  isSecureContext,
} from '../../utils/platform';
import { setElectronAPIOverride } from '../../utils/electronBridge';

describe('platform utilities', () => {
  const originalUserAgent = navigator.userAgent;

  beforeEach(() => {
    // A web browser unless a test installs a bridge (setup.ts clears it after each test).
    setElectronAPIOverride(null);
  });

  afterEach(() => {
    Object.defineProperty(navigator, 'userAgent', {
      value: originalUserAgent,
      configurable: true,
    });
  });

  describe('isElectron', () => {
    it('returns true when the Electron bridge is present', () => {
      setElectronAPIOverride({ isElectron: true });
      expect(isElectron()).toBe(true);
    });

    it('returns false when electronAPI is undefined', () => {
      expect(isElectron()).toBe(false);
    });
  });

  describe('isMobile', () => {
    it('returns true for iPhone user agent', () => {
      Object.defineProperty(navigator, 'userAgent', {
        value: 'Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X)',
        configurable: true,
      });
      expect(isMobile()).toBe(true);
    });

    it('returns false for desktop user agent', () => {
      Object.defineProperty(navigator, 'userAgent', {
        value: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36',
        configurable: true,
      });
      expect(isMobile()).toBe(false);
    });
  });

  describe('isDesktopBrowser', () => {
    it('returns true for desktop web (not mobile)', () => {
      Object.defineProperty(navigator, 'userAgent', {
        value: 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36',
        configurable: true,
      });
      expect(isDesktopBrowser()).toBe(true);
    });

    it('returns false for a mobile browser', () => {
      Object.defineProperty(navigator, 'userAgent', {
        value: 'Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X)',
        configurable: true,
      });
      expect(isDesktopBrowser()).toBe(false);
    });
  });

  describe('supportsMediaDevices', () => {
    it('returns true when navigator.mediaDevices.getUserMedia exists', () => {
      // jsdom may not provide navigator.mediaDevices, so we stub the entire chain
      const originalMediaDevices = navigator.mediaDevices;
      const fakeMediaDevices = {
        getUserMedia: () => Promise.resolve(null),
      } as unknown as MediaDevices;
      Object.defineProperty(navigator, 'mediaDevices', {
        value: fakeMediaDevices,
        configurable: true,
      });
      expect(supportsMediaDevices()).toBe(true);
      // restore
      Object.defineProperty(navigator, 'mediaDevices', {
        value: originalMediaDevices,
        configurable: true,
      });
    });
  });

  describe('isSecureContext', () => {
    it('returns true when window.isSecureContext is true', () => {
      // jsdom typically sets isSecureContext based on the URL
      // localhost is considered secure context
      expect(isSecureContext()).toBe(true);
    });
  });
});
