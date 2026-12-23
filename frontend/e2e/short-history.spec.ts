/**
 * A conversation whose newest page fits the window never scrolls, and still loads its history: a tall window, 40
 * one-word messages (two pages of the server's 25), and the first one is there to read. In both designs.
 *
 * Run: scripts/run-e2e.sh short-history
 */
import { test, expect, openSession, sendTestMessage, deleteWorlds } from './fixtures';
import { loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });
test.afterEach(async ({ request }) => deleteWorlds(request));

const TALL = { width: 1280, height: 1800 };

for (const design of ['classic', 'lounge'] as const) {
  test(`the first message of a short-worded history is reachable in a tall window (${design})`, async ({ browser, request }) => {
    const world = await loungeWorld(request);
    for (let i = 1; i <= 40; i++) await sendTestMessage(request, world.c1.lobbyId, `w${i}`, world.owner.token);
    const { context, page } = await openSession(browser, world.member, TALL);
    try {
      let pages = 0;
      page.on('request', (r) => {
        if (r.url().includes(`/api/messages/channel/${world.c1.lobbyId}?`)) pages += 1;
      });
      await page.goto(`/#/community/${world.c1.id}/channel/${world.c1.lobbyId}?design=${design}`);
      const list = page.getByRole('list', { name: 'Messages' });
      await expect(list.getByText('w40', { exact: true })).toBeVisible({ timeout: 20_000 });
      await expect(list.getByText('w1', { exact: true })).toBeVisible({ timeout: 20_000 });
      // The newest message is still on screen (the older page did not move the reader), and the start stops it.
      await expect(list.getByText('w40', { exact: true })).toBeInViewport();
      await page.screenshot({ path: test.info().outputPath(`tall-${design}.png`) });
      expect(pages).toBe(2);
    } finally {
      await context.close();
    }
  });
}
