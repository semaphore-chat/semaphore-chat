/**
 * The Lounge Friends page (C4 I3) on the real route `/friends`, with the new design on.
 *
 * Each test builds its own world (`loungeWorld`): the seeded owner, a fresh member N, and a fresh F added to C1 so
 * N's people search finds F. N works the page; F answers through the API, and N's page follows the socket events.
 *
 * Run: scripts/run-e2e.sh lounge-friends
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, API_BASE, openSession, shot, deleteWorlds } from './fixtures';
import { loungeWorld, registerFreshUser, type FreshUser, type LoungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };

const escapeRe = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const hashUrl = (path: string) => new RegExp(`#${escapeRe(path)}$`);
const inbox = (page: Page) => page.getByRole('navigation', { name: 'Inbox', exact: true });
const lounge = (page: Page) => page.locator('[data-shell="lounge"]');
const friendsTab = (page: Page, name: string) => page.getByRole('tablist', { name: 'Friends' }).getByRole('tab', { name: new RegExp(`^${name}`) });

interface FriendsWorld extends LoungeWorld {
  friend: FreshUser;
}

async function friendsWorld(request: APIRequestContext): Promise<FriendsWorld> {
  const world = await loungeWorld(request);
  const friend = await registerFreshUser(request);
  const join = await request.post(`${API_BASE}/membership`, {
    data: { userId: friend.id, communityId: world.c1.id },
    headers: { Authorization: `Bearer ${world.owner.token}` },
  });
  if (!join.ok()) throw new Error(`Adding F failed: ${join.status()} ${await join.text()}`);
  return { ...world, friend };
}

const auth = (token: string) => ({ Authorization: `Bearer ${token}` });

async function api<T>(request: APIRequestContext, path: string, token: string): Promise<T> {
  const res = await request.get(`${API_BASE}${path}`, { headers: auth(token) });
  if (!res.ok()) throw new Error(`GET ${path}: ${res.status()}`);
  return (await res.json()) as T;
}

const friendIds = async (request: APIRequestContext, token: string) =>
  (await api<Array<{ id: string }>>(request, '/friends', token)).map((f) => f.id);
const blockedIds = async (request: APIRequestContext, token: string) =>
  (await api<Array<{ id: string }>>(request, '/users/blocked', token)).map((u) => u.id);
const receivedFrom = async (request: APIRequestContext, token: string) =>
  (await api<{ received: Array<{ id: string; userAId: string }> }>(request, '/friends/requests', token)).received;

async function openFriends(page: Page, path = '/friends'): Promise<void> {
  const join = path.includes('?') ? '&' : '?';
  await page.goto(`/#${path}${join}design=lounge`);
  await expect(lounge(page)).toBeAttached(EVENTUAL);
}

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge Friends page', () => {
  test('wide: the inbox entry leads here; Add friend sends a request; an accept shows the friend; Block asks, then ends the friendship on the server', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await friendsWorld(request);
    const { context, page } = await openSession(browser, world.member, WIDE);
    try {
      await page.goto('/#/direct-messages?design=lounge');
      await expect(inbox(page)).toBeVisible(EVENTUAL);
      const entry = inbox(page).getByRole('link', { name: /^Friends/ });
      await expect(entry).toHaveAttribute('href', '#/friends');
      await entry.click();
      await expect(page).toHaveURL(hashUrl('/friends'), EVENTUAL);
      await expect(entry).toHaveAttribute('aria-current', /.+/, EVENTUAL);
      await expect(page.getByRole('heading', { name: 'No friends online' })).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'i3-friends-empty-wide');

      // Add friend: pushed, the field focused; F's match sends a request, then says so.
      await page.getByRole('button', { name: 'Add friend' }).first().click();
      await expect(page).toHaveURL(hashUrl('/friends?add=1'), EVENTUAL);
      const field = page.getByRole('searchbox', { name: 'Search by username' });
      await expect(field).toBeFocused(EVENTUAL);
      await field.fill(world.friend.username);
      const results = page.getByRole('region', { name: /1 person on / });
      await expect(results).toBeVisible(EVENTUAL);
      await results.getByRole('button', { name: `Send request to ${world.friend.username}` }).click();
      await expect(results.getByText('Request sent')).toBeVisible(EVENTUAL);
      await expect(page.getByRole('region', { name: 'Waiting for an answer' }).getByText(world.friend.username, { exact: true })).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'i3-friends-add-wide');
      const [request0] = await receivedFrom(request, world.friend.token);
      expect(request0.userAId).toBe(world.member.id);

      // F accepts (API): N's All tab shows F, live.
      const accepted = await request.post(`${API_BASE}/friends/accept/${request0.id}`, { headers: auth(world.friend.token) });
      expect(accepted.ok()).toBe(true);
      await friendsTab(page, 'All').click();
      await expect(page).toHaveURL(hashUrl('/friends?tab=all'), EVENTUAL);
      await expect(page.getByRole('button', { name: new RegExp(`^Message ${escapeRe(world.friend.username)}, `) })).toBeVisible(EVENTUAL);
      expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
      await shot(page, testInfo, 'i3-friends-all-wide');

      // Block from More: the question says they leave your friends; one call ends the friendship for both.
      await page.getByRole('button', { name: `More for ${world.friend.username}` }).click();
      await page.getByRole('menuitem', { name: 'Block' }).click();
      const question = page.getByRole('dialog', { name: `Block ${world.friend.username}?` });
      await expect(question.getByText(/They'll be removed from your friends\./)).toBeVisible(EVENTUAL);
      await question.getByRole('button', { name: 'Block' }).click();
      await expect.poll(() => blockedIds(request, world.member.token), EVENTUAL).toContain(world.friend.id);
      await expect.poll(() => friendIds(request, world.member.token), EVENTUAL).not.toContain(world.friend.id);
      await expect.poll(() => friendIds(request, world.friend.token), EVENTUAL).not.toContain(world.member.id);
      await expect(page.getByRole('heading', { name: 'No friends yet' })).toBeVisible(EVENTUAL);

      // Blocked lists F; Unblock clears it.
      await friendsTab(page, 'Blocked').click();
      await expect(page.getByText(world.friend.username, { exact: true })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: `Unblock ${world.friend.username}` }).click();
      await expect.poll(() => blockedIds(request, world.member.token), EVENTUAL).not.toContain(world.friend.id);
      await expect(page.getByRole('heading', { name: "You haven't blocked anyone" })).toBeVisible(EVENTUAL);
    } finally {
      await context.close();
    }
  });

  test('phone: an incoming request waits in Pending; Accept makes a friend; Back goes to the inbox', async ({ browser, request }, testInfo) => {
    const world = await friendsWorld(request);
    const sent = await request.post(`${API_BASE}/friends/request/${world.member.id}`, { headers: auth(world.friend.token) });
    expect(sent.ok()).toBe(true);
    const { context, page } = await openSession(browser, world.member, PHONE);
    try {
      await openFriends(page, '/friends?tab=pending');
      await expect(page.getByRole('heading', { name: 'Friends', level: 1 })).toBeVisible(EVENTUAL);
      await expect(page.getByText('0 online · 1 request')).toBeVisible(EVENTUAL);
      const incoming = page.getByRole('region', { name: 'Incoming' });
      await expect(incoming.getByText(world.friend.username, { exact: true })).toBeVisible(EVENTUAL);
      expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
      await shot(page, testInfo, 'i3-friends-pending-phone');

      await incoming.getByRole('button', { name: `Accept ${world.friend.username}` }).click();
      await expect.poll(() => friendIds(request, world.member.token), EVENTUAL).toContain(world.friend.id);
      await expect(page.getByRole('heading', { name: 'No pending requests' })).toBeVisible(EVENTUAL);

      await page.getByRole('button', { name: 'Back to the inbox' }).click();
      await expect(page).toHaveURL(hashUrl('/direct-messages'), EVENTUAL);
      await expect(inbox(page)).toBeVisible(EVENTUAL);
    } finally {
      await context.close();
    }
  });
});
