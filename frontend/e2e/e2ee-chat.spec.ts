/**
 * An encrypted 1:1 (#1576) on the screen: two people against a real server with encrypted DMs on. One turns it on in
 * the details, both write, both reload, and the page's own API answers hold none of the typed words. Turning it off
 * stops the other side's sending until they choose.
 *
 * Run: scripts/run-e2e.sh e2ee-chat
 */
import type { APIRequestContext, Browser, Page } from '@playwright/test';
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

/** A row's "More actions" menu. */
async function action(page: Page, text: string, what: string) {
  await row(page, text).hover();
  await row(page, text).getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: what }).click();
}

/** A tab nobody looks at, as the browser tells it. */
const hide = (page: Page) =>
  page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
    document.dispatchEvent(new Event('visibilitychange'));
  });

/** Two new people and their conversation, turned on by the first, each with it on screen. */
async function encryptedPair(browser: Browser, request: APIRequestContext) {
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
  }
  return { one, two, chat, a, b };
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
    // The details beside the chat say the same: the box is in the chat itself
    const chatArea = b.page.getByRole('main');
    await expect(chatArea.getByText(words.STOPPED_SENDING)).toBeVisible(EVENTUAL);
    await expect(b.page.getByRole('textbox', { name: /message/i })).toHaveCount(0);
    await chatArea.getByRole('button', { name: words.WRITE_WITHOUT }).click();
    await b.page.getByRole('textbox', { name: 'Message' }).fill('plain porridge');
    await b.page.getByRole('button', { name: 'Send message' }).click();
    await expect(row(a.page, 'plain porridge')).toBeVisible(EVENTUAL);

    await a.context.close();
    await b.context.close();
  });

  test('edits, deletes and quotes, also from a second tab while the first is hidden', async ({ browser, request }) => {
    const { one, two, chat, a, b } = await encryptedPair(browser, request);
    await write(a.page, two.username, 'pickled lemons');
    await write(a.page, two.username, 'burnt toast');
    await expect(row(b.page, 'burnt toast')).toBeVisible(EVENTUAL);

    await action(a.page, 'pickled lemons', 'Edit message');
    const field = list(a.page).getByRole('textbox');
    await field.fill('pickled limes');
    await field.press('Enter');
    await expect(row(b.page, 'pickled limes')).toBeVisible(EVENTUAL);

    await action(a.page, 'burnt toast', 'Delete message');
    await a.page.getByRole('dialog').getByRole('button', { name: 'Delete message' }).click();
    await expect(row(b.page, 'burnt toast')).toHaveCount(0, EVENTUAL);

    await row(b.page, 'pickled limes').hover();
    await row(b.page, 'pickled limes').getByRole('button', { name: 'Reply', exact: true }).click();
    await write(b.page, one.username, 'rye crackers');
    for (const page of [a.page, b.page]) {
      await expect(row(page, 'rye crackers')).toContainText('pickled limes', EVENTUAL);
    }

    const tab = await a.context.newPage();
    await tab.goto(`/#/direct-messages/${chat}`);
    await phase(tab).toBe('follower');
    await hide(a.page);
    await write(tab, two.username, 'fig jam');
    await expect(row(b.page, 'fig jam')).toBeVisible(EVENTUAL);
    await write(b.page, one.username, 'oat biscuits');
    await expect(row(tab, 'oat biscuits')).toBeVisible(EVENTUAL);

    await a.context.close();
    await b.context.close();
  });

  test('says so when another browser of mine saved an edit first', async ({ browser, request }) => {
    const { one, two, chat, a, b } = await encryptedPair(browser, request);
    const second = await openSession(browser, one, WIDE);
    await phase(second.page).toBe('waiting');
    const question = a.page.getByRole('dialog', { name: 'New sign-in. Is this you?' });
    const yes = question.getByRole('button', { name: "Yes, that's me" });
    await expect(yes).not.toHaveAttribute('aria-disabled', 'true', EVENTUAL);
    await yes.click();
    await phase(second.page).toBe('listed');
    await second.page.goto(`/#/direct-messages/${chat}`);
    await write(a.page, two.username, 'plum crumble');
    await expect(row(second.page, 'plum crumble')).toBeVisible(EVENTUAL);

    await action(second.page, 'plum crumble', 'Edit message');
    const mine = list(second.page).getByRole('textbox');
    await mine.fill('plum pudding');

    await action(a.page, 'plum crumble', 'Edit message');
    const theirs = list(a.page).getByRole('textbox');
    await theirs.fill('plum tart');
    await theirs.press('Enter');
    await expect(row(b.page, 'plum tart')).toBeVisible(EVENTUAL);

    await mine.press('Enter');
    await expect(second.page.getByText(words.EDITED_ELSEWHERE)).toBeVisible(EVENTUAL);
    await expect(second.page.getByText('plum tart')).toBeVisible();
    await second.page.getByRole('button', { name: words.SAVE_MINE }).click();
    await expect(row(b.page, 'plum pudding')).toBeVisible(EVENTUAL);

    await second.context.close();
    await a.context.close();
    await b.context.close();
  });

  test('takes reactions, seen by both people and my other device, and after a reload', async ({ browser, request }) => {
    const { one, two, chat, a, b } = await encryptedPair(browser, request);
    const second = await openSession(browser, one, WIDE);
    await phase(second.page).toBe('waiting');
    const yes = a.page.getByRole('dialog', { name: 'New sign-in. Is this you?' }).getByRole('button', { name: "Yes, that's me" });
    await expect(yes).not.toHaveAttribute('aria-disabled', 'true', EVENTUAL);
    await yes.click();
    await phase(second.page).toBe('listed');
    await second.page.goto(`/#/direct-messages/${chat}`);
    await write(a.page, two.username, 'damson jelly');
    for (const page of [b.page, second.page]) await expect(row(page, 'damson jelly')).toBeVisible(EVENTUAL);

    /** What is sent for a reaction. */
    const sent: string[] = [];
    for (const page of [a.page, b.page]) {
      page.on('request', (one) => {
        if (one.url().includes('reaction')) sent.push(`${one.method()} ${one.url()} ${one.postData() ?? ''}`);
      });
    }
    const chip = (page: Page, count: number) =>
      row(page, 'damson jelly').getByRole('button', { name: `👍 reaction, ${count}`, exact: true });
    const pages = [a.page, b.page, second.page];

    await row(b.page, 'damson jelly').hover();
    await row(b.page, 'damson jelly').getByRole('button', { name: 'More actions' }).click();
    await b.page.getByRole('menu').getByLabel('React with thumbs up').click();
    for (const page of pages) await expect(chip(page, 1)).toBeVisible(EVENTUAL);
    await chip(a.page, 1).click();
    for (const page of pages) await expect(chip(page, 2)).toBeVisible(EVENTUAL);
    await expect(chip(second.page, 2)).toHaveAttribute('aria-pressed', 'true');

    // Taken back from my other device
    await chip(second.page, 2).click();
    for (const page of pages) await expect(chip(page, 1)).toBeVisible(EVENTUAL);
    await expect(chip(a.page, 1)).toHaveAttribute('aria-pressed', 'false');

    for (const page of pages) {
      await page.reload();
      await expect(chip(page, 1)).toBeVisible(EVENTUAL);
    }
    expect(sent.length).toBeGreaterThan(0);
    expect(sent.join('\n')).toContain('sealed-reaction');
    expect(decodeURIComponent(sent.join('\n'))).not.toContain('👍');

    await second.context.close();
    await a.context.close();
    await b.context.close();
  });
});
