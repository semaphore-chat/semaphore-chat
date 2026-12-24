/**
 * Release smoke: the Read-only and Announcement channel presets (live and on a fresh load), #channel mentions, also
 * of a private channel, and no editing or deleting of someone else's message, in the UI or the API.
 *
 * Run: scripts/run-e2e.sh release-features
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, TEST_USER, API_BASE, openSession, sendSpans, sendTestMessage, shot, deleteWorlds } from './fixtures';
import { chatPath, loungeWorld } from './fixtures/lounge';

const EVENTUAL = { timeout: 20_000 };

const messages = (page: Page) => page.getByRole('list', { name: 'Messages' });
const row = (page: Page, text: string) => messages(page).getByRole('article').filter({ hasText: text });
const field = (page: Page) => page.getByRole('textbox', { name: 'Message #lobby' });

/** The Read-only preset on a channel, through the new channel editor. */
async function makeReadOnly(browser: Parameters<typeof openSession>[0], communityId: string): Promise<void> {
  const owner = await openSession(browser, TEST_USER);
  try {
    await owner.page.goto(`/#/community/${communityId}/settings/channels`);
    await owner.page.getByRole('button', { name: 'Edit #lobby' }).click(EVENTUAL);
    const editor = owner.page.getByRole('dialog', { name: 'Edit #lobby' });
    await editor.getByRole('tab', { name: 'Permissions' }).click();
    await editor.getByRole('radio', { name: /Read-only/ }).check();
    await editor.getByRole('button', { name: 'Save changes' }).click();
    await expect(editor).toBeHidden(EVENTUAL);
  } finally {
    await owner.context.close();
  }
}

