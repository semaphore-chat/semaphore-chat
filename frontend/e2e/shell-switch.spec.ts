/**
 * The shell switch: the new design is the default; with it off nothing of the new shell shows or is fetched; a
 * `?design=` link overrides it for one tab, and the switches (Settings > Appearance in either shell, /debug/design)
 * turn it off and on. Specs that change an account's setting use a user of their own.
 *
 * Run: scripts/run-e2e.sh shell-switch
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import type { Page, Request } from '@playwright/test';
import { test, expect, TEST_USER, API_BASE, createWorld, deleteWorlds, openSession, shot, pinClassicShell } from './fixtures';
import { NEW_SHELL_REQUEST, registerFreshUser } from './fixtures/lounge';

test.describe.configure({ mode: 'serial' });

/** The viewport meta tag as index.html ships it: this change must not touch it. */
const VIEWPORT_META = /<meta name="viewport" content="([^"]+)"/.exec(
  readFileSync(path.resolve(process.cwd(), 'index.html'), 'utf-8'),
)![1];

function recordRequests(page: Page): string[] {
  const urls: string[] = [];
  page.on('request', (request: Request) => urls.push(request.url()));
  return urls;
}

const marker = (page: Page) => page.getByRole('heading', { name: 'New design preview' });
const oldShell = (page: Page) => page.getByTestId('shortcut-announcer');

// Drop the communities this test's worlds created so the shared `testuser` does not pile them up
test.afterEach(async ({ request }) => deleteWorlds(request));

const lounge = (page: Page) => page.locator('[data-shell="lounge"]');
const eventually = { timeout: 30_000 };

