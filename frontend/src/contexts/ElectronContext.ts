/**
 * The Electron bridge for components and hooks, or `null` outside the old
 * Electron desktop app. Only browser sign-in (`useBrowserLogin`) still asks.
 */

import type { ElectronAPI } from '../types/electron-api';
import { getElectronAPI } from '../utils/electronBridge';

export function useElectronAPI(): ElectronAPI | null {
  return getElectronAPI();
}
