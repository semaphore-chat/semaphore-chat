/**
 * Signing in with the instance's own provider, against a real one (Keycloak, with the realm and
 * users in e2e/assets/keycloak-realm.json): setting it up, a first and a second sign-in, connecting
 * an existing account, approving an app, and password sign-in off. The steps build on each other.
 *
 * `scripts/run-e2e.sh` runs `semaphore-admin enable-password-login` between the last step and the
 * `@after-server-command` one.
 *
 * Run: scripts/run-e2e.sh oidc
 */
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import type { Browser, BrowserContext, Page } from '@playwright/test';
import { request as playwrightRequest } from '@playwright/test';
import { test, expect, TEST_USER, API_BASE, loginViaApi, shot } from './fixtures';

const ISSUER = process.env.E2E_OIDC_ISSUER ?? '';
const BUTTON = 'Sign in with Keycloak';
const KC_PASSWORD = 'kc-password';
const LINKED_USER = { username: 'testuser3', password: 'Test123!@#' };

async function freshContext(browser: Browser): Promise<{ context: BrowserContext; page: Page }> {
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('native-app-nudge-dismissed', Date.now().toString()));
  return { context, page: await context.newPage() };
}

/** Keycloak's login form. When it asks an already known person again, there is no username to type. */
async function atKeycloak(page: Page, username: string): Promise<void> {
  await expect(page).toHaveURL(new RegExp(`^${ISSUER}/`));
  await expect(page.locator('#password')).toBeVisible();
  const name = page.locator('#username');
  if (await name.isVisible()) await name.fill(username);
  await page.locator('#password').fill(KC_PASSWORD);
  await page.locator('#kc-login').click();
}

