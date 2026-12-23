/**
 * Role colour and grouping (#1285) in the new shell on the real routes: a coloured role shown separately gives its
 * holder a group in the member list and a coloured name there and on their message, and an edit of the role shows
 * on the open screen without a reload.
 *
 * Run: scripts/run-e2e.sh lounge-role-colour
 */
import type { Locator } from '@playwright/test';
import { test, expect, API_BASE, openSession, shot, sendTestMessage, deleteWorlds } from './fixtures';
import { loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });
test.afterEach(async ({ request }) => deleteWorlds(request));

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };

/** The drawn colour's strongest channel: the stored colour is moved for contrast, its hue kept. */
async function hueOf(name: Locator): Promise<string> {
  const [r, g, b] = (await name.evaluate((el) => getComputedStyle(el).color)).match(/\d+/g)!.map(Number);
  if (r > g + 40 && r > b + 40) return 'red';
  if (g > r + 40 && g > b + 40) return 'green';
  return `other ${r},${g},${b}`;
}

test('a coloured, grouped role shows in the member list and on a message, live after an edit', async ({ browser, request }, testInfo) => {
  const world = await loungeWorld(request);
  const headers = { Authorization: `Bearer ${world.owner.token}` };
  const roles = `${API_BASE}/roles/community/${world.c1.id}`;
  const created = await request.post(roles, {
    data: { name: 'Painters', actions: ['READ_MESSAGE'], colour: '#ff0000', hoist: true },
    headers,
  });
  expect(created.ok(), await created.text()).toBe(true);
  const roleId = ((await created.json()) as { id: string }).id;
  const assigned = await request.post(`${roles}/assign`, { data: { userId: world.member.id, roleId }, headers });
  expect(assigned.ok(), await assigned.text()).toBe(true);
  await sendTestMessage(request, world.c1.lobbyId, 'painted in red', world.member.token);

  const { context, page } = await openSession(browser, world.member, WIDE);
  try {
    await page.goto(`/#/community/${world.c1.id}/channel/${world.c1.lobbyId}?design=lounge`);
    const message = page.getByRole('article').filter({ hasText: 'painted in red' });
    await expect(message).toBeVisible(EVENTUAL);
    const author = message.getByRole('button', { name: world.member.username, exact: true });
    await expect.poll(() => hueOf(author), EVENTUAL).toBe('red');

    const inList = (heading: string) =>
      page.getByRole('heading', { name: heading }).locator('..').getByText(world.member.username, { exact: true });
    await expect(inList('Painters — 1')).toBeVisible(EVENTUAL);
    await expect.poll(() => hueOf(inList('Painters — 1')), EVENTUAL).toBe('red');
    await shot(page, testInfo, 'role-colour');

    const edited = await request.put(`${roles}/${roleId}`, {
      data: { name: 'Gardeners', colour: '#00ff00' },
      headers,
    });
    expect(edited.ok(), await edited.text()).toBe(true);
    await expect(inList('Gardeners — 1')).toBeVisible(EVENTUAL);
    await expect.poll(() => hueOf(author), EVENTUAL).toBe('green');
    await expect.poll(() => hueOf(inList('Gardeners — 1')), EVENTUAL).toBe('green');
  } finally {
    await context.close();
  }
});
