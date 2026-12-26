/**
 * A community's settings in the new shell (#848 C4, U3a part 1) on the real routes, with the tab's new-design preview
 * (``): the owner opens them from the community menu, renames the community, creates and deletes an
 * invite, opens every section in the new shell, and deletes a community by typing its name; a plain
 * member has no menu and no access; a community is created from the dock's sheet.
 *
 * Each test builds its own world (`loungeWorld`: communities owned by the seeded `testuser`, an instance OWNER, with a
 * fresh plain member); the afterEach drops them.
 *
 * Part 2 (#848 C4, U3a part 2): a channel is created from the channel list's "+", renamed from its gear and deleted
 * from Channels; a private channel's member is added and removed; a preset is applied; an admin whose role lacks
 * DELETE_CHANNEL sees no Delete.
 *
 * Part 3 (#848 C4, U3b): a role is created with a permission picked from the searched list, renamed, and deleted; a
 * member is found by search, given a role, and removed.
 *
 * Part 4 (#848 C4, M2): a custom emoji and a soundboard clip are uploaded and deleted; a mention group is made with a
 * member, renamed and deleted; a banned member is unbanned, a timeout removed, and the log records both.
 *
 * Run: scripts/run-e2e.sh lounge-community
 */
import type { APIRequestContext, Locator, Page } from '@playwright/test';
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
  await session.page.goto(`/#${path}`);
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
  name = generateTestName('e2e-role'),
): Promise<void> {
  const created = await request.post(`${API_BASE}/roles/community/${communityId}`, {
    data: { name, actions },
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

interface ApiChannel {
  id: string;
  name: string;
  type: string;
  isPrivate: boolean;
}

async function channelsOf(request: APIRequestContext, token: string, communityId: string): Promise<ApiChannel[]> {
  const res = await request.get(`${API_BASE}/channels/community/${communityId}`, { headers: auth(token) });
  expect(res.ok(), `GET /channels/community: ${res.status()}`).toBe(true);
  return res.json();
}

async function channelMemberIds(request: APIRequestContext, token: string, channelId: string): Promise<string[]> {
  const res = await request.get(`${API_BASE}/channel-membership/channel/${channelId}`, { headers: auth(token) });
  expect(res.ok(), `GET /channel-membership/channel: ${res.status()}`).toBe(true);
  return ((await res.json()) as { userId: string }[]).map((row) => row.userId);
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

  test('Invites: the owner creates one with a use limit and deletes it @smoke', async ({ browser, request }, testInfo) => {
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

  test('Invites: the owner sets a custom link, and someone else opens it in capitals and joins @smoke', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const name = `e2e-${Math.random().toString(36).slice(2, 10)}`;
    const newcomer = await registerFreshUser(request);
    const owner = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/invites`);
    try {
      await owner.page.getByRole('button', { name: 'Set a custom link' }).click();
      const dialog = owner.page.getByRole('dialog', { name: 'Set a custom link' });
      await dialog.getByRole('textbox', { name: 'Link name' }).fill(name);
      await dialog.getByRole('button', { name: 'Save link' }).click();
      await expect(dialog).toBeHidden(EVENTUAL);
      await expect(owner.page.getByText(`/#/join/${name}`)).toBeVisible();
      await shot(owner.page, testInfo, 'custom-link');
    } finally {
      await owner.context.close();
    }

    // The join page is a card on its own, not inside the shell.
    const { context, page } = await openSession(browser, newcomer, WIDE);
    try {
      await page.goto(`/#/join/${name.toUpperCase()}`);
      await page.getByRole('button', { name: 'Accept invite' }).click();
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}`), EVENTUAL);
      await expect(leftIsland(page).getByRole('heading', { name: world.c1.name, level: 2 })).toBeVisible(EVENTUAL);
    } finally {
      await context.close();
    }
  });

  test('a role is given a colour and its own member group, kept across a reload, then cleared', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const name = generateTestName('e2e-colour');
    await giveCommunityRole(request, world.owner.token, world.c1.id, world.owner.id, ['CREATE_MESSAGE'], name);
    const stored = async () => {
      const res = await request.get(`${API_BASE}/roles/community/${world.c1.id}`, { headers: auth(world.owner.token) });
      const { roles } = (await res.json()) as { roles: { name: string; colour: string | null; hoist: boolean }[] };
      const role = roles.find((entry) => entry.name === name);
      return { colour: role?.colour, hoist: role?.hoist };
    };
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/roles`);
    try {
      const editor = page.getByRole('dialog', { name: `Edit ${name}` });
      const grouping = editor.getByRole('switch', { name: 'Show members separately in the member list' });
      const hex = editor.getByRole('textbox', { name: 'Name color (hex)' });
      const open = () => page.getByRole('button', { name: `Edit ${name}` }).click();
      const save = async () => {
        await editor.getByRole('button', { name: 'Save changes' }).click();
        await expect(editor).toBeHidden(EVENTUAL);
      };

      await open();
      await expect(editor.getByRole('radio', { name: 'No color' })).toBeChecked();
      await editor.getByRole('radio', { name: 'Blue' }).check();
      await grouping.click();
      await shot(page, testInfo, 'role-colour');
      await save();
      expect(await stored()).toEqual({ colour: '#6fb1f5', hoist: true });

      await page.reload();
      await open();
      await expect(hex).toHaveValue('#6fb1f5', EVENTUAL);
      await expect(grouping).toBeChecked();
      await editor.getByRole('radio', { name: 'No color' }).check();
      await grouping.click();
      await save();
      expect(await stored()).toEqual({ colour: null, hoist: false });
    } finally {
      await context.close();
    }
  });

  test('every section renders in the new shell', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings`);
    try {
      for (const [name, id] of [
        ['Channels', 'channels'],
        ['Private channels', 'private-channels'],
        ['Roles', 'roles'],
        ['Custom emoji', 'custom-emoji'],
        ['Soundboard', 'soundboard'],
        ['Mention groups', 'mention-groups'],
        ['Members', 'members'],
        ['Invites', 'invites'],
        ['Moderation', 'moderation'],
        ['Overview', 'overview'],
      ] as const) {
        await nav(page).getByRole('button', { name: new RegExp(`^${escapeRe(name)}$`) }).click();
        await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/settings/${id}$`), EVENTUAL);
        await expect(page.getByRole('heading', { name, level: 2 })).toBeVisible(EVENTUAL);
        await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
      }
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
      await dialog.getByRole('textbox', { name: /Community name/ }).fill(doomed.name);
      await shot(page, testInfo, 'delete-community');
      await confirm.click();
      await expect(page).toHaveURL(/#\/direct-messages$/, EVENTUAL);
      const gone = await request.get(`${API_BASE}/community/${doomed.id}`, { headers: auth(world.owner.token) });
      expect([403, 404]).toContain(gone.status());
    } finally {
      await context.close();
    }
  });

  test("a plain member's community menu has only Leave community, and the settings path says they have no access", async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, world.member, `/community/${world.c1.id}`);
    try {
      await expect(leftIsland(page).getByRole('heading', { name: world.c1.name, level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: /community menu/ }).click();
      await expect(page.getByRole('menuitem', { name: 'Leave community' })).toBeVisible();
      await expect(page.getByRole('menuitem', { name: 'Community settings' })).toHaveCount(0);
      await expect(page.getByRole('menuitem', { name: 'Invite people' })).toHaveCount(0);
      await page.keyboard.press('Escape');
      await page.goto(`/#/community/${world.c1.id}/settings`);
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

  test('a user with only the instance Invite Manager role sees no Community settings in the menu', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const inviteManager = await registerFreshUser(request);
    await joinCommunity(request, world.owner.token, world.c1.id, inviteManager.id);
    await giveInstanceRole(request, world.owner.token, inviteManager.id, 'Invite Manager');
    const { context, page } = await openOn(browser, inviteManager, `/community/${world.c1.id}`);
    try {
      await expect(leftIsland(page).getByRole('heading', { name: world.c1.name, level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: /community menu/ }).click();
      await expect(page.getByRole('menuitem', { name: 'Leave community' })).toBeVisible();
      await expect(page.getByRole('menuitem', { name: 'Community settings' })).toHaveCount(0);
      await page.keyboard.press('Escape');
      await page.goto(`/#/community/${world.c1.id}/settings`);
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

test.describe('The Lounge community settings: channels (U3a part 2)', () => {
  test('a channel is created from the list, renamed from its gear, and deleted from Channels @smoke', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}`);
    try {
      await expect(leftIsland(page).getByRole('heading', { name: world.c1.name, level: 2 })).toBeVisible(EVENTUAL);
      await leftIsland(page).getByRole('button', { name: 'Create channel', exact: true }).click();
      const create = page.getByRole('dialog', { name: 'Create channel' });
      await create.getByRole('textbox', { name: /Channel name/ }).fill('  Game Night  ');
      await shot(page, testInfo, 'create-channel');
      await create.getByRole('button', { name: 'Create channel' }).click();
      await expect(create).toBeHidden(EVENTUAL);
      // At wide the community home already shows its first channel: wait for the new channel's own route.
      let created: ApiChannel | undefined;
      await expect
        .poll(async () => {
          created = (await channelsOf(request, world.owner.token, world.c1.id)).find((channel) => channel.name === 'Game Night');
          return created?.id ?? null;
        }, EVENTUAL)
        .not.toBeNull();
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/channel/${created!.id}$`), EVENTUAL);

      // The gear shows on hover or focus (Discord's): hover the row, then press it.
      const row = leftIsland(page).getByRole('link', { name: /^Game Night\b/ });
      await row.hover();
      await leftIsland(page).getByRole('button', { name: 'Edit #Game Night' }).click();
      const editor = page.getByRole('dialog', { name: 'Edit #Game Night' });
      const name = editor.getByRole('textbox', { name: /Channel name/ });
      await name.fill('game-night');
      await editor.getByRole('button', { name: 'Save changes' }).click();
      await expect(editor).toBeHidden(EVENTUAL);
      await expect(leftIsland(page).getByRole('link', { name: /^game-night\b/ })).toBeVisible(EVENTUAL);
      expect((await channelsOf(request, world.owner.token, world.c1.id)).some((channel) => channel.name === 'game-night')).toBe(true);

      await page.goto(`/#/community/${world.c1.id}/settings/channels`);
      await expect(page.getByRole('heading', { name: 'Channels', level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: 'Delete #game-night' }).click();
      const confirm = page.getByRole('dialog', { name: 'Delete #game-night?' });
      await expect(confirm).toContainText('Messages in it will be gone for everyone.');
      await confirm.getByRole('button', { name: 'Delete channel' }).click();
      await expect(confirm).toBeHidden(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Delete #game-night' })).toHaveCount(0, EVENTUAL);
      await expect
        .poll(async () => (await channelsOf(request, world.owner.token, world.c1.id)).some((channel) => channel.id === created!.id), EVENTUAL)
        .toBe(false);
    } finally {
      await context.close();
    }
  });

  test('Private channels: the owner adds a member to the private channel and removes them', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const staffId = world.c1.staffId!;
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/private-channels`);
    try {
      await expect(page.getByRole('heading', { name: 'Private channels', level: 2 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('list', { name: 'Members of #staff' })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: 'Add members' }).click();
      const sheet = page.getByRole('dialog', { name: 'Add members to #staff' });
      await sheet.getByRole('searchbox', { name: 'Search members' }).fill(world.member.username);
      await sheet.getByRole('checkbox', { name: `Select ${world.member.username}` }).check();
      await shot(page, testInfo, 'add-members');
      await sheet.getByRole('button', { name: 'Add', exact: true }).click();
      await expect(sheet).toBeHidden(EVENTUAL);
      await expect(page.getByRole('button', { name: `Remove ${world.member.username}` })).toBeVisible(EVENTUAL);
      expect(await channelMemberIds(request, world.owner.token, staffId)).toContain(world.member.id);

      await page.getByRole('button', { name: `Remove ${world.member.username}` }).click();
      const confirm = page.getByRole('dialog', { name: `Remove ${world.member.username} from #staff?` });
      await confirm.getByRole('button', { name: 'Remove' }).click();
      // The open question hides the page from the accessibility tree: wait for it to close before reading the list.
      await expect(confirm).toBeHidden(EVENTUAL);
      await expect(page.getByRole('button', { name: `Remove ${world.member.username}` })).toHaveCount(0, EVENTUAL);
      await expect.poll(() => channelMemberIds(request, world.owner.token, staffId), EVENTUAL).not.toContain(world.member.id);
    } finally {
      await context.close();
    }
  });

  test('the channel editor applies the Read-only preset', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/channels`);
    try {
      await page.getByRole('button', { name: 'Edit #lobby' }).click();
      const editor = page.getByRole('dialog', { name: 'Edit #lobby' });
      await editor.getByRole('tab', { name: 'Permissions' }).click();
      await editor.getByRole('radio', { name: /Read-only/ }).check();
      await shot(page, testInfo, 'preset');
      await editor.getByRole('button', { name: 'Save changes' }).click();
      await expect(editor).toBeHidden(EVENTUAL);
      const res = await request.get(`${API_BASE}/channels/${world.c1.lobbyId}/overwrites`, { headers: auth(world.owner.token) });
      expect(res.ok(), `GET /channels/:id/overwrites: ${res.status()}`).toBe(true);
      const stored = (await res.json()) as { preset: string; overwrites: { targetType: string; deny: string[] }[] };
      expect(stored.preset).toBe('READ_ONLY');
      expect(stored.overwrites.find((overwrite) => overwrite.targetType === 'EVERYONE')?.deny).toEqual(
        expect.arrayContaining(['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION']),
      );
    } finally {
      await context.close();
    }
  });

  test('two admins editing the same channel at once keep both changes', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const first = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/channels`);
    const second = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/channels`);
    const edit = async (page: Page) => {
      await page.getByRole('button', { name: 'Edit #lobby' }).click();
      const editor = page.getByRole('dialog', { name: 'Edit #lobby' });
      await editor.getByRole('tab', { name: 'Permissions' }).click();
      return editor;
    };
    try {
      const mine = await edit(first.page);
      await mine.getByRole('switch', { name: 'Members can attach files' }).click();

      const theirs = await edit(second.page);
      await theirs.getByRole('button', { name: /Advanced permissions/ }).click();
      await theirs.getByRole('combobox', { name: 'Permissions for' }).click();
      await second.page.getByRole('option', { name: /^@everyone/ }).click();
      await theirs.getByRole('radiogroup', { name: 'Pin messages', exact: true }).getByRole('radio', { name: 'Deny' }).click();
      await theirs.getByRole('button', { name: 'Save changes' }).click();
      await expect(theirs).toBeHidden(EVENTUAL);

      await mine.getByRole('button', { name: 'Save changes' }).click();
      await expect(mine.getByText(/Someone else changed this channel's permissions/)).toBeVisible(EVENTUAL);
      await shot(first.page, testInfo, 'merged');
      await mine.getByRole('button', { name: 'Save changes' }).click();
      await expect(mine).toBeHidden(EVENTUAL);

      const res = await request.get(`${API_BASE}/channels/${world.c1.lobbyId}/overwrites`, { headers: auth(world.owner.token) });
      expect(res.ok(), `GET /channels/:id/overwrites: ${res.status()}`).toBe(true);
      const stored = (await res.json()) as { overwrites: { targetType: string; deny: string[] }[] };
      expect(stored.overwrites.find((overwrite) => overwrite.targetType === 'EVERYONE')?.deny.sort()).toEqual(['ATTACH_FILES', 'PIN_MESSAGE']);
    } finally {
      await first.context.close();
      await second.context.close();
    }
  });

  test('denying a role Send turns the member\'s composer read-only while they watch', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const roleName = generateTestName('e2e-crew');
    await giveCommunityRole(request, world.owner.token, world.c1.id, world.member.id, ['CREATE_MESSAGE', 'READ_CHANNEL'], roleName);
    const member = await openOn(browser, world.member, `/community/${world.c1.id}/channel/${world.c1.lobbyId}`);
    const owner = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/channels`);
    try {
      await expect(member.page.getByRole('textbox', { name: 'Message #lobby' })).toBeVisible(EVENTUAL);
      await owner.page.getByRole('button', { name: 'Edit #lobby' }).click();
      const editor = owner.page.getByRole('dialog', { name: 'Edit #lobby' });
      await editor.getByRole('tab', { name: 'Permissions' }).click();
      await editor.getByRole('button', { name: /Advanced permissions/ }).click();
      await editor.getByRole('combobox', { name: 'Permissions for' }).click();
      await owner.page.getByRole('option', { name: roleName }).click();
      // The default Member role keeps Send, so @everyone is denied it and the member's other role too
      await editor.getByRole('radiogroup', { name: 'Send messages' }).getByRole('radio', { name: 'Deny' }).click();
      await editor.getByRole('combobox', { name: 'Permissions for' }).click();
      await owner.page.getByRole('option', { name: /^@everyone/ }).click();
      await editor.getByRole('radiogroup', { name: 'Send messages' }).getByRole('radio', { name: 'Deny' }).click();
      await shot(owner.page, testInfo, 'advanced');
      await editor.getByRole('button', { name: 'Save changes' }).click();
      await expect(editor).toBeHidden(EVENTUAL);
      await expect(member.page.getByText("You can't send messages in #lobby")).toBeVisible(EVENTUAL);
      await expect(member.page.getByRole('textbox', { name: 'Message #lobby' })).toHaveCount(0);
    } finally {
      await owner.context.close();
      await member.context.close();
    }
  });

  test('allowing a role on a private channel adds it to the member\'s sidebar', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const roleName = generateTestName('e2e-crew');
    await giveCommunityRole(request, world.owner.token, world.c1.id, world.member.id, ['READ_CHANNEL'], roleName);
    const member = await openOn(browser, world.member, `/community/${world.c1.id}`);
    const owner = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/channels`);
    try {
      await expect(leftIsland(member.page).getByRole('link', { name: /lobby/ })).toBeVisible(EVENTUAL);
      await expect(leftIsland(member.page).getByRole('link', { name: /staff/ })).toHaveCount(0);
      await owner.page.getByRole('button', { name: 'Edit #staff' }).click();
      const editor = owner.page.getByRole('dialog', { name: 'Edit #staff' });
      await editor.getByRole('tab', { name: 'Permissions' }).click();
      await editor.getByRole('checkbox', { name: roleName }).check();
      await expect(editor.getByRole('alert')).toContainText('can read everything already posted.');
      await shot(owner.page, testInfo, 'private-role');
      await editor.getByRole('button', { name: 'Save changes' }).click();
      await expect(editor).toBeHidden(EVENTUAL);
      await expect(leftIsland(member.page).getByRole('link', { name: /staff/ })).toBeVisible(EVENTUAL);
    } finally {
      await owner.context.close();
      await member.context.close();
    }
  });

  test('privacy and permissions are saved together: a role denied View never gets in, either way round', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const roleName = generateTestName('e2e-crew');
    await giveCommunityRole(request, world.owner.token, world.c1.id, world.member.id, ['READ_CHANNEL'], roleName);
    const staffId = world.c1.staffId!;
    const read = async (channelId: string) =>
      (await request.get(`${API_BASE}/messages/channel/${channelId}`, { headers: auth(world.member.token) })).status();
    const owner = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/channels`);
    const sent: string[] = [];
    owner.page.on('request', (req) => {
      if (['PATCH', 'PUT'].includes(req.method())) sent.push(req.method());
    });
    const edit = async (name: string) => {
      await owner.page.getByRole('button', { name: `Edit #${name}` }).click();
      const editor = owner.page.getByRole('dialog', { name: `Edit #${name}` });
      await editor.getByRole('tab', { name: 'Permissions' }).click();
      return editor;
    };
    const viewOfCrew = async (editor: Locator, state: 'Deny' | 'Inherit') => {
      await editor.getByRole('button', { name: /Advanced permissions/ }).click();
      await editor.getByRole('combobox', { name: 'Permissions for' }).click();
      await owner.page.getByRole('option', { name: new RegExp(`^${roleName}`) }).click();
      await editor.getByRole('radiogroup', { name: 'View channel' }).getByRole('radio', { name: state }).click();
    };
    try {
      // Private to public, with the role denied in the same save
      expect(await read(staffId)).toBe(403);
      let editor = await edit('staff');
      await editor.getByRole('switch', { name: /Private channel/ }).click();
      await viewOfCrew(editor, 'Deny');
      await editor.getByRole('button', { name: 'Save changes' }).click();
      await expect(editor).toBeHidden(EVENTUAL);
      expect(sent).toEqual(['PUT']);
      expect(await read(staffId)).toBe(403);

      // And back: Private on, the deny lifted. The dialog says how many on its list stay.
      editor = await edit('staff');
      await editor.getByRole('switch', { name: /Private channel/ }).click();
      await expect(editor.getByRole('alert')).toContainText('already on its list');
      await expect(editor.getByRole('alert')).toContainText('The instance owner always sees it.');
      await viewOfCrew(editor, 'Inherit');
      // The Save stays in view however long the page is
      await expect(editor.getByRole('button', { name: 'Save changes' })).toBeInViewport({ ratio: 1 });
      await shot(owner.page, testInfo, 'private-again');
      await editor.getByRole('button', { name: 'Save changes' }).click();
      await expect(editor).toBeHidden(EVENTUAL);
      expect(sent).toEqual(['PUT', 'PUT']);
      expect(await read(staffId)).toBe(403);
    } finally {
      await owner.context.close();
    }
  });

  test('an admin whose role lacks DELETE_CHANNEL can edit channels but sees no Delete', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const admin = await registerFreshUser(request);
    await joinCommunity(request, world.owner.token, world.c1.id, admin.id);
    await giveCommunityRole(request, world.owner.token, world.c1.id, admin.id, ['CREATE_CHANNEL', 'UPDATE_CHANNEL', 'READ_CHANNEL']);
    const { context, page } = await openOn(browser, admin, `/community/${world.c1.id}/settings/channels`);
    try {
      await expect(page.getByRole('heading', { name: 'Channels', level: 2 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Edit #lobby' })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Move #lobby up' })).toBeVisible();
      await expect(page.getByRole('button', { name: /^Delete / })).toHaveCount(0);
      // The list's gear and "+" follow the same gates.
      await page.goto(`/#/community/${world.c1.id}`);
      await expect(leftIsland(page).getByRole('button', { name: 'Create channel', exact: true })).toBeVisible(EVENTUAL);
      await expect(leftIsland(page).getByRole('button', { name: 'Edit #lobby' })).toBeAttached();
    } finally {
      await context.close();
    }
  });
});

