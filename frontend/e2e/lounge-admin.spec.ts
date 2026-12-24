/**
 * Instance administration in the Lounge (#848 C4) on the real `/admin` routes with the tab's new-design preview:
 * every page renders, and each page's main action works — a tile's link, a ban, a community force-delete, an invite
 * created and deleted, a role created and deleted, a storage recalculation and an instance setting saved (and put
 * back). A plain member sees no page; a phone opens a page from the list.
 *
 * The seeded `testuser` is an instance OWNER, so it may use every page. Each action cleans up after itself.
 *
 * Run: scripts/run-e2e.sh lounge-admin
 */
import type { Page } from '@playwright/test';
import {
  test,
  expect,
  TEST_USER,
  API_BASE,
  openSession,
  shot,
  createTestCommunity,
  generateTestName,
  loginViaApi,
} from './fixtures';
import { goTo, registerFreshUser } from './fixtures/lounge';

test.describe.configure({ timeout: 180_000 });

const EVENTUAL = { timeout: 20_000 };
const PHONE = { width: 390, height: 844 };
const WIDE = { width: 1440, height: 900 };

const auth = (token: string) => ({ Authorization: `Bearer ${token}` });

async function openAdmin(
  browser: Parameters<typeof openSession>[0],
  pagePath: string,
  viewport = WIDE,
  credentials: { username: string; password: string } = TEST_USER,
) {
  const session = await openSession(browser, credentials, viewport);
  await session.page.goto(`/#${pagePath}?design=lounge`);
  await expect(session.page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
  return session;
}

const nav = (page: Page) => page.getByRole('navigation', { name: 'Instance admin sections' });

test.describe('The Lounge instance admin', () => {
  test('every page renders in the Lounge', async ({ browser }, testInfo) => {
    const { page, context } = await openAdmin(browser, '/admin');
    await expect(page.getByRole('heading', { name: 'Dashboard', level: 2 }).first()).toBeVisible(EVENTUAL);
    await expect(page.getByText('Totals')).toBeVisible();
    await shot(page, testInfo, 'dashboard');

    const pages: { path: string; heading: string }[] = [
      { path: '/admin/users', heading: 'Users' },
      { path: '/admin/communities', heading: 'Communities' },
      { path: '/admin/invites', heading: 'Invites' },
      { path: '/admin/roles', heading: 'Roles' },
      { path: '/admin/storage', heading: 'Storage' },
      { path: '/admin/settings', heading: 'Settings' },
    ];
    for (const entry of pages) {
      await goTo(page, entry.path);
      await expect(page.getByRole('heading', { name: entry.heading, level: 2 }).first()).toBeVisible(EVENTUAL);
      await shot(page, testInfo, entry.path.replace('/admin/', 'page-'));
    }
    await context.close();
  });

  test('a dashboard tile opens its page', async ({ browser }) => {
    const { page, context } = await openAdmin(browser, '/admin');
    const tile = page.getByRole('button', { name: /^Users: / });
    await expect(tile).toBeVisible(EVENTUAL);
    await tile.click();
    await expect(page).toHaveURL(/#\/admin\/users$/);
    await expect(page.getByRole('heading', { name: 'Users', level: 2 }).first()).toBeVisible(EVENTUAL);
    await context.close();
  });

  test('the banned-users tile opens the filtered list', async ({ browser }) => {
    const { page, context } = await openAdmin(browser, '/admin');
    const tile = page.getByRole('button', { name: /^Banned users: / });
    await expect(tile).toBeVisible(EVENTUAL);
    await tile.click();
    await expect(page).toHaveURL(/#\/admin\/users\?status=banned$/);
    await expect(page.getByRole('combobox', { name: 'Status' })).toContainText('Banned');
    await context.close();
  });

  test('an admin resets a password and can sign in with it', async ({ browser, request }, testInfo) => {
    const target = await registerFreshUser(request);
    const { token, page, context } = await openAdmin(browser, '/admin/users');
    const search = page.getByPlaceholder('Search users');
    await expect(search).toBeVisible(EVENTUAL);
    await search.fill(target.username);
    await page.getByRole('button', { name: `Actions for ${target.username}` }).click();
    await page.getByRole('menuitem', { name: 'Reset password' }).click();
    const dialog = page.getByRole('dialog', { name: `Reset password for ${target.username}` });
    await expect(dialog).toBeVisible(EVENTUAL);
    await dialog.getByRole('button', { name: 'Generate a password' }).click();
    const field = dialog.getByLabel('New password');
    await expect(field).toHaveAttribute('type', 'text');
    const password = await field.inputValue();
    expect(password).toHaveLength(16);
    await expect(dialog.getByLabel('Confirm password')).toHaveValue(password);
    await dialog.getByRole('button', { name: 'Reset password' }).click();
    await expect(dialog.getByText('Password updated. The user can sign in with it now.')).toBeVisible(EVENTUAL);
    await expect(dialog.getByText(password)).toBeVisible();
    await shot(page, testInfo, 'users-password-reset');
    await dialog.getByRole('button', { name: 'Close' }).click();
    const relogin = await loginViaApi(request, { username: target.username, password });
    expect(relogin.accessToken.length).toBeGreaterThan(0);
    const removed = await request.delete(`${API_BASE}/users/admin/${target.id}`, { headers: auth(token) });
    expect(removed.ok()).toBe(true);
    await context.close();
  });

  test('a non-owner admin sees no owner-only actions', async ({ browser, request }) => {
    const { accessToken: ownerToken } = await loginViaApi(request, TEST_USER);
    const admin = await registerFreshUser(request);
    const roleName = generateTestName('e2e-admin');
    const created = await request.post(`${API_BASE}/roles/instance`, {
      data: { name: roleName, actions: ['READ_USER', 'UPDATE_USER', 'BAN_USER', 'DELETE_USER'] },
      headers: auth(ownerToken),
    });
    expect(created.ok()).toBe(true);
    const role = (await created.json()) as { id: string };
    const assigned = await request.post(`${API_BASE}/roles/instance/${role.id}/assign`, {
      data: { userId: admin.id },
      headers: auth(ownerToken),
    });
    expect(assigned.ok()).toBe(true);
    const target = await registerFreshUser(request);

    const { page, context } = await openAdmin(browser, '/admin/users', WIDE, admin);
    const search = page.getByPlaceholder('Search users');
    await expect(search).toBeVisible(EVENTUAL);
    await search.fill(target.username);
    await page.getByRole('button', { name: `Actions for ${target.username}` }).click();
    await expect(page.getByRole('menuitem', { name: 'Ban user' })).toBeVisible(EVENTUAL);
    await expect(page.getByRole('menuitem', { name: 'Make owner' })).toBeHidden();
    await page.keyboard.press('Escape');
    await search.fill(TEST_USER.username);
    // An owner row offers a non-owner nothing: not the owner role, not the password, not ban or delete.
    await expect(page.getByRole('button', { name: /^Actions for / })).toHaveCount(0, EVENTUAL);

    // The server refuses to delete a role anyone still holds: unassign it first.
    const unassigned = await request.delete(`${API_BASE}/roles/instance/${role.id}/users/${admin.id}`, {
      headers: auth(ownerToken),
    });
    expect(unassigned.ok()).toBe(true);
    const removedRole = await request.delete(`${API_BASE}/roles/instance/${role.id}`, { headers: auth(ownerToken) });
    expect(removedRole.ok()).toBe(true);
    for (const user of [admin, target]) {
      const removed = await request.delete(`${API_BASE}/users/admin/${user.id}`, { headers: auth(ownerToken) });
      expect(removed.ok()).toBe(true);
    }
    await context.close();
  });

  test('a user is banned from the users page', async ({ browser, request }, testInfo) => {
    const target = await registerFreshUser(request);
    const { token, page, context } = await openAdmin(browser, '/admin/users');
    const search = page.getByPlaceholder('Search users');
    await expect(search).toBeVisible(EVENTUAL);
    await search.fill(target.username);
    await expect(page.getByText(`@${target.username}`)).toBeVisible(EVENTUAL);
    await page.getByRole('button', { name: `Actions for ${target.username}` }).click();
    await page.getByRole('menuitem', { name: 'Ban user' }).click();
    const dialog = page.getByRole('dialog', { name: `Ban ${target.username}?` });
    await expect(dialog).toBeVisible(EVENTUAL);
    await shot(page, testInfo, 'users-ban-dialog');
    await dialog.getByRole('button', { name: 'Ban user' }).click();
    await expect
      .poll(async () => {
        const res = await request.get(`${API_BASE}/users/admin/list?search=${target.username}`, { headers: auth(token) });
        const body = (await res.json()) as { users: { id: string; banned: boolean }[] };
        return body.users.find((entry) => entry.id === target.id)?.banned;
      }, EVENTUAL)
      .toBe(true);
    // Put the account back before it is deleted.
    const unban = await request.patch(`${API_BASE}/users/admin/${target.id}/ban`, {
      data: { banned: false },
      headers: auth(token),
    });
    expect(unban.ok()).toBe(true);
    const removed = await request.delete(`${API_BASE}/users/admin/${target.id}`, { headers: auth(token) });
    expect(removed.ok()).toBe(true);
    await context.close();
  });

  test('a community is force-deleted from the communities page', async ({ browser, request }, testInfo) => {
    const { token, page, context } = await openAdmin(browser, '/admin/communities');
    const name = generateTestName('admin-delete');
    const community = await createTestCommunity(request, { name }, token);
    const search = page.getByPlaceholder('Search communities');
    await expect(search).toBeVisible(EVENTUAL);
    await search.fill(name);
    await expect(page.getByRole('button', { name: `Delete ${name}` })).toBeVisible(EVENTUAL);
    await page.getByRole('button', { name: `Delete ${name}` }).click();
    const dialog = page.getByRole('dialog', { name: `Delete ${name}?` });
    await expect(dialog).toBeVisible(EVENTUAL);
    await shot(page, testInfo, 'communities-delete-dialog');
    await dialog.getByRole('textbox', { name: /Community name/ }).fill(name);
    await dialog.getByRole('button', { name: 'Delete community' }).click();
    await expect
      .poll(async () => {
        const res = await request.get(`${API_BASE}/community/${community.id}`, { headers: auth(token) });
        return res.status();
      }, EVENTUAL)
      .toBe(404);
    await context.close();
  });

  test('an invite is created and deleted from the invites page', async ({ browser }, testInfo) => {
    const { page, context } = await openAdmin(browser, '/admin/invites');
    await expect(page.getByRole('heading', { name: 'Invites', level: 2 }).first()).toBeVisible(EVENTUAL);
    const created = page.waitForResponse(
      (res) => res.url().endsWith('/api/invite') && res.request().method() === 'POST',
    );
    await page.getByRole('button', { name: 'Create invite' }).click();
    const dialog = page.getByRole('dialog', { name: 'Create instance invite' });
    await expect(dialog).toBeVisible(EVENTUAL);
    await dialog.getByLabel('Max uses').fill('1');
    await shot(page, testInfo, 'invites-create-dialog');
    await dialog.getByRole('button', { name: 'Create invite' }).click();
    const invite = (await (await created).json()) as { code: string };
    await expect(page.getByRole('dialog', { name: 'Your invite link' })).toBeVisible(EVENTUAL);
    await page.getByRole('button', { name: 'Done' }).click();
    await expect(page.getByRole('dialog', { name: 'Your invite link' })).toBeHidden(EVENTUAL);
    await expect(page.getByText(invite.code, { exact: true })).toBeVisible(EVENTUAL);

    await page.getByRole('button', { name: `Delete invite ${invite.code}` }).click();
    const confirm = page.getByRole('dialog', { name: `Delete invite ${invite.code}?` });
    await expect(confirm).toBeVisible(EVENTUAL);
    await confirm.getByRole('button', { name: 'Delete invite' }).click();
    await expect(page.getByText(invite.code, { exact: true })).toBeHidden(EVENTUAL);
    await context.close();
  });

  test('a role is created on the roles page', async ({ browser, request }, testInfo) => {
    const { page, context, token } = await openAdmin(browser, '/admin/roles');
    await expect(page.getByRole('heading', { name: 'Roles', level: 2 }).first()).toBeVisible(EVENTUAL);
    const name = generateTestName('e2e-role');
    const created = page.waitForResponse(
      (res) => res.url().endsWith('/api/roles/instance') && res.request().method() === 'POST',
    );
    await page.getByRole('button', { name: 'Create role' }).click();
    const dialog = page.getByRole('dialog', { name: 'Create instance role' });
    await expect(dialog).toBeVisible(EVENTUAL);
    await dialog.getByLabel('Role name').fill(name);
    await dialog.getByRole('checkbox', { name: 'View instance stats' }).click();
    await shot(page, testInfo, 'roles-create-dialog');
    await dialog.getByRole('button', { name: 'Create role' }).click();
    const role = (await (await created).json()) as { id: string };
    await expect(page.getByText(`Created ${name}`)).toBeVisible(EVENTUAL);
    // The server lists a custom instance role only once someone holds it, so this test stops at the create and
    // removes the role through the API (the unassigned role cannot be deleted from the page after a reload).
    const removed = await request.delete(`${API_BASE}/roles/instance/${role.id}`, { headers: auth(token) });
    expect(removed.ok()).toBe(true);
    await context.close();
  });

  test('a storage recalculation is sent', async ({ browser }) => {
    const session = await openAdmin(browser, '/admin/storage');
    const { page, context } = session;
    await expect(page.getByRole('heading', { name: 'Storage', level: 2 }).first()).toBeVisible(EVENTUAL);
    const recalculated = page.waitForResponse(
      (res) => /\/api\/storage\/users\/[^/]+\/recalculate$/.test(res.url()) && res.request().method() === 'POST',
    );
    await page.getByRole('button', { name: /^Recalculate storage for / }).first().click();
    expect((await recalculated).ok()).toBe(true);
    await context.close();
  });

  test('an instance setting is saved and put back', async ({ browser, request }) => {
    const { page, context, token } = await openAdmin(browser, '/admin/settings');
    await expect(page.getByRole('heading', { name: 'Settings', level: 2 }).first()).toBeVisible(EVENTUAL);
    const before = await request.get(`${API_BASE}/instance/settings`, { headers: auth(token) });
    const original = (await before.json()) as { description: string | null };
    const marker = generateTestName('admin settings');
    const saved = page.waitForResponse(
      (res) => res.url().endsWith('/api/instance/settings') && res.request().method() === 'PATCH',
    );
    const description = page.getByLabel('Description');
    await description.fill(marker);
    await page.getByRole('button', { name: 'Save changes' }).click();
    expect((await saved).ok()).toBe(true);
    await expect(page.getByRole('region', { name: 'Notifications' }).getByText('Instance settings saved')).toBeVisible(EVENTUAL);
    const after = await request.get(`${API_BASE}/instance/settings`, { headers: auth(token) });
    expect((await after.json()).description).toBe(marker);
    const restored = await request.patch(`${API_BASE}/instance/settings`, {
      data: { description: original.description ?? undefined },
      headers: auth(token),
    });
    expect(restored.ok()).toBe(true);
    await context.close();
  });

  test('a phone opens a page from the list', async ({ browser }) => {
    const { page, context } = await openAdmin(browser, '/admin', PHONE);
    await expect(nav(page).getByRole('button', { name: 'Users' })).toBeVisible(EVENTUAL);
    await nav(page).getByRole('button', { name: 'Users' }).click();
    await expect(page).toHaveURL(/#\/admin\/users$/);
    await expect(page.getByRole('heading', { name: 'Users' })).toBeVisible(EVENTUAL);
    await expect(page.getByRole('button', { name: 'Back' })).toBeVisible();
    await context.close();
  });

  test('a plain member sees no page', async ({ browser, request }) => {
    const member = await registerFreshUser(request);
    const session = await openSession(browser, member, WIDE);
    await session.page.goto('/#/admin?design=lounge');
    await expect(session.page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
    await expect(session.page.getByText("You don't have access")).toBeVisible(EVENTUAL);
    await session.context.close();
  });
});

// No module-level token: every request in these tests uses its own session's token.
