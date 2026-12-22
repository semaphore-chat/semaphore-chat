/**
 * Which native app fits a device. On its own, apart from the links and texts (nativeApps.ts), because the install
 * offer needs it in the first page load.
 */

export type NativeAppPlatform = 'windows' | 'linux' | 'android';

export interface DeviceHints {
  userAgent: string;
  /** `navigator.platform`, which still tells an ARM device when the user agent is frozen at x86_64. */
  platform?: string;
}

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
