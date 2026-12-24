/**
 * Nobody is locked out when a part of the app will not load: a sign-in screen or the app's shell whose chunk fails
 * shows a plain screen, and its Retry gets in once the chunk can be had again. A browser may keep a failed dynamic
 * import for the life of the page, so Retry reloads the page when the import fails again; the test notes which of
 * the two happened.
 *
 * Run: scripts/run-e2e.sh load-failed
 */
import type { Page, TestInfo } from '@playwright/test';
import { test, expect, loginViaApi, TEST_USER } from './fixtures';

/** The dev server's module or the build's chunk. */
const SHELL = /\/(src\/shell\/lounge\/LoungeRoot\.tsx|assets\/LoungeRoot-[^/]*\.js)/;
const SIGN_IN = /\/(src\/shell\/lounge\/auth\/LoungeAuthRoot\.tsx|assets\/LoungeAuthRoot-[^/]*\.js)/;

// A service worker's fetches would not pass through `page.route`.
test.use({ serviceWorkers: 'block' });

/** Blocks `chunk` until the failed screen shows, then presses Retry. */
async function failThenRetry(page: Page, chunk: RegExp, path: string, testInfo: TestInfo): Promise<void> {
  let blocked = true;
  let refused = 0;
  await page.route(chunk, (route) => {
    if (!blocked) return route.continue();
    refused += 1;
    return route.abort();
  });
  await page.goto(path);
  await expect(page.getByRole('heading', { name: 'Semaphore Chat could not load' })).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole('button', { name: 'Reload' })).toBeVisible();
  expect(refused, 'the chunk was asked for and refused').toBeGreaterThan(0);

  blocked = false;
  await page.evaluate(() => {
    (window as unknown as { __samePage?: boolean }).__samePage = true;
  });
  await page.getByRole('button', { name: 'Retry' }).click();
  await expect(page.getByRole('heading', { name: 'Semaphore Chat could not load' })).toHaveCount(0, { timeout: 20_000 });
  const samePage = await page
    .evaluate(() => (window as unknown as { __samePage?: boolean }).__samePage === true)
    .catch(() => false);
  testInfo.annotations.push({ type: 'retry', description: samePage ? 'loaded in place' : 'reloaded the page' });
  console.warn(`[load-failed] ${testInfo.title}: Retry ${samePage ? 'loaded in place' : 'reloaded the page'}`);
}

test.describe('A part of the app that will not load', () => {
  // Contexts of their own: a sign-in of this test's, not the shared (rotating) refresh cookie.
  const fresh = () => ({ storageState: { cookies: [], origins: [] }, serviceWorkers: 'block' as const });

  test("the app's shell: Retry gets in @smoke", async ({ browser }, testInfo) => {
    const context = await browser.newContext(fresh());
    try {
      await loginViaApi(context.request, TEST_USER);
      const page = await context.newPage();
      await failThenRetry(page, SHELL, '/#/friends', testInfo);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached({ timeout: 20_000 });
    } finally {
      await context.close();
    }
  });

  test('a sign-in screen: Retry gets in @smoke', async ({ browser }, testInfo) => {
    const context = await browser.newContext(fresh());
    try {
      const page = await context.newPage();
      await failThenRetry(page, SIGN_IN, '/#/login', testInfo);
      await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible({ timeout: 20_000 });
    } finally {
      await context.close();
    }
  });
});