async function passwordSignIn(page: Page, user: { username: string; password: string }): Promise<void> {
  await page.goto('/#/login');
  await page.locator('input[name="username"]').fill(user.username);
  await page.locator('input[name="password"]').fill(user.password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(page).toHaveURL(/#\/direct-messages$/);
}

async function providerSignIn(page: Page, kcUser: string): Promise<void> {
  await page.goto('/#/login');
  await page.getByRole('button', { name: BUTTON }).click();
  await atKeycloak(page, kcUser);
}

/** The signed-in account, asked with the browser's own session. */
async function whoAmI(page: Page): Promise<string> {
  return page.evaluate(async () => {
    const { accessToken } = await (await fetch('/api/auth/refresh', { method: 'POST' })).json();
    const profile = await fetch('/api/users/profile', {
      headers: { Authorization: `Bearer ${accessToken}` },
    });
    return (await profile.json()).username as string;
  });
}

/**
 * The browser half of the desktop app's "Sign in with browser": the page opens with the app's PKCE
 * challenge, `approve` gets it to the question, and the code that comes back is redeemed as the app
 * would. Returns the username the app is signed in as.
 */
async function approveApp(page: Page, approve: () => Promise<void>): Promise<string> {
  const verifier = randomBytes(32).toString('base64url');
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  const state = randomBytes(16).toString('base64url');
  const port = 45123;
  let callback: URL | undefined;
  await page.route(`http://127.0.0.1:${port}/**`, async (route) => {
    callback = new URL(route.request().url());
    await route.fulfill({ contentType: 'text/html', body: 'You can close this tab.' });
  });

  await page.goto(`/#/desktop-login?challenge=${challenge}&state=${state}&port=${port}&via=oidc`);
  await approve();
  await expect(page.getByRole('heading', { name: 'Sign in to the desktop app?' })).toBeVisible();
  await page.getByRole('button', { name: 'Sign in to the desktop app' }).click();
  await expect.poll(() => callback?.searchParams.get('state')).toBe(state);

  // The app's own requests: a context of its own, with no cookies and no page headers
  const headers = { 'X-Client-Type': 'desktop-native', 'X-Device-Id': randomUUID() };
  const app = await playwrightRequest.newContext({
    baseURL: test.info().project.use.baseURL,
    userAgent: 'semaphore-e2e',
    extraHTTPHeaders: headers,
  });
  try {
    const token = await app.post(`${API_BASE}/auth/desktop/token`, {
      data: { code: callback!.searchParams.get('code'), codeVerifier: verifier },
    });
    expect(token.status(), await token.text()).toBe(200);
    const { accessToken, refreshToken } = await token.json();
    expect(refreshToken).toBeTruthy();
    const profile = await app.get(`${API_BASE}/users/profile`, {
      headers: { Authorization: `Bearer ${accessToken}` },
    });
    return (await profile.json()).username;
  } finally {
    await app.dispose();
  }
}

test.describe.serial('Sign in with your own provider', () => {
  test.beforeAll(() => {
    expect(ISSUER, 'run this with scripts/run-e2e.sh oidc').not.toBe('');
  });

  test('the owner sets the provider up', async ({ browser, baseURL }, testInfo) => {
    const { context, page } = await freshContext(browser);
    try {
      await passwordSignIn(page, TEST_USER);
      await page.goto('/#/admin/sign-in');
      await page.getByRole('switch', { name: 'Sign in with your provider' }).click();
      await page.getByLabel('Issuer URL').fill(ISSUER);
      await page.getByLabel('Client ID').fill('semaphore-chat');
      await page.getByLabel('Client secret').fill('e2e-oidc-client-secret');
      await page.getByLabel('Public address of this server').fill(baseURL!);
      await page.getByLabel('Button text').fill(BUTTON);
      await page.getByRole('button', { name: 'Check connection' }).click();
      await expect(page.getByText('The provider answered')).toBeVisible();
      await page.getByRole('button', { name: 'Save changes' }).click();
      await expect(page.getByRole('region', { name: 'Notifications' }).getByText('Sign-in settings saved')).toBeVisible();
      await expect(page.getByText(`${baseURL}/api/auth/oidc/callback`)).toBeVisible();
      await shot(page, testInfo, '1-set-up');
    } finally {
      await context.close();
    }
  });

  test('a first sign-in asks for a username and makes the account', async ({ browser }, testInfo) => {
    const { context, page } = await freshContext(browser);
    try {
      await providerSignIn(page, 'kc-newcomer');
      await expect(page.getByRole('heading', { name: 'Create your account' })).toBeVisible();
      await expect(page.getByLabel('Username')).toHaveValue('kc-newcomer');
      await shot(page, testInfo, '2-first-sign-in');
      await page.getByRole('button', { name: 'Create account' }).click();
      await expect(page).toHaveURL(/#\/(direct-messages)?$/);
      await expect.poll(() => whoAmI(page)).toBe('kc-newcomer');
    } finally {
      await context.close();
    }
  });

  test('a second sign-in goes straight in', async ({ browser }) => {
    const { context, page } = await freshContext(browser);
    try {
      await providerSignIn(page, 'kc-newcomer');
      await expect(page).toHaveURL(/#\/direct-messages$/);
      expect(await whoAmI(page)).toBe('kc-newcomer');
    } finally {
      await context.close();
    }
  });

  test('an existing account is connected with its password', async ({ browser }, testInfo) => {
    const first = await freshContext(browser);
    try {
      await providerSignIn(first.page, 'kc-linker');
      // Its email is in use here, so the form for an existing account comes first
      await expect(first.page.getByRole('heading', { name: 'Connect your account' })).toBeVisible();
      await first.page.getByLabel('Username').fill(LINKED_USER.username);
      await first.page.getByLabel('Password', { exact: true }).fill(LINKED_USER.password);
      await shot(first.page, testInfo, '3-connect');
      await first.page.getByRole('button', { name: 'Connect and sign in' }).click();
      await expect(first.page).toHaveURL(/#\/direct-messages$/);
      expect(await whoAmI(first.page)).toBe(LINKED_USER.username);
    } finally {
      await first.context.close();
    }

    const again = await freshContext(browser);
    try {
      await providerSignIn(again.page, 'kc-linker');
      await expect(again.page).toHaveURL(/#\/direct-messages$/);
      expect(await whoAmI(again.page)).toBe(LINKED_USER.username);
    } finally {
      await again.context.close();
    }
  });

  test('a signed-out browser approves the desktop app at the provider', async ({ browser }) => {
    const { context, page } = await freshContext(browser);
    try {
      const signedInAs = await approveApp(page, () => atKeycloak(page, 'kc-newcomer'));
      expect(signedInAs).toBe('kc-newcomer');
    } finally {
      await context.close();
    }
  });

  test('a signed-in browser must sign in at the provider again to approve', async ({ browser }) => {
    const { context, page } = await freshContext(browser);
    try {
      await providerSignIn(page, 'kc-newcomer');
      await expect(page).toHaveURL(/#\/direct-messages$/);
      // Keycloak still knows the browser, and asks all the same
      const signedInAs = await approveApp(page, () => atKeycloak(page, 'kc-newcomer'));
      expect(signedInAs).toBe('kc-newcomer');
    } finally {
      await context.close();
    }
  });

  test('the owner connects their account and turns password sign-in off', async ({ browser, request }, testInfo) => {
    const { context, page } = await freshContext(browser);
    try {
      await passwordSignIn(page, TEST_USER);
      await page.goto('/#/settings/sessions');
      await page.getByRole('button', { name: 'Connect', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Password', { exact: true }).fill(TEST_USER.password);
      await dialog.getByRole('button', { name: 'Continue' }).click();
      await atKeycloak(page, 'kc-owner');
      await expect(page.getByRole('heading', { name: 'Connect this sign-in?' })).toBeVisible();
      await page.getByRole('button', { name: 'Connect', exact: true }).click();
      await expect(page.getByText('Connected as kc-owner@idp.local')).toBeVisible();

      await page.goto('/#/admin/sign-in');
      await page.getByRole('button', { name: 'Turn off password sign-in' }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Turn off password sign-in' }).click();
      await expect(page.getByText('Off: people can sign in only with your provider.')).toBeVisible();
    } finally {
      await context.close();
    }

    const refused = await request.post(`${API_BASE}/auth/login`, { data: TEST_USER });
    expect(refused.status()).toBe(403);

    const out = await freshContext(browser);
    try {
      await out.page.goto('/#/login');
      await expect(out.page.getByRole('button', { name: BUTTON })).toBeVisible();
      await expect(out.page.locator('input[name="password"]')).toHaveCount(0);
      await shot(out.page, testInfo, '4-passwords-off');
      await out.page.getByRole('button', { name: BUTTON }).click();
      await atKeycloak(out.page, 'kc-owner');
      await expect(out.page).toHaveURL(/#\/direct-messages$/);
      expect(await whoAmI(out.page)).toBe(TEST_USER.username);
    } finally {
      await out.context.close();
    }
  });
});

test.describe('After `semaphore-admin enable-password-login` @after-server-command', () => {
  test('passwords work again', async ({ browser, request }) => {
    await loginViaApi(request, TEST_USER);
    const { context, page } = await freshContext(browser);
    try {
      await passwordSignIn(page, TEST_USER);
      // The provider stays on beside it
      await page.context().clearCookies();
      await page.goto('/#/login');
      await page.reload();
      await expect(page.getByRole('button', { name: BUTTON })).toBeVisible();
    } finally {
      await context.close();
    }
  });
});
