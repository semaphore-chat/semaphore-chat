// @vitest-environment node
/** electron/native-move.ts: where the native app can run, where its file is, and whether it is in use. */
import path from 'node:path';
import { describe, it, expect } from 'vitest';
import {
  MOVED_WINDOW_MS,
  NATIVE_DOWNLOAD_URLS,
  NATIVE_MOVE_PLATFORMS,
  detectNativePackage,
  nativeLastServerFile,
  nativeMoveStatus,
  shouldClaimLinks,
  type Machine,
  type NativePackage,
} from '../../../electron/native-move';
import { nativeMovePackage } from '../../utils/nativeApps';

const NOW = Date.UTC(2026, 11, 22);
const BOTH = { linux: true, windows: true };

function machine(over: Partial<Machine> & { packageType?: string; mtime?: number | null } = {}): Machine {
  const { packageType, mtime = null, ...rest } = over;
  return {
    platform: 'linux',
    arch: 'x64',
    env: { APPIMAGE: '/opt/x.AppImage' },
    resourcesPath: '/opt/app/resources',
    homeDir: '/home/u',
    glibcVersion: '2.39',
    readFile: (file) => {
      expect(file).toBe(path.join('/opt/app/resources', 'package-type'));
      if (packageType === undefined) throw new Error('ENOENT');
      return packageType;
    },
    mtimeMs: () => mtime,
    ...rest,
  };
}

describe('detectNativePackage', () => {
  it.each([
    ['appimage', {}],
    ['deb', { env: {}, packageType: 'deb\n' }],
    ['rpm', { env: {}, packageType: 'rpm' }],
  ])('%s', (expected, over) => {
    expect(detectNativePackage(machine(over))).toBe(expected);
  });

  it.each([
    ['another package type', { env: {}, packageType: 'pacman' }],
    ['no package-type and no AppImage', { env: {} }],
    ['ARM', { arch: 'arm64' }],
    ['glibc 2.34', { glibcVersion: '2.34' }],
    ['glibc 2.31', { glibcVersion: '2.31' }],
    ['no glibc (musl)', { glibcVersion: undefined }],
    ['macOS', { platform: 'darwin' }],
  ])('nothing on %s', (_name, over) => {
    expect(detectNativePackage(machine(over), BOTH)).toBeNull();
  });

  it.each(['2.35', '2.36', '3.0'])('glibc %s is new enough', (glibcVersion) => {
    expect(detectNativePackage(machine({ glibcVersion }))).toBe('appimage');
  });

  it('is on for Linux and off for Windows', () => {
    expect(NATIVE_MOVE_PLATFORMS).toEqual({ linux: true, windows: false });
    expect(detectNativePackage(machine({ platform: 'win32', env: {}, glibcVersion: undefined }))).toBeNull();
    expect(detectNativePackage(machine({ platform: 'win32', env: {}, glibcVersion: undefined }), BOTH)).toBe('windows');
    expect(detectNativePackage(machine(), { linux: false, windows: false })).toBeNull();
  });
});

describe('the download addresses', () => {
  it.each(Object.keys(NATIVE_DOWNLOAD_URLS) as NativePackage[])(
    '%s is an https file of our releases, the same as the web app names',
    (pkg) => {
      expect(NATIVE_DOWNLOAD_URLS[pkg]).toMatch(
        /^https:\/\/github\.com\/semaphore-chat\/semaphore-chat\/releases\/latest\/download\/[\w.-]+$/,
      );
      expect(nativeMovePackage(pkg).url).toBe(NATIVE_DOWNLOAD_URLS[pkg]);
    },
  );
});

describe('nativeLastServerFile', () => {
  it('is in the native data folder', () => {
    expect(nativeLastServerFile(machine())).toBe(path.join('/home/u/.local/share/semaphore/last-server'));
    expect(nativeLastServerFile(machine({ env: { XDG_DATA_HOME: '/data' } }))).toBe(
      path.join('/data/semaphore/last-server'),
    );
    expect(nativeLastServerFile(machine({ env: { XDG_DATA_HOME: 'relative' } }))).toBe(
      path.join('/home/u/.local/share/semaphore/last-server'),
    );
  });

  it('is under APPDATA on Windows', () => {
    expect(nativeLastServerFile(machine({ platform: 'win32', env: { APPDATA: '/roaming' } }))).toBe(
      path.join('/roaming/semaphorechat/semaphore/data/last-server'),
    );
    expect(nativeLastServerFile(machine({ platform: 'win32', env: {} }))).toBeNull();
  });
});

describe('nativeMoveStatus', () => {
  it('has not moved without the file', () => {
    expect(nativeMoveStatus(machine(), NOW)).toEqual({ package: 'appimage', moved: false });
  });

  it('has moved when the native app signed in within 30 days', () => {
    expect(nativeMoveStatus(machine({ mtime: NOW - MOVED_WINDOW_MS }), NOW).moved).toBe(true);
  });

  it('is back when the file is old, as after removing the native app', () => {
    expect(nativeMoveStatus(machine({ mtime: NOW - MOVED_WINDOW_MS - 1 }), NOW).moved).toBe(false);
  });

  it('says nothing where the native app is not offered', () => {
    expect(nativeMoveStatus(machine({ glibcVersion: '2.31', mtime: NOW }), NOW)).toEqual({
      package: null,
      moved: false,
    });
  });
});

describe('shouldClaimLinks', () => {
  it.each([
    [{ moved: false, isDefault: false, handler: 'semaphore.desktop' }, true],
    [{ moved: true, isDefault: false, handler: 'semaphore.desktop' }, false],
    [{ moved: true, isDefault: true, handler: 'semaphore-chat.desktop' }, true],
    [{ moved: true, isDefault: false, handler: '' }, true],
  ])('%o -> %s', (links, expected) => {
    expect(shouldClaimLinks(links)).toBe(expected);
  });
});
