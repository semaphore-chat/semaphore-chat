/**
 * Profiles on the Lounge (#848 C4, U2), on real data: Settings > Profile saves a new display name, status, bio and
 * avatar that survive a reload, and the profile Sheet that replaces the old dialog opens from a members row and a
 * message author, sends a friend request, and Message opens the 1:1, whose right island shows the same profile.
 *
 * Each test signs in fresh users, so the shared `testuser`'s profile never changes.
 *
 * Run: scripts/run-e2e.sh lounge-profile
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, API_BASE, openSession, shot, deleteWorlds, sendTestMessage } from './fixtures';
import { loungeWorld, registerFreshUser } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };

const auth = (token: string) => ({ Authorization: `Bearer ${token}` });
const escapeRe = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** A 1×1 PNG, small enough to inline and a real image for the server's checks. */
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

async function setNewDesign(request: APIRequestContext, token: string): Promise<void> {
  const res = await request.patch(`${API_BASE}/appearance-settings`, { headers: auth(token), data: { newDesign: true } });
  expect(res.ok(), `PATCH appearance-settings: ${res.status()}`).toBe(true);
}

async function profileOf(request: APIRequestContext, token: string): Promise<Record<string, unknown>> {
  const res = await request.get(`${API_BASE}/users/profile`, { headers: auth(token) });
  expect(res.ok()).toBe(true);
  return res.json();
}