async function channelId(request: APIRequestContext, communityId: string, token: string, name: string): Promise<string> {
  const res = await request.get(`${API_BASE}/channels/community/${communityId}`, {
    headers: { Authorization: `Bearer ${token}` },
  });
  const channel = ((await res.json()) as { id: string; name: string }[]).find((c) => c.name === name);
  if (!channel) throw new Error(`no channel ${name}`);
  return channel.id;
}

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('Release smoke: channel permissions and messages', () => {
  test.describe.configure({ timeout: 120_000 });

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
      await expect(field(member.page)).toBeVisible(EVENTUAL);

      await apply(/Announcement/);
      await expect(member.page.getByText(/#lobby is read-only\. Only .+ can post/)).toBeVisible(EVENTUAL);
      await expect(field(member.page)).toHaveCount(0);
      await owner.page.goto(`/#${chat}`);
      const marked = owner.page.getByRole('link', { name: /^lobby.*announcement channel/ });
      await expect(marked).toBeVisible(EVENTUAL);
      await field(owner.page).fill('an announcement');
      await field(owner.page).press('Enter');
      await expect(row(member.page, 'an announcement')).toBeVisible(EVENTUAL);
      await shot(member.page, testInfo, 'announcement-member');

      await apply(/Normal/);
      await expect(field(member.page)).toBeVisible(EVENTUAL);
      await field(member.page).fill('a member posts again');
      await field(member.page).press('Enter');
      await owner.page.goto(`/#${chat}`);
      await expect(row(owner.page, 'a member posts again')).toBeVisible(EVENTUAL);
      await expect(marked).toHaveCount(0);
    } finally {
      await owner.context.close();
      await member.context.close();
    }
  });

  test('a member gets the read-only notice without reloading, and again on a fresh load @smoke', async ({
    browser,
    request,
  }, testInfo) => {
    test.setTimeout(90_000);
    const world = await loungeWorld(request);
    const member = await openSession(browser, world.member);
    try {
      await member.page.goto(`/#${chatPath('real', world.c1.id, world.c1.lobbyId)}`);
      await expect(field(member.page)).toBeVisible(EVENTUAL);

      await makeReadOnly(browser, world.c1.id);

      const notice = member.page.getByText(/#lobby is read-only\. Only .+ can post/);
      await expect(notice).toBeVisible(EVENTUAL);
      await expect(field(member.page)).toHaveCount(0);
      await shot(member.page, testInfo, 'lounge-read-only-live');

      await member.page.reload();
      await expect(notice).toBeVisible(EVENTUAL);
      await expect(field(member.page)).toHaveCount(0);
    } finally {
      await member.context.close();
    }
  });

  test('#channel mentions are links, and a private one reads "#private-channel" for a member @smoke', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const staffId = await channelId(request, world.c1.id, world.owner.token, 'staff');
    const hangoutId = await channelId(request, world.c1.id, world.owner.token, 'hangout');
    await sendSpans(
      request,
      world.c1.lobbyId,
      [
        { type: 'PLAINTEXT', text: 'meet in ' },
        { type: 'CHANNEL_MENTION', channelId: staffId },
      ],
      world.owner.token,
    );
    const owner = await openSession(browser, TEST_USER);
    try {
      await owner.page.goto(`/#${chatPath('real', world.c1.id, world.c1.lobbyId)}`);
      await expect(row(owner.page, 'meet in')).toContainText('#staff', EVENTUAL);
    } finally {
      await owner.context.close();
    }
    const member = await openSession(browser, world.member);
    try {
      const page = member.page;
      await page.goto(`/#${chatPath('real', world.c1.id, world.c1.lobbyId)}`);
      await expect(row(page, 'meet in')).toContainText('#private-channel', EVENTUAL);
      await expect(page.getByText('#staff')).toHaveCount(0);

      // Typed by the member, resolved against the channels they can see.
      await field(page).fill('look at #hangout');
      await field(page).press('Enter');
      const link = row(page, 'look at').getByRole('link', { name: '#hangout' });
      await expect(link).toHaveAttribute('href', new RegExp(`/channel/${hangoutId}$`), EVENTUAL);
      await shot(page, testInfo, 'lounge-channel-mentions');
      await link.click();
      await expect(page).toHaveURL(new RegExp(`/channel/${hangoutId}$`), EVENTUAL);
    } finally {
      await member.context.close();
    }
  });

  test("a member cannot edit or delete someone else's message @smoke", async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const ownerMessage = await sendTestMessage(request, world.c1.lobbyId, 'the owner wrote this', world.owner.token);
    await sendTestMessage(request, world.c1.lobbyId, 'the member wrote this', world.member.token);
    const member = await openSession(browser, world.member);
    try {
      const page = member.page;
      await page.goto(`/#${chatPath('real', world.c1.id, world.c1.lobbyId)}`);
      const actionsOf = async (text: string) => {
        await row(page, text).focus();
        await page.keyboard.press('Enter');
        const actions = page.getByRole('menu').or(page.getByRole('dialog'));
        await expect(actions).toBeVisible(EVENTUAL);
        return actions;
      };

      // Control: their own message offers both.
      const own = await actionsOf('the member wrote this');
      await expect(own.getByText('Edit message')).toBeVisible();
      await expect(own.getByText('Delete message')).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(own).toHaveCount(0);

      const others = await actionsOf('the owner wrote this');
      await expect(others.getByText('Reply', { exact: true })).toBeVisible();
      await expect(others.getByText('Edit message')).toHaveCount(0);
      await expect(others.getByText('Delete message')).toHaveCount(0);
      await shot(page, testInfo, 'lounge-others-message');
      await page.keyboard.press('Escape');
      await expect(others).toHaveCount(0);

      // The same through a right-click.
      await row(page, 'the owner wrote this').click({ button: 'right' });
      const menu = page.getByRole('menu');
      await expect(menu.getByText('Reply', { exact: true })).toBeVisible(EVENTUAL);
      await expect(menu.getByText('Edit message')).toHaveCount(0);
      await expect(menu.getByText('Delete message')).toHaveCount(0);
      await page.keyboard.press('Escape');

      // The API refuses the member's token on both routes, and the message is intact.
      const headers = { Authorization: `Bearer ${world.member.token}` };
      const patch = await request.patch(`${API_BASE}/messages/${ownerMessage.id}`, {
        headers,
        data: { spans: [{ type: 'PLAINTEXT', text: 'hijacked' }] },
      });
      expect(patch.status()).toBe(403);
      const del = await request.delete(`${API_BASE}/messages/${ownerMessage.id}`, { headers });
      expect(del.status()).toBe(403);
      await page.reload();
      await expect(row(page, 'the owner wrote this')).toBeVisible(EVENTUAL);
      await expect(messages(page).getByText('hijacked')).toHaveCount(0);
    } finally {
      await member.context.close();
    }
  });
});
