/**
 * The web app's offer of the native app, in the real app: it comes after sign-in, and "Dismiss" keeps it away
 * across a reload. Its own browser context: the fixtures' contexts start with the offer put away.
 */
import { test, expect, type Page } from '@playwright/test';
import { API_BASE, NEW_DESIGN_BANNER_KEY } from './fixtures/auth.fixture';
// Nothing turns this account's new design on: the old shell is what a first visit gets.
import { MEMBER_USER } from './fixtures/release';

/** Resolves once the app's socket has a message from the server: the offer waits for the connection. */
function socketUp(page: Page): Promise<unknown> {
  return page
    .waitForEvent('websocket', (socket) => socket.url().includes('socket.io'))
    .then((socket) => socket.waitForEvent('framereceived'));
}

test.describe('Native app offer', { tag: '@smoke' }, () => {
  test('appears after sign-in, and stays away once dismissed, across a reload', async ({ browser }) => {
    // The desktop Chrome of the project says Windows, so the offer is the desktop app.
    const context = await browser.newContext({ storageState: { cookies: [], origins: [] } });
    try {
      // The "new design" strip would hold the offer back in the old shell.
      await context.addInitScript((key) => localStorage.setItem(key, 'true'), NEW_DESIGN_BANNER_KEY);
      const login = await context.request.post(`${API_BASE}/auth/login`, { data: MEMBER_USER });
      expect(login.ok(), `login: ${login.status()}`).toBe(true);
      const page = await context.newPage();
      // Page timers can then be run forward, to look past the offer's delay after the reload.
      await page.clock.install();
      await page.goto('/');

      const offer = page.getByText('Get the desktop app', { exact: true });
      await expect(offer).toBeVisible({ timeout: 20_000 });
      await page.getByRole('button', { name: 'Dismiss' }).click();
      await expect(offer).toBeHidden();

      const connected = socketUp(page);
      await page.reload();
      await connected;
      await expect(page.getByTestId('shortcut-announcer')).toBeAttached();
      await page.clock.runFor(10_000);
      await expect(offer).toHaveCount(0);
    } finally {
      await context.close();
    }
  });
});
