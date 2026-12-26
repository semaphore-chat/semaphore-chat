/**
 * The new shell's user settings (#848 C4, U1a) on the real routes `/settings` and `/settings/:section`: a saved
 * notification change survives a reload, a theme and a custom color picked here are saved, signing out of
 * the other devices ends them, and Voice & video's input mode and sensitivity survive a reload without opening a
 * device on their own.
 *
 * Each test signs in a fresh user, so the shared `testuser`'s settings never change.
 *
 * Run: scripts/run-e2e.sh lounge-settings
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, API_BASE, openSession, shot } from './fixtures';
import { countGetUserMedia, registerFreshUser, type FreshUser } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };

const auth = (token: string) => ({ Authorization: `Bearer ${token}` });

async function appearance(request: APIRequestContext, token: string): Promise<Record<string, unknown>> {
  const res = await request.get(`${API_BASE}/appearance-settings`, { headers: auth(token) });
  expect(res.ok()).toBe(true);
  return res.json();
}

/** A fresh user, signed in at `viewport`, on `path`. */
async function openSettings(browser: Parameters<typeof openSession>[0], request: APIRequestContext, path: string, viewport = WIDE) {
  const user = await registerFreshUser(request);
  const session = await openSession(browser, user, viewport);
  await session.page.goto(`/#${path}`);
  await expect(session.page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
  return { user, ...session };
}

const nav = (page: Page) => page.getByRole('navigation', { name: 'Settings sections' });

test.describe('The Lounge user settings', () => {
  test('Notifications: a change pins the unsaved bar; Save keeps it across a reload @smoke', async ({ browser, request }, testInfo) => {
    const { user, page, context } = await openSettings(browser, request, '/settings/notifications');
    await expect(page.getByRole('heading', { name: 'Notifications', level: 2 })).toBeVisible(EVENTUAL);
    const dms = page.getByRole('switch', { name: /Direct messages/ });
    await expect(dms).toHaveAttribute('aria-checked', 'true');
    await dms.click();
    await expect(page.getByText('1 unsaved change')).toBeVisible();
    await shot(page, testInfo, 'notifications-unsaved');
    await page.getByRole('button', { name: 'Save changes' }).click();
    await expect(page.getByText('1 unsaved change')).toBeHidden(EVENTUAL);

    const saved = await request.get(`${API_BASE}/notifications/settings`, { headers: auth(user.token) });
    expect((await saved.json()).dmNotifications).toBe(false);
    await page.reload();
    await expect(page.getByRole('switch', { name: /Direct messages/ })).toHaveAttribute('aria-checked', 'false', EVENTUAL);
    await context.close();
  });

  test('Appearance: a named theme and a custom color are saved, and both survive a reload', async ({ browser, request }, testInfo) => {
    const { user, page, context } = await openSettings(browser, request, '/settings/appearance');
    const tile = (name: string) => page.getByRole('radiogroup', { name: 'Dark themes' }).getByRole('radio', { name, exact: true });
    await tile('Ember').check(EVENTUAL);
    await expect.poll(async () => (await appearance(request, user.token)).darkTheme, EVENTUAL).toBe('ember');
    await page.reload();
    await expect(tile('Ember')).toBeChecked(EVENTUAL);

    await tile('Custom').check();
    await page.getByRole('textbox', { name: 'Background (hex)' }).fill('#123456');
    await expect.poll(async () => (await appearance(request, user.token)).customDark, EVENTUAL).toMatchObject({ base: '#123456' });
    await shot(page, testInfo, 'appearance-custom');
    const saved = await appearance(request, user.token);
    expect(saved.darkTheme).toBeNull();
    // What an app without themes draws.
    expect(saved.baseColor).toBe('#123456');
    await page.reload();
    await expect(tile('Custom')).toBeChecked(EVENTUAL);
    await expect(page.getByRole('textbox', { name: 'Background (hex)' })).toHaveValue('#123456');
    await context.close();
  });

  test('Sessions: signing out of all other devices ends them', async ({ browser, request }) => {
    const user: FreshUser = await registerFreshUser(request);
    // Another device: a second sign-in.
    const other = await openSession(browser, user, WIDE);
    const { page, context } = await openSession(browser, user, WIDE);
    await page.goto('/#/settings/sessions');
    await expect(page.getByRole('heading', { name: 'Sessions', level: 2 })).toBeVisible(EVENTUAL);
    const signOutAll = page.getByRole('button', { name: 'Sign out of all other devices' });
    await expect(signOutAll).toBeVisible(EVENTUAL);
    await signOutAll.click();
    const dialog = page.getByRole('dialog', { name: 'Sign out of all other devices?' });
    await dialog.getByRole('button', { name: 'Sign out others' }).click();
    await expect(page.getByText('You are not signed in anywhere else.')).toBeVisible(EVENTUAL);

    // The registration's API session was another device too, so the other browser is the one to ask: its refresh
    // token no longer works.
    const refreshed = await other.context.request.post(`${API_BASE}/auth/refresh`);
    expect(refreshed.ok()).toBe(false);
    await other.context.close();
    await context.close();
  });

  test('Voice & video: input mode and sensitivity survive a reload; nothing opens a device on its own', async ({ browser, request }, testInfo) => {
    const { page, context } = await openSettings(browser, request, '/settings/voice');
    // Count getUserMedia from the next load, and prove this section's own load did not ask for anything.
    await page.addInitScript(countGetUserMedia);
    await page.reload();
    await expect(page.getByRole('heading', { name: 'Voice & video', level: 2 })).toBeVisible(EVENTUAL);
    const sensitivity = page.getByRole('slider', { name: 'Sensitivity' });
    await expect(sensitivity).toBeVisible(EVENTUAL);
    await sensitivity.focus();
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowLeft');
    await expect(sensitivity).toHaveValue('98');
    await page.getByRole('radio', { name: 'Push to talk' }).check();
    await expect(page.getByText('Push-to-talk key')).toBeVisible();
    await shot(page, testInfo, 'voice-push-to-talk');
    expect(await page.evaluate(() => window.__gumCount ?? -1)).toBe(0);
    expect(await page.evaluate(() => window.__gumVideoCount ?? -1)).toBe(0);

    await page.reload();
    await expect(page.getByRole('radio', { name: 'Push to talk' })).toBeChecked(EVENTUAL);
    await expect(page.getByRole('slider', { name: 'Sensitivity' })).toHaveCount(0);
    await page.getByRole('radio', { name: 'Voice activity' }).check();
    await expect(page.getByRole('slider', { name: 'Sensitivity' })).toHaveValue('98');
    expect(await page.evaluate(() => window.__gumCount ?? -1)).toBe(0);
    await context.close();
  });

  test('Back leaves settings', async ({ browser, request }) => {
    const { page, context } = await openSettings(browser, request, '/settings');
    // The list path shows the first section, Profile (#848 C4, U2), beside the list at wide.
    await expect(page.getByRole('heading', { name: 'Profile', level: 2 })).toBeVisible(EVENTUAL);
    await page.goto('/#/settings/sessions');
    await expect(nav(page)).toBeVisible(EVENTUAL);
    await nav(page).getByRole('button', { name: /^Back/ }).click();
    await expect(page).not.toHaveURL(/#\/settings/, EVENTUAL);
    await context.close();
  });

  test('a phone shows the list, then a section with Back to the list', async ({ browser, request }) => {
    const { page, context } = await openSettings(browser, request, '/settings', { width: 390, height: 844 });
    await expect(nav(page)).toBeVisible(EVENTUAL);
    await expect(page.getByRole('heading', { name: 'Profile', level: 2 })).toHaveCount(0);
    await nav(page).getByRole('button', { name: /^Privacy/ }).click();
    await expect(page.getByRole('switch', { name: /Load pictures and previews/ })).toBeVisible(EVENTUAL);
    await page.getByRole('button', { name: 'Back' }).first().click();
    await expect(page).toHaveURL(/#\/settings$/);
    await context.close();
  });
});
