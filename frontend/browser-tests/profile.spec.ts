import { expect, test } from '@playwright/test';
import { tokens } from '../src/theme/generated/tokens.ts';
import { openStory } from './story.ts';

/**
 * Profiles in the new shell at real widths (#848 C4, U2; jsdom does not lay out): the kit ProfileCover's banner is
 * 3:1 with the avatar standing on its lower edge, and the profile Sheet and Settings > Profile fit every width with
 * long text wrapping instead of scrolling the page sideways.
 */
const { phone } = tokens.breakpoint;

const VIEWS = [
  { width: 360, height: 740 },
  { width: phone, height: 800 },
  { width: 820, height: 1180 },
  { width: 1440, height: 900 },
];

const pageOverflows = (page: import('@playwright/test').Page) =>
  page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);

test('kit-profile-cover--covers: a 3:1 banner, the avatar overlapping its lower edge by half', async ({ page }) => {
  await openStory(page, 'kit-profile-cover--covers', { width: 1024, height: 900 });
  const cover = page.locator('[data-kit-profile-cover]').first();
  const box = await cover.boundingBox();
  const banner = await cover.locator('> div').first().boundingBox();
  const avatar = await cover.getByRole('img', { name: /Aiko Tanaka/ }).boundingBox();
  expect(box && banner && avatar).toBeTruthy();
  expect(Math.abs(banner!.width / banner!.height - 3)).toBeLessThan(0.05);
  expect(avatar!.height).toBe(tokens.avatar.xl);
  // Its middle sits on the banner's lower edge, and it starts inside the cover.
  expect(Math.abs(avatar!.y + avatar!.height / 2 - (banner!.y + banner!.height))).toBeLessThan(tokens.space.xs + 1);
  expect(avatar!.x).toBeGreaterThan(box!.x);
});

for (const view of VIEWS) {
  test(`profile-sheet--long-content at ${view.width}: long text wraps, the Sheet fits, nothing scrolls sideways`, async ({ page }) => {
    await openStory(page, 'profile-sheet--long-content', view);
    const sheet = page.getByRole('dialog', { name: 'Profile' });
    await expect(sheet.getByRole('heading', { name: /Maximilian/ })).toBeVisible();
    const sheetBox = await sheet.boundingBox();
    expect(sheetBox!.x).toBeGreaterThanOrEqual(0);
    expect(sheetBox!.x + sheetBox!.width).toBeLessThanOrEqual(view.width + 1);
    const handle = await sheet.getByText(/^@a_handle_that/).boundingBox();
    expect(handle!.x + handle!.width).toBeLessThanOrEqual(sheetBox!.x + sheetBox!.width + 1);
    expect(await pageOverflows(page)).toBe(false);
  });

  test(`user-settings--profile-long-text at ${view.width}: the preview and the fields fit the content island`, async ({ page }) => {
    await openStory(page, 'user-settings--profile-long-text', view);
    await expect(page.getByRole('textbox', { name: /Display name/ })).toBeVisible();
    const cover = await page.locator('[data-kit-profile-cover]').boundingBox();
    const main = await page.locator('main').boundingBox();
    expect(cover!.x + cover!.width).toBeLessThanOrEqual(main!.x + main!.width + 1);
    expect(await pageOverflows(page)).toBe(false);
  });
}
