/**
 * The Lounge's auth screens, behind the design preview: `/#/login?design=lounge` marks the
 * screen, a wrong password explains itself (and a 360 px phone scrolls neither way), a good one
 * signs in with the preview kept for the signed-in shell, and a server with registration closed
 * offers no Register action. Registration with an admin-made invite creates the account and signs
 * in; a reset link whose token cannot be one shows the invalid state without asking the server.
 *
 * Each test opens its own signed-out browser context (`browser.newContext`), because the suite's
 * default context carries a saved session and would send /login home.
 *
 * Run: scripts/run-e2e.sh lounge-auth
 */
import type { Browser, Page } from '@playwright/test';
import {
  test,
  expect,
  TEST_USER,
  API_BASE,
  isAuthenticated,
  loginViaApi,
  shot,
} from './fixtures';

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

      await expect(page).toHaveURL(/#\/direct-messages$/);
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toHaveCount(0);
      await expect.poll(() => isAuthenticated(page)).toBe(true);
      expect(await page.evaluate(() => sessionStorage.getItem('semaphore-design-preview'))).toBe('lounge');
      await shot(page, testInfo, '3-signed-in-with-the-preview');
    } finally {
      await context.close();
    }
  });

  test('a deep link is kept through signing in', async ({ browser }) => {
    const { context, page } = await signedOutPage(browser);
    try {
      await page.goto('/#/settings?design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();

      await page.locator('input[name="username"]').fill(TEST_USER.username);
      await page.locator('input[name="password"]').fill(TEST_USER.password);
      await signIn(page).click();

      await expect(page).toHaveURL(/#\/settings/, { timeout: 15000 });
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toHaveCount(0);
      await expect.poll(() => isAuthenticated(page)).toBe(true);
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

test.describe('The Lounge registration screen', () => {
  test('an invite code made by an admin registers the account and signs in', async ({
    browser,
    request,
  }, testInfo) => {
    const { accessToken } = await loginViaApi(request, TEST_USER);
    const invite = await request.post(`${API_BASE}/invite`, {
      data: { maxUses: 1, communityIds: [] },
      headers: { Authorization: `Bearer ${accessToken}` },
    });
    if (!invite.ok()) {
      throw new Error(`POST /invite: ${invite.status()} ${await invite.text()}`);
    }
    const { code } = (await invite.json()) as { code: string };

    const { context, page } = await signedOutPage(browser);
    const username = `lng${Date.now().toString(36)}`;
    try {
      await page.goto('/#/register?design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      await expect(page.getByRole('heading', { name: 'Create an account' })).toBeVisible();
      await shot(page, testInfo, '1-lounge-register');

      await page.locator('input[name="username"]').fill(username);
      await page.locator('input[name="email"]').fill(`${username}@test.local`);
      await page.locator('input[name="password"]').fill('Lounge123!@#');
      await page.locator('input[name="confirmPassword"]').fill('Lounge123!@#');
      await page.locator('input[name="code"]').fill(code);
      await page.getByRole('button', { name: 'Register' }).click();

      await expect(page).toHaveURL(/#\/direct-messages$/);
      await expect.poll(() => isAuthenticated(page)).toBe(true);
      await shot(page, testInfo, '2-registered-and-signed-in');
    } finally {
      await context.close();
      await request.delete(`${API_BASE}/invite/${code}`, {
        headers: { Authorization: `Bearer ${accessToken}` },
      });
    }
  });

  test('a server with registration closed shows the closed card', async ({ browser }, testInfo) => {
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
      await page.goto('/#/register?design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      await expect(page.getByRole('heading', { name: 'Registration is closed' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Already have an account? Sign in' })).toBeVisible();
      await expect(page.locator('input[name="username"]')).toHaveCount(0);
      await shot(page, testInfo, '3-registration-closed-card');
    } finally {
      await context.close();
    }
  });
});

test.describe('The Lounge reset-password screen', () => {
  test('a link whose token cannot be one shows the invalid state and sends nothing', async ({
    browser,
  }, testInfo) => {
    const { context, page } = await signedOutPage(browser);
    const resetRequests: string[] = [];
    page.on('request', (request) => {
      if (request.url().includes('/api/auth/reset-password')) resetRequests.push(request.url());
    });
    try {
      await page.goto('/#/reset-password?token=not-a-token&design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      await expect(page.getByText('This reset link is invalid.')).toBeVisible();
      await expect(page.getByRole('button', { name: 'Request a new link' })).toBeVisible();
      await expect(page.locator('input[name="newPassword"]')).toHaveCount(0);
      expect(resetRequests).toEqual([]);
      await shot(page, testInfo, '1-invalid-reset-link');
    } finally {
      await context.close();
    }
  });
});

test.describe('The Lounge invite screen', () => {
  test('a signed-out visitor registers through the invite code in the link', async ({
    browser,
    request,
  }, testInfo) => {
    const { accessToken } = await loginViaApi(request, TEST_USER);
    const invite = await request.post(`${API_BASE}/invite`, {
      data: { maxUses: 1, communityIds: [] },
      headers: { Authorization: `Bearer ${accessToken}` },
    });
    if (!invite.ok()) {
      throw new Error(`POST /invite: ${invite.status()} ${await invite.text()}`);
    }
    const { code } = (await invite.json()) as { code: string };

    const { context, page } = await signedOutPage(browser);
    const username = `jng${Date.now().toString(36)}`;
    try {
      await page.goto(`/#/join/${code}?design=lounge`);
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      await expect(page.getByText(`You've been invited by @${TEST_USER.username}`)).toBeVisible();
      await expect(page.locator('input[name="code"]')).toHaveCount(0);
      await shot(page, testInfo, '1-lounge-invite-signed-out');

      await page.locator('input[name="username"]').fill(username);
      await page.locator('input[name="email"]').fill(`${username}@test.local`);
      await page.locator('input[name="password"]').fill('Lounge123!@#');
      await page.locator('input[name="confirmPassword"]').fill('Lounge123!@#');
      await page.getByRole('button', { name: 'Join the community' }).click();

      await expect(page).toHaveURL(/#\/direct-messages$/);
      await expect.poll(() => isAuthenticated(page)).toBe(true);
      await shot(page, testInfo, '2-registered-through-the-invite');
    } finally {
      await context.close();
      await request.delete(`${API_BASE}/invite/${code}`, {
        headers: { Authorization: `Bearer ${accessToken}` },
      });
    }
  });

  test('a signed-in member accepts the invite and lands home', async ({ browser, request }, testInfo) => {
    const { accessToken } = await loginViaApi(request, TEST_USER);
    const invite = await request.post(`${API_BASE}/invite`, {
      data: { maxUses: 1, communityIds: [] },
      headers: { Authorization: `Bearer ${accessToken}` },
    });
    if (!invite.ok()) {
      throw new Error(`POST /invite: ${invite.status()} ${await invite.text()}`);
    }
    const { code } = (await invite.json()) as { code: string };

    // A context with the API sign-in's cookies (the setup project's storage
    // state carries only the access cookie, and the page's session check needs
    // the refresh cookie to restore a session on a direct visit).
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      storageState: await request.storageState(),
    });
    const page = await context.newPage();
    try {
      await page.goto(`/#/join/${code}?design=lounge`);
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      const accept = page.getByRole('button', { name: 'Accept invite' });
      await expect(accept).toBeVisible();
      await expect(page.locator('input[name="username"]')).toHaveCount(0);
      await shot(page, testInfo, '3-lounge-invite-signed-in');

      await accept.click();
      await expect(page).toHaveURL(/#\/direct-messages$/);
      await shot(page, testInfo, '4-invite-accepted');
    } finally {
      await context.close();
      await request.delete(`${API_BASE}/invite/${code}`, {
        headers: { Authorization: `Bearer ${accessToken}` },
      });
    }
  });

  test('an invalid code shows the invalid state and a way home', async ({ browser }, testInfo) => {
    const { context, page } = await signedOutPage(browser);
    try {
      await page.goto('/#/join/not-a-real-code?design=lounge');
      await expect(page.locator(`[data-lounge-auth="${MARKER}"]`)).toBeAttached();
      await expect(page.getByText('This invite link is invalid or has expired.')).toBeVisible();
      await expect(page.getByRole('button', { name: 'Go to Semaphore' })).toBeVisible();
      await expect(page.locator('input[name="username"]')).toHaveCount(0);
      await shot(page, testInfo, '5-invalid-invite');
    } finally {
      await context.close();
    }
  });
});
