/**
 * Moving to the native desktop app: whether it can run on this install, where its file is, and whether
 * the person is using it already. No Electron imports, so it can be unit-tested; main.ts passes in what
 * it knows about the machine.
 *
 * The download addresses are fixed here, so the page can ask for "the download" but never name one.
 * They must match src/utils/nativeApps.ts (a test compares them; a file here must not import from `src/`).
 */
import * as path from 'path';

/** Where the notice is on. Windows waits until the installer has been tried on a real PC. */
export const NATIVE_MOVE_PLATFORMS = { linux: true, windows: false };

export type NativePackage = 'appimage' | 'deb' | 'rpm' | 'windows';

const DOWNLOADS = 'https://github.com/semaphore-chat/semaphore-chat/releases/latest/download';

export const NATIVE_DOWNLOAD_URLS: Readonly<Record<NativePackage, string>> = {
  appimage: `${DOWNLOADS}/Semaphore-Chat-Linux.AppImage`,
  deb: `${DOWNLOADS}/Semaphore-Chat-Linux.deb`,
  rpm: `${DOWNLOADS}/Semaphore-Chat-Linux.rpm`,
  windows: `${DOWNLOADS}/Semaphore-Chat-Windows.exe`,
};

/** The native app does not start on an older glibc. */
const MIN_GLIBC = [2, 35] as const;
/** How recently the native app must have signed in for this person to count as using it. */
export const MOVED_WINDOW_MS = 30 * 24 * 60 * 60 * 1000;

export interface Machine {
  platform: string;
  arch: string;
  env: Readonly<Record<string, string | undefined>>;
  /** `process.resourcesPath`: electron-builder writes `package-type` here for .deb and .rpm. */
  resourcesPath: string;
  homeDir: string;
  /** `process.report`'s glibcVersionRuntime; undefined on musl and elsewhere. */
  glibcVersion: string | undefined;
  /** Throws when the file can't be read. */
  readFile(file: string): string;
  /** Null when there is no such file. */
  mtimeMs(file: string): number | null;
}

function glibcIsNewEnough(version: string | undefined): boolean {
  const match = /^(\d+)\.(\d+)/.exec(version ?? '');
  if (!match) return false;
  const [major, minor] = [Number(match[1]), Number(match[2])];
  return major > MIN_GLIBC[0] || (major === MIN_GLIBC[0] && minor >= MIN_GLIBC[1]);
}

/** How this copy was installed, or null where the native app is not offered. */
export function detectNativePackage(
  machine: Machine,
  enabled: { linux: boolean; windows: boolean } = NATIVE_MOVE_PLATFORMS,
): NativePackage | null {
  if (machine.arch !== 'x64') return null;
  if (machine.platform === 'win32') return enabled.windows ? 'windows' : null;
  if (machine.platform !== 'linux' || !enabled.linux || !glibcIsNewEnough(machine.glibcVersion)) return null;
  if (machine.env.APPIMAGE) return 'appimage';
  try {
    const type = machine.readFile(path.join(machine.resourcesPath, 'package-type')).trim();
    return type === 'deb' || type === 'rpm' ? type : null;
  } catch {
    return null;
  }
}

/** The file the native app rewrites at each signed-in start (native/crates/semaphore-app/src/services.rs). */
export function nativeLastServerFile(machine: Machine): string | null {
  if (machine.platform === 'win32') {
    const appData = machine.env.APPDATA;
    return appData ? path.join(appData, 'semaphorechat', 'semaphore', 'data', 'last-server') : null;
  }
  const xdg = machine.env.XDG_DATA_HOME;
  // A relative XDG_DATA_HOME is ignored, as the native app does.
  const data = xdg && path.isAbsolute(xdg) ? xdg : path.join(machine.homeDir, '.local', 'share');
  return path.join(data, 'semaphore', 'last-server');
}

export interface NativeMoveStatus {
  package: NativePackage | null;
  /** The native app signed in within MOVED_WINDOW_MS. */
  moved: boolean;
}

export function nativeMoveStatus(
  machine: Machine,
  now: number,
  enabled: { linux: boolean; windows: boolean } = NATIVE_MOVE_PLATFORMS,
): NativeMoveStatus {
  const pkg = detectNativePackage(machine, enabled);
  if (!pkg) return { package: null, moved: false };
  const file = nativeLastServerFile(machine);
  const changed = file ? machine.mtimeMs(file) : null;
  // The file alone means nothing: the native uninstaller leaves it behind.
  return { package: pkg, moved: changed !== null && now - changed <= MOVED_WINDOW_MS };
}

/**
 * Whether to register `semaphore://` links at this start: not while the person uses the native app and
 * another app holds them.
 */
export function shouldClaimLinks(links: { moved: boolean; isDefault: boolean; handler: string }): boolean {
  return !links.moved || links.isDefault || links.handler === '';
}
