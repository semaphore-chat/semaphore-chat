/**
 * Moving to the native desktop app: whether it can run on this install, where its file is, and whether
 * the person is using it already. No Electron imports, so it can be unit-tested; main.ts passes in what
 * it knows about the machine.
 *
 * The download addresses are fixed here, so the page can ask for "the download" but never name one.
 * They must match src/utils/nativeApps.ts (a test compares them; a file here must not import from `src/`).
 */
import * as path from 'path';

/** Where the notice is on. */
export const NATIVE_MOVE_PLATFORMS = { linux: true, windows: true };

/** What electron-builder's NSIS installer writes beside the app, named after productName. */
const WINDOWS_UNINSTALLER = 'Uninstall Semaphore Chat.exe';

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
  /**
   * Windows: this app's own uninstaller. Both apps are listed as "Semaphore Chat" in Settings > Apps,
   * so the steps name the file.
   */
  uninstaller?: string;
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
  const status = { package: pkg, moved: changed !== null && now - changed <= MOVED_WINDOW_MS };
  if (pkg !== 'windows') return status;
  // `resources` sits in the install folder.
  return { ...status, uninstaller: path.join(path.dirname(machine.resourcesPath), WINDOWS_UNINSTALLER) };
}

/** The native app's desktop entry (APP_ID in native/crates/semaphore-platform-desktop/src/links.rs). */
const NATIVE_DESKTOP_ID = 'app.semaphorechat.semaphore.desktop';

/** An absolute XDG variable, else its default under the home folder. */
function xdgHome(machine: Machine, variable: string, fallback: string): string {
  const value = machine.env[variable];
  return value && path.isAbsolute(value) ? value : path.join(machine.homeDir, fallback);
}

function readText(machine: Machine, file: string): string | null {
  try {
    return machine.readFile(file);
  } catch {
    return null;
  }
}

/** The values of `key` in one group of a desktop-style file; the first one, or null. */
function groupValue(text: string, group: string, key: string): string | null {
  let inGroup = false;
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (line.startsWith('[')) {
      inGroup = line === `[${group}]`;
      continue;
    }
    const equals = line.indexOf('=');
    if (inGroup && equals > 0 && line.slice(0, equals).trim() === key) return line.slice(equals + 1).trim();
  }
  return null;
}

/** The program of an `Exec` value, quoted or not; null when it can't be told. */
function execProgram(exec: string): string | null {
  // The value's own string escapes come off first, then those inside the quotes.
  const value = exec.replace(/\\([sntr\\])/g, (_, c: string) => ({ s: ' ', n: '\n', t: '\t', r: '\r' })[c] ?? '\\');
  const quoted = /^"((?:[^"\\]|\\.)*)"(?:\s|$)/.exec(value);
  if (value.startsWith('"') && !quoted) return null;
  const program = quoted ? quoted[1].replace(/\\(.)/g, '$1') : value.split(/\s/)[0];
  return program.replace(/%%/g, '%') || null;
}

function programExists(machine: Machine, program: string): boolean {
  if (path.isAbsolute(program)) return machine.mtimeMs(program) !== null;
  if (program.includes('/')) return false;
  return (machine.env.PATH ?? '')
    .split(':')
    .some((dir) => path.isAbsolute(dir) && machine.mtimeMs(path.join(dir, program)) !== null);
}

/**
 * What the user's `mimeapps.list` says about the native app and `semaphore://`: null when it doesn't name the
 * native app, `working` when it does and that entry starts a program that is there, `broken` otherwise.
 * Read directly: xdg-utils skips an entry with a quoted `Exec`, as the native AppImage writes it, and would
 * call this app the default.
 */
export function nativeLinkEntry(machine: Machine): 'working' | 'broken' | null {
  const list = readText(machine, path.join(xdgHome(machine, 'XDG_CONFIG_HOME', '.config'), 'mimeapps.list'));
  const named = list === null ? null : groupValue(list, 'Default Applications', 'x-scheme-handler/semaphore');
  if (named?.split(';')[0].trim() !== NATIVE_DESKTOP_ID) return null;
  const dataDirs = [
    xdgHome(machine, 'XDG_DATA_HOME', path.join('.local', 'share')),
    ...(machine.env.XDG_DATA_DIRS || '/usr/local/share:/usr/share').split(':').filter((dir) => path.isAbsolute(dir)),
  ];
  for (const dir of dataDirs) {
    const entry = readText(machine, path.join(dir, 'applications', NATIVE_DESKTOP_ID));
    if (entry === null) continue;
    const exec = groupValue(entry, 'Desktop Entry', 'Exec');
    const program = exec === null ? null : execProgram(exec);
    return program !== null && programExists(machine, program) ? 'working' : 'broken';
  }
  return 'broken';
}

/**
 * Whether to register `semaphore://` links at this start: not while the person uses the native app and it, or
 * another app, holds them. `lookup` asks the system and is only called when that decides.
 */
export function shouldClaimLinks(
  machine: Machine,
  moved: boolean,
  lookup: () => { isDefault: boolean; handler: string },
): boolean {
  if (!moved) return true;
  const native = nativeLinkEntry(machine);
  if (native) return native === 'broken';
  const { isDefault, handler } = lookup();
  return isDefault || handler === '';
}

/** `process.report`, as far as it is used here. */
export interface DiagnosticReport {
  excludeNetwork?: boolean;
  getReport(): unknown;
}

/**
 * The running glibc's version, read once: the report is built synchronously, and without network data it does
 * no address lookups.
 */
export function createGlibcReader(report: DiagnosticReport | undefined): () => string | undefined {
  let read: { version: string | undefined } | null = null;
  return () => {
    if (!read) {
      if (report) report.excludeNetwork = true;
      const header = (report?.getReport() as { header?: { glibcVersionRuntime?: string } } | undefined)?.header;
      read = { version: header?.glibcVersionRuntime };
    }
    return read.version;
  };
}
