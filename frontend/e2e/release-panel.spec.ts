/**
 * Release smoke: the right-hand island (threads, pinned messages) on wide desktop windows, and the Sheet in narrower
 * ones.
 *
 * Run: scripts/run-e2e.sh release-panel
 */
import type { Page } from '@playwright/test';
import { test, expect, API_BASE, openSession, sendTestMessage, deleteWorlds, shot } from './fixtures';
import { chatPath, loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const messages = (page: Page) => page.getByRole('list', { name: 'Messages' });
const row = (page: Page, text: string) => messages(page).getByRole('article').filter({ hasText: text });
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message #lobby' });
const island = (page: Page, name: string | RegExp) => page.getByRole('complementary', { name });
const holdsFocus = (page: Page, name: string | RegExp) =>
  island(page, name).evaluate((el) => el.contains(document.activeElement));

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('Release smoke: side panel', () => {
  test('thread and pins share the right island: a post with a thread open, the swap, and Escape @smoke', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const parent = await sendTestMessage(request, world.c1.lobbyId, 'the thread parent', world.owner.token);
    const auth = { Authorization: `Bearer ${world.owner.token}` };
    const pinned = await request.post(`${API_BASE}/moderation/pin/${parent.id}`, { data: {}, headers: auth });
    expect(pinned.ok()).toBe(true);
    const reply = await request.post(`${API_BASE}/threads/${parent.id}/replies`, {
      data: { spans: [{ type: 'PLAINTEXT', text: 'a first reply' }], attachments: [] },
      headers: auth,
    });
    expect(reply.ok()).toBe(true);
    const { context, page } = await openSession(browser, world.member, { width: 1440, height: 900 });
    try {
      await page.goto(`/#${chatPath('real', world.c1.id, world.c1.lobbyId)}`);
      const openThread = row(page, 'the thread parent').getByRole('button', { name: '1 reply, open the thread' });
      await openThread.click();
      await expect(island(page, 'Thread')).toBeVisible(EVENTUAL);

      await composer(page).fill('posted while the thread is open');
      await composer(page).press('Enter');
      await expect(row(page, 'posted while the thread is open')).toBeVisible(EVENTUAL);
      await expect(island(page, 'Thread')).toBeVisible();

      await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('menuitem', { name: 'Pinned messages (1)' }).click();
      const pins = island(page, /^Pinned messages/);
      await expect(pins.getByRole('button', { name: /the thread parent/ })).toBeVisible(EVENTUAL);
      await expect(island(page, 'Thread')).toHaveCount(0);
      await shot(page, testInfo, 'pins-swapped-in');
      await expect.poll(() => holdsFocus(page, /^Pinned messages/)).toBe(true);
      await page.keyboard.press('Escape');
      await expect(pins).toHaveCount(0);

      await openThread.click();
      await expect(island(page, 'Thread')).toBeVisible(EVENTUAL);
      await expect.poll(() => holdsFocus(page, 'Thread')).toBe(true);
      await page.keyboard.press('Escape');
      await expect(island(page, 'Thread')).toHaveCount(0);
      await expect(composer(page)).toBeVisible();

      // In a narrower window the thread is a Sheet over the channel, not an island.
      await page.setViewportSize({ width: 1024, height: 800 });
      await openThread.click();
      const sheet = page.getByRole('dialog', { name: 'Thread', exact: true });
      await expect(sheet.getByText('a first reply')).toBeVisible(EVENTUAL);
      await expect(island(page, 'Thread')).toHaveCount(0);
      await shot(page, testInfo, 'thread-sheet-at-1024');
    } finally {
      await context.close();
    }
  });
});
