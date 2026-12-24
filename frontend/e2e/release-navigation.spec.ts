/**
 * Release smoke: where opening a community lands (and moving between its channels), the not-found state, and a
 * private channel hidden from a member who is not on its list.
 *
 * Run: scripts/run-e2e.sh release-navigation
 */
import { randomUUID } from 'node:crypto';
import type { Page } from '@playwright/test';
import { test, expect, TEST_USER, openSession, shot, deleteWorlds, createTestChannel } from './fixtures';
import { chatPath, loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };

const lounge = (page: Page) => page.locator('[data-shell="lounge"]');
const chatHeading = (page: Page, name: string) => page.getByRole('heading', { name: `# ${name}`, level: 1 });
const channelLink = (page: Page, name: string) =>
  page.getByRole('navigation', { name: 'Community', exact: true }).getByRole('link', { name: new RegExp(`^${name}`) });

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('Release smoke: navigation', () => {
  test('opening a community lands in a text channel, then in the one last visited', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const second = await createTestChannel(request, world.c1.id, { name: 'garden' }, world.owner.token);
    const { context, page } = await openSession(browser, TEST_USER);
    try {
      await page.goto(`/#/community/${world.c1.id}`);
      // The first text channel: the `general` that every new community gets.
      await expect(page).toHaveURL(/#\/community\/[\w-]+\/channel\/[\w-]+$/, EVENTUAL);
      await expect(chatHeading(page, 'general')).toBeVisible(EVENTUAL);
      await shot(page, testInfo, '1-landed-in-first-channel');

      // Switch channels from the list, leave, come back: the last-visited one.
      await channelLink(page, 'garden').click();
      await expect(chatHeading(page, 'garden')).toBeVisible(EVENTUAL);
      await channelLink(page, 'lobby').click();
      await expect(chatHeading(page, 'lobby')).toBeVisible(EVENTUAL);
      await channelLink(page, 'garden').click();
      await expect(chatHeading(page, 'garden')).toBeVisible(EVENTUAL);
      await page.goto(`/#/community/${world.c2.id}`);
      await expect(chatHeading(page, 'general')).toBeVisible(EVENTUAL);
      await page.goto(`/#/community/${world.c1.id}`);
      await expect(page).toHaveURL(new RegExp(`/channel/${second.id}$`), EVENTUAL);
      await expect(chatHeading(page, 'garden')).toBeVisible(EVENTUAL);
    } finally {
      await context.close();
    }
  });

  test('a community that does not exist says so, with a way out @smoke', async ({ browser }, testInfo) => {
    const { context, page } = await openSession(browser, TEST_USER);
    try {
      await page.goto(`/#/community/${randomUUID()}`);
      const heading = page.getByRole('heading', { name: "You're not a member of this community" });
      await expect(heading).toBeVisible(EVENTUAL);
      await shot(page, testInfo, '2-community-not-found');
      await page.getByRole('button', { name: 'Go to your communities' }).click();
      await expect(page).toHaveURL(/#\/communities(\?.*)?$/);
      await expect(heading).toHaveCount(0);
      await expect(lounge(page)).toBeAttached();
    } finally {
      await context.close();
    }
  });

  test('a private channel is hidden from a member who is not on its list', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const lobby = chatPath('real', world.c1.id, world.c1.lobbyId);
    const owner = await openSession(browser, TEST_USER);
    const member = await openSession(browser, world.member);
    try {
      // Control: the owner sees it in the list, marked private.
      await owner.page.goto(`/#${lobby}`);
      await expect(channelLink(owner.page, 'staff')).toHaveAccessibleName(/private/i, EVENTUAL);
      await shot(owner.page, testInfo, '4-owner-sees-private-channel');

      await member.page.goto(`/#${lobby}`);
      await expect(channelLink(member.page, 'lobby')).toBeVisible(EVENTUAL);
      await expect(channelLink(member.page, 'staff')).toHaveCount(0);
      await shot(member.page, testInfo, '4-member-list-without-private-channel');

      // Deep link: no access, no name, no composer.
      await member.page.goto(`/#${chatPath('real', world.c1.id, world.c1.staffId!)}`);
      await expect(
        member.page.getByRole('heading', { name: /You don't have access to this channel|Channel not found/ }),
      ).toBeVisible(EVENTUAL);
      await expect(member.page.getByRole('textbox', { name: /^Message #/ })).toHaveCount(0);
      await expect(member.page.getByText(/^#? ?staff$/)).toHaveCount(0);
      await shot(member.page, testInfo, '4-member-deep-link-no-access');
    } finally {
      await owner.context.close();
      await member.context.close();
    }
  });
});
