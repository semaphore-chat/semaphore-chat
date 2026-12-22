/** utils/nativeApps.ts: which native app fits a device, from real user agent strings, and where it is downloaded. */
import { describe, it, expect } from 'vitest';
import { detectNativeAppPlatform, nativeAppDownload, type NativeAppPlatform } from '../../utils/nativeApps';

const WEBKIT = 'AppleWebKit/537.36 (KHTML, like Gecko)';

const CASES: [string, NativeAppPlatform | null, string, string?][] = [
  ['Chrome on Windows', 'windows', `Mozilla/5.0 (Windows NT 10.0; Win64; x64) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'Win32'],
  ['Firefox on Windows', 'windows', 'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:143.0) Gecko/20100101 Firefox/143.0', 'Win32'],
  ['Windows on ARM (Edge, frozen x64)', 'windows', `Mozilla/5.0 (Windows NT 10.0; Win64; x64) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0`, 'Win32'],
  ['Windows on ARM (Firefox)', 'windows', 'Mozilla/5.0 (Windows NT 10.0; Win64; aarch64; rv:143.0) Gecko/20100101 Firefox/143.0', 'Win32'],
  ['Chrome on Linux', 'linux', `Mozilla/5.0 (X11; Linux x86_64) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'Linux x86_64'],
  ['Firefox on Ubuntu', 'linux', 'Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:143.0) Gecko/20100101 Firefox/143.0', 'Linux x86_64'],
  ['Linux aarch64 (Firefox)', null, 'Mozilla/5.0 (X11; Linux aarch64; rv:143.0) Gecko/20100101 Firefox/143.0', 'Linux aarch64'],
  ['Linux ARM behind a frozen x86_64 agent', null, `Mozilla/5.0 (X11; Linux x86_64) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'Linux aarch64'],
  ['Android tablet asking for desktop sites', null, `Mozilla/5.0 (X11; Linux x86_64) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'Linux armv81'],
  ['Android phone (reduced agent)', 'android', `Mozilla/5.0 (Linux; Android 10; K) ${WEBKIT} Chrome/140.0.0.0 Mobile Safari/537.36`, 'Linux armv81'],
  ['Android tablet', 'android', `Mozilla/5.0 (Linux; Android 14; SM-X710) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'Linux aarch64'],
  ['Firefox on Android', 'android', 'Mozilla/5.0 (Android 15; Mobile; rv:143.0) Gecko/143.0 Firefox/143.0', ''],
  ['32-bit ARM Android', null, `Mozilla/5.0 (Linux; Android 10; K) ${WEBKIT} Chrome/140.0.0.0 Mobile Safari/537.36`, 'Linux armv7l'],
  ['64-bit ARM Android (armv8l)', 'android', `Mozilla/5.0 (Linux; Android 10; K) ${WEBKIT} Chrome/140.0.0.0 Mobile Safari/537.36`, 'Linux armv8l'],
  ['Android 7', null, `Mozilla/5.0 (Linux; Android 7.1.1; SM-T550) ${WEBKIT} Chrome/119.0.0.0 Safari/537.36`, 'Linux aarch64'],
  ['Android 8', 'android', `Mozilla/5.0 (Linux; Android 8.0.0; SM-G950F) ${WEBKIT} Chrome/119.0.0.0 Mobile Safari/537.36`, 'Linux aarch64'],
  ['Android on x86_64', null, `Mozilla/5.0 (Linux; Android 14; x86_64) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`],
  ['Android on x86 by platform only', null, `Mozilla/5.0 (Linux; Android 10; K) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'Linux i686'],
  ['ChromeOS', null, `Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'Linux x86_64'],
  ['iPhone', null, 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1', 'iPhone'],
  ['iPad', null, 'Mozilla/5.0 (iPad; CPU OS 12_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/12.1.2 Mobile/15E148 Safari/604.1', 'iPad'],
  ['iPadOS posing as a Mac', null, 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15', 'MacIntel'],
  ['Mac', null, `Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ${WEBKIT} Chrome/140.0.0.0 Safari/537.36`, 'MacIntel'],
  ['something else', null, 'Mozilla/5.0 (PlayStation 5) AppleWebKit/605.1.15'],
];

describe('detectNativeAppPlatform', () => {
  it.each(CASES)('%s -> %s', (_name, expected, userAgent, platform) => {
    expect(detectNativeAppPlatform({ userAgent, platform })).toBe(expected);
  });
});

describe('nativeAppDownload', () => {
  const base = 'https://github.com/semaphore-chat/semaphore-chat/releases/latest';

  it.each([
    ['windows', 'Semaphore-Chat-Windows.exe', 'Get the desktop app'],
    ['linux', 'Semaphore-Chat-Linux.AppImage', 'Get the desktop app'],
    ['android', 'Semaphore-Chat-Android.apk', 'Get the Android app'],
  ] as const)('%s links the version-less copy on the latest release', (platform, file, title) => {
    const download = nativeAppDownload(platform);
    expect(download.url).toBe(`${base}/download/${file}`);
    expect(download.title).toBe(title);
    expect(`${download.title} ${download.text}`).not.toMatch(/beta|preview|alpha/i);
  });

  it('warns about the unsigned installer on Windows only', () => {
    expect(nativeAppDownload('windows').text).toMatch(/warn.*isn't signed/);
    expect(nativeAppDownload('linux').text).not.toMatch(/signed/);
    expect(nativeAppDownload('android').text).not.toMatch(/signed/);
  });

  it('gives Linux the release page for .deb and .rpm', () => {
    expect(nativeAppDownload('linux').otherPackages?.url).toBe(base);
    expect(nativeAppDownload('windows').otherPackages).toBeUndefined();
  });
});