// ---------------------------------------------------------------------------------------------------------------
// Part 3: Roles and Members (U3b)

interface ApiRole {
  id: string;
  name: string;
  actions: string[];
  isDefault: boolean;
}

async function rolesOf(request: APIRequestContext, token: string, communityId: string): Promise<ApiRole[]> {
  const res = await request.get(`${API_BASE}/roles/community/${communityId}`, { headers: auth(token) });
  expect(res.ok(), `GET /roles/community: ${res.status()}`).toBe(true);
  return ((await res.json()) as { roles: ApiRole[] }).roles;
}

async function userRoleIds(request: APIRequestContext, token: string, communityId: string, userId: string): Promise<string[]> {
  const res = await request.get(`${API_BASE}/roles/user/${userId}/community/${communityId}`, { headers: auth(token) });
  expect(res.ok(), `GET /roles/user: ${res.status()}`).toBe(true);
  return ((await res.json()) as { roles: ApiRole[] }).roles.map((role) => role.id);
}

async function memberIdsOf(request: APIRequestContext, token: string, communityId: string): Promise<string[]> {
  const res = await request.get(`${API_BASE}/membership/community/${communityId}?limit=100`, { headers: auth(token) });
  expect(res.ok(), `GET /membership/community: ${res.status()}`).toBe(true);
  return ((await res.json()) as { members: { userId: string }[] }).members.map((member) => member.userId);
}

