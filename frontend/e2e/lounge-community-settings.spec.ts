/**
 * A community's settings in the new shell (#848 C4, U3a part 1) on the real routes, with the tab's new-design preview
 * (`?design=lounge`): the owner opens them from the community menu, renames the community, creates and deletes an
 * invite, follows a not-yet-converted section to the classic page, and deletes a community by typing its name; a plain
 * member has no menu and no access; a community is created from the dock's sheet.
 *
 * Each test builds its own world (`loungeWorld`: communities owned by the seeded `testuser`, an instance OWNER, with a
 * fresh plain member); the afterEach drops them.
 *
 * Run: scripts/run-e2e.sh lounge-community
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, TEST_USER, API_BASE, openSession, shot, createTestCommunity, generateTestName, deleteWorlds } from './fixtures';
import { loungeWorld, registerFreshUser } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const PHONE = { width: 390, height: 844 };
const WIDE = { width: 1440, height: 900 };

const auth = (token: string) => ({ Authorization: `Bearer ${token}` });
const nav = (page: Page) => page.getByRole('navigation', { name: 'Settings sections', exact: true });
const leftIsland = (page: Page) => page.getByRole('navigation', { name: 'Community', exact: true });
const escapeRe = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** A session of `user` on `path` with this tab's new-design preview, once the new shell shows. */
async function openOn(
  browser: Parameters<typeof openSession>[0],
  user: { username: string; password: string },
  path: string,
  viewport = WIDE,
) {
  const session = await openSession(browser, user, viewport);
  await session.page.goto(`/#${path}?design=lounge`);
  await expect(session.page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
  return session;
}

async function invitesOf(request: APIRequestContext, token: string, communityId: string): Promise<{ code: string; maxUses: number | null }[]> {
  const res = await request.get(`${API_BASE}/invite?communityId=${communityId}`, { headers: auth(token) });
  expect(res.ok(), `GET /invite: ${res.status()}`).toBe(true);
  return res.json();
}

/** Adds a fresh user to a community as a plain member. */
async function joinCommunity(request: APIRequestContext, ownerToken: string, communityId: string, userId: string): Promise<void> {
  const res = await request.post(`${API_BASE}/membership`, {
    data: { userId, communityId },
    headers: auth(ownerToken),
  });
  expect(res.ok(), `POST /membership: ${res.status()} ${await res.text()}`).toBe(true);
}

/** Creates a community role and assigns it to a member (both with the owner's token). */
async function giveCommunityRole(
  request: APIRequestContext,
  ownerToken: string,
  communityId: string,
  userId: string,
  actions: string[],
): Promise<void> {
  const created = await request.post(`${API_BASE}/roles/community/${communityId}`, {
    data: { name: generateTestName('e2e-role'), actions },
    headers: auth(ownerToken),
  });
  expect(created.ok(), `POST /roles/community: ${created.status()} ${await created.text()}`).toBe(true);
  const role = (await created.json()) as { id: string };
  const assigned = await request.post(`${API_BASE}/roles/community/${communityId}/assign`, {
    data: { userId, roleId: role.id },
    headers: auth(ownerToken),
  });
  expect(assigned.ok(), `POST /roles/community/assign: ${assigned.status()} ${await assigned.text()}`).toBe(true);
}

/** Assigns an instance role by name to a user, creating the invite-manager role if the stack has no such seed. */
async function giveInstanceRole(
  request: APIRequestContext,
  ownerToken: string,
  userId: string,
  name: string,
): Promise<void> {
  const listed = await request.get(`${API_BASE}/roles/instance/all`, { headers: auth(ownerToken) });
  expect(listed.ok(), `GET /roles/instance/all: ${listed.status()}`).toBe(true);
  const roles = (await listed.json()) as { id: string; name: string }[];
  let role = roles.find((entry) => entry.name === name);
  if (!role) {
    const created = await request.post(`${API_BASE}/roles/instance`, {
      data: {
        name,
        actions: ['READ_INSTANCE_INVITE', 'CREATE_INSTANCE_INVITE', 'DELETE_INSTANCE_INVITE', 'UPDATE_INSTANCE_INVITE'],
      },
      headers: auth(ownerToken),
    });
    expect(created.ok(), `POST /roles/instance: ${created.status()} ${await created.text()}`).toBe(true);
    role = (await created.json()) as { id: string; name: string };
  }
  const assigned = await request.post(`${API_BASE}/roles/instance/${role.id}/assign`, {
    data: { userId },
    headers: auth(ownerToken),
  });
  expect(assigned.ok(), `POST /roles/instance/assign: ${assigned.status()} ${await assigned.text()}`).toBe(true);
}

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge community settings', () => {
  test('the owner opens them from the community menu and renames the community; Back returns to it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}`);
    try {
      await page.getByRole('button', { name: `${world.c1.name}, community menu` }).click();
      await page.getByRole('menuitem', { name: 'Community settings' }).click();
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/settings$`), EVENTUAL);
      const name = page.getByRole('textbox', { name: /Community name/ });
      await expect(name).toHaveValue(world.c1.name, EVENTUAL);
      await shot(page, testInfo, 'overview');

      const renamed = `${world.c1.name} renamed`;
      await name.fill(renamed);
      await expect(page.getByText('1 unsaved change')).toBeVisible();
      await page.getByRole('button', { name: 'Save changes' }).click();
      await expect(page.getByText('1 unsaved change')).toBeHidden(EVENTUAL);
      const saved = await request.get(`${API_BASE}/community/${world.c1.id}`, { headers: auth(world.owner.token) });
      expect((await saved.json()).name).toBe(renamed);

      // Back to where settings were opened from: the community (at wide its home shows its first channel).
      await nav(page).getByRole('button', { name: `Back to ${renamed}` }).click();
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}(/channel/[^/]+)?$`), EVENTUAL);
      await expect(leftIsland(page).getByRole('heading', { name: renamed, level: 2 })).toBeVisible(EVENTUAL);
    } finally {
      await context.close();
    }
  });

  test('Invites: the owner creates one with a use limit and deletes it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/invites`);
    try {
      await expect(page.getByRole('heading', { name: 'Invites', level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: 'Create invite' }).click();
      const dialog = page.getByRole('dialog', { name: 'Create an invite' });
      await dialog.getByRole('combobox', { name: 'Max number of uses' }).click();
      await page.getByRole('option', { name: '5 uses', exact: true }).click();
      await dialog.getByRole('button', { name: 'Create invite' }).click();
      const created = page.getByRole('dialog', { name: 'Your invite link' });
      await expect(created).toContainText('/#/join/', EVENTUAL);
      await shot(page, testInfo, 'invite-created');

      const [invite] = await invitesOf(request, world.owner.token, world.c1.id);
      expect(invite.maxUses).toBe(5);
      await expect(created).toContainText(invite.code);
      await created.getByRole('button', { name: 'Done' }).click();

      const table = page.getByRole('table', { name: 'Invites' });
      await expect(table.getByText(invite.code, { exact: true })).toBeVisible(EVENTUAL);
      await expect(table.getByText('0 of 5 uses')).toBeVisible();
      await page.getByRole('button', { name: `Delete invite ${invite.code}` }).click();
      await page.getByRole('dialog', { name: 'Delete this invite?' }).getByRole('button', { name: 'Delete invite' }).click();
      await expect(table).toHaveCount(0, EVENTUAL);
      await expect(page.getByText('No invites yet. Create one to bring people in.')).toBeVisible();
      expect(await invitesOf(request, world.owner.token, world.c1.id)).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test('a section the new shell has not converted opens the classic page on its tab', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings`);
    try {
      await nav(page).getByRole('button', { name: 'Roles, opens the classic settings page' }).click();
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/edit\\?tab=roles$`), EVENTUAL);
      await expect(page.locator('[data-shell="lounge"]')).toHaveCount(0, EVENTUAL);
      await expect(page.getByRole('tab', { name: 'Roles', exact: true })).toHaveAttribute('aria-selected', 'true', EVENTUAL);
    } finally {
      await context.close();
    }
  });

  test('Delete community: the name typed, then it is gone for good and the owner lands home', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const doomed = await createTestCommunity(request, { name: generateTestName('lng-doomed') }, world.owner.token);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${doomed.id}/settings/overview`);
    try {
      await nav(page).getByRole('button', { name: 'Delete community' }).click();
      const dialog = page.getByRole('dialog', { name: `Delete ${doomed.name}?` });
      const confirm = dialog.getByRole('button', { name: 'Delete community' });
      await expect(confirm).toBeDisabled();
      await dialog.getByRole('textbox', { name: /Type the community's name/ }).fill(doomed.name);
      await shot(page, testInfo, 'delete-community');
      await confirm.click();
      await expect(page).toHaveURL(/#\/$/, EVENTUAL);
      const gone = await request.get(`${API_BASE}/community/${doomed.id}`, { headers: auth(world.owner.token) });
      expect([403, 404]).toContain(gone.status());
    } finally {
      await context.close();
    }
  });

  test('a plain member has no community menu, and the settings path says they have no access', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, world.member, `/community/${world.c1.id}`);
    try {
      await expect(leftIsland(page).getByRole('heading', { name: world.c1.name, level: 2 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: /community menu/ })).toHaveCount(0);
      await page.goto(`/#/community/${world.c1.id}/settings?design=lounge`);
      await expect(page.getByText("You don't have access to this community's settings.")).toBeVisible(EVENTUAL);
      await expect(nav(page).getByRole('button', { name: 'Delete community' })).toHaveCount(0);
    } finally {
      await context.close();
    }
  });

  test('a community admin manages Overview and Invites, but sees no Delete community', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const admin = await registerFreshUser(request);
    await joinCommunity(request, world.owner.token, world.c1.id, admin.id);
    await giveCommunityRole(request, world.owner.token, world.c1.id, admin.id, ['UPDATE_COMMUNITY', 'CREATE_INVITE']);
    const { context, page } = await openOn(browser, admin, `/community/${world.c1.id}`);
    try {
      await expect(leftIsland(page).getByRole('heading', { name: world.c1.name, level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: `${world.c1.name}, community menu` }).click();
      await page.getByRole('menuitem', { name: 'Community settings' }).click();
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/settings$`), EVENTUAL);
      const name = page.getByRole('textbox', { name: /Community name/ });
      await expect(name).toHaveValue(world.c1.name, EVENTUAL);
      await expect(nav(page).getByRole('button', { name: 'Overview' })).toBeVisible();
      await expect(nav(page).getByRole('button', { name: 'Delete community' })).toHaveCount(0);

      const renamed = `${world.c1.name} admin`;
      await name.fill(renamed);
      await page.getByRole('button', { name: 'Save changes' }).click();
      await expect(page.getByText('1 unsaved change')).toBeHidden(EVENTUAL);
      const saved = await request.get(`${API_BASE}/community/${world.c1.id}`, { headers: auth(admin.token) });
      expect((await saved.json()).name).toBe(renamed);

      await nav(page).getByRole('button', { name: /^Invites/ }).click();
      await expect(page.getByRole('heading', { name: 'Invites', level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: 'Create invite' }).click();
      const dialog = page.getByRole('dialog', { name: 'Create an invite' });
      await dialog.getByRole('button', { name: 'Create invite' }).click();
      await expect(page.getByRole('dialog', { name: 'Your invite link' })).toContainText('/#/join/', EVENTUAL);
      await shot(page, testInfo, 'community-admin');
      expect((await invitesOf(request, admin.token, world.c1.id)).length).toBeGreaterThan(0);
    } finally {
      await context.close();
    }
  });

  test('a user with only the instance Invite Manager role sees no Community settings', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const inviteManager = await registerFreshUser(request);
    await joinCommunity(request, world.owner.token, world.c1.id, inviteManager.id);
    await giveInstanceRole(request, world.owner.token, inviteManager.id, 'Invite Manager');
    const { context, page } = await openOn(browser, inviteManager, `/community/${world.c1.id}`);
    try {
      await expect(leftIsland(page).getByRole('heading', { name: world.c1.name, level: 2 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: /community menu/ })).toHaveCount(0);
      await page.goto(`/#/community/${world.c1.id}/settings?design=lounge`);
      await expect(page.getByText("You don't have access to this community's settings.")).toBeVisible(EVENTUAL);
      await expect(nav(page).getByRole('button', { name: 'Delete community' })).toHaveCount(0);
    } finally {
      await context.close();
    }
  });

  test('at 390 px a community is created from the dock sheet and opens', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}`, PHONE);
    let createdId: string | null = null;
    try {
      await page.getByRole('navigation', { name: 'Communities', exact: true }).getByRole('button', { name: 'All communities', exact: true }).click();
      await page.getByRole('dialog', { name: 'All communities', exact: true }).getByRole('link', { name: 'Create a community', exact: true }).click();
      await expect(page).toHaveURL(/#\/community\/create$/, EVENTUAL);
      const name = generateTestName('lng-new');
      await page.getByRole('textbox', { name: /Community name/ }).fill(name);
      await shot(page, testInfo, 'create-community');
      await page.getByRole('button', { name: 'Create community' }).click();
      await expect(page).toHaveURL(/#\/community\/[0-9a-f-]{36}$/, EVENTUAL);
      createdId = /#\/community\/([0-9a-f-]{36})$/.exec(page.url())?.[1] ?? null;
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
      await expect(leftIsland(page).getByRole('heading', { name: new RegExp(`^${escapeRe(name)}$`), level: 2 })).toBeVisible(EVENTUAL);
    } finally {
      if (createdId !== null) await request.delete(`${API_BASE}/community/${createdId}`, { headers: auth(world.owner.token) });
      await context.close();
    }
  });
});
