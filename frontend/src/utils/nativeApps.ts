/**
 * The native apps: which one fits a device, where to download it, and the words that go with it.
 *
 * Headless and free of web-only assumptions (no `navigator`, `window` or storage): callers pass what they know
 * about the device, so the desktop app can reuse it. The URLs name the version-less copies every release carries
 * (.github/scripts/combine-release.py), so they always serve the newest one.
 */

export type NativeAppPlatform = 'windows' | 'linux' | 'android';

export interface DeviceHints {
  userAgent: string;
  /** `navigator.platform`, which still tells an ARM device when the user agent is frozen at x86_64. */
  platform?: string;
}

const RELEASES = 'https://github.com/semaphore-chat/semaphore-chat/releases/latest';

export const NATIVE_APP_RELEASE_PAGE = RELEASES;

const FILES: Record<NativeAppPlatform, string> = {
  windows: 'Semaphore-Chat-Windows.exe',
  linux: 'Semaphore-Chat-Linux.AppImage',
  android: 'Semaphore-Chat-Android.apk',
};

/**
 * The native app for this device, or null (iPhone, iPad, Mac, ChromeOS, anything else).
 *
 * The APK needs arm64 and Android 8. Browsers often hide the CPU, so Android gets it unless the device is known to be
 * x86 or 32-bit ARM (`armv7l`; a 64-bit phone's Chrome says `armv81` or `armv8l`), or to run an Android below 8.
 * Linux gets the x86_64 AppImage only when both the user agent and the platform agree it is not ARM. Windows always
 * gets the x64 installer (Windows 11 on ARM runs it by emulation). An Android tablet asking for desktop sites looks
 * like Linux on ARM and gets nothing.
 */
export function detectNativeAppPlatform({ userAgent, platform = '' }: DeviceHints): NativeAppPlatform | null {
  if (/iPhone|iPad|iPod|Windows Phone|CrOS/.test(userAgent)) return null;
  if (/Android/.test(userAgent)) {
    const version = /Android (\d+)/.exec(userAgent)?.[1];
    if (version !== undefined && Number(version) < 8) return null;
    return /\b(x86|x86_64|i[3-6]86|amd64|armv7l)\b/i.test(`${userAgent} ${platform}`) ? null : 'android';
  }
  if (/Windows NT/.test(userAgent)) return 'windows';
  if (/X11;[^)]*Linux x86_64/.test(userAgent) && !/arm|aarch64/i.test(platform)) return 'linux';
  return null;
}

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
