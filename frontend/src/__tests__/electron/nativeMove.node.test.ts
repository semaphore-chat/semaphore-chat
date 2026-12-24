// @vitest-environment node
/** electron/native-move.ts: where the native app can run, where its file is, and whether it is in use. */
import path from 'node:path';
import { describe, it, expect, vi } from 'vitest';
import {
  MOVED_WINDOW_MS,
  createGlibcReader,
  NATIVE_DOWNLOAD_URLS,
  NATIVE_MOVE_PLATFORMS,
  detectNativePackage,
  nativeLastServerFile,
  nativeLinkEntry,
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

  it('is on for Linux and Windows', () => {
    expect(NATIVE_MOVE_PLATFORMS).toEqual({ linux: true, windows: true });
    const windows = machine({ platform: 'win32', env: {}, glibcVersion: undefined });
    expect(detectNativePackage(windows)).toBe('windows');
    expect(detectNativePackage({ ...windows, arch: 'arm64' })).toBeNull();
    expect(detectNativePackage(windows, { linux: true, windows: false })).toBeNull();
    expect(detectNativePackage(machine(), { linux: false, windows: false })).toBeNull();
  });

  it('names the uninstaller beside the app on Windows, and nowhere else', () => {
    const windows = machine({
      platform: 'win32',
      env: {},
      glibcVersion: undefined,
      resourcesPath: '/programs/Semaphore Chat/resources',
    });
    expect(nativeMoveStatus(windows, 0).uninstaller).toBe('/programs/Semaphore Chat/Uninstall Semaphore Chat.exe');
    expect(nativeMoveStatus(machine(), 0)).not.toHaveProperty('uninstaller');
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

const ID = 'app.semaphorechat.semaphore.desktop';
const NAMES_NATIVE = `[Default Applications]\nx-scheme-handler/semaphore=${ID}\n`;
const entry = (exec: string) => `[Desktop Entry]\nType=Application\nExec=${exec}\n`;

/** A machine whose disk is `files` (path to contents). */
function disk(files: Record<string, string>, env: Machine['env'] = {}): Machine {
  return machine({
    env,
    readFile: (file) => {
      if (!(file in files)) throw new Error('ENOENT');
      return files[file];
    },
    mtimeMs: (file) => (file in files ? 0 : null),
  });
}

const LIST = '/home/u/.config/mimeapps.list';
const USER_ENTRY = `/home/u/.local/share/applications/${ID}`;
const SYSTEM_ENTRY = `/usr/share/applications/${ID}`;
const APP = '/home/u/My Apps/Semaphore.AppImage';
const BIN = '/usr/bin/semaphore-chat-native';

describe('nativeLinkEntry', () => {
  it.each<[string, Record<string, string>, Machine['env']?]>([
    ['the AppImage entry, quoted', { [LIST]: NAMES_NATIVE, [USER_ENTRY]: entry(`"${APP}" -- %u`), [APP]: '' }],
    ['the package entry, unquoted', { [LIST]: NAMES_NATIVE, [SYSTEM_ENTRY]: entry(`${BIN} -- %u`), [BIN]: '' }],
    [
      'escapes in a quoted path',
      { [LIST]: NAMES_NATIVE, [USER_ENTRY]: entry('"/a/\\\\$b 100%%" %u'), ['/a/$b 100%']: '' },
    ],
    [
      'a program on PATH',
      { [LIST]: NAMES_NATIVE, [SYSTEM_ENTRY]: entry('semaphore-chat-native %u'), [BIN]: '' },
      { PATH: '/bin:/usr/bin' },
    ],
    [
      'XDG folders',
      { ['/cfg/mimeapps.list']: NAMES_NATIVE, [`/data/applications/${ID}`]: entry(BIN), [BIN]: '' },
      { XDG_CONFIG_HOME: '/cfg', XDG_DATA_HOME: '/data' },
    ],
  ])('working: %s', (_name, files, env) => {
    expect(nativeLinkEntry(disk(files, env))).toBe('working');
  });

  it.each<[string, Record<string, string>]>([
    ['the AppImage was deleted', { [LIST]: NAMES_NATIVE, [USER_ENTRY]: entry(`"${APP}" -- %u`) }],
    ['no entry file', { [LIST]: NAMES_NATIVE }],
    ['no Exec', { [LIST]: NAMES_NATIVE, [USER_ENTRY]: '[Desktop Entry]\n' }],
    ['an unclosed quote', { [LIST]: NAMES_NATIVE, [USER_ENTRY]: entry(`"${APP}`), [APP]: '' }],
    ['a relative path', { [LIST]: NAMES_NATIVE, [USER_ENTRY]: entry('./app'), ['./app']: '' }],
  ])('broken: %s', (_name, files) => {
    expect(nativeLinkEntry(disk(files))).toBe('broken');
  });

  it.each<[string, Record<string, string>]>([
    ['no mimeapps.list', { [USER_ENTRY]: entry(BIN), [BIN]: '' }],
    ['another default', { [LIST]: '[Default Applications]\nx-scheme-handler/semaphore=semaphore-chat.desktop\n' }],
    ['only an added association', { [LIST]: `[Added Associations]\nx-scheme-handler/semaphore=${ID};\n` }],
    ['garbage', { [LIST]: '\u0000\u0001 = [' }],
  ])('not named: %s', (_name, files) => {
    expect(nativeLinkEntry(disk(files))).toBeNull();
  });
});

describe('shouldClaimLinks', () => {
  const working = { [LIST]: NAMES_NATIVE, [USER_ENTRY]: entry(`"${APP}" -- %u`), [APP]: '' };
  const claims = (files: Record<string, string>, moved: boolean, isDefault: boolean, handler: string) =>
    shouldClaimLinks(disk(files), moved, () => ({ isDefault, handler }));

  it('claims, without looking anything up, until the person has moved', () => {
    const lookup = vi.fn(() => ({ isDefault: false, handler: 'semaphore.desktop' }));
    expect(shouldClaimLinks(disk(working), false, lookup)).toBe(true);
    expect(lookup).not.toHaveBeenCalled();
  });

  it('leaves a working native default alone, even when xdg-mime calls this app the default', () => {
    expect(claims(working, true, true, 'semaphore-chat.desktop')).toBe(false);
  });

  it('takes the links back when the native program is gone', () => {
    expect(claims({ [LIST]: NAMES_NATIVE, [USER_ENTRY]: entry(`"${APP}"`) }, true, false, ID)).toBe(true);
  });

  it.each([
    [false, 'semaphore.desktop', false],
    [true, 'semaphore-chat.desktop', true],
    [false, '', true],
  ])('with no native default: isDefault %s, handler %s -> %s', (isDefault, handler, expected) => {
    expect(claims({}, true, isDefault, handler)).toBe(expected);
  });
});

describe('createGlibcReader', () => {
  it('reads the report once, without network data', () => {
    const report = {
      excludeNetwork: false,
      getReport: vi.fn(function (this: void) {
        expect(report.excludeNetwork).toBe(true);
        return { header: { glibcVersionRuntime: '2.39' } };
      }),
    };
    const read = createGlibcReader(report);
    expect([read(), read()]).toEqual(['2.39', '2.39']);
    expect(report.getReport).toHaveBeenCalledTimes(1);
  });

  it('is undefined without a report', () => {
    expect(createGlibcReader(undefined)()).toBeUndefined();
  });
});
