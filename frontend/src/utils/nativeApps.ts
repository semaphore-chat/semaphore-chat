/**
 * The native apps: which one fits a device, where to download it, and the words that go with it.
 *
 * Headless and free of web-only assumptions (no `navigator`, `window` or storage): callers pass what they know
 * about the device, so the desktop app can reuse it. The URLs name the version-less copies every release carries
 * (.github/scripts/combine-release.py), so they always serve the newest one.
 */

import type { NativeAppPlatform } from './nativeAppPlatform';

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
