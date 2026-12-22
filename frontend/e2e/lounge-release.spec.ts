/**
 * The release smoke behaviours on the new design (release-features.spec.ts holds the classic shell's): a read-only
 * channel's notice, live and on a fresh load; #channel mentions, also of a private channel; and no Edit or Delete
 * on someone else's message.
 *
 * Run: scripts/run-e2e.sh lounge-release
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

test.describe('Release smoke on the new design', () => {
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
    await sendTestMessage(request, world.c1.lobbyId, 'the owner wrote this', world.owner.token);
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
    } finally {
      await member.context.close();
    }
  });
});
