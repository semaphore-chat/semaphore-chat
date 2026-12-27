/**
 * An encrypted 1:1 (#1576) on the screen: two people against a real server with encrypted DMs on. One turns it on in
 * the details, both write, both reload, and the page's own API answers hold none of the typed words. Turning it off
 * stops the other side's sending until they choose.
 *
 * Run: scripts/run-e2e.sh e2ee-chat
 */
import type { Page } from '@playwright/test';
import { test, expect, openSession, API_BASE } from './fixtures';
import { registerFreshUser, type FreshUser } from './fixtures/lounge';
import { holdEncryptedDms, releaseEncryptedDms } from './fixtures/encryptedDms';
import type { E2eeSnapshot } from '../src/e2ee/device/snapshot';
import * as words from '../src/data/chat/encryptionWords';

test.describe.configure({ mode: 'default', timeout: 180_000 });

const EVENTUAL = { timeout: 30_000 };
const WIDE = { width: 1440, height: 900 };
/** A variable, so that TypeScript does not look for the module from here. */
const MODULE = '/src/e2ee/device/index.ts';
type Engine = typeof import('../src/e2ee/device');

const phase = (page: Page) =>
  expect.poll(
    async () =>
      (await page.evaluate(
        async (path) => ((await import(/* @vite-ignore */ path)) as Engine).getE2eeSnapshot() as E2eeSnapshot,
        MODULE,
      )).phase,
    EVENTUAL,
  );

const list = (page: Page) => page.getByRole('list', { name: 'Messages' });
const row = (page: Page, text: string) => list(page).getByRole('article').filter({ hasText: text });

async function write(page: Page, to: string, text: string) {
  await page.getByRole('textbox', { name: words.encryptedMessageTo(to) }).fill(text);
  await page.getByRole('button', { name: 'Send message' }).click();
  await expect(row(page, text)).toBeVisible(EVENTUAL);
}

/** The details are beside the chat where there is room; else they are opened. */
async function details(page: Page, what: string) {
  const press = page.getByRole('button', { name: what }).first();
  // Only once the screen had time to draw them: the "Details" button would close them again
  const beside = await press.waitFor({ timeout: 10_000 }).then(() => true, () => false);
  if (!beside) await page.getByRole('button', { name: 'Details', exact: true }).click();
  await press.click(EVENTUAL);
}

/** The bodies of the messages the page is sent, from now on. */
function answers(page: Page): string[] {
  const bodies: string[] = [];
  page.on('response', async (response) => {
    if (response.request().method() === 'GET' && response.url().includes('/api/messages/group/')) {
      bodies.push(await response.text().catch(() => ''));
    }
  });
  return bodies;
}

test.describe('An encrypted chat', () => {
  test.beforeAll(async ({ request }) => {
    test.setTimeout(10 * 60_000);
    await holdEncryptedDms(request);
  });
  test.afterAll(async ({ request }) => releaseEncryptedDms(request));

  test('is turned on, written in, reloaded and turned off', async ({ browser, request }) => {
    const one: FreshUser = await registerFreshUser(request);
    const two: FreshUser = await registerFreshUser(request);
    const created = await request.post(`${API_BASE}/direct-messages`, {
      data: { userIds: [two.id], isGroup: false },
      headers: { Authorization: `Bearer ${one.token}` },
    });
    expect(created.ok()).toBeTruthy();
    const chat = (await created.json()).id as string;

    const a = await openSession(browser, one, WIDE);
    const b = await openSession(browser, two, WIDE);
    await phase(a.page).toBe('listed');
    await phase(b.page).toBe('listed');
    await a.page.goto(`/#/direct-messages/${chat}`);
    await b.page.goto(`/#/direct-messages/${chat}`);

    await details(a.page, words.TURN_ON_ROW);
    await a.page.getByRole('dialog').getByRole('button', { name: words.ASK_ON_BUTTON }).click();
    for (const page of [a.page, b.page]) {
      await expect(page.getByRole('button', { name: words.ENCRYPTED, exact: true })).toBeVisible(EVENTUAL);
      await expect(page.getByText(words.ON_LINE, { exact: true })).toBeVisible(EVENTUAL);
    }

    await write(a.page, two.username, 'quince marmalade');
    await expect(row(b.page, 'quince marmalade')).toBeVisible(EVENTUAL);
    await write(b.page, one.username, 'walnut bread');
    await expect(row(a.page, 'walnut bread')).toBeVisible(EVENTUAL);

    const seen = answers(a.page);
    await a.page.reload();
    await b.page.reload();
    for (const page of [a.page, b.page]) {
      await expect(row(page, 'quince marmalade')).toBeVisible(EVENTUAL);
      await expect(row(page, 'walnut bread')).toBeVisible(EVENTUAL);
    }
    await expect.poll(() => seen.join('')).toContain('"sealed"');
    expect(seen.join('')).not.toMatch(/quince|marmalade|walnut|bread/);

    await details(a.page, words.TURN_OFF);
    await a.page.getByRole('dialog').getByRole('button', { name: words.TURN_OFF }).click();
    await expect(b.page.getByText(words.STOPPED_SENDING)).toBeVisible(EVENTUAL);
    await expect(b.page.getByRole('textbox', { name: /message/i })).toHaveCount(0);
    await b.page.getByRole('button', { name: words.WRITE_WITHOUT }).click();
    await b.page.getByRole('textbox', { name: 'Message' }).fill('plain porridge');
    await b.page.getByRole('button', { name: 'Send message' }).click();
    await expect(row(a.page, 'plain porridge')).toBeVisible(EVENTUAL);

    await a.context.close();
    await b.context.close();
  });
});
