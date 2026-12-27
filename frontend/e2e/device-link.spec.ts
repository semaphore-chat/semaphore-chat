/**
 * Signing in with a code, browser to browser (#1170): one signed-in browser shows the code in Settings > Sessions,
 * a second, phone-sized one signs in by typing it or by opening its link, and the first one approves or refuses.
 *
 * Each test signs in a fresh user. The suite opens the app at localhost, where the code is deliberately not shown
 * ("your phone can't reach this address"), so the start answer gets a public address put into it.
 *
 * Run: scripts/run-e2e.sh device-link
 */
import type { APIRequestContext, Browser, Page } from '@playwright/test';
import { test, expect, openSession } from './fixtures';
import { dismissNativeAppOffer } from './fixtures/auth.fixture';
import { registerFreshUser, type FreshUser } from './fixtures/lounge';

test.describe.configure({ timeout: 90_000 });

const EVENTUAL = { timeout: 20_000 };
const PHONE = { width: 390, height: 844 };

/** The signed-in browser with a code on screen. */
async function showCode(browser: Browser, request: APIRequestContext) {
  const user: FreshUser = await registerFreshUser(request);
  const { page, context } = await openSession(browser, user, { width: 1440, height: 900 });
  const code = { secret: '' };
  await page.route('**/api/auth/device-link', async (route) => {
    const response = await route.fetch();
    const json = await response.json();
    code.secret = json.secret;
    await route.fulfill({ response, json: { ...json, serverUrl: 'https://chat.example.test' } });
  });
  await page.goto('/#/settings/sessions');
  await page.getByRole('button', { name: 'Show code' }).click(EVENTUAL);
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Password', { exact: true }).fill(user.password);
  await dialog.getByRole('button', { name: 'Show code' }).click();
  const letters = await dialog.getByText(/^[A-Z]{4}-[A-Z]{4}$/).textContent(EVENTUAL);
  return { page, context, dialog, user, code, letters: letters! };
}

/** A signed-out phone. */
async function openPhone(browser: Browser) {
  const context = await browser.newContext({ viewport: PHONE, storageState: { cookies: [], origins: [] } });
  await dismissNativeAppOffer(context);
  return { context, page: await context.newPage() };
}

/** Both show the same number; then the signed-in browser approves, and the phone is in. */
async function approve(computer: Page, phone: Page) {
  await expect(phone.getByRole('heading', { name: 'Now approve on your other device' })).toBeVisible(EVENTUAL);
  const digits = await phone.getByText(/^\d{3} \d{3}$/).textContent();
  const dialog = computer.getByRole('dialog');
  await expect(dialog.getByText(digits!, { exact: true })).toBeVisible(EVENTUAL);
  const button = dialog.getByRole('button', { name: 'Sign in this browser' });
  // A press in the first second doesn't count, so press until it does.
  await expect(async () => {
    if (await button.isVisible()) await button.click({ timeout: 1000 });
    await expect(phone.locator('[data-shell="lounge"]')).toBeAttached({ timeout: 4000 });
  }).toPass(EVENTUAL);
}

test.describe('Signing in with a code', () => {
  test('the typed code signs a second browser in, and the first lists it @smoke', async ({ browser, request }) => {
    const computer = await showCode(browser, request);
    const phone = await openPhone(browser);
    await phone.page.goto('/#/login');
    await phone.page.getByRole('button', { name: 'Use a code' }).click(EVENTUAL);
    await phone.page.getByRole('textbox', { name: 'Code' }).fill(computer.letters.toLowerCase());
    await phone.page.getByRole('button', { name: 'Continue' }).click();

    await approve(computer.page, phone.page);
    await expect(phone.page.getByText(`Signed in as ${computer.user.username}`).first()).toBeVisible(EVENTUAL);
    await expect(computer.dialog.getByRole('heading', { name: 'Your browser is signed in' })).toBeVisible(EVENTUAL);
    await computer.dialog.getByRole('button', { name: 'Done' }).click();
    // The session the code made, listed beside this one and the registration's.
    await expect(computer.page.getByRole('button', { name: /^Sign out of / }).nth(1)).toBeVisible(EVENTUAL);
    await phone.context.close();
    await computer.context.close();
  });

  test("the code's link asks first, leaves the address bar, and signs in", async ({ browser, request }) => {
    const computer = await showCode(browser, request);
    const phone = await openPhone(browser);
    await phone.page.goto(`/#/link?v=1&s=${computer.code.secret}`);
    const signIn = phone.page.getByRole('button', { name: 'Sign in here' });
    await expect(signIn).toBeVisible(EVENTUAL);
    expect(phone.page.url()).toMatch(/#\/link$/);
    await signIn.click();

    await approve(computer.page, phone.page);
    await phone.context.close();
    await computer.context.close();
  });

  test('refusing tells the phone, and it stays signed out', async ({ browser, request }) => {
    const computer = await showCode(browser, request);
    const phone = await openPhone(browser);
    await phone.page.goto(`/#/link?v=1&s=${computer.code.secret}`);
    await phone.page.getByRole('button', { name: 'Sign in here' }).click(EVENTUAL);
    await computer.dialog.getByRole('button', { name: "Don't sign in" }).click(EVENTUAL);
    await expect(phone.page.getByText('The sign-in was refused on your other device.')).toBeVisible(EVENTUAL);
    await phone.page.reload();
    await expect(phone.page.getByRole('textbox', { name: 'Code' })).toBeVisible(EVENTUAL);
    await phone.context.close();
    await computer.context.close();
  });
});