const saved = (page: Page) =>
  page.waitForResponse(
    (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'PATCH',
  );

test.describe('Shell switch', () => {
  test('a first visit gets the new design, whatever a browser cached before it was the default', async ({
    browser,
    request,
  }) => {
    const user = await registerFreshUser(request);
    const context = await browser.newContext({ storageState: { cookies: [], origins: [] } });
    try {
      // The entry the previous version wrote for nearly everyone.
      await context.addInitScript(() => {
        if (!sessionStorage.getItem('seeded')) {
          sessionStorage.setItem('seeded', '1');
          localStorage.setItem('semaphore-theme', JSON.stringify({ mode: 'light', newDesign: false }));
        }
      });
      const login = await context.request.post(`${API_BASE}/auth/login`, { data: user });
      expect(login.ok(), `login: ${login.status()}`).toBe(true);
      const page = await context.newPage();
      const patches: string[] = [];
      page.on('request', (r) => {
        if (r.method() === 'PATCH' && r.url().includes('/api/appearance-settings')) patches.push(r.postData() ?? '');
      });
      await page.goto('/#/');
      await expect(lounge(page)).toBeAttached(eventually);
      await expect(oldShell(page)).toHaveCount(0);
      expect(patches).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test('with the new design off, nothing of the new shell shows or is fetched, also after a reload', async ({
    browser,
    request,
  }, testInfo) => {
    const user = await registerFreshUser(request);
    const world = await createWorld(request);
    const added = await request.post(`${API_BASE}/membership`, {
      data: { userId: user.id, communityId: world.communityId },
      headers: { Authorization: `Bearer ${world.ownerToken}` },
    });
    expect(added.ok(), `POST membership: ${added.status()}`).toBe(true);
    const { context, page } = await openSession(browser, user, undefined, 'off');
    try {
      const urls = recordRequests(page);
      await page.reload();
      await expect(oldShell(page)).toBeAttached();

      await page.goto(`/#/community/${world.communityId}`);
      await expect(page.getByRole('textbox', { name: /^Message #/ })).toBeVisible();
      await expect(oldShell(page)).toBeAttached();

      await page.goto('/#/__lounge');
      await expect(page.getByText('Page not found')).toBeVisible();
      await expect(oldShell(page)).toBeAttached();
      await expect(marker(page)).toHaveCount(0);
      await shot(page, testInfo, '1-marker-route-is-not-found-with-the-setting-off');

      expect(urls.length).toBeGreaterThan(0);
      expect(urls.filter((url) => NEW_SHELL_REQUEST.test(url))).toEqual([]);
      expect(await page.locator('meta[name="viewport"]').getAttribute('content')).toBe(VIEWPORT_META);
    } finally {
      await context.close();
    }
  });

  test('a ?design= link turns the preview on for this tab only, and reset clears it', async ({
    browser,
    request,
  }, testInfo) => {
    const user = await registerFreshUser(request);
    const { context, page } = await openSession(browser, user, undefined, 'off');
    try {
      await page.goto('/#/__lounge?design=lounge');
      await expect(marker(page)).toBeVisible();
      await expect(page).toHaveURL(/#\/__lounge$/);
      await expect(lounge(page)).toBeAttached();
      await expect(oldShell(page)).toHaveCount(0);
      await shot(page, testInfo, '2-marker-from-a-preview-link');

      // A reload keeps the tab's preview.
      await page.reload();
      await expect(marker(page)).toBeVisible();
      await expect(page.getByText('Page not found')).toHaveCount(0);

      // Another browser context (another tab or device) does not have it.
      const other = await openSession(browser, user, undefined, 'off');
      try {
        await other.page.goto('/#/__lounge');
        await expect(other.page.getByText('Page not found')).toBeVisible();
        await expect(marker(other.page)).toHaveCount(0);
      } finally {
        await other.context.close();
      }

      await page.goto('/#/__lounge?design=reset');
      await expect(page.getByText('Page not found')).toBeVisible();
      await expect(page).toHaveURL(/#\/__lounge$/);
      await expect(marker(page)).toHaveCount(0);
    } finally {
      await context.close();
    }
  });

  test('the switch at /debug/design shows the new design on another device, then turns it off', async ({
    browser,
    request,
  }, testInfo) => {
    const user = await registerFreshUser(request);
    const { context, page } = await openSession(browser, user, undefined, 'off');
    try {
      await page.goto('/#/debug/design');
      // The card is inside the app shell: the old shell is around it.
      await expect(oldShell(page)).toBeAttached();
      const toggle = page.getByLabel('New design (saved to your account)');
      await expect(toggle).not.toBeChecked();
      const on = saved(page);
      await toggle.check();
      expect((await on).ok()).toBe(true);
      await shot(page, testInfo, '3-debug-card-on');

      const other = await openSession(browser, user);
      try {
        await other.page.goto('/#/friends');
        await expect(lounge(other.page)).toBeAttached(eventually);
        // The test pages stay closed to the account setting: they need a `?design=lounge` link.
        await other.page.goto('/#/__lounge');
        await expect(other.page.getByText('Page not found')).toBeVisible();
        await expect(marker(other.page)).toHaveCount(0);
      } finally {
        await other.context.close();
      }

      // Off again, through the same switch.
      const off = saved(page);
      await toggle.uncheck();
      expect((await off).ok()).toBe(true);
      await page.goto('/#/__lounge');
      await expect(page.getByText('Page not found')).toBeVisible();
    } finally {
      await context.close();
    }
  });

  test('Settings > Appearance turns the new design off, it stays off after a reload, and turns it on again', async ({
    browser,
    request,
  }, testInfo) => {
    const user = await registerFreshUser(request);
    const { context, page } = await openSession(browser, user);
    try {
      await page.goto('/#/settings/appearance');
      const off = page.getByRole('switch', { name: 'New design' });
      await expect(off).toBeChecked(eventually);
      await expect(page.getByText('The old design will be removed in the next release.')).toBeVisible();
      await shot(page, testInfo, '4-switch-in-the-new-shell');
      const savedOff = saved(page);
      await off.click();
      expect((await savedOff).ok()).toBe(true);
      await expect(lounge(page)).toHaveCount(0, eventually);

      await page.goto('/#/');
      await page.reload();
      await expect(oldShell(page)).toBeAttached(eventually);
      await expect(lounge(page)).toHaveCount(0);

      await page.goto('/#/settings');
      const on = page.getByRole('switch', { name: 'New design' });
      await expect(on).not.toBeChecked();
      const savedOn = saved(page);
      await on.click();
      expect((await savedOn).ok()).toBe(true);
      await expect(lounge(page)).toBeAttached(eventually);
    } finally {
      await context.close();
    }
  });

  test('with it off, signing out and in again lands on the old Home, never on the new design @smoke', async ({
    browser,
    request,
  }) => {
    const user = await registerFreshUser(request);
    const { context, page } = await openSession(browser, user, undefined, 'off');
    try {
      await expect(oldShell(page)).toBeAttached(eventually);
      await page.getByRole('button', { name: 'Account menu' }).click();
      await page.getByRole('menuitem', { name: 'Log out…' }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Log out', exact: true }).click();
      await expect(page.locator('[data-lounge-auth]')).toBeAttached(eventually);

      // Recorded from inside the page: a new shell that only flashes would still move the address.
      await page.evaluate(() => {
        new MutationObserver(() => {
          if (document.querySelector('[data-shell="lounge"]')) sessionStorage.setItem('saw-new-shell', '1');
        }).observe(document.body, { childList: true, subtree: true });
      });
      await page.locator('input[name="username"]').fill(user.username);
      await page.locator('input[name="password"]').fill(user.password);
      await page.getByRole('button', { name: 'Sign in' }).click();
      await expect(oldShell(page)).toBeAttached(eventually);
      await expect(page).toHaveURL(/#\/$/);
      expect(await page.evaluate(() => sessionStorage.getItem('saw-new-shell'))).toBeNull();
    } finally {
      await context.close();
    }
  });

  test('after a new shell that fails to load, "Use the old design" keeps the page and Settings brings the new one back @smoke', async ({
    browser,
    request,
  }) => {
    const user = await registerFreshUser(request);
    const { context, page } = await openSession(browser, user);
    try {
      await expect(lounge(page)).toBeAttached(eventually);
      const chunk = /\/src\/shell\/lounge\/LoungeRoot\.tsx|\/assets\/LoungeRoot-[^/]*\.js/;
      await page.route(chunk, (route) => route.fulfill({ status: 404, body: 'Not found' }));
      await page.goto('/#/settings');
      await page.reload();
      await page.getByRole('button', { name: 'Use the old design' }).click(eventually);
      await expect(oldShell(page)).toBeAttached(eventually);
      await expect(page).toHaveURL(/#\/settings$/);

      await page.unroute(chunk);
      const toggle = page.getByRole('switch', { name: 'New design' });
      const off = saved(page);
      await toggle.click();
      expect((await off).ok()).toBe(true);
      const on = saved(page);
      await toggle.click();
      expect((await on).ok()).toBe(true);
      await expect(lounge(page)).toBeAttached(eventually);
    } finally {
      await context.close();
    }
  });

  test('"Back to the app" leads from / to the inbox, still in the preview', async ({ browser, request }) => {
    const user = await registerFreshUser(request);
    const { context, page } = await openSession(browser, user, undefined, 'off');
    try {
      await page.goto('/#/__lounge?design=lounge');
      await expect(marker(page)).toBeVisible();
      await page.getByRole('button', { name: 'Back to the app' }).click();
      await expect(page).toHaveURL(/#\/direct-messages$/);
      await expect(lounge(page)).toBeAttached();
      await expect(oldShell(page)).toHaveCount(0);
      await expect(marker(page)).toHaveCount(0);
    } finally {
      await context.close();
    }
  });

  for (const viewport of [
    { width: 390, height: 844 },
    { width: 820, height: 1180 },
    { width: 1440, height: 900 },
  ]) {
    test(`at ${viewport.width} px the marker fills the frame with no page scroll`, async ({ browser }, testInfo) => {
      const { context, page } = await openSession(browser, TEST_USER, viewport);
      try {
        await page.goto('/#/__lounge?design=lounge');
        await expect(marker(page)).toBeVisible();
        const box = await page.getByRole('main', { name: 'New design preview' }).boundingBox();
        const metrics = await page.evaluate(() => ({
          scrollWidth: document.documentElement.scrollWidth,
          scrollHeight: document.documentElement.scrollHeight,
          innerWidth: window.innerWidth,
          innerHeight: window.innerHeight,
        }));
        expect(metrics.scrollWidth, 'no horizontal page scroll').toBeLessThanOrEqual(metrics.innerWidth);
        expect(metrics.scrollHeight, 'no vertical page scroll').toBeLessThanOrEqual(metrics.innerHeight);
        expect(box).not.toBeNull();
        // The island sits inside the frame's gutter and takes most of the screen.
        expect(box!.x).toBeGreaterThan(0);
        expect(box!.y).toBeGreaterThan(0);
        expect(box!.x + box!.width).toBeLessThan(viewport.width);
        expect(box!.y + box!.height).toBeLessThan(viewport.height);
        expect(box!.width).toBeGreaterThan(viewport.width * 0.9);
        expect(box!.height).toBeGreaterThan(viewport.height * 0.9);
        await shot(page, testInfo, `5-marker-${viewport.width}`);
      } finally {
        await context.close();
      }
    });
  }

  test('signed out, /login shows the new sign-in screen; asked for the classic one, none of its chunk loads', async ({
    browser,
  }) => {
    const context = await browser.newContext({ storageState: { cookies: [], origins: [] } });
    try {
      const page = await context.newPage();
      await page.goto('/#/login');
      await expect(page.locator('[data-lounge-auth]')).toBeAttached(eventually);

      await pinClassicShell(context);
      const classic = await context.newPage();
      const urls = recordRequests(classic);
      await classic.goto('/#/login');
      await expect(classic.locator('#username')).toBeVisible();
      await expect(classic.locator('[data-lounge-auth]')).toHaveCount(0);
      expect(urls.filter((url) => /\/src\/shell\/lounge\/auth\/|\/assets\/LoungeAuth/.test(url))).toEqual([]);
    } finally {
      await context.close();
    }
  });
});
