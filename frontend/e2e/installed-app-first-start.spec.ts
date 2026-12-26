/**
 * An iPhone's Home Screen app starts with a copy of Safari's cookies but none of its storage. It must not use that
 * session (both would hold one refresh token, and the second use ends it for both): it asks to sign in once, and both
 * stay signed in. Also run on WebKit (the `installed-app-webkit` project). The cookie copy itself and iOS are stood in
 * for here; only a real iPhone shows them.
 */
import type { Browser, BrowserContext, Page } from '@playwright/test';
import { test, expect, TEST_USER } from './fixtures';

const IPHONE = {
  userAgent:
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
  viewport: { width: 390, height: 844 },
  hasTouch: true,
  storageState: { cookies: [], origins: [] },
};

test.use(IPHONE);

const signInHeading = (page: Page) => page.getByRole('heading', { name: 'Sign in' });
// The signed-in phone layout's bottom dock
const signedIn = (page: Page) => page.getByRole('navigation', { name: 'Communities' });

async function signIn(page: Page) {
  await page.locator('input[name="username"]').fill(TEST_USER.username);
  await page.locator('input[name="password"]').fill(TEST_USER.password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(signedIn(page)).toBeVisible();
}

/** A Home Screen app just added: Safari's cookies, no storage. */
async function addToHomeScreen(browser: Browser, safari: BrowserContext, baseURL: string | undefined) {
  const app = await browser.newContext({ ...IPHONE, baseURL });
  await app.addCookies(await safari.cookies());
  await app.addInitScript(() => Object.defineProperty(navigator, 'standalone', { value: true }));
  return app;
}

test('a newly added Home Screen app signs in by itself, and Safari stays signed in', async ({
  browser,
  context,
  page,
  baseURL,
}) => {
  await page.goto('/#/login');
  await signIn(page);

  const app = await addToHomeScreen(browser, context, baseURL);
  try {
    const installed = await app.newPage();
    const refreshes: string[] = [];
    installed.on('request', (request) => {
      if (request.url().includes('/api/auth/refresh')) refreshes.push(request.url());
    });

    await installed.goto('/');
    await expect(signInHeading(installed)).toBeVisible();
    await installed.reload();
    await expect(signInHeading(installed)).toBeVisible();
    expect(refreshes).toEqual([]);

    await signIn(installed);
    // From now on it restores its own session
    await installed.reload();
    await expect(signedIn(installed)).toBeVisible();
    expect(refreshes.length).toBeGreaterThan(0);

    await page.reload();
    await expect(signedIn(page)).toBeVisible();
  } finally {
    await app.close();
  }
});
