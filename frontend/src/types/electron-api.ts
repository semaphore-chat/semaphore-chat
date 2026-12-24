/**
 * What the sign-in and token code still calls on the old Electron desktop app's
 * bridge (`window.electronAPI`).
 */

/**
 * Whether the OS keychain (via Electron's `safeStorage`) is available for
 * encrypting values on this system.
 */
export type SecureStorageAvailability = 'available' | 'unavailable';

/** Result of a `storeRefreshToken` call. */
export interface SecureStorageStoreResult {
  stored: boolean;
  availability: SecureStorageAvailability;
}

/** How a browser sign-in ended in the desktop app's main process. */
export type BrowserLoginResult =
  | { status: 'code'; code: string }
  | { status: 'denied' }
  | { status: 'cancelled' }
  | { status: 'timeout' }
  | { status: 'error'; message: string };

export interface ElectronAPI {
  isElectron?: boolean;
  storeRefreshToken?: (token: string) => Promise<SecureStorageStoreResult>;
  getRefreshToken?: () => Promise<string | null>;
  deleteRefreshToken?: () => Promise<void>;
  /**
   * Sign in with browser: open the instance's sign-in page in the system
   * browser and resolve with the code it hands back over loopback. Missing
   * on older desktop builds.
   */
  startBrowserLogin?: (request: {
    instanceUrl: string;
    codeChallenge: string;
  }) => Promise<BrowserLoginResult>;
  /** Stop waiting for the browser (the pending start resolves `cancelled`). */
  cancelBrowserLogin?: () => Promise<void>;
  [key: string]: unknown;
}

declare global {
  interface Window {
    electronAPI?: ElectronAPI;
  }
}
