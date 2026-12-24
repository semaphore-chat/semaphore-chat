/**
 * A conversation whose newest page fits the window never scrolls, and still loads its history: a tall window, 40
 * one-word messages (two pages of the server's 25), and the first one is there to read. In both designs.
 * And when that older page fails: the "Couldn't load" row takes room beside the list, which still knows when the
 * reader is at the end and when they have left it.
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

test('a failed older page does not keep the reader at the end', async ({ browser, request }) => {
  const world = await loungeWorld(request);
  for (let i = 1; i <= 40; i++) await sendTestMessage(request, world.c1.lobbyId, `w${i}`, world.owner.token);
  const { context, page } = await openSession(browser, world.member, { width: 1280, height: 500 });
  try {
    await page.route(
      (url) => url.pathname.endsWith(`/api/messages/channel/${world.c1.lobbyId}`) && !!url.searchParams.get('continuationToken'),
      (route) => route.fulfill({ status: 500, json: { statusCode: 500, message: 'no' } }),
    );
    await page.goto(`/#/community/${world.c1.id}/channel/${world.c1.lobbyId}?design=lounge`);
    const list = page.getByRole('list', { name: 'Messages' });
    const row = (text: string) => list.getByText(text, { exact: true });
    const fromEnd = () => list.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
    await expect(row('w40')).toBeInViewport({ timeout: 20_000 });
    await list.hover();
    await page.mouse.wheel(0, -5000);
    await expect(page.getByText("Couldn't load older messages")).toBeVisible({ timeout: 30_000 });

    // To the end and away from it again, with the row still there: the list is not at the end any more, and says so.
    await page.mouse.wheel(0, 9000);
    await expect.poll(fromEnd).toBeLessThan(2);
    await page.mouse.wheel(0, -250);
    await expect.poll(fromEnd).toBeGreaterThan(200);
    await expect(page.getByText("Couldn't load older messages")).toBeVisible();
    await expect(page.getByRole('button', { name: 'Jump to latest' })).toBeVisible({ timeout: 5_000 });

    // So a new message is counted, not jumped to.
    await sendTestMessage(request, world.c1.lobbyId, 'not followed', world.owner.token);
    await expect(page.getByRole('button', { name: /1 new/ })).toBeVisible({ timeout: 20_000 });
    expect(await fromEnd()).toBeGreaterThan(200);
  } finally {
    await context.close();
  }
});
