/**
 * The shell switch: with the new design off (every user today) nothing
 * changes and nothing of the new shell is fetched; the hidden ways in (a
 * `?design=` link for one tab, the account switch at /debug/design) show the
 * marker screen at /__lounge, and "Back to the app" leads to the old shell.
 *
 * Run: scripts/run-e2e.sh shell-switch
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import type { Page, Request } from '@playwright/test';
import { test, expect, bannerControl, TEST_USER, API_BASE, MEMBER_USER, createWorld, openSession, sendSpans, shot, deleteWorlds } from './fixtures';
import { NEW_SHELL_REQUEST } from './fixtures/lounge';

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

async function setAccountNewDesign(page: Page, token: string, on: boolean): Promise<void> {
  const res = await page.request.patch(`${API_BASE}/appearance-settings`, {
    headers: { Authorization: `Bearer ${token}` },
    data: { newDesign: on },
  });
  expect(res.ok(), `PATCH appearance-settings: ${res.status()}`).toBe(true);
}

// Drop the communities this test's worlds created so the shared `testuser` does not pile them up
test.afterEach(async ({ request }) => {
  bannerControl.show = false;
  await deleteWorlds(request);
});

test.describe('Shell switch', () => {
  test('with the new design off, nothing changes and nothing of the new shell is fetched', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await createWorld(request);
    const { context, page, token } = await openSession(browser, TEST_USER);
    try {
      await setAccountNewDesign(page, token, false);
      const urls = recordRequests(page);
      await page.goto('/#/');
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

  test('a ?design= link turns the preview on for this tab only, and reset clears it', async ({ browser }, testInfo) => {
    const { context, page, token } = await openSession(browser, TEST_USER);
    try {
      await setAccountNewDesign(page, token, false);
      await page.goto('/#/__lounge?design=lounge');
      await expect(marker(page)).toBeVisible();
      await expect(page).toHaveURL(/#\/__lounge$/);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
      await expect(oldShell(page)).toHaveCount(0);
      await shot(page, testInfo, '2-marker-from-a-preview-link');

      // A reload keeps the tab's preview.
      await page.reload();
      await expect(marker(page)).toBeVisible();
      await expect(page.getByText('Page not found')).toHaveCount(0);

      // Another browser context (another tab or device) does not have it.
      const other = await openSession(browser, TEST_USER);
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

  test('the account switch at /debug/design shows the new design on another device, then turns it off', async ({
    browser,
  }, testInfo) => {
    const { context, page, token } = await openSession(browser, MEMBER_USER);
    try {
      await setAccountNewDesign(page, token, false);
      await page.goto('/#/debug/design');
      // The card is inside the app shell: the old shell is around it.
      await expect(oldShell(page)).toBeAttached();
      const toggle = page.getByLabel('New design (saved to your account)');
      await expect(toggle).not.toBeChecked();
      const saved = page.waitForResponse(
        (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'PATCH',
      );
      await toggle.check();
      expect((await saved).ok()).toBe(true);
      await shot(page, testInfo, '3-debug-card-on');

      const other = await openSession(browser, MEMBER_USER);
      try {
        await other.page.goto('/#/__lounge');
        await expect(marker(other.page)).toBeVisible();
      } finally {
        await other.context.close();
      }

      // Off again, through the same switch.
      const savedOff = page.waitForResponse(
        (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'PATCH',
      );
      await toggle.uncheck();
      expect((await savedOff).ok()).toBe(true);
      await page.goto('/#/__lounge');
      await expect(page.getByText('Page not found')).toBeVisible();
    } finally {
      await setAccountNewDesign(page, token, false).catch(() => {});
      await context.close();
    }
  });

  test('the banner in the old shell: "Try it" switches at once and saves; "No thanks" stays away after a reload', async ({
    browser,
    request,
  }, testInfo) => {
    test.setTimeout(120_000);
    const lounge = (page: Page) => page.locator('[data-shell="lounge"]');
    const eventually = { timeout: 30_000 };
    // Every other spec starts with the banner dismissed; this one is about the banner.
    bannerControl.show = true;
    const world = await createWorld(request);
    // Enough messages in the channel to scroll, for the scroll-to-latest button.
    const channels = await request.get(`${API_BASE}/channels/community/${world.communityId}`, {
      headers: { Authorization: `Bearer ${world.ownerToken}` },
    });
    const general = ((await channels.json()) as { id: string; type: string }[]).find((c) => c.type === 'TEXT')!;
    for (let i = 0; i < 40; i++) {
      await sendSpans(request, general.id, [{ type: 'PLAINTEXT', text: `filler ${i}\n\nline two\n\nline three` }], world.ownerToken);
    }
    const { context, page, token } = await openSession(browser, MEMBER_USER);
    try {
      await setAccountNewDesign(page, token, false);
      await page.goto('/#/');
      await page.reload();
      await expect(oldShell(page)).toBeAttached();
      const strip = page.getByRole('region', { name: 'New design' });
      const offer = strip.getByText('Try the new design:');
      await expect(offer).toBeVisible();
      await shot(page, testInfo, '5-new-design-banner');

      // In a channel the strip is in flow: the rail, the channel header and the messages start below it, and it
      // covers none of the composer, the scroll-to-latest button, the account menu or the members list.
      await page.goto(`/#/community/${world.communityId}`);
      const composer = page.getByRole('textbox', { name: /^Message #/ });
      await expect(composer).toBeVisible();
      const members = page.getByTestId('member-list');
      await expect(members).toBeVisible();
      const messages = page.getByRole('list', { name: 'Messages' });
      await expect(messages.getByText('filler 39')).toBeVisible();
      // Scroll up until the scroll-to-latest button shows.
      const toLatest = page.getByRole('button', { name: 'Scroll to latest messages' });
      await messages.hover();
      await expect(async () => {
        await page.mouse.wheel(0, -2000);
        await expect(toLatest).toBeVisible({ timeout: 1000 });
      }).toPass(eventually);
      const header = page.getByRole('button', { name: 'Search messages' });
      const accountMenu = page.getByRole('button', { name: 'Account menu' });
      const dms = page.getByRole('button', { name: /Direct Messages/ }).first();
      await expect
        .poll(async () => {
          const named = { composer, 'scroll-to-latest': toLatest, 'account menu': accountMenu, 'members list': members };
          const below = { 'channel header': header, messages, rail: dms };
          const s = await strip.boundingBox();
          if (!s) return 'no strip';
          const problems: string[] = [];
          for (const [name, locator] of Object.entries(named)) {
            const o = await locator.boundingBox();
            if (!o) problems.push(`${name}: no box`);
            else if (s.x < o.x + o.width && o.x < s.x + s.width && s.y < o.y + o.height && o.y < s.y + s.height)
              problems.push(`covers the ${name}`);
          }
          for (const [name, locator] of Object.entries(below)) {
            const o = await locator.boundingBox();
            if (!o) problems.push(`${name}: no box`);
            else if (o.y < s.y + s.height) problems.push(`${name} starts above the strip's bottom`);
          }
          return problems.join(', ');
        }, eventually)
        .toBe('');
      await shot(page, testInfo, '5b-new-design-strip-in-a-channel');

      await page.getByRole('button', { name: 'No thanks' }).click();
      await expect(offer).toHaveCount(0);
      await page.reload();
      await expect(oldShell(page)).toBeAttached();
      await expect(offer).toHaveCount(0);

      // The offer is gone, but Settings > Appearance still has the switch; turning it on saves to the account.
      await page.goto('/#/settings');
      const toggle = page.getByRole('switch', { name: 'New design' });
      await expect(toggle).not.toBeChecked();
      const saved = page.waitForResponse(
        (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'PATCH',
      );
      await toggle.click();
      expect((await saved).ok()).toBe(true);
      await expect(lounge(page)).toBeAttached(eventually);

      // And the way back, from inside the new shell's Settings > Appearance.
      await page.goto('/#/settings/appearance');
      const back = page.getByRole('switch', { name: 'New design' });
      await expect(back).toBeChecked(eventually);
      const savedOff = page.waitForResponse(
        (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'PATCH',
      );
      await back.click();
      expect((await savedOff).ok()).toBe(true);
      await expect(lounge(page)).toHaveCount(0, eventually);
    } finally {
      await setAccountNewDesign(page, token, false).catch(() => {});
      await context.close();
    }
    // "Try it" on a browser that has not dismissed the banner.
    const fresh = await openSession(browser, MEMBER_USER);
    try {
      await setAccountNewDesign(fresh.page, fresh.token, false);
      await fresh.page.goto('/#/');
      await fresh.page.reload();
      const saved = fresh.page.waitForResponse(
        (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'PATCH',
      );
      await fresh.page.getByRole('button', { name: 'Try it' }).click();
      expect((await saved).ok()).toBe(true);
      await expect(lounge(fresh.page)).toBeAttached(eventually);

      // Switching back from the new shell's Appearance: the offer does not return ("Try it" was a choice too).
      await fresh.page.goto('/#/settings/appearance');
      const back = fresh.page.getByRole('switch', { name: 'New design' });
      await expect(back).toBeChecked(eventually);
      const savedOff = fresh.page.waitForResponse(
        (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'PATCH',
      );
      await back.click();
      expect((await savedOff).ok()).toBe(true);
      await expect(lounge(fresh.page)).toHaveCount(0, eventually);
      await fresh.page.goto('/#/');
      const loaded = fresh.page.waitForResponse(
        (response) => response.url().includes('/api/appearance-settings') && response.request().method() === 'GET',
      );
      await fresh.page.reload();
      await loaded;
      await expect(oldShell(fresh.page)).toBeAttached();
      await expect(fresh.page.getByRole('region', { name: 'New design' })).toHaveCount(0);
    } finally {
      await setAccountNewDesign(fresh.page, fresh.token, false).catch(() => {});
      await fresh.context.close();
    }
  });

  test('"Back to the app" leads from / to the inbox, still in the preview', async ({ browser }) => {
    const { context, page, token } = await openSession(browser, TEST_USER);
    try {
      await setAccountNewDesign(page, token, false);
      await page.goto('/#/__lounge?design=lounge');
      await expect(marker(page)).toBeVisible();
      await page.getByRole('button', { name: 'Back to the app' }).click();
      await expect(page).toHaveURL(/#\/direct-messages$/);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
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

  test('/login without the preview loads none of the Lounge sign-in chunk', async ({ browser }) => {
    const context = await browser.newContext({ storageState: { cookies: [], origins: [] } });
    const page = await context.newPage();
    const urls = recordRequests(page);
    try {
      await page.goto('/#/login');
      await expect(page.locator('#username')).toBeVisible();
      await expect(page.locator('[data-lounge-auth]')).toHaveCount(0);
      expect(urls.filter((url) => /\/src\/shell\/lounge\/auth\/|\/assets\/LoungeAuth/.test(url))).toEqual([]);
    } finally {
      await context.close();
    }
  });
});
