/**
 * The Lounge inbox (C4 I1a) on the real routes `/direct-messages` and `/notifications`, with the new design on.
 *
 * Each test builds its own world (`loungeWorld`): the seeded `testuser` (the owner) and a fresh member N. The owner
 * sends N a direct message and @mentions N in C1's lobby; N opens the inbox.
 *
 * Run: scripts/run-e2e.sh lounge-inbox
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, API_BASE, openSession, shot, sendSpans, deleteWorlds } from './fixtures';
import { goTo, loungeWorld, registerFreshUser, type LoungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };

const escapeRe = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const hashUrl = (path: string) => new RegExp(`#${escapeRe(path)}$`);
const inbox = (page: Page) => page.getByRole('navigation', { name: 'Inbox', exact: true });
const dock = (page: Page) => page.getByRole('navigation', { name: 'Communities', exact: true });
const tab = (page: Page, name: string) => inbox(page).getByRole('tab', { name: new RegExp(`^${name}`) });
const lounge = (page: Page) => page.locator('[data-shell="lounge"]');

interface InboxWorld extends LoungeWorld {
  dmId: string;
  /** The owner as the rows name them (display name, else username). */
  ownerName: string;
}

/** The owner opens a DM with N and says hello, then @mentions N in C1's lobby. */
async function inboxWorld(request: APIRequestContext): Promise<InboxWorld> {
  const world = await loungeWorld(request);
  const auth = { Authorization: `Bearer ${world.owner.token}` };
  const profile = (await (await request.get(`${API_BASE}/users/profile`, { headers: auth })).json()) as { username: string; displayName?: string | null };
  const ownerName = profile.displayName || profile.username;
  const created = await request.post(`${API_BASE}/direct-messages`, { data: { userIds: [world.member.id], isGroup: false }, headers: auth });
  if (!created.ok()) throw new Error(`POST /direct-messages: ${created.status()} ${await created.text()}`);
  const dmId = (await created.json()).id as string;
  const dm = await request.post(`${API_BASE}/messages/dm`, {
    data: { directMessageGroupId: dmId, spans: [{ type: 'PLAINTEXT', text: 'are you coming friday?' }], attachments: [] },
    headers: auth,
  });
  if (!dm.ok()) throw new Error(`POST /messages (DM): ${dm.status()} ${await dm.text()}`);
  await sendSpans(
    request,
    world.c1.lobbyId,
    [
      { type: 'USER_MENTION', userId: world.member.id, text: `@${world.member.username}` },
      { type: 'PLAINTEXT', text: ' did you see the clip' },
    ],
    world.owner.token,
  );
  return { ...world, dmId, ownerName };
}

async function memberNotifications(request: APIRequestContext, token: string) {
  const res = await request.get(`${API_BASE}/notifications?limit=50`, { headers: { Authorization: `Bearer ${token}` } });
  return ((await res.json()) as { notifications: Array<{ id: string; type: string; read: boolean; dismissed: boolean; channelId: string | null }> }).notifications;
}

async function mentionCount(request: APIRequestContext, token: string, channelId: string) {
  const res = await request.get(`${API_BASE}/read-receipts/unread-counts`, { headers: { Authorization: `Bearer ${token}` } });
  const rows = (await res.json()) as Array<{ channelId?: string | null; mentionCount: number }>;
  return rows.find((r) => r.channelId === channelId)?.mentionCount ?? 0;
}

