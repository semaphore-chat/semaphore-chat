/**
 * The native apps: which one fits a device, where to download it, and the words that go with it.
 *
 * Headless and free of web-only assumptions (no `navigator`, `window` or storage): callers pass what they know
 * about the device, so the desktop app can reuse it. The URLs name the version-less copies every release carries
 * (.github/scripts/combine-release.py), so they always serve the newest one.
 */

import type { NativeAppPlatform } from './nativeAppPlatform';
import type { NativePackage } from '../types/electron-api';

export { detectNativeAppPlatform, type DeviceHints, type NativeAppPlatform } from './nativeAppPlatform';

const RELEASES = 'https://github.com/semaphore-chat/semaphore-chat/releases/latest';

export const NATIVE_APP_RELEASE_PAGE = RELEASES;

const FILES: Record<NativeAppPlatform, string> = {
  windows: 'Semaphore-Chat-Windows.exe',
  linux: 'Semaphore-Chat-Linux.AppImage',
  android: 'Semaphore-Chat-Android.apk',
};

export interface NativeAppDownload {
  platform: NativeAppPlatform;
  title: string;
  /** One line under the title. */
  text: string;
  url: string;
  /** Linux: where the .deb and .rpm are. */
  otherPackages?: { label: string; url: string };
}

export function nativeAppDownload(platform: NativeAppPlatform): NativeAppDownload {
  const url = `${RELEASES}/download/${FILES[platform]}`;
  switch (platform) {
    case 'windows':
      return {
        platform,
        url,
        title: 'Get the desktop app',
        text: "Windows may warn you, because the installer isn't signed yet.",
      };
    case 'linux':
      return {
        platform,
        url,
        title: 'Get the desktop app',
        text: 'Download the AppImage, or get a .deb or .rpm from the releases page.',
        otherPackages: { label: 'Other packages', url: NATIVE_APP_RELEASE_PAGE },
      };
    case 'android':
      return {
        platform,
        url,
        title: 'Get the Android app',
        text: 'Download the APK and open it to install. Needs Android 8 or newer on a 64-bit phone.',
      };
  }
}

/**
 * The desktop app's move to the native app (data/nativeMove.ts): the file for each way it can be installed,
 * and the steps. The file opened is chosen by the Electron main process (electron/native-move.ts), which
 * holds the same addresses.
 */
export interface NativeMovePackage {
  url: string;
  /** How to install it, after downloading. */
  install: string;
  /** How to remove the old app. */
  remove: string;
  /** The step that stops this app once the new one runs. */
  quit: string;
}

const QUIT = 'Quit this app, so you are not notified twice.';

const MOVE: Record<NativePackage, Omit<NativeMovePackage, 'url' | 'quit'> & { file: string; quit?: string }> = {
  appimage: {
    file: 'Semaphore-Chat-Linux.AppImage',
    install: 'Make the AppImage executable, then open it.',
    remove: 'Delete the old AppImage file, and its menu entry if you made one.',
  },
  deb: {
    file: 'Semaphore-Chat-Linux.deb',
    install: 'Open the file with your software installer, or run: sudo apt install ./Semaphore-Chat-Linux.deb',
    remove: 'Run: sudo apt remove semaphore-chat',
  },
  rpm: {
    file: 'Semaphore-Chat-Linux.rpm',
    install: 'Open the file with your software installer, or run: sudo dnf install ./Semaphore-Chat-Linux.rpm',
    remove: 'Run: sudo dnf remove semaphore-chat',
  },
  windows: {
    file: FILES.windows,
    install:
      "Run the installer. It isn't signed yet: if Windows warns you, choose More info, then Run anyway. " +
      'The new app may be called Semaphore in the Start menu.',
    remove:
      'Run Uninstall Semaphore Chat.exe in the folder this app is installed in. ' +
      'Settings > Apps lists both apps as Semaphore Chat, so use that file.',
    // Closing the window only hides it in the tray.
    quit: 'Quit this app from its icon near the clock, so you are not notified twice.',
  },
};

export function nativeMovePackage(pkg: NativePackage): NativeMovePackage {
  const { file, quit = QUIT, ...words } = MOVE[pkg];
  return { ...words, quit, url: `${RELEASES}/download/${file}` };
}
