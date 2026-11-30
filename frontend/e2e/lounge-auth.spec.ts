/**
 * The Lounge's sign-in screen, behind the design preview: `/#/login?design=lounge` marks the
 * screen, a wrong password explains itself (and a 360 px phone scrolls neither way), a good one
 * signs in with the preview kept for the signed-in shell, and a server with registration closed
 * offers no Register action.
 *
 * Each test opens its own signed-out browser context (`browser.newContext`), because the suite's
 * default context carries a saved session and would send /login home.
 *
 * Run: scripts/run-e2e.sh lounge-auth
 */
import type { Browser, Page } from '@playwright/test';
import { test, expect, TEST_USER, isAuthenticated, shot } from './fixtures';

const MARKER = 'semaphore-lounge-auth';

async function signedOutPage(browser: Browser, viewport = { width: 1280, height: 800 }) {
  const context = await browser.newContext({
    viewport,
    storageState: { cookies: [], origins: [] },
  });
  return { context, page: await context.newPage() };
}

const signIn = (page: Page) => page.getByRole('button', { name: 'Sign in' });

test.describe('The Lounge sign-in screen', () => {
  test('shows for the preview, explains a wrong password, and fits a 360 px phone', async ({
    browser,
  }, testInfo) => {
    const { context, page } = await signedOutPage(browser, { width: 360, height: 800 });
    try {
      await page.goto('/#/login?design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible();
      await shot(page, testInfo, '1-lounge-sign-in-360');

      await page.locator('input[name="username"]').fill(TEST_USER.username);
      await page.locator('input[name="password"]').fill('not-the-password');
      await signIn(page).click();
      await expect(page.getByRole('alert')).toHaveText('Wrong username or password.');
      await shot(page, testInfo, '2-wrong-password-360');

      const widths = await page.evaluate(() => ({
        document: [document.documentElement.scrollWidth, document.documentElement.clientWidth],
        body: [document.body.scrollWidth, document.body.clientWidth],
      }));
      expect(widths.document[0]).toBeLessThanOrEqual(widths.document[1] + 1);
      expect(widths.body[0]).toBeLessThanOrEqual(widths.body[1] + 1);
    } finally {
      await context.close();
    }
  });

  test('a good sign-in lands signed in, with the preview kept', async ({ browser }, testInfo) => {
    const { context, page } = await signedOutPage(browser);
    try {
      await page.goto('/#/login?design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();

      await page.locator('input[name="username"]').fill(TEST_USER.username);
      await page.locator('input[name="password"]').fill(TEST_USER.password);
      await signIn(page).click();

      await expect(page).toHaveURL(/#\/$/);
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toHaveCount(0);
      await expect.poll(() => isAuthenticated(page)).toBe(true);
      expect(await page.evaluate(() => sessionStorage.getItem('semaphore-design-preview'))).toBe('lounge');
      await shot(page, testInfo, '3-signed-in-with-the-preview');
    } finally {
      await context.close();
    }
  });

  test('a server with registration closed offers no Register', async ({ browser }, testInfo) => {
    const { context, page } = await signedOutPage(browser);
    try {
      await page.route('**/api/instance/settings/public', (route) =>
        route.fulfill({
          json: {
            name: 'Closed Instance',
            registrationMode: 'CLOSED',
            maxFileSizeBytes: 10_000_000,
            gifSearchEnabled: false,
            passwordResetEnabled: true,
            desktopBrowserLogin: false,
          },
        }),
      );
      await page.goto('/#/login?design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      await expect(page.getByText('Closed Instance')).toBeVisible();
      await expect(page.getByRole('button', { name: 'Forgot your password?' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Need an account? Register' })).toHaveCount(0);
      await shot(page, testInfo, '4-registration-closed');
    } finally {
      await context.close();
    }
  });
});
