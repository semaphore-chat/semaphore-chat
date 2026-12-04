/**
 * The Lounge's channel search, communities list and not-found page (#848 C4), on the real routes and the real
 * backend (the new design on for this tab through `?design=lounge`):
 *
 *   - typing in the full-screen search finds a seeded message and choosing it jumps to that message in the channel;
 *   - `/communities` lists the user's communities;
 *   - an unknown path shows the Lounge's not-found page, not the classic one.
 *
 * Each test builds its own world (`loungeWorld`): two communities owned by the seeded `testuser`, with `lobby` and
 * `hangout`, and a fresh plain member in both.
 *
 * Run: scripts/run-e2e.sh lounge-search-notfound
 */
import type { Page } from '@playwright/test';
import { test, expect, openSession, sendTestMessage, shot, deleteWorlds } from './fixtures';
import { loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const PHONE = { width: 500, height: 900 };
const lounge = (page: Page) => page.locator('[data-shell="lounge"]');

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge search, communities and not-found page', () => {
  test('search finds a seeded message and jumps to it', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const needle = `search needle ${Math.random().toString(36).slice(2, 8)}`;
    const message = await sendTestMessage(request, world.c1.lobbyId, needle, world.owner.token);
    const { context, page } = await openSession(browser, world.member, PHONE);
    try {
      await page.goto(`/#/community/${world.c1.id}/channel/${world.c1.lobbyId}/search?design=lounge`);
      await expect(lounge(page)).toBeAttached(EVENTUAL);
      const field = page.getByRole('searchbox', { name: 'Search messages' });
      await expect(field).toBeVisible(EVENTUAL);
      await field.fill(needle);

      const result = page.getByRole('button', { name: new RegExp(needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')) });
      await expect(result).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'search-results-phone');
      await result.click();

      await expect(page).toHaveURL(
        new RegExp(`#/community/${world.c1.id}/channel/${world.c1.lobbyId}\\?highlight=${message.id}`),
        EVENTUAL,
      );
      await expect(page.getByText(needle)).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'search-jumped-phone');
    } finally {
      await context.close();
    }
  });

  test('the communities list renders', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openSession(browser, world.member, PHONE);
    try {
      await page.goto('/#/communities?design=lounge');
      await expect(lounge(page)).toBeAttached(EVENTUAL);
      await expect(page.getByRole('heading', { name: 'Communities', level: 1 })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('link', { name: new RegExp(world.c1.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')) })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('link', { name: new RegExp(world.c2.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')) })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Join with an invite' })).toBeVisible();
      await shot(page, testInfo, 'communities-phone');
    } finally {
      await context.close();
    }
  });

  test('an unknown path shows the not-found page', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openSession(browser, world.member, PHONE);
    try {
      await page.goto('/#/no/such/page?design=lounge');
      await expect(lounge(page)).toBeAttached(EVENTUAL);
      await expect(page.getByRole('heading', { name: 'Page not found' })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Go to inbox' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Go home' })).toBeVisible();
      await shot(page, testInfo, 'not-found-phone');
    } finally {
      await context.close();
    }
  });
});
