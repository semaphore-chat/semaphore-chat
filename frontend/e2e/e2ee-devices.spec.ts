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

// One worker: the server setting both tests need is shared
test.describe.configure({ mode: 'default', timeout: 180_000 });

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

/**
 * A DM between `page`'s user and `friendId`, turned on, with one sending key sealed to every listed device of both,
 * written in the page with the app's own format functions (the web app sends no encrypted messages yet).
 */
async function makeSendingKey(page: Page, userId: string, friendId: string): Promise<string> {
  return page.evaluate(
    async ({ userId, friendId, paths }) => {
      const load = async <T>(path: string) => (await import(/* @vite-ignore */ path)) as T;
      const { e2ee } = await load<typeof import('@semaphore-chat/shared')>(paths.shared);
      const crypto = await load<typeof import('../src/e2ee/crypto')>(paths.crypto);
      const { DeviceStore } = await load<typeof import('../src/e2ee/device/store')>(paths.store);
      const { getAccessToken } = await load<typeof import('../src/utils/tokenService')>(paths.token);
      const call = async <T>(method: string, url: string, body?: unknown): Promise<T> => {
        const response = await fetch(url, {
          method,
          headers: { Authorization: `Bearer ${getAccessToken()}`, 'Content-Type': 'application/json' },
          body: body === undefined ? undefined : JSON.stringify(body),
        });
        if (!response.ok) throw new Error(`${method} ${url}: ${response.status} ${await response.text()}`);
        return (await response.json()) as T;
      };
      const b64 = e2ee.bytesToBase64Url;
      const bytes = (text: string) => e2ee.base64UrlToBytes(text)!;
      const uuid = (id: string) => e2ee.uuidToBytes(id)!;

      const loaded = await new DeviceStore().load(userId);
      if (loaded.kind !== 'ok' || !loaded.keys) throw new Error('no keys');
      const keys = loaded.keys;
      const me = uuid(userId) as import('@semaphore-chat/shared').e2ee.UserId;
      const friend = uuid(friendId) as typeof me;
      const dm = await call<{ id: string }>('POST', '/api/direct-messages', { userIds: [friendId], isGroup: false });
      const chat = uuid(dm.id) as import('@semaphore-chat/shared').e2ee.ChatId;

      const rows = await call<{ userId: string; entries: string }[]>(
        'GET',
        `/api/e2ee/lists?userIds=${userId},${friendId}`,
      );
      const lists = await Promise.all(
        rows.map(async (row) => {
          const list = await e2ee.readList(uuid(row.userId) as typeof me, bytes(row.entries));
          if ('outcome' in list) throw new Error(list.reason);
          return list;
        }),
      );

      const record = await crypto.writeRecord(
        keys.sign,
        me,
        chat,
        null,
        { kind: 'on', people: [me, friend] },
        new Uint8Array(),
      );
      if (!record.ok) throw new Error(record.error);
      await call('POST', `/api/direct-messages/${dm.id}/encryption`, { records: [b64(record.value)] });

      const made = await crypto.createHeader(keys.sign, {
        user: me,
        chat,
        record: { number: 1, hash: await e2ee.hash('record hash', record.value) },
        members: lists.map((list) => ({ user: list.user, head: list.head })),
        extension: new Uint8Array(),
      });
      if (!made.ok) throw new Error(made.error);
      const header = await e2ee.readHeaderOuter(made.value.header);
      if ('outcome' in header) throw new Error(header.reason);
      const seals: { user: string; device: string; sealed: string }[] = [];
      for (const list of lists) {
        for (const entry of list.active) {
          const device = await e2ee.deviceId(entry.sign);
          const sealed = await crypto.sealKey(header, made.value.key, list, device);
          if (!sealed.ok) throw new Error(sealed.error);
          seals.push({ user: e2ee.bytesToUuid(list.user)!, device: e2ee.bytesToUuid(device)!, sealed: b64(sealed.value) });
        }
      }
      await call('POST', '/api/e2ee/keys', {
        dm: dm.id,
        device: e2ee.bytesToUuid(keys.sign.deviceId),
        header: b64(made.value.header),
        seals,
      });
      return b64(header.keyRef);
    },
    {
      userId,
      friendId,
      paths: {
        shared: '/@id/@semaphore-chat/shared',
        crypto: '/src/e2ee/crypto/index.ts',
        store: '/src/e2ee/device/store.ts',
        token: '/src/utils/tokenService.ts',
      },
    },
  );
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

  test('waits again after a wrong password, and takes the yes', async ({ browser, request }) => {
    const user: FreshUser = await registerFreshUser(request);
    const first = await openSession(browser, user);
    await phase(first.page).toBe('listed');
    const second = await openSession(browser, user);
    await phase(second.page).toBe('waiting');
    const before = await asked(first.page);

    await second.page.goto('/#/settings/sessions');
    await second.page.getByRole('button', { name: "I don't have my other devices" }).click();
    const dialog = second.page.getByRole('dialog', { name: 'Start over?' });
    await dialog.getByLabel('Password', { exact: true }).fill('not-the-password');
    await dialog.getByRole('button', { name: 'Start over' }).click();
    await expect(dialog.getByText('Wrong password')).toBeVisible(EVENTUAL);
    await dialog.getByRole('button', { name: 'Cancel' }).click();

    // Waiting again, with new keys the other one is asked about
    await phase(second.page).toBe('waiting');
    await expect.poll(async () => (await snapshot(second.page)).deviceId, EVENTUAL).not.toBe(before);
    const secondId = (await snapshot(second.page)).deviceId;
    await expect.poll(async () => (await snapshot(first.page)).waiting.map((item) => item.id), EVENTUAL).toEqual([secondId]);
    await answer(first.page, 'Yes, that\'s me');
    await phase(second.page).toBe('listed');

    await first.context.close();
    await second.context.close();
  });

  test('gets the older keys, is signed out, and can start over', async ({ browser, request }) => {
    const user: FreshUser = await registerFreshUser(request);
    const friend: FreshUser = await registerFreshUser(request);
    const account = async (token: string) => {
      const response = await request.get('/api/e2ee/me', { headers: { Authorization: `Bearer ${token}` } });
      return (await response.json()) as { lists: unknown[]; devices: { id: string; status: string }[] };
    };

    const first = await openSession(browser, user);
    await phase(first.page).toBe('listed');
    const other = await openSession(browser, friend);
    await phase(other.page).toBe('listed');
    const ref = await makeSendingKey(first.page, user.id, friend.id);
    await other.context.close();

    // Yes, with the older messages (the switch is on): the new device gets a seal of the key
    const second = await openSession(browser, user);
    await phase(second.page).toBe('waiting');
    const secondId = await asked(first.page);
    await answer(first.page, 'Yes, that\'s me');
    await phase(second.page).toBe('listed');
    await expect
      .poll(async () => {
        const response = await request.get(`/api/e2ee/keys?refs=${ref}`, {
          headers: { Authorization: `Bearer ${user.token}` },
        });
        const keys = (await response.json()) as { seals: { device: string }[] }[];
        return keys[0]?.seals.some((seal) => seal.device === secondId);
      }, EVENTUAL)
      .toBe(true);

    // Signing out on one removes it from the list and deletes its keys
    await second.page.goto('/#/settings/sessions');
    await second.page.getByRole('button', { name: 'Account menu', exact: true }).click();
    await second.page.getByRole('menuitem', { name: 'Sign out…' }).click();
    await second.page.getByRole('dialog', { name: 'Sign out?' }).getByRole('button', { name: 'Sign out', exact: true }).click();
    await expect(second.page).toHaveURL(/#\/login/, EVENTUAL);
    await expect
      .poll(async () => (await account(user.token)).devices.find((device) => device.id === secondId)?.status, EVENTUAL)
      .toBe('removed');
    await second.context.close();

    // A browser without the other devices starts over: a new list, and the first one's session ends
    const third = await openSession(browser, user);
    await phase(third.page).toBe('waiting');
    await third.page.goto('/#/settings/sessions');
    await third.page.getByRole('button', { name: "I don't have my other devices" }).click();
    const dialog = third.page.getByRole('dialog', { name: 'Start over?' });
    await dialog.getByLabel('Password', { exact: true }).fill(user.password);
    await dialog.getByRole('button', { name: 'Start over' }).click();
    await phase(third.page).toBe('listed');
    await expect(first.page).toHaveURL(/#\/login/, EVENTUAL);
    expect((await account(third.token)).lists).toHaveLength(2);

    await first.context.close();
    await third.context.close();
  });
});
