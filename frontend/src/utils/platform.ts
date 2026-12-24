/**
 * Platform Detection Utility
 *
 * Centralized browser and device checks.
 */

import { getElectronAPI } from './electronBridge';

/**
 * Check if running in the old Electron desktop app (the preload script's bridge
 * is present, or a test override is set). Only sign-in and token code asks.
 */
export const isElectron = (): boolean => {
  return getElectronAPI() !== null;
};

/**
 * Check if running on macOS.
 * Decides Cmd versus Ctrl for keyboard shortcuts and their labels.
 */
export const isMacPlatform = (): boolean => {
  if (typeof navigator === 'undefined') return false;
  const uaData = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData;
  const platform = uaData?.platform || navigator.platform || '';
  return /mac/i.test(platform);
};

/**
 * Check if running on mobile device
 */
export const isMobile = (): boolean => {
  return typeof window !== 'undefined' && /iPhone|iPad|iPod|Android/i.test(navigator.userAgent);
};

/** Android, whose browsers refuse `new Notification()` and leave an OS alert to the service worker. */
export const isAndroid = (): boolean => {
  return typeof navigator !== 'undefined' && /Android/i.test(navigator.userAgent);
};

/**
 * Check if running on desktop browser (not mobile)
 * Used to differentiate desktop web from mobile web
 */
export const isDesktopBrowser = (): boolean => {
  return typeof window !== 'undefined' && !isMobile();
};

/**
 * Feature detection for getUserMedia (camera/microphone)
 */
export const supportsMediaDevices = (): boolean => {
  return typeof navigator?.mediaDevices?.getUserMedia === 'function';
};

/**
 * Check if running on HTTPS or localhost (required for some browser APIs)
 */
export const isSecureContext = (): boolean => {
  if (typeof window === 'undefined') {
    return false;
  }
  return (
    window.isSecureContext ||
    window.location.protocol === 'https:' ||
    window.location.hostname === 'localhost' ||
    window.location.hostname === '127.0.0.1'
  );
};