const sheet = (page: Page) => page.getByRole('dialog', { name: 'Profile' });

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('Profiles on the Lounge', () => {
  test('Settings > Profile: name, status, bio and a new avatar are saved and survive a reload', async ({ browser, request }, testInfo) => {
    const user = await registerFreshUser(request);
    await setNewDesign(request, user.token);
    const { page, context } = await openSession(browser, user, WIDE);
    try {
      await page.goto('/#/settings/profile');
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
      const name = page.getByRole('textbox', { name: /Display name/ });
      await expect(name).toHaveValue(user.username, EVENTUAL);

      await name.fill('Profile Tester');
      await page.getByRole('textbox', { name: /Status/ }).fill('Testing the Lounge');
      await page.getByRole('textbox', { name: /About me/ }).fill('Line one\nLine two');
      await page.getByLabel('Choose a new avatar').setInputFiles({ name: 'me.png', mimeType: 'image/png', buffer: PNG });
      await expect(page.getByRole('button', { name: 'Remove avatar' })).toBeVisible();
      await expect(page.getByText('4 unsaved changes')).toBeVisible();
      await shot(page, testInfo, 'profile-unsaved');

      await page.getByRole('button', { name: 'Save changes' }).click();
      await expect(page.getByRole('button', { name: 'Save changes' })).toBeHidden(EVENTUAL);
      const saved = await profileOf(request, user.token);
      expect(saved).toMatchObject({ displayName: 'Profile Tester', status: 'Testing the Lounge', bio: 'Line one\nLine two' });
      expect(saved.avatarUrl).toEqual(expect.any(String));

      await page.reload();
      await expect(page.getByRole('textbox', { name: /Display name/ })).toHaveValue('Profile Tester', EVENTUAL);
      await expect(page.getByRole('heading', { name: 'Profile Tester' })).toBeVisible();

      // Remove the avatar again: sent as "no picture".
      await page.getByRole('button', { name: 'Remove avatar' }).click();
      await page.getByRole('button', { name: 'Save changes' }).click();
      await expect.poll(async () => (await profileOf(request, user.token)).avatarUrl, EVENTUAL).toBeNull();
    } finally {
      await context.close();
    }
  });

  test('the profile Sheet opens from a members row and a message author; Add friend; Message opens the 1:1 with the profile beside it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const owner = await profileOf(request, world.owner.token);
    const ownerName = (owner.displayName as string | null) || (owner.username as string);
    await sendTestMessage(request, world.c1.lobbyId, 'profile check-in', world.owner.token);
    await setNewDesign(request, world.member.token);
    const { page, context } = await openSession(browser, world.member, WIDE);
    try {
      await page.goto(`/#/community/${world.c1.id}/channel/${world.c1.lobbyId}`);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);

      // From the members island.
      const members = page.getByRole('complementary', { name: 'Members', exact: true });
      await members.getByRole('button', { name: new RegExp(`^${escapeRe(ownerName)}`) }).first().click(EVENTUAL);
      await expect(sheet(page).getByRole('heading', { name: ownerName, level: 2 })).toBeVisible(EVENTUAL);
      await expect(sheet(page).getByText(`@${owner.username as string}`)).toBeVisible();
      await shot(page, testInfo, 'profile-sheet');

      // Add friend: the request is sent, and the owner sees it waiting.
      await sheet(page).getByRole('button', { name: 'Add friend' }).click();
      await expect(sheet(page).getByRole('button', { name: 'Cancel friend request' })).toBeVisible(EVENTUAL);
      const status = await request.get(`${API_BASE}/friends/status/${world.member.id}`, { headers: auth(world.owner.token) });
      expect(await status.json()).toMatchObject({ status: 'PENDING', direction: 'received' });
      await page.keyboard.press('Escape');
      await expect(sheet(page)).toBeHidden();

      // From the message's author: Message opens the 1:1, whose right island is the same profile.
      const message = page.getByRole('list', { name: 'Messages' }).getByRole('article').filter({ hasText: 'profile check-in' });
      await message.getByRole('button', { name: ownerName, exact: true }).click(EVENTUAL);
      await expect(sheet(page).getByRole('heading', { name: ownerName })).toBeVisible(EVENTUAL);
      await sheet(page).getByRole('button', { name: 'Message' }).click();
      await expect(page).toHaveURL(/#\/direct-messages\/[^/]+$/, EVENTUAL);
      await expect(sheet(page)).toBeHidden();
      const details = page.getByRole('complementary').filter({ has: page.getByRole('heading', { name: ownerName, level: 2 }) });
      await expect(details).toBeVisible(EVENTUAL);
      await expect(details.getByRole('button', { name: 'Message' })).toHaveCount(0);
      await expect(details.getByRole('button', { name: 'Cancel friend request' })).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'dm-profile-island');

      // Clean up the request, so the owner's list stays as it was.
      await details.getByRole('button', { name: 'Cancel friend request' }).click();
      await expect(details.getByRole('button', { name: 'Add friend' })).toBeVisible(EVENTUAL);
    } finally {
      await context.close();
    }
  });

  test('old addresses: signing in lands on the inbox, a profile link opens the profile, the community edit page its settings', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    await setNewDesign(request, world.member.token);
    const context = await browser.newContext({ viewport: WIDE, storageState: { cookies: [], origins: [] } });
    const page = await context.newPage();
    try {
      // Sign-in goes to `/`, which the inbox replaces once the account's design is known.
      await page.goto('/#/login');
      await page.locator('input[name="username"]').fill(world.member.username);
      await page.locator('input[name="password"]').fill(world.member.password);
      await page.getByRole('button', { name: 'Sign in', exact: true }).click();
      await expect(page).toHaveURL(/#\/direct-messages$/, EVENTUAL);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);

      // Going to `/` again replaces it: Back returns to where it was opened from, never to `/`.
      await page.goto('/#/friends');
      await page.goto('/#/');
      await expect(page).toHaveURL(/#\/direct-messages$/, EVENTUAL);
      await page.goBack();
      await expect(page).toHaveURL(/#\/friends$/, EVENTUAL);

      await page.goto(`/#/profile/${world.owner.id}`);
      await expect(page.getByRole('heading', { name: 'Profile', level: 1 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Message' })).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'old-profile-link');

      await page.goto(`/#/profile/${world.member.id}`);
      await expect(page).toHaveURL(/#\/settings\/profile$/, EVENTUAL);

      await page.goto(`/#/community/${world.c1.id}/edit?tab=members`);
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/settings/members$`), EVENTUAL);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
      await shot(page, testInfo, 'old-community-edit-link');
    } finally {
      await context.close();
    }
  });

  test('home asked for again while the inbox is still loading: the inbox, not a blank page', async ({ browser, request }) => {
    const user = await registerFreshUser(request);
    await setNewDesign(request, user.token);
    const { page, context } = await openSession(browser, user, WIDE);
    try {
      // The inbox's code arrives when the test says so (the dev server's module, or a build's chunk).
      let release!: () => void;
      const held = new Promise<void>((resolve) => (release = resolve));
      await page.route(/\/InboxScreen[.-]/, async (route) => {
        await held;
        await route.continue();
      });
      await page.goto('/#/');
      await expect(page).toHaveURL(/#\/direct-messages$/, EVENTUAL);
      await page.goto('/#/friends');
      await page.goto('/#/');
      await expect(page).toHaveURL(/#\/direct-messages$/, EVENTUAL);
      release();
      await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible(EVENTUAL);
      await expect(page).toHaveURL(/#\/direct-messages$/);
    } finally {
      await context.close();
    }
  });
});
