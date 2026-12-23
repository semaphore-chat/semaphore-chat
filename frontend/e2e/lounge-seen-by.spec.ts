/**
 * "Seen by" on the Lounge conversation, with two users: the line shows under the sender's newest message once the
 * other person has read it, live, and not under an older one or on the reader's side.
 *
 * Run: scripts/run-e2e.sh lounge-seen-by
 */
import type { Page } from '@playwright/test';
import { test, expect, API_BASE, TEST_USER, openSession, shot, deleteWorlds } from './fixtures';
import { loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };
const messages = (page: Page) => page.getByRole('list', { name: 'Messages' });
const row = (page: Page, text: string) => messages(page).getByRole('article').filter({ hasText: text });

async function send(page: Page, text: string): Promise<void> {
  await page.getByRole('textbox', { name: 'Message' }).fill(text);
  await page.getByRole('button', { name: 'Send message' }).click();
  await expect(row(page, text)).toBeVisible(EVENTUAL);
}

test.afterEach(async ({ request }) => deleteWorlds(request));

test('the sender sees "Seen by" once the other person reads the conversation, under the newest message only', async ({
  browser,
  request,
}, testInfo) => {
  const world = await loungeWorld(request);
  const created = await request.post(`${API_BASE}/direct-messages`, {
    data: { userIds: [world.member.id], isGroup: false },
    headers: { Authorization: `Bearer ${world.owner.token}` },
  });
  expect(created.ok()).toBe(true);
  const dmPath = `/#/direct-messages/${(await created.json()).id as string}?design=lounge`;

  const owner = await openSession(browser, TEST_USER, WIDE);
  const member = await openSession(browser, world.member, WIDE);
  try {
    // The member is elsewhere while the owner writes: nobody has seen it.
    await owner.page.goto(dmPath);
    await expect(owner.page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
    await send(owner.page, 'first of two');
    await expect(owner.page.getByText(/^Seen by/)).toHaveCount(0);

    // The member opens the conversation: the owner's line appears without a reload.
    await member.page.goto(dmPath);
    await expect(row(member.page, 'first of two')).toBeVisible(EVENTUAL);
    const seen = `Seen by ${world.member.username}`;
    await expect(row(owner.page, 'first of two').getByText(seen)).toBeVisible(EVENTUAL);
    // The reader has no line: it is not their message.
    await expect(member.page.getByText(/^Seen by/)).toHaveCount(0);

    // A newer message takes the line with it, once it is read.
    await send(owner.page, 'second of two');
    await expect(row(member.page, 'second of two')).toBeVisible(EVENTUAL);
    await expect(row(owner.page, 'second of two').getByText(seen)).toBeVisible(EVENTUAL);
    await expect(owner.page.getByText(seen)).toHaveCount(1);
    await shot(owner.page, testInfo, 'seen-by-wide');
  } finally {
    await owner.context.close();
    await member.context.close();
  }
});