async function openInbox(page: Page, path = '/direct-messages'): Promise<void> {
  const join = path.includes('?') ? '&' : '?';
  await page.goto(`/#${path}${join}design=lounge`);
  await expect(lounge(page)).toBeAttached(EVENTUAL);
  await expect(inbox(page)).toBeVisible(EVENTUAL);
}

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge inbox', () => {
  test('wide: the tabs count what the rows show; a mention opens the chat and is read; a conversation opens in the Lounge', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await inboxWorld(request);
    const { context, page } = await openSession(browser, world.member, WIDE);
    try {
      await openInbox(page);
      const dmRow = inbox(page).getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)}\\s?, unread, 1 new message`) });
      const mentionRow = inbox(page).getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)} in #lobby\\s?, unread`) });
      await expect(dmRow).toBeVisible(EVENTUAL);
      await expect(mentionRow).toBeVisible(EVENTUAL);
      await expect(dmRow).toHaveAttribute('href', `#/direct-messages/${world.dmId}`);
      // The counts are data/unread's (read receipts); the rows are the DM list and the notifications. They agree.
      await expect(tab(page, 'All')).toHaveText(/2/, EVENTUAL);
      await expect(tab(page, 'Messages')).toHaveText(/1/);
      await expect(tab(page, 'Mentions')).toHaveText(/1/);
      // The dock's Inbox is current here, with the same count.
      await expect(dock(page).getByRole('button', { name: /^Inbox/ })).toHaveAttribute('aria-current', /.+/);
      expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
      await shot(page, testInfo, 'i1-inbox-all-wide');

      // Mentions is /notifications; the DM is not a mention row.
      await tab(page, 'Mentions').click();
      await expect(page).toHaveURL(hashUrl('/notifications'), EVENTUAL);
      // The rows only: the Friends entry above the tabs is a link too.
      await expect(inbox(page).locator('a[href]:not([href="#/friends"])')).toHaveCount(1);
      await shot(page, testInfo, 'i1-inbox-mentions-wide');

      // Opening the mention: the Lounge chat of #lobby, and the notification is read on the server.
      await mentionRow.click();
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/channel/${world.c1.lobbyId}`), EVENTUAL);
      await expect(page.getByRole('heading', { name: '# lobby', level: 1 })).toBeVisible(EVENTUAL);
      await expect(lounge(page)).toBeAttached();
      await expect
        .poll(async () => (await memberNotifications(request, world.member.token)).filter((n) => n.channelId === world.c1.lobbyId && !n.read).length, EVENTUAL)
        .toBe(0);
      // Reading the channel clears its mention count too: the Mentions count and the row agree again.
      await expect.poll(() => mentionCount(request, world.member.token, world.c1.lobbyId), EVENTUAL).toBe(0);

      // The dock's Inbox leads back to the Lounge inbox, Mentions now without a count or an unread row.
      await dock(page).getByRole('button', { name: /^Inbox/ }).click();
      await expect(page).toHaveURL(hashUrl('/direct-messages'), EVENTUAL);
      await expect(inbox(page)).toBeVisible(EVENTUAL);
      await expect(tab(page, 'Mentions')).toHaveText(/^Mentions$/, EVENTUAL);
      await expect(inbox(page).getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)} in #lobby`) })).not.toHaveAccessibleName(/unread/);

      // A conversation is the Lounge's own screen (I2b): the chat beside the inbox.
      await dmRow.click();
      await expect(page).toHaveURL(hashUrl(`/direct-messages/${world.dmId}`), EVENTUAL);
      await expect(lounge(page)).toBeAttached(EVENTUAL);
      await expect(page.getByRole('heading', { name: world.ownerName, level: 1 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('list', { name: 'Messages' }).getByText('are you coming friday?')).toBeVisible(EVENTUAL);
      // Its row in the island is the current one.
      await expect(inbox(page).locator(`a[href="#/direct-messages/${world.dmId}"]`)).toHaveAttribute('aria-current', 'page');
      await shot(page, testInfo, 'i2b-conversation-wide');
    } finally {
      await context.close();
    }
  });

  test('New message: the header button opens the picker (Escape returns focus to it); picking a person creates the DM and opens its conversation', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await inboxWorld(request);
    const friend = await registerFreshUser(request);
    const { context, page } = await openSession(browser, world.member, WIDE);
    try {
      await openInbox(page);
      const opener = inbox(page).getByRole('button', { name: 'New message' });
      await opener.click();
      const sheet = page.getByRole('dialog', { name: 'New message' });
      await expect(sheet).toBeVisible(EVENTUAL);
      await expect(sheet.getByRole('button', { name: 'Message', exact: true })).toBeDisabled();
      await shot(page, testInfo, 'i1b-new-message-idle');

      // Focus returns to the opener on close.
      await page.keyboard.press('Escape');
      await expect(sheet).toBeHidden(EVENTUAL);
      await expect(opener).toBeFocused();

      // The empty centre has its own opener.
      await page.getByRole('button', { name: 'New message' }).last().click();
      await expect(sheet).toBeVisible(EVENTUAL);
      await sheet.getByRole('searchbox', { name: 'Find people' }).fill(friend.username);
      // The row's name is its two lines: the display name (here the username), then its @username.
      const row = sheet.getByRole('button', { name: `${friend.username} @${friend.username}`, exact: true });
      await expect(row).toBeVisible(EVENTUAL);
      await row.click();
      await expect(sheet.getByRole('checkbox', { name: `Select ${friend.username}` })).toBeChecked();
      await shot(page, testInfo, 'i1b-new-message-selected');
      await sheet.getByRole('button', { name: 'Message', exact: true }).click();

      // The conversation is the Lounge's own screen (I2b).
      await expect(page).toHaveURL(/#\/direct-messages\/[A-Za-z0-9-]+$/, EVENTUAL);
      await expect(sheet).toBeHidden(EVENTUAL);
      await expect(lounge(page)).toBeAttached(EVENTUAL);
      await expect(page.getByRole('heading', { name: friend.username, level: 1 })).toBeVisible(EVENTUAL);
      const dms = (await (await request.get(`${API_BASE}/direct-messages`, { headers: { Authorization: `Bearer ${world.member.token}` } })).json()) as Array<{
        id: string;
        members: Array<{ user: { id: string } }>;
      }>;
      const created = dms.find((dm) => dm.members.some((m) => m.user.id === friend.id));
      expect(created).toBeDefined();
      expect(page.url()).toContain(`#/direct-messages/${created?.id}`);
    } finally {
      await context.close();
    }
  });

  test('a mention read elsewhere (the channel opened directly): its notification is read too, so the Mentions count and the row agree', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await inboxWorld(request);
    const { context, page } = await openSession(browser, world.member, WIDE);
    try {
      // Read the lobby without the inbox: the server clears the channel's mention count and reads its notifications.
      await page.goto(`/#/community/${world.c1.id}/channel/${world.c1.lobbyId}?design=lounge`);
      await expect(page.getByRole('heading', { name: '# lobby', level: 1 })).toBeVisible(EVENTUAL);
      await expect.poll(() => mentionCount(request, world.member.token, world.c1.lobbyId), EVENTUAL).toBe(0);
      await expect
        .poll(async () => (await memberNotifications(request, world.member.token)).filter((n) => n.channelId === world.c1.lobbyId && !n.read).length, EVENTUAL)
        .toBe(0);

      await goTo(page, '/notifications');
      await expect(inbox(page)).toBeVisible(EVENTUAL);
      await expect(tab(page, 'Mentions')).toHaveText(/^Mentions$/, EVENTUAL);
      const row = inbox(page).getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)} in #lobby`) });
      await expect(row).toBeVisible(EVENTUAL);
      await expect(row).not.toHaveAccessibleName(/unread/, EVENTUAL);
      await expect(inbox(page).getByRole('button', { name: 'Mark all read' })).toBeDisabled();
      await shot(page, testInfo, 'i1-mentions-after-reading-channel');
    } finally {
      await context.close();
    }
  });

  test('a mention is marked read, then dismissed, from its row without opening it; another tab follows', async ({ browser, request }, testInfo) => {
    const world = await inboxWorld(request);
    const { context, page } = await openSession(browser, world.member, WIDE);
    try {
      await openInbox(page, '/notifications');
      const other = await context.newPage();
      await openInbox(other, '/notifications');
      const mention = (on: Page) => inbox(on).getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)} in #lobby`) });
      await expect(mention(page)).toHaveAccessibleName(/unread/, EVENTUAL);
      await expect(mention(other)).toHaveAccessibleName(/unread/, EVENTUAL);

      await mention(page).hover();
      await shot(page, testInfo, 'i1-mention-hover-actions');
      await inbox(page).getByRole('button', { name: 'Mark as read' }).click();
      await expect(mention(page)).not.toHaveAccessibleName(/unread/);
      await expect(tab(page, 'Mentions')).toHaveText(/^Mentions$/);
      await expect(page).toHaveURL(/#\/notifications/);
      await expect(mention(other)).not.toHaveAccessibleName(/unread/, EVENTUAL);
      await expect(tab(other, 'Mentions')).toHaveText(/^Mentions$/, EVENTUAL);

      await mention(page).hover();
      await inbox(page).getByRole('button', { name: 'Dismiss' }).click();
      await expect(mention(page)).toHaveCount(0);
      await expect(mention(other)).toHaveCount(0, EVENTUAL);
      await expect
        .poll(async () => (await memberNotifications(request, world.member.token)).filter((n) => n.channelId === world.c1.lobbyId && !n.dismissed).length, EVENTUAL)
        .toBe(0);
    } finally {
      await context.close();
    }
  });

  test('phone: the inbox is the list; the old ?group= link opens the conversation in the Lounge', async ({ browser, request }, testInfo) => {
    const world = await inboxWorld(request);
    const { context, page } = await openSession(browser, world.member, PHONE);
    try {
      await openInbox(page);
      await expect(inbox(page).getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)}\\s?, unread`) })).toBeVisible(EVENTUAL);
      await expect(tab(page, 'All')).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
      await shot(page, testInfo, 'i1-inbox-phone');

      await goTo(page, `/direct-messages?group=${world.dmId}`);
      await expect(page).toHaveURL(hashUrl(`/direct-messages/${world.dmId}`), EVENTUAL);
      await expect(lounge(page)).toBeAttached(EVENTUAL);
      await expect(page.getByRole('heading', { name: world.ownerName, level: 1 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('list', { name: 'Messages' }).getByText('are you coming friday?')).toBeVisible(EVENTUAL);
      // Back leaves the chat for the inbox (a phone shows one pane at a time).
      await page.getByRole('button', { name: 'Back to the inbox' }).click();
      await expect(page).toHaveURL(hashUrl('/direct-messages'), EVENTUAL);
      await expect(inbox(page)).toBeVisible(EVENTUAL);
    } finally {
      await context.close();
    }
  });
});
