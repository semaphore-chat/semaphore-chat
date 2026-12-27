/**
 * A browser's encryption device (#1576): two browser profiles of one account against a real server with encrypted
 * DMs on. The yes and the no are pressed on the screen; to read the engine's state the spec imports its own module
 * in the page, which the Vite dev server of the E2E stack serves at its source path. Nothing for tests is in the app.
 *
 * Run: scripts/run-e2e.sh e2ee-devices
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, openSession } from './fixtures';
import { TEST_USER } from './fixtures/auth.fixture';
import { registerFreshUser, type FreshUser } from './fixtures/lounge';
import { loginViaApi } from './fixtures';
import type { E2eeSnapshot } from '../src/e2ee/device/snapshot';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 30_000 };
/** A variable, so that TypeScript does not look for the module from here. */
const MODULE = '/src/e2ee/device/index.ts';

type Engine = typeof import('../src/e2ee/device');

const snapshot = (page: Page): Promise<E2eeSnapshot> =>
  page.evaluate(async (path) => ((await import(/* @vite-ignore */ path)) as Engine).getE2eeSnapshot(), MODULE);

const phase = (page: Page) => expect.poll(async () => (await snapshot(page)).phase, EVENTUAL);

/** Answers the question on the screen of `page`; a new question takes no press for half a second. */
async function answer(page: Page, button: 'Yes, that\'s me' | 'No, sign it out') {
  const dialog = page.getByRole('dialog', { name: 'New sign-in. Is this you?' });
  await expect(dialog).toBeVisible(EVENTUAL);
  const press = dialog.getByRole('button', { name: button });
  await expect(press).not.toHaveAttribute('aria-disabled', 'true');
  await press.click();
}

/** The id of the one device `page` is asked about. */
async function asked(page: Page): Promise<string> {
  await expect.poll(async () => (await snapshot(page)).waiting.length, EVENTUAL).toBe(1);
  return (await snapshot(page)).waiting[0].id;
}

/** Whether the listed device still waits for its handover note. */
const awaitsNote = (page: Page, userId: string) =>
  page.evaluate(
    (id) =>
      new Promise<boolean>((resolve, reject) => {
        const open = indexedDB.open('semaphore-e2ee');
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const get = open.result.transaction('accounts').objectStore('accounts').get(id);
          get.onsuccess = () => {
            open.result.close();
            resolve(JSON.parse((get.result as { state: string }).state).own.awaits_note);
          };
        };
      }),
    userId,
  );

/** The sign keys each register call of a page sent. */
function registered(page: Page): string[] {
  const keys: string[] = [];
  page.on('request', (request) => {
    if (request.method() === 'POST' && request.url().endsWith('/api/e2ee/devices')) {
      keys.push((request.postDataJSON() as { signKey: string }).signKey);
    }
  });
  return keys;
}

async function setEncryptedDms(request: APIRequestContext, on: boolean) {
  const { accessToken } = await loginViaApi(request, TEST_USER);
  const response = await request.patch('/api/instance/settings', {
    headers: { Authorization: `Bearer ${accessToken}` },
    data: { encryptedDms: on },
  });
  expect(response.ok()).toBeTruthy();
}

test.describe('A browser’s encryption device', () => {
  test.beforeAll(async ({ request }) => setEncryptedDms(request, true));
  test.afterAll(async ({ request }) => setEncryptedDms(request, false));

  test('is started, waits, is added or refused, and keeps its keys', async ({ browser, request }) => {
    const user: FreshUser = await registerFreshUser(request);
    const account = async () => {
      const response = await request.get('/api/e2ee/me', { headers: { Authorization: `Bearer ${user.token}` } });
      return (await response.json()) as { lists: { number: number }[]; devices: { status: string }[] };
    };

    const first = await openSession(browser, user);
    await phase(first.page).toBe('listed');
    const firstId = (await snapshot(first.page)).deviceId;

    const second = await openSession(browser, user);
    const sent = registered(second.page);
    await phase(second.page).toBe('waiting');
    const secondId = await asked(first.page);
    expect((await snapshot(second.page)).deviceId).toBe(secondId);

    // Reloaded while waiting: the same keys
    await second.page.reload();
    await phase(second.page).toBe('waiting');
    expect((await snapshot(second.page)).deviceId).toBe(secondId);

    await answer(first.page, 'Yes, that\'s me');
    await phase(second.page).toBe('listed');
    await expect(first.page.getByRole('region', { name: 'Notifications' }).getByText(/is ready$/)).toBeVisible(EVENTUAL);
    await expect.poll(() => awaitsNote(second.page, user.id), EVENTUAL).toBe(false);
    await expect.poll(async () => (await snapshot(first.page)).devices.length, EVENTUAL).toBe(2);

    for (const [session, id] of [
      [first, firstId],
      [second, secondId],
    ] as const) {
      await session.page.reload();
      await phase(session.page).toBe('listed');
      expect((await snapshot(session.page)).deviceId).toBe(id);
    }
    expect((await account()).devices.map((device) => device.status)).toEqual(['listed', 'listed']);
    expect(new Set(sent).size).toBe(1);

    // No: the third one's session ends
    const third = await openSession(browser, user);
    await phase(third.page).toBe('waiting');
    await answer(first.page, 'No, sign it out');
    await first.page.getByRole('dialog', { name: 'Signed out' }).getByRole('button', { name: 'Done' }).click();
    await expect(third.page).toHaveURL(/#\/login/, EVENTUAL);
    expect((await account()).lists.at(-1)!.number).toBe(2);
    await third.context.close();

    // A session the server ends keeps the keys, and a new sign-in goes on without a question
    const sid = JSON.parse(Buffer.from(second.token.split('.')[1], 'base64url').toString()).sid as string;
    const ended = await request.delete(`/api/auth/sessions/${sid}`, {
      headers: { Authorization: `Bearer ${user.token}` },
    });
    expect(ended.ok()).toBeTruthy();
    await expect(second.page).toHaveURL(/#\/login/, EVENTUAL);
    const login = await second.context.request.post('/api/auth/login', {
      data: { username: user.username, password: user.password },
    });
    expect(login.ok()).toBeTruthy();
    await second.page.goto('/');
    await second.page.reload();
    await phase(second.page).toBe('listed');
    expect((await snapshot(second.page)).deviceId).toBe(secondId);
    expect((await snapshot(first.page)).waiting).toEqual([]);
    expect(new Set(sent).size).toBe(1);

    // Two tabs: one writes, the other follows and takes over
    const tab = await first.context.newPage();
    await tab.goto('/');
    await phase(tab).toBe('follower');
    await expect.poll(async () => (await snapshot(tab)).leader?.phase, EVENTUAL).toBe('listed');
    expect((await snapshot(first.page)).phase).toBe('listed');
    await first.page.close();
    await phase(tab).toBe('listed');
    expect((await snapshot(tab)).deviceId).toBe(firstId);

    await first.context.close();
    await second.context.close();
  });
});
