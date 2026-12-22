/**
 * Smoke checks for the packaged Electron app, driven by Playwright's Electron
 * driver. Runs inside the electron-smoke container (see run.sh / README.md):
 * the app is mounted at /app, results go to /out, SERVER_URL is the backend.
 *
 * Node runs this file directly (type stripping), so: no TS-only runtime
 * syntax (enums, parameter properties, namespaces).
 */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer, type IncomingHttpHeaders } from 'node:http';
import type { AddressInfo } from 'node:net';
import { networkInterfaces } from 'node:os';
import { appendFileSync, cpSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, normalize } from 'node:path';
import { _electron as electron, chromium } from 'playwright-core';
import type { ElectronApplication, Page } from 'playwright-core';

const APP = process.env.SMOKE_APP ?? '/app/semaphore-chat';
const OUT = process.env.SMOKE_OUT ?? '/out';
const SERVER_URL = process.env.SERVER_URL ?? 'http://localhost:3000';
const KEYRING = process.env.SMOKE_KEYRING !== 'false';
const DESKTOP = KEYRING ? (process.env.SMOKE_DESKTOP ?? 'GNOME') : undefined;
// The seeded e2e user (backend/prisma/seed-e2e.ts).
const USER = { username: 'testuser', password: 'Test123!@#' };
// The web build (frontend/dist), for the browser half of "Sign in with browser"
const WEB_DIST = process.env.SMOKE_WEB_DIST ?? '/web';
// The instance as the browser sees it: an https origin Playwright serves
// (the web build, and /api + /socket.io proxied to SERVER_URL), so the
// hand-back is a real https -> http://127.0.0.1 top-level navigation
const WEB_ORIGIN = 'https://semaphore.smoke.test';

// --no-sandbox: Chromium's sandbox needs the SUID chrome-sandbox helper or
// unprivileged user namespaces, neither of which the container has (the same
// reason CI's smoke steps pass it). --use-fake-device-for-media-stream gives
// the voice check a microphone/camera. NOT --use-fake-ui-for-media-stream:
// that auto-grants getDisplayMedia inside Chromium and so bypasses main.ts's
// permission and display-media handlers, which are what this checks.
const LAUNCH_ARGS = ['--no-sandbox', '--use-fake-device-for-media-stream'];

interface Check {
  name: string;
  ok: boolean;
  detail?: string;
}
const checks: Check[] = [];
const results: Record<string, unknown> = { keyring: KEYRING, desktop: DESKTOP, checks };

mkdirSync(OUT, { recursive: true });