test.describe('The Lounge community settings: Roles and Members (U3b)', () => {
  test('the owner creates a role with a searched permission, renames it, and deletes it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/roles`);
    try {
      await expect(page.getByRole('heading', { name: 'Roles', level: 2 })).toBeVisible(EVENTUAL);
      await expect(nav(page).getByRole('button', { name: /^Roles/ })).toHaveAttribute('aria-current');

      await page.getByRole('button', { name: 'Create role' }).click();
      const editor = page.getByRole('dialog', { name: 'Create role' });
      await editor.getByRole('textbox', { name: /Role name/ }).fill('Event night');
      await editor.getByRole('searchbox', { name: 'Search permissions' }).fill('ban');
      await editor.getByRole('switch', { name: 'Ban users', exact: true }).click();
      await shot(page, testInfo, 'role-create');
      await editor.getByRole('button', { name: 'Create role' }).click();
      await expect(editor).toBeHidden(EVENTUAL);

      let created: ApiRole | undefined;
      await expect
        .poll(async () => {
          created = (await rolesOf(request, world.owner.token, world.c1.id)).find((role) => role.name === 'Event night');
          return created?.actions ?? null;
        }, EVENTUAL)
        .toEqual(['BAN_USER']);
      const rolesList = page.getByRole('list', { name: 'Roles' });
      await expect(rolesList.getByText('Event night', { exact: true })).toBeVisible(EVENTUAL);

      await page.getByRole('button', { name: 'Edit Event night' }).click();
      const edit = page.getByRole('dialog', { name: 'Edit Event night' });
      await edit.getByRole('textbox', { name: /Role name/ }).fill('Game night');
      await edit.getByRole('switch', { name: 'Kick users', exact: true }).click();
      await edit.getByRole('button', { name: 'Save changes' }).click();
      await expect(edit).toBeHidden(EVENTUAL);
      await expect
        .poll(async () => {
          const role = (await rolesOf(request, world.owner.token, world.c1.id)).find((entry) => entry.name === 'Game night');
          return role?.actions ?? null;
        }, EVENTUAL)
        .toEqual(expect.arrayContaining(['BAN_USER', 'KICK_USER']));

      await page.getByRole('button', { name: 'Delete Game night' }).click();
      const confirm = page.getByRole('dialog', { name: 'Delete Game night?' });
      await confirm.getByRole('button', { name: 'Delete role' }).click();
      await expect(confirm).toBeHidden(EVENTUAL);
      await expect.poll(async () => (await rolesOf(request, world.owner.token, world.c1.id)).some((role) => role.name === 'Game night'), EVENTUAL).toBe(false);
    } finally {
      await context.close();
    }
  });

  test('a member is found by search, given a role, and kicked', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/members`);
    try {
      await expect(page.getByRole('heading', { name: 'Members', level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('searchbox', { name: 'Search members' }).fill(world.member.username);
      await expect(page.getByText('1 of 2 members')).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: `More for ${world.member.username}` }).click();
      await page.getByRole('menuitem', { name: 'Change roles' }).click();
      const roles = page.getByRole('dialog', { name: `Change roles for ${world.member.username}` });
      const moderator = roles.getByRole('switch', { name: 'Moderator', exact: true });
      await expect(moderator).toBeVisible(EVENTUAL);
      await moderator.click();
      await shot(page, testInfo, 'member-roles');
      await roles.getByRole('button', { name: 'Save changes' }).click();
      await expect(roles).toBeHidden(EVENTUAL);
      const moderatorId = (await rolesOf(request, world.owner.token, world.c1.id)).find((role) => role.name === 'Moderator')!.id;
      await expect.poll(() => userRoleIds(request, world.owner.token, world.c1.id, world.member.id), EVENTUAL).toContain(moderatorId);

      await page.getByRole('button', { name: `More for ${world.member.username}` }).click();
      // Kick stands in for "Remove from community" wherever it is allowed.
      await page.getByRole('menuitem', { name: 'Kick', exact: true }).click();
      const confirm = page.getByRole('dialog', { name: `Kick ${world.member.username}` });
      await confirm.getByRole('button', { name: 'Kick user' }).click();
      await expect(confirm).toBeHidden(EVENTUAL);
      await expect.poll(async () => memberIdsOf(request, world.owner.token, world.c1.id), EVENTUAL).not.toContain(world.member.id);
    } finally {
      await context.close();
    }
  });
});

// ---------------------------------------------------------------------------------------------------------------
// Part 4: Custom emoji, Soundboard, Mention groups and Moderation (M2)

/** A real 1x1 PNG: the upload validator checks the bytes against the declared MIME type. */
const PNG_1X1 = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==',
  'base64',
);

/** One second of silence as a valid 8-bit mono WAV (the upload probes its length). */
function silentWav(seconds = 1, rate = 8000): Buffer {
  const samples = seconds * rate;
  const bytes = Buffer.alloc(44 + samples);
  bytes.write('RIFF', 0);
  bytes.writeUInt32LE(36 + samples, 4);
  bytes.write('WAVE', 8);
  bytes.write('fmt ', 12);
  bytes.writeUInt32LE(16, 16);
  bytes.writeUInt16LE(1, 20);
  bytes.writeUInt16LE(1, 22);
  bytes.writeUInt32LE(rate, 24);
  bytes.writeUInt32LE(rate, 28);
  bytes.writeUInt16LE(1, 32);
  bytes.writeUInt16LE(8, 34);
  bytes.write('data', 36);
  bytes.writeUInt32LE(samples, 40);
  Buffer.alloc(samples, 128).copy(bytes, 44);
  return bytes;
}

async function emojiNames(request: APIRequestContext, token: string, communityId: string): Promise<string[]> {
  const res = await request.get(`${API_BASE}/custom-emoji/community/${communityId}`, { headers: auth(token) });
  expect(res.ok(), `GET /custom-emoji/community: ${res.status()}`).toBe(true);
  return ((await res.json()) as { name: string }[]).map((entry) => entry.name);
}

async function soundNames(request: APIRequestContext, token: string, communityId: string): Promise<string[]> {
  const res = await request.get(`${API_BASE}/soundboard/community/${communityId}`, { headers: auth(token) });
  expect(res.ok(), `GET /soundboard/community: ${res.status()}`).toBe(true);
  return ((await res.json()) as { name: string }[]).map((entry) => entry.name);
}

async function aliasGroupNames(request: APIRequestContext, token: string, communityId: string): Promise<string[]> {
  const res = await request.get(`${API_BASE}/alias-groups/community/${communityId}`, { headers: auth(token) });
  expect(res.ok(), `GET /alias-groups/community: ${res.status()}`).toBe(true);
  return ((await res.json()) as { name: string }[]).map((entry) => entry.name);
}

test.describe('The Lounge community settings: emoji, soundboard, mention groups and moderation (M2)', () => {
  test('Custom emoji: the owner uploads one and deletes it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/custom-emoji`);
    try {
      await expect(page.getByRole('heading', { name: 'Custom emoji', level: 2 })).toBeVisible(EVENTUAL);
      await page.locator('input[type="file"][aria-label="Emoji image"]').setInputFiles({ name: 'party.png', mimeType: 'image/png', buffer: PNG_1X1 });
      await page.getByRole('textbox', { name: 'Shortcode' }).fill('party_ball');
      await page.getByRole('button', { name: 'Add emoji' }).click();
      const table = page.getByRole('table', { name: 'Custom emoji' });
      await expect(table.getByText(':party_ball:', { exact: true })).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'custom-emoji');
      expect(await emojiNames(request, world.owner.token, world.c1.id)).toContain('party_ball');

      await page.getByRole('button', { name: 'Delete :party_ball:' }).click();
      const confirm = page.getByRole('dialog', { name: 'Delete :party_ball:?' });
      await confirm.getByRole('button', { name: 'Delete emoji' }).click();
      await expect(confirm).toBeHidden(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Delete :party_ball:' })).toHaveCount(0, EVENTUAL);
      await expect.poll(() => emojiNames(request, world.owner.token, world.c1.id), EVENTUAL).not.toContain('party_ball');
    } finally {
      await context.close();
    }
  });

  test('Soundboard: the owner adds a clip with an emoji and deletes it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/soundboard`);
    try {
      await expect(page.getByRole('heading', { name: 'Soundboard', level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: 'Add sound' }).click();
      const dialog = page.getByRole('dialog', { name: 'Add sound' });
      await dialog.locator('input[type="file"]').setInputFiles({ name: 'horn.wav', mimeType: 'audio/wav', buffer: silentWav() });
      await dialog.getByRole('textbox', { name: 'Name' }).fill('Air horn');
      await dialog.getByRole('textbox', { name: 'Emoji (optional)' }).fill('📯');
      await dialog.getByRole('button', { name: 'Add sound' }).click();
      await expect(dialog).toBeHidden(EVENTUAL);
      const table = page.getByRole('table', { name: 'Soundboard' });
      await expect(table.getByText('Air horn', { exact: true })).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'soundboard');
      expect(await soundNames(request, world.owner.token, world.c1.id)).toContain('Air horn');

      await page.getByRole('button', { name: 'Delete Air horn' }).click();
      const confirm = page.getByRole('dialog', { name: 'Delete Air horn?' });
      await confirm.getByRole('button', { name: 'Delete sound' }).click();
      await expect(confirm).toBeHidden(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Delete Air horn' })).toHaveCount(0, EVENTUAL);
      await expect.poll(() => soundNames(request, world.owner.token, world.c1.id), EVENTUAL).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test('Mention groups: the owner creates one with a member, renames it and deletes it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/mention-groups`);
    try {
      await expect(page.getByRole('heading', { name: 'Mention groups', level: 2 })).toBeVisible(EVENTUAL);
      await page.getByRole('button', { name: 'Create group' }).click();
      let sheet = page.getByRole('dialog', { name: 'Create mention group' });
      await sheet.getByRole('textbox', { name: 'Group name' }).fill('designers');
      await sheet.getByRole('searchbox', { name: 'Search members' }).fill(world.member.username);
      await sheet.getByRole('checkbox', { name: world.member.username, exact: true }).check();
      await shot(page, testInfo, 'mention-group-create');
      await sheet.getByRole('button', { name: 'Create group' }).click();
      await expect(sheet).toBeHidden(EVENTUAL);
      await expect(page.getByRole('list', { name: 'Mention groups' })).toContainText('@designers');
      expect(await aliasGroupNames(request, world.owner.token, world.c1.id)).toContain('designers');

      await page.getByRole('button', { name: 'Edit @designers' }).click();
      sheet = page.getByRole('dialog', { name: 'Edit @designers' });
      await expect(sheet.getByRole('checkbox', { name: world.member.username, exact: true })).toBeChecked(EVENTUAL);
      await sheet.getByRole('textbox', { name: 'Group name' }).fill('artists');
      await sheet.getByRole('button', { name: 'Save changes' }).click();
      await expect(sheet).toBeHidden(EVENTUAL);
      await expect(page.getByRole('list', { name: 'Mention groups' })).toContainText('@artists');
      await expect.poll(() => aliasGroupNames(request, world.owner.token, world.c1.id), EVENTUAL).toEqual(['artists']);

      await page.getByRole('button', { name: 'Delete @artists' }).click();
      const confirm = page.getByRole('dialog', { name: 'Delete @artists?' });
      await confirm.getByRole('button', { name: 'Delete group' }).click();
      await expect(confirm).toBeHidden(EVENTUAL);
      await expect.poll(() => aliasGroupNames(request, world.owner.token, world.c1.id), EVENTUAL).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test('Moderation: the owner unbans and removes a timeout, and the log names the actions', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const timedOut = await registerFreshUser(request);
    await joinCommunity(request, world.owner.token, world.c1.id, timedOut.id);
    const banned = await request.post(`${API_BASE}/moderation/ban/${world.c1.id}/${world.member.id}`, {
      data: { reason: 'Spam' },
      headers: auth(world.owner.token),
    });
    expect(banned.ok(), `POST /moderation/ban: ${banned.status()} ${await banned.text()}`).toBe(true);
    const timeout = await request.post(`${API_BASE}/moderation/timeout/${world.c1.id}/${timedOut.id}`, {
      data: { durationSeconds: 600, reason: 'Cooling off' },
      headers: auth(world.owner.token),
    });
    expect(timeout.ok(), `POST /moderation/timeout: ${timeout.status()} ${await timeout.text()}`).toBe(true);
    const { context, page } = await openOn(browser, TEST_USER, `/community/${world.c1.id}/settings/moderation`);
    try {
      await expect(page.getByRole('heading', { name: 'Moderation', level: 2 })).toBeVisible(EVENTUAL);
      const bans = page.getByRole('list', { name: 'Banned people' });
      await expect(bans).toContainText(world.member.username, EVENTUAL);
      await expect(bans).toContainText('Reason: Spam');
      const timeouts = page.getByRole('list', { name: 'Timed out people' });
      await expect(timeouts).toContainText(timedOut.username, EVENTUAL);
      const log = page.getByRole('list', { name: 'Moderation log' });
      await expect(log).toContainText(`Ban: ${world.member.username}`, EVENTUAL);
      await shot(page, testInfo, 'moderation');

      await bans.getByRole('button', { name: 'Unban' }).click();
      let dialog = page.getByRole('dialog', { name: `Unban ${world.member.username}?` });
      await dialog.getByRole('textbox', { name: 'Reason (optional)' }).fill('appeal accepted');
      await dialog.getByRole('button', { name: 'Unban' }).click();
      await expect(dialog).toBeHidden(EVENTUAL);
      await expect(page.getByText('No one is banned.')).toBeVisible(EVENTUAL);
      // The log refreshes on screen after the action, not only through the API.
      await expect(log).toContainText(`Unban: ${world.member.username}`, EVENTUAL);

      await timeouts.getByRole('button', { name: 'Remove' }).click();
      dialog = page.getByRole('dialog', { name: `Remove ${timedOut.username}'s timeout?` });
      await dialog.getByRole('button', { name: 'Remove timeout' }).click();
      await expect(dialog).toBeHidden(EVENTUAL);
      await expect(page.getByText('No active timeouts.')).toBeVisible(EVENTUAL);
      await expect(log).toContainText(`Timeout removed: ${timedOut.username}`, EVENTUAL);

      const res = await request.get(`${API_BASE}/moderation/logs/${world.c1.id}?limit=100`, { headers: auth(world.owner.token) });
      expect(res.ok(), `GET /moderation/logs: ${res.status()}`).toBe(true);
      const { logs } = (await res.json()) as { logs: { action: string }[] };
      expect(logs.map((entry) => entry.action)).toEqual(expect.arrayContaining(['BAN_USER', 'UNBAN_USER', 'TIMEOUT_USER', 'REMOVE_TIMEOUT']));
    } finally {
      await context.close();
    }
  });
});
