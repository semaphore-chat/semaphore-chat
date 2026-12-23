/**
 * Moderation from the new design's member list on the real server: a moderator who is not the instance owner times
 * someone out for an hour, kicks them and bans another for a week, each with a reason, and each loses the access that
 * goes with it.
 *
 * Run: scripts/run-e2e.sh lounge-moderation
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, API_BASE, openSession, generateTestName, deleteWorlds } from './fixtures';
import { loungeWorld, registerFreshUser, type FreshUser } from './fixtures/lounge';

test.describe.configure({ timeout: 180_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };
const auth = (token: string) => ({ Authorization: `Bearer ${token}` });

async function post(request: APIRequestContext, token: string, path: string, data: object) {
  const res = await request.post(`${API_BASE}${path}`, { data, headers: auth(token) });
  expect(res.ok(), `POST ${path}: ${res.status()} ${await res.text()}`).toBe(true);
  return res;
}

/** A person's row in the member list ("name , offline"); the chat's author button is the bare name. */
const row = (page: Page, name: string) => page.getByRole('button', { name: new RegExp(`^${name} ,`) });

async function choose(page: Page, name: string, item: string) {
  await row(page, name).click({ button: 'right' });
  await page.getByRole('menu', { name: `Options for ${name}` }).getByRole('menuitem', { name: item, exact: true }).click();
}

test.afterEach(async ({ request }) => deleteWorlds(request));

test('a moderator times out, kicks and bans from the member list', async ({ browser, request }) => {
  const world = await loungeWorld(request);
  const { owner, c1 } = world;
  const moderator = await registerFreshUser(request);
  const target: FreshUser = world.member;
  const banned = await registerFreshUser(request);
  for (const user of [moderator, banned]) await post(request, owner.token, '/membership', { userId: user.id, communityId: c1.id });
  await post(request, owner.token, '/membership', { userId: moderator.id, communityId: world.c2.id });
  const role = await post(request, owner.token, `/roles/community/${c1.id}`, {
    name: generateTestName('e2e-mod'),
    actions: ['READ_COMMUNITY', 'READ_CHANNEL', 'READ_MESSAGE', 'READ_MEMBER', 'KICK_USER', 'TIMEOUT_USER', 'BAN_USER'],
  });
  await post(request, owner.token, `/roles/community/${c1.id}/assign`, { userId: moderator.id, roleId: ((await role.json()) as { id: string }).id });

  const say = () =>
    request.post(`${API_BASE}/messages`, {
      data: { channelId: c1.lobbyId, spans: [{ type: 'PLAINTEXT', text: 'hello' }], attachments: [] },
      headers: auth(target.token),
    });
  expect((await say()).ok(), 'the target can post before anything').toBe(true);

  const { context, page } = await openSession(browser, moderator, WIDE);
  try {
    await page.goto(`/#/community/${c1.id}/channel/${c1.lobbyId}?design=lounge`);
    await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
    await expect(page.getByRole('heading', { name: "Who's around" })).toBeVisible(EVENTUAL);

    // A menu left open does not follow to another community (a notification or a deep link moves the route under it).
    await row(page, target.username).click({ button: 'right' });
    const stray = page.getByRole('menu', { name: `Options for ${target.username}` });
    await expect(stray.getByRole('menuitem', { name: 'Kick', exact: true })).toBeVisible(EVENTUAL);
    await page.evaluate((hash) => void (window.location.hash = hash), `#/community/${world.c2.id}?design=lounge`);
    await expect(page).toHaveURL(new RegExp(world.c2.id), EVENTUAL);
    await expect(stray).toBeHidden(EVENTUAL);
    await page.goto(`/#/community/${c1.id}/channel/${c1.lobbyId}?design=lounge`);

    // Time out for an hour.
    await choose(page, target.username, 'Time out');
    let dialog = page.getByRole('dialog', { name: `Time out ${target.username}` });
    await dialog.getByRole('textbox', { name: 'Reason (optional)' }).fill('cool off');
    await dialog.getByRole('radio', { name: '1 hour' }).check();
    await dialog.getByRole('button', { name: 'Time out user' }).click();
    await expect(dialog).toBeHidden(EVENTUAL);
    expect((await say()).status(), 'a timed-out member cannot post').toBe(403);
    const timeouts = (await (await request.get(`${API_BASE}/moderation/timeouts/${c1.id}`, { headers: auth(owner.token) })).json()) as {
      userId: string;
      reason: string | null;
      expiresAt: string;
    }[];
    const timeout = timeouts.find((row) => row.userId === target.id);
    expect(timeout?.reason).toBe('cool off');
    expect(Date.parse(timeout?.expiresAt ?? '') - Date.now()).toBeGreaterThan(50 * 60_000);

    // Kick.
    await choose(page, target.username, 'Kick');
    dialog = page.getByRole('dialog', { name: `Kick ${target.username}` });
    await dialog.getByRole('textbox', { name: 'Reason (optional)' }).fill('spamming');
    await dialog.getByRole('button', { name: 'Kick user' }).click();
    await expect(dialog).toBeHidden(EVENTUAL);
    await expect(row(page, target.username)).toHaveCount(0, EVENTUAL);
    const after = await request.get(`${API_BASE}/channels/community/${c1.id}`, { headers: auth(target.token) });
    expect(after.status(), 'a kicked member cannot read the community').toBe(403);

    // Ban for a week.
    await choose(page, banned.username, 'Ban');
    dialog = page.getByRole('dialog', { name: `Ban ${banned.username}` });
    await dialog.getByRole('textbox', { name: 'Reason (optional)' }).fill('raiding');
    await dialog.getByRole('radio', { name: 'Temporary' }).check();
    await dialog.getByRole('radio', { name: '1 week' }).check();
    await dialog.getByRole('button', { name: 'Ban user' }).click();
    await expect(dialog).toBeHidden(EVENTUAL);
    await expect(row(page, banned.username)).toHaveCount(0, EVENTUAL);
    const bans = (await (await request.get(`${API_BASE}/moderation/bans/${c1.id}`, { headers: auth(owner.token) })).json()) as {
      userId: string;
      reason: string | null;
      expiresAt: string | null;
    }[];
    const ban = bans.find((row) => row.userId === banned.id);
    expect(ban?.reason).toBe('raiding');
    expect(Date.parse(ban?.expiresAt ?? '') - Date.now()).toBeGreaterThan(6 * 24 * 3_600_000);
    const locked = await request.get(`${API_BASE}/channels/community/${c1.id}`, { headers: auth(banned.token) });
    expect(locked.status(), 'a banned member cannot read the community').toBe(403);
  } finally {
    await context.close();
  }
});