function record(name: string, ok: boolean, detail?: string) {
  checks.push({ name, ok, ...(detail ? { detail } : {}) });
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` - ${detail}` : ''}`);
}

/** Run one check; a thrown error fails it (with the message) without aborting the run. */
async function check(name: string, fn: () => Promise<string | void>): Promise<boolean> {
  try {
    const detail = await fn();
    record(name, true, detail || undefined);
    return true;
  } catch (err) {
    record(name, false, err instanceof Error ? err.message.split('\n')[0] : String(err));
    return false;
  }
}

function assert(cond: unknown, message: string): asserts cond {
  if (!cond) throw new Error(message);
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------ logs

const mainLog: string[] = [];
const rendererErrors: string[] = [];

async function launch(
  label: string,
  { exe = APP, args = [] as string[] } = {},
): Promise<{ app: ElectronApplication; win: Page }> {
  const logFile = `${OUT}/main-${label}.log`;
  const consoleFile = `${OUT}/renderer-${label}.log`;
  const app = await electron.launch({
    executablePath: exe,
    args: [...LAUNCH_ARGS, ...args],
    env: { ...process.env } as Record<string, string>,
    timeout: 60_000,
  });
  const onData = (stream: string) => (data: Buffer) => {
    const text = data.toString();
    appendFileSync(logFile, text);
    for (const line of text.split('\n')) if (line.trim()) mainLog.push(`[${label}:${stream}] ${line}`);
  };
  app.process().stdout?.on('data', onData('out'));
  app.process().stderr?.on('data', onData('err'));
  const win = await app.firstWindow();
  win.on('console', (msg) => {
    appendFileSync(consoleFile, `[${msg.type()}] ${msg.text()}\n`);
    if (msg.type() === 'error') rendererErrors.push(`[${label}] ${msg.text()}`);
  });
  win.on('pageerror', (err) => {
    appendFileSync(consoleFile, `[pageerror] ${err.message}\n`);
    rendererErrors.push(`[${label}] pageerror: ${err.message}`);
  });
  await win.waitForLoadState('domcontentloaded');
  return { app, win };
}

async function shot(win: Page, name: string) {
  await win.screenshot({ path: `${OUT}/${name}.png` }).catch(() => {});
}

// ------------------------------------------------------------------ API

interface Channel { id: string; name: string; type: string }
async function api<T>(path: string, init: RequestInit & { token?: string } = {}): Promise<T> {
  const res = await fetch(`${SERVER_URL}/api${path}`, {
    ...init,
    headers: {
      'Content-Type': 'application/json',
      ...(init.token ? { Authorization: `Bearer ${init.token}` } : {}),
    },
  });
  if (!res.ok) throw new Error(`${init.method ?? 'GET'} ${path}: ${res.status} ${await res.text()}`);
  return (await res.json()) as T;
}

// ------------------------------------------------------------------ run

async function main() {
  const { accessToken } = await api<{ accessToken: string }>('/auth/login', {
    method: 'POST',
    body: JSON.stringify(USER),
  });
  const communities = await api<{ id: string; name: string }[]>('/community/mine', { token: accessToken });
  const community = communities.find((c) => c.name === 'Test Community');
  assert(community, 'seeded "Test Community" not found');
  const channels = await api<Channel[]>(`/channels/community/${community.id}`, { token: accessToken });
  const byName = (n: string) => {
    const c = channels.find((ch) => ch.name === n);
    assert(c, `seeded channel ${n} not found`);
    return c;
  };
  const general = byName('general');
  const random = byName('random');
  const voice = byName('voice-chat');

  // ---------------------------------------------------------- first launch
  let { app, win } = await launch('first');

  const versions = await app.evaluate(() => ({
    electron: process.versions.electron,
    chrome: process.versions.chrome,
    node: process.versions.node,
    v8: process.versions.v8,
  }));
  results.versions = versions;
  console.log('versions', versions);

  await check('main window loads index.html from the app bundle', async () => {
    const url = win.url();
    assert(url.startsWith('file://') && url.includes('/dist/index.html'), `unexpected URL ${url}`);
    await win.waitForSelector('#root > *', { state: 'attached', timeout: 20_000 });
    return url.replace(/^.*\/resources\//, 'resources/');
  });

  await check('preload bridge exposed (isElectron), no Node globals in the renderer', async () => {
    const r = await win.evaluate(() => {
      const w = window as unknown as Record<string, unknown> & { electronAPI?: Record<string, unknown> };
      return {
        isElectron: w.electronAPI?.isElectron,
        platform: w.electronAPI?.platform,
        bridgeKeys: w.electronAPI ? Object.keys(w.electronAPI).length : 0,
        require: typeof w.require,
        process: typeof w.process,
        module: typeof w.module,
      };
    });
    assert(r.isElectron === true, `electronAPI.isElectron = ${String(r.isElectron)}`);
    assert(r.require === 'undefined' && r.process === 'undefined' && r.module === 'undefined',
      `Node globals leaked: require=${r.require} process=${r.process} module=${r.module}`);
    return `platform=${String(r.platform)}, ${r.bridgeKeys} bridge members`;
  });

  await check('webPreferences: contextIsolation, sandbox on, nodeIntegration off', async () => {
    const prefs = await app.evaluate(({ BrowserWindow }) => {
      // Undocumented (and untyped) but long-standing: the preferences the
      // renderer was actually created with.
      const wc = BrowserWindow.getAllWindows()[0].webContents as unknown as {
        getLastWebPreferences(): { contextIsolation?: boolean; sandbox?: boolean; nodeIntegration?: boolean } | null;
      };
      const p = wc.getLastWebPreferences();
      return p ? { contextIsolation: p.contextIsolation, sandbox: p.sandbox, nodeIntegration: p.nodeIntegration } : null;
    });
    assert(prefs, 'no web preferences');
    assert(prefs.contextIsolation === true && prefs.sandbox === true && prefs.nodeIntegration === false,
      JSON.stringify(prefs));
    return JSON.stringify(prefs);
  });

  await check('native app notice: nothing for an unpacked build (no package kind)', async () => {
    const status = await win.evaluate(() =>
      (window as unknown as { electronAPI: { getNativeMove(): Promise<unknown> } }).electronAPI.getNativeMove());
    assert(JSON.stringify(status) === '{"package":null,"moved":false}', JSON.stringify(status));
  });

  // ---------------------------------------------------------- wizard + login
  await check('connection wizard: add the server', async () => {
    await win.getByRole('button', { name: /get started|next/i }).first().click({ timeout: 20_000 });
    await win.getByLabel('Server URL').fill(SERVER_URL);
    await win.getByRole('button', { name: /next|connect/i }).last().click();
    // With browser sign-in available the last step offers it next to the password
    await win.getByRole('button', { name: /finish|continue|done|sign in with password/i }).click({ timeout: 20_000 });
    await shot(win, '01-after-wizard');
  });

  // The one-time "secure storage unavailable" toast (SecureStorageWarning)
  // appears right after sign-in when safeStorage can't encrypt: watch for it
  // from before the login on, it hides itself after a few seconds.
  let secureStorageWarning: Promise<boolean> = Promise.resolve(false);
  await check('login through the UI', async () => {
    await win.getByLabel('Username').fill(USER.username, { timeout: 20_000 });
    secureStorageWarning = win.getByText(/secure credential storage is unavailable/i).first()
      .waitFor({ timeout: 20_000 }).then(() => true, () => false);
    await win.getByLabel('Password').fill(USER.password);
    const loginRequest = win.waitForRequest(
      (r) => r.method() === 'POST' && r.url().endsWith('/api/auth/login'),
      { timeout: 20_000 },
    );
    await win.locator('button[type="submit"]').click();
    await win.waitForFunction(() => !location.hash.includes('/login'), undefined, { timeout: 20_000 });
    await shot(win, '02-after-login');
    const headers = await (await loginRequest).allHeaders();
    assert(headers['x-client-type'] === 'electron', `X-Client-Type = ${headers['x-client-type']}`);
    return win.url().replace(/^.*#/, '#');
  });

  // What a server's body-delivery check sees from the packaged app, on the
  // wire (isBrowserPageRequest in backend/src/auth/client-type.util.ts): it
  // must not read as a web page. On 127.0.0.1, which like HTTPS gets fetch
  // metadata, and on this container's address, which like plain HTTP doesn't.
  await check('requests from the app do not read as a web page', async () => {
    const seen = new Map<string, IncomingHttpHeaders>();
    const server = createServer((req, res) => {
      res.setHeader('Access-Control-Allow-Origin', req.headers.origin ?? '*');
      res.setHeader('Access-Control-Allow-Headers', 'x-client-type,content-type');
      if (req.method === 'POST') seen.set(req.headers.host ?? '', req.headers);
      res.end('{}');
    }).listen(0, '0.0.0.0');
    await once(server, 'listening');
    const { port } = server.address() as AddressInfo;
    const lan = Object.values(networkInterfaces()).flat()
      .find((address) => address?.family === 'IPv4' && !address.internal)?.address;
    const hosts = ['127.0.0.1', ...(lan ? [lan] : [])].map((host) => `${host}:${port}`);
    const report: string[] = [];
    for (const host of hosts) {
      await win.evaluate(async (url) => {
        await fetch(url, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-Client-Type': 'electron' },
          body: '{}',
        });
      }, `http://${host}/probe`);
      const headers = seen.get(host);
      assert(headers, `no request reached ${host}`);
      const { origin } = headers;
      const site = headers['sec-fetch-site'];
      assert(!/^https?:/i.test(origin ?? ''), `Origin = ${origin}`);
      assert(site !== 'same-origin' && site !== 'same-site', `Sec-Fetch-Site = ${site}`);
      report.push(`${host === hosts[0] ? 'loopback' : 'plain HTTP'}: Origin ${origin}, Sec-Fetch-Site ${site}`);
    }
    server.close();
    server.closeAllConnections();
    return report.join('; ');
  });

  await check('community + text channel render', async () => {
    await win.evaluate(([c, ch]) => { location.hash = `#/community/${c}/channel/${ch}`; }, [community.id, general.id]);
    await win.getByPlaceholder(/message/i).first().waitFor({ timeout: 20_000 });
    await win.getByText('general').first().waitFor();
    await shot(win, '03-channel');
  });

  const text = `electron smoke ${versions.electron} ${Date.now()}`;
  await check('send a message (UI) and the server stores it', async () => {
    const input = win.getByPlaceholder(/message/i).first();
    await input.click();
    await input.fill(text);
    await input.press('Enter');
    await win.getByText(text).first().waitFor({ timeout: 15_000 });
    const page = await api<{ messages?: { spans?: { text?: string }[] }[] }>(
      `/messages/channel/${general.id}?limit=20`, { token: accessToken });
    const found = JSON.stringify(page).includes(text);
    assert(found, 'message rendered but not found through the API');
    await shot(win, '04-message-sent');
  });

  // ---------------------------------------------------------- safeStorage
  const storage = await app.evaluate(({ safeStorage }) => ({
    available: safeStorage.isEncryptionAvailable(),
    backend: process.platform === 'linux' ? safeStorage.getSelectedStorageBackend() : 'n/a',
  }));
  results.safeStorage = storage;
  if (KEYRING) {
    // A Secret Service is on the bus: safeStorage must use it, on a desktop
    // Chromium knows (GNOME) and on one it doesn't (Hyprland, #549).
    await check(`safeStorage: keyring used (XDG_CURRENT_DESKTOP=${DESKTOP})`, async () => {
      assert(storage.available, `encryption unavailable (backend ${storage.backend})`);
      return `backend ${storage.backend}`;
    });
  }
  await check(`safeStorage: refresh token persisted (available=${storage.available}, backend ${storage.backend})`, async () => {
    // Let the post-login persist finish.
    await sleep(1000);
    const onDisk = await app.evaluate(({ app: a }) => {
      const fs = process.getBuiltinModule('fs');
      const p = process.getBuiltinModule('path').join(a.getPath('userData'), 'secure-tokens', 'refreshToken');
      return fs.existsSync(p) ? fs.readFileSync(p).length : -1;
    });
    const inLocalStorage = await win.evaluate(() => localStorage.getItem('refreshToken') !== null);
    if (storage.available) {
      assert(onDisk > 0, 'safeStorage available but no secure-tokens/refreshToken file');
      assert(!inLocalStorage, 'refresh token ALSO in localStorage');
      return `${onDisk}-byte encrypted file, not in localStorage`;
    }
    assert(inLocalStorage, 'safeStorage unavailable and no localStorage fallback');
    return 'safeStorage unavailable: fell back to localStorage';
  });

  await check(`SecureStorageWarning ${storage.available ? 'not shown (safeStorage available)' : 'shown (safeStorage unavailable)'}`, async () => {
    const shown = await secureStorageWarning;
    assert(shown === !storage.available, `warning ${shown ? 'shown' : 'not shown'}`);
  });

  // ---------------------------------------------------------- clipboard (Electron 44: async API)
  await check('clipboard: writeClipboard bridge -> main clipboard.writeText', async () => {
    const value = `smoke-clip-${Date.now()}`;
    await win.evaluate((v) => {
      (window as unknown as { electronAPI: { writeClipboard: (t: string) => void } }).electronAPI.writeClipboard(v);
    }, value);
    await sleep(300);
    // `await` works for both the sync (<= 43) and async (44+) readText.
    const read = await app.evaluate(async ({ clipboard }) => await clipboard.readText());
    assert(read === value, `clipboard has ${JSON.stringify(read)}`);
  });

  // ---------------------------------------------------------- desktopCapturer
  await check('desktopCapturer.getSources via the bridge returns sources with thumbnails', async () => {
    const sources = await win.evaluate(async () => {
      const api = (window as unknown as { electronAPI: { getDesktopSources: (t: string[]) => Promise<{ id: string; name: string; thumbnail: string }[]> } }).electronAPI;
      const s = await api.getDesktopSources(['screen', 'window']);
      return s.map((x) => ({ id: x.id, name: x.name, thumb: x.thumbnail.slice(0, 22), thumbLen: x.thumbnail.length }));
    });
    results.desktopSources = sources;
    assert(sources.length > 0, 'no sources');
    assert(sources.some((s) => s.id.startsWith('screen:')), 'no screen source');
    assert(sources.every((s) => s.thumb.startsWith('data:image/png') && s.thumbLen > 100), 'missing thumbnails');
    return sources.map((s) => `${s.id} "${s.name}"`).join(', ');
  });

  // ---------------------------------------------------------- notifications
  await check('desktop notification via the bridge does not throw', async () => {
    const supported = await app.evaluate(({ Notification }) => Notification.isSupported());
    const before = mainLog.length;
    await win.evaluate(() => {
      (window as unknown as { electronAPI: { showNotification: (o: object) => void } }).electronAPI
        .showNotification({ title: 'Electron smoke', body: 'notification check', tag: 'smoke' });
    });
    await sleep(1000);
    const failed = mainLog.slice(before).find((l) => /Failed to show notification/.test(l));
    assert(!failed, failed ?? '');
    return `Notification.isSupported()=${supported}`;
  });

  // ---------------------------------------------------------- deep link (second instance)
  await check('deep link via second instance (semaphore://community/<id>/channel/<id>)', async () => {
    const url = `semaphore://community/${community.id}/channel/${random.id}`;
    const second = spawn(APP, [...LAUNCH_ARGS, url], { env: process.env, stdio: 'ignore' });
    const code = await new Promise<number | null>((resolve) => {
      const t = setTimeout(() => { second.kill('SIGKILL'); resolve(null); }, 20_000);
      second.on('exit', (c) => { clearTimeout(t); resolve(c); });
    });
    await win.waitForFunction((id) => location.hash.includes(`/channel/${id}`), random.id, { timeout: 10_000 });
    await shot(win, '06-deep-link');
    return `second instance exited ${code}, renderer at ${win.url().replace(/^.*#/, '#')}`;
  });

  // ---------------------------------------------------------- voice + screen share picker
  await check('voice: join a voice channel (LiveKit)', async () => {
    await win.evaluate(([c, ch]) => { location.hash = `#/community/${c}/channel/${ch}`; }, [community.id, voice.id]);
    // Joining is a click on the voice channel in the sidebar.
    await win.getByText('voice-chat', { exact: true }).first().click({ timeout: 15_000 });
    await win.getByLabel('Share screen').first().waitFor({ timeout: 30_000 });
    await shot(win, '07-voice-connected');
  });

  await check('screen share: ScreenSourcePicker opens with desktopCapturer sources', async () => {
    await win.getByLabel('Share screen').first().click();
    const dialog = win.getByRole('dialog', { name: /choose what to share/i });
    await dialog.waitFor({ timeout: 15_000 });
    await dialog.getByText('Entire Screens', { exact: false }).waitFor({ timeout: 15_000 });
    const tiles = await dialog.locator('img').count();
    await shot(win, '09-source-picker');
    assert(tiles > 0, 'picker has no source thumbnails');
    return `${tiles} source tiles`;
  });

  await check('screen share: select a screen -> setDisplayMediaRequestHandler -> publishing', async () => {
    const dialog = win.getByRole('dialog', { name: /choose what to share/i });
    await dialog.locator('img').first().click();
    await dialog.getByRole('button', { name: 'Share', exact: true }).click();
    await win.getByLabel('Stop screen share').first().waitFor({ timeout: 30_000 });
    await shot(win, '10-screen-sharing');
    const handled = mainLog.some((l) => /Callback invoked successfully/.test(l));
    assert(handled, 'main process display-media handler did not grant a source');
    await win.getByLabel('Stop screen share').first().click();
  });

  // ---------------------------------------------------------- screen share denied
  // The deny paths of main's setDisplayMediaRequestHandler. Main's
  // desktopCapturer.getSources is stubbed to return no sources for the
  // duration of a check (restored afterwards), which is how both "the picked
  // source is gone" and "no sources at all" look to the handler.
  const DENY_ERRORS = /TypeError|Video was requested|must be called with null|Uncaught|Unhandled|already been called/;
  const stubNoSources = (on: boolean) => app.evaluate(({ desktopCapturer }, enable) => {
    const dc = desktopCapturer as unknown as { getSources: unknown; __smokeReal?: unknown };
    if (enable) {
      dc.__smokeReal ??= dc.getSources;
      dc.getSources = async () => [];
      return (dc.getSources as () => Promise<unknown[]>)().then((s) => s.length);
    }
    if (dc.__smokeReal) {
      dc.getSources = dc.__smokeReal;
      delete dc.__smokeReal;
    }
    return -1;
  }, on);
  /** Main-process and renderer lines logged since the given marks. */
  const since = (mainMark: number, rendererMark: number) => ({
    main: mainLog.slice(mainMark),
    renderer: rendererErrors.slice(rendererMark),
  });
  const shareIsOff = async () => {
    await win.getByLabel('Share screen').first().waitFor({ timeout: 15_000 });
    assert(!(await win.getByLabel('Stop screen share').count()), 'screen share shows as on');
  };

  await check('screen share: Cancel in the picker leaves sharing off (no request to main)', async () => {
    await win.getByLabel('Share screen').first().waitFor({ timeout: 15_000 });
    const mark = mainLog.length;
    await win.getByLabel('Share screen').first().click();
    const dialog = win.getByRole('dialog', { name: /choose what to share/i });
    await dialog.waitFor({ timeout: 15_000 });
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await dialog.waitFor({ state: 'hidden', timeout: 10_000 });
    await shareIsOff();
    const requested = mainLog.slice(mark).some((l) => /=== Screen Share Request ===/.test(l));
    assert(!requested, 'Cancel still sent a display-media request');
  });

  await check('screen share: picked source gone -> denied cleanly, sharing stays off', async () => {
    await win.getByLabel('Share screen').first().click();
    const dialog = win.getByRole('dialog', { name: /choose what to share/i });
    await dialog.locator('img').first().click({ timeout: 15_000 });
    const mainMark = mainLog.length;
    const rendererMark = rendererErrors.length;
    const left = await stubNoSources(true);
    assert(left === 0, `stub not applied (${left} sources)`);
    try {
      await dialog.getByRole('button', { name: 'Share', exact: true }).click();
      await dialog.waitFor({ state: 'hidden', timeout: 10_000 });
      await sleep(3000);
    } finally {
      await stubNoSources(false);
    }
    await shareIsOff();
    await shot(win, '11-share-denied');
    const { main, renderer } = since(mainMark, rendererMark);
    assert(main.some((l) => /Selected source not found/.test(l)), 'handler did not take the source-not-found path');
    const bad = main.filter((l) => DENY_ERRORS.test(l));
    assert(bad.length === 0, `main: ${bad.slice(0, 2).join(' | ')}`);
    const pageErrors = renderer.filter((l) => l.includes('pageerror'));
    assert(pageErrors.length === 0, `renderer: ${pageErrors.slice(0, 2).join(' | ')}`);
    return renderer.filter((l) => /screen share/i.test(l)).map((l) => l.slice(0, 140)).join(' | ') || 'no renderer errors';
  });

  await check('screen share: no sources at all -> getDisplayMedia rejects cleanly', async () => {
    const mainMark = mainLog.length;
    const left = await stubNoSources(true);
    assert(left === 0, `stub not applied (${left} sources)`);
    let outcome: string;
    try {
      outcome = await win.evaluate(() => navigator.mediaDevices.getDisplayMedia({ video: true })
        .then((s) => { s.getTracks().forEach((t) => t.stop()); return 'granted'; },
          (e: Error) => `rejected ${e.name}: ${e.message}`));
    } finally {
      await stubNoSources(false);
    }
    assert(outcome.startsWith('rejected'), `getDisplayMedia was ${outcome}`);
    const main = mainLog.slice(mainMark);
    assert(main.some((l) => /No screen sources available/.test(l)), 'handler did not take the no-sources path');
    const bad = main.filter((l) => DENY_ERRORS.test(l));
    assert(bad.length === 0, `main: ${bad.slice(0, 2).join(' | ')}`);
    await shareIsOff();
    return outcome;
  });

  await check('screen share still works after the denials', async () => {
    await win.getByLabel('Share screen').first().click();
    const dialog = win.getByRole('dialog', { name: /choose what to share/i });
    await dialog.locator('img').first().click({ timeout: 15_000 });
    await dialog.getByRole('button', { name: 'Share', exact: true }).click();
    await win.getByLabel('Stop screen share').first().waitFor({ timeout: 30_000 });
    await win.getByLabel('Stop screen share').first().click();
    await shareIsOff();
  });

  // ---------------------------------------------------------- auto-updater
  await check('auto-updater: no uncaught updater errors', async () => {
    const lines = mainLog.filter((l) => /auto-?updater|checking for update|update (not )?available|APPIMAGE/i.test(l));
    results.updaterLog = lines;
    const uncaught = mainLog.find((l) => /Uncaught|UnhandledPromiseRejection/i.test(l));
    assert(!uncaught, uncaught ?? '');
    return lines.slice(0, 3).map((l) => l.replace(/^\[[^\]]+\] /, '')).join(' | ') || 'no updater output';
  });

  await app.close();

  // ---------------------------------------------------------- restart
  ({ app, win } = await launch('restart'));
  await check('restart: still signed in (refresh token restored)', async () => {
    await win.waitForSelector('#root > *', { state: 'attached', timeout: 20_000 });
    await sleep(3000);
    await shot(win, '12-after-restart');
    const hash = await win.evaluate(() => location.hash);
    assert(!hash.includes('/login'), `landed on ${hash}`);
    await win.evaluate(([c, ch]) => { location.hash = `#/community/${c}/channel/${ch}`; }, [community.id, general.id]);
    await win.getByText(text).first().waitFor({ timeout: 20_000 });
    return `landed on ${hash || '#/'}; channel history loads`;
  });

  // ---------------------------------------------------------- sign in with browser
  await check('sign in with browser: system browser -> confirm -> loopback hand-back -> signed in', async () => {
    assert(existsSync(join(WEB_DIST, 'index.html')), `no web build at ${WEB_DIST}`);
    // Signed out, server still configured
    await win.evaluate(async () => {
      const api = (window as unknown as { electronAPI: { deleteRefreshToken(): Promise<void> } }).electronAPI;
      await api.deleteRefreshToken();
      localStorage.removeItem('refreshToken');
      location.hash = '#/login';
      location.reload();
    }).catch(() => { /* the reload destroys the evaluation context */ });
    await win.getByRole('button', { name: /sign in with browser/i }).waitFor({ timeout: 20_000 });
    await shot(win, '13-login-with-browser');

    // Catch the URL main opens instead of launching a browser in the container
    await app.evaluate(({ shell }) => {
      const g = globalThis as unknown as { __openedUrls: string[] };
      g.__openedUrls = [];
      shell.openExternal = (url: string) => {
        g.__openedUrls.push(url);
        return Promise.resolve();
      };
    });
    await win.getByRole('button', { name: /sign in with browser/i }).click();
    await win.getByText(/waiting for your browser/i).waitFor({ timeout: 10_000 });
    let opened: string | undefined;
    for (let i = 0; i < 50 && !opened; i++) {
      opened = await app.evaluate(() => (globalThis as unknown as { __openedUrls: string[] }).__openedUrls[0]);
      if (!opened) await sleep(200);
    }
    assert(opened, 'main never opened the browser');
    assert(opened.startsWith(`${SERVER_URL}/#/desktop-login?`), `unexpected URL ${opened}`);
    const browserUrl = WEB_ORIGIN + opened.slice(SERVER_URL.length);

    const browser = await chromium.launch({ args: ['--no-sandbox'] });
    try {
      const context = await browser.newContext({ ignoreHTTPSErrors: true });
      await context.route(`${WEB_ORIGIN}/**`, async (route) => {
        const url = new URL(route.request().url());
        if (url.pathname.startsWith('/api/') || url.pathname.startsWith('/socket.io/')) {
          const response = await route.fetch({ url: `${SERVER_URL}${url.pathname}${url.search}` });
          await route.fulfill({ response });
          return;
        }
        const file = normalize(join(WEB_DIST, url.pathname === '/' ? 'index.html' : url.pathname));
        await route.fulfill({
          path: file.startsWith(`${WEB_DIST}/`) && existsSync(file) ? file : join(WEB_DIST, 'index.html'),
        });
      });
      const page = await context.newPage();
      await page.goto(browserUrl);
      // Not signed in in this browser: the normal web login first
      await page.getByLabel('Username').fill(USER.username, { timeout: 20_000 });
      await page.locator('input[name="password"]').fill(USER.password);
      await page.locator('button[type="submit"]').click();
      await page.getByRole('heading', { name: /sign in to the desktop app/i }).waitFor({ timeout: 20_000 });
      await page.screenshot({ path: `${OUT}/14-browser-confirm.png` }).catch(() => {});
      await page.locator('input[name="password"]').fill(USER.password);
      await page.getByRole('button', { name: /^sign in to the desktop app$/i }).click();
      // The page hands the code to the app's loopback listener (https -> http://127.0.0.1)
      await page.waitForURL(/^http:\/\/127\.0\.0\.1:\d+\/callback\?/, { timeout: 20_000 });
      await page.getByText(/you.re signed in/i).waitFor({ timeout: 10_000 });
      await page.screenshot({ path: `${OUT}/15-browser-handed-back.png` }).catch(() => {});
      results.browserLoginChromium = browser.version();
    } finally {
      await browser.close();
    }

    await win.waitForFunction(() => !location.hash.includes('/login'), undefined, { timeout: 20_000 });
    await shot(win, '16-signed-in-with-browser');
    const stored = await win.evaluate(() =>
      (window as unknown as { electronAPI: { getRefreshToken(): Promise<string | null> } }).electronAPI.getRefreshToken());
    assert(stored || (await win.evaluate(() => localStorage.getItem('refreshToken'))), 'no refresh token stored');
    return `Chromium ${String(results.browserLoginChromium)} navigated ${WEB_ORIGIN} -> http://127.0.0.1; app signed in`;
  });
  await app.close();

  // ---------------------------------------------------------- logs
  await check('no renderer page errors', async () => {
    const pageErrors = rendererErrors.filter((e) => e.includes('pageerror'));
    assert(pageErrors.length === 0, pageErrors.slice(0, 3).join(' | '));
    return `${rendererErrors.length} console.error line(s) (see renderer-*.log)`;
  });
  await check('no main-process errors', async () => {
    // Playwright reads the first lines of the app's output itself; its
    // pw:browser debug log (DEBUG_FILE, see entrypoint.sh) has all of it.
    const full = process.env.DEBUG_FILE && existsSync(process.env.DEBUG_FILE)
      ? readFileSync(process.env.DEBUG_FILE, 'utf8').split('\n') : [];
    const bad = [...full, ...mainLog].filter((l) =>
      /Uncaught|Unhandled|TypeError|ReferenceError|FATAL|is not a function|Error in auto-updater/.test(l));
    assert(bad.length === 0, bad.slice(0, 3).join(' | '));
  });
  results.rendererErrors = rendererErrors;

  // ---------------------------------------------------------- native app notice
  // A copy of the app marked as the .deb install, so main offers the native app. After the log checks:
  // this copy has an active updater, which is kept off the network and so logs an error.
  const debDir = '/tmp/app-deb';
  cpSync(dirname(APP), debDir, { recursive: true, verbatimSymlinks: true });
  writeFileSync(join(debDir, 'resources', 'package-type'), 'deb');
  const debLaunch = {
    exe: join(debDir, basename(APP)),
    args: ['--host-resolver-rules=MAP github.com ~NOTFOUND, MAP api.github.com ~NOTFOUND'],
  };
  // The account has the new design on, as anyone who turned it on in a browser: the desktop app keeps its
  // classic shell and must still show the notice.
  await api('/appearance-settings', { method: 'PATCH', token: accessToken, body: JSON.stringify({ newDesign: true }) });
  ({ app, win } = await launch('notice', debLaunch));
  await check('native app notice: banner, dialog, and Download opens the .deb of our releases', async () => {
    // The earlier voice call is rejoined at start, and the notice stays away during a call.
    const leave = win.getByRole('button', { name: 'Disconnect' }).or(win.locator('[title="Disconnect"]')).first();
    await leave.click({ timeout: 30_000 });
    await win.getByText('Semaphore Chat has a new desktop app that replaces this one.').waitFor({ timeout: 45_000 })
      .catch(async (error: unknown) => {
        await shot(win, '17-native-notice-missing');
        results.noticeMissing = await win.evaluate(() => `${location.hash}\n${document.body.innerText.slice(0, 1500)}`);
        console.log(results.noticeMissing);
        throw error;
      });
    const newDesign = await win.waitForFunction(
      () => Object.values(localStorage).some((value) => /"newDesign":true/.test(value)),
      undefined,
      { timeout: 15_000 },
    ).then(() => true, () => false);
    assert(newDesign, 'the new design setting did not reach the app');
    await shot(win, '17-native-notice');
    await app.evaluate(({ shell }) => {
      const g = globalThis as unknown as { __openedUrls: string[] };
      g.__openedUrls = [];
      shell.openExternal = (url: string) => {
        g.__openedUrls.push(url);
        return Promise.resolve();
      };
    });
    await win.getByRole('button', { name: 'Get the new app' }).click();
    await win.getByRole('dialog', { name: 'Get the new app' }).waitFor({ timeout: 15_000 });
    const banner = win.getByTestId('native-move-offer');
    assert((await banner.evaluate((el) => getComputedStyle(el).opacity)) === '0', 'banner shows over its dialog');
    await shot(win, '18-native-dialog');
    await win.getByRole('button', { name: 'Download' }).click();
    await sleep(500);
    const opened = await app.evaluate(() => (globalThis as unknown as { __openedUrls: string[] }).__openedUrls);
    const expected = 'https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Linux.deb';
    assert(opened.length === 1 && opened[0] === expected, `opened ${JSON.stringify(opened)}`);
    await win.getByRole('button', { name: 'Close' }).click();
    await win.getByRole('dialog', { name: 'Get the new app' }).waitFor({ state: 'detached', timeout: 15_000 });
    const focused = await win.evaluate(() => document.activeElement?.textContent ?? '');
    assert(focused === 'Get the new app', `focus after close is on ${JSON.stringify(focused)}`);
    await shot(win, '18-native-closed');
  });
  await app.close();

  const nativeData = join(process.env.HOME ?? '/tmp/home', '.local', 'share', 'semaphore');
  mkdirSync(nativeData, { recursive: true });
  writeFileSync(join(nativeData, 'last-server'), `${SERVER_URL}\n`);
  ({ app, win } = await launch('moved', debLaunch));
  await check('native app notice: once the native app has signed in, this one can go', async () => {
    await win.getByText("You're using the new app. You can remove this one.").waitFor({ timeout: 45_000 });
    await shot(win, '19-native-moved');
  });
  await app.close();
}

main()
  .catch((err) => {
    record('smoke run', false, err instanceof Error ? err.stack ?? err.message : String(err));
  })
  .finally(() => {
    writeFileSync(`${OUT}/results.json`, JSON.stringify(results, null, 2));
    process.exit(checks.every((c) => c.ok) ? 0 : 1);
  });
