/**
 * The new design's edges, on the real routes with the account's default setting: a community that does not exist,
 * the right island (Escape, focus, thread swapped for pins, posting with a thread open), the Announcement preset and
 * back, and touch-target sizes on a phone.
 *
 * Run: scripts/run-e2e.sh lounge-cases
 */
import { randomUUID } from 'node:crypto';
import type { Page } from '@playwright/test';
import { test, expect, API_BASE, TEST_USER, openSession, sendTestMessage, deleteWorlds, shot } from './fixtures';
import { chatPath, loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const lounge = (page: Page) => page.locator('[data-shell="lounge"]');
const messages = (page: Page) => page.getByRole('list', { name: 'Messages' });
const row = (page: Page, text: string) => messages(page).getByRole('article').filter({ hasText: text });
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message #lobby' });
const island = (page: Page, name: string | RegExp) => page.getByRole('complementary', { name });
const holdsFocus = (page: Page, name: string | RegExp) =>
  island(page, name).evaluate((el) => el.contains(document.activeElement));

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge edges', () => {
  test('a community that does not exist says so, with a way out @smoke', async ({ browser }) => {
    const { context, page } = await openSession(browser, TEST_USER);
    try {
      await page.goto(`/#/community/${randomUUID()}`);
      await expect(page.getByRole('heading', { name: "You're not a member of this community" })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: 'Go to your communities' }).click();
      await expect(page).toHaveURL(/#\/communities(\?.*)?$/);
      await expect(lounge(page)).toBeAttached();
    } finally {
      await context.close();
    }
  });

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
    } finally {
      await context.close();
    }
  });

  test('the Announcement preset makes a member read-only while the owner posts, and Normal undoes it @smoke', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const chat = chatPath('real', world.c1.id, world.c1.lobbyId);
    const member = await openSession(browser, world.member);
    const owner = await openSession(browser, TEST_USER);
    const apply = async (preset: RegExp) => {
      await owner.page.goto(`/#/community/${world.c1.id}/settings/channels`);
      await owner.page.getByRole('button', { name: 'Edit #lobby' }).click(EVENTUAL);
      const editor = owner.page.getByRole('dialog', { name: 'Edit #lobby' });
      await editor.getByRole('tab', { name: 'Permissions' }).click();
      await editor.getByRole('radio', { name: preset }).check();
      await editor.getByRole('button', { name: 'Save changes' }).click();
      await expect(editor).toBeHidden(EVENTUAL);
    };
    try {
      await member.page.goto(`/#${chat}`);
      await expect(composer(member.page)).toBeVisible(EVENTUAL);

      await apply(/Announcement/);
      await expect(member.page.getByText(/#lobby is read-only\. Only .+ can post/)).toBeVisible(EVENTUAL);
      await expect(composer(member.page)).toHaveCount(0);
      await owner.page.goto(`/#${chat}`);
      const marked = owner.page.getByRole('link', { name: /^lobby.*announcement channel/ });
      await expect(marked).toBeVisible(EVENTUAL);
      await composer(owner.page).fill('an announcement');
      await composer(owner.page).press('Enter');
      await expect(row(member.page, 'an announcement')).toBeVisible(EVENTUAL);
      await shot(member.page, testInfo, 'announcement-member');

      await apply(/Normal/);
      await expect(composer(member.page)).toBeVisible(EVENTUAL);
      await composer(member.page).fill('a member posts again');
      await composer(member.page).press('Enter');
      await owner.page.goto(`/#${chat}`);
      await expect(row(owner.page, 'a member posts again')).toBeVisible(EVENTUAL);
      await expect(marked).toHaveCount(0);
    } finally {
      await owner.context.close();
      await member.context.close();
    }
  });

  test('on a touch phone the chat controls are full-size touch targets @smoke', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const context = await browser.newContext({
      viewport: { width: 412, height: 915 },
      hasTouch: true,
      isMobile: true,
      storageState: { cookies: [], origins: [] },
    });
    try {
      const login = await context.request.post(`${API_BASE}/auth/login`, {
        data: { username: world.member.username, password: world.member.password },
      });
      expect(login.ok()).toBe(true);
      const page = await context.newPage();
      await page.goto(`/#${chatPath('real', world.c1.id, world.c1.lobbyId)}`);
      await composer(page).fill('a thumb-sized send');
      // The kit's `control.md`, its touch minimum.
      const minimum = 40;
      for (const name of ['Back to the community', 'More', 'Send message']) {
        const box = await page.getByRole('button', { name, exact: true }).boundingBox();
        expect(box, name).not.toBeNull();
        expect(Math.round(box!.width), `${name} width`).toBeGreaterThanOrEqual(minimum);
        expect(Math.round(box!.height), `${name} height`).toBeGreaterThanOrEqual(minimum);
      }
    } finally {
      await context.close();
    }
  });
});
