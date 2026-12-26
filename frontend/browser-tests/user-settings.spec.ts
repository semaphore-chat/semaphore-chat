import { expect, test } from '@playwright/test';
import { tokens } from '../src/theme/generated/tokens.ts';
import { openStory } from './story.ts';

/**
 * The new shell's user settings at real widths (#848 C4, U1a; jsdom does not lay out): the unsaved-changes bar stays
 * pinned to the content island's foot while the section scrolls under it, nothing scrolls the page sideways, and the
 * colour swatches and the session rows fit a phone.
 */
const { phone } = tokens.breakpoint;

const VIEWS = [
  { width: 360, height: 740 },
  { width: phone, height: 800 },
  { width: 820, height: 1180 },
  { width: 1440, height: 900 },
];

for (const view of VIEWS) {
  test(`user-settings--notifications-unsaved at ${view.width}: the bar stays at the island's foot while the section scrolls`, async ({ page }) => {
    await openStory(page, 'user-settings--notifications-unsaved', view);
    const footer = page.locator('[data-slot="footer"]');
    await expect(footer).toContainText('1 unsaved change');
    await expect(footer.getByRole('button', { name: 'Save changes' })).toBeVisible();
    const main = page.locator('main');
    const before = await footer.boundingBox();
    // Scroll whatever scrolls inside the main to its end.
    await page.evaluate(() => {
      for (const element of Array.from(document.querySelectorAll('main, main *'))) {
        if (element.scrollHeight > element.clientHeight + 1 && getComputedStyle(element).overflowY !== 'visible') {
          element.scrollTop = element.scrollHeight;
        }
      }
    });
    const after = await footer.boundingBox();
    const mainBox = await main.boundingBox();
    expect(before && after && mainBox).toBeTruthy();
    expect(Math.abs(after!.y - before!.y)).toBeLessThan(1);
    expect(after!.y + after!.height).toBeLessThanOrEqual(mainBox!.y + mainBox!.height + 1);
    // The last group (Test) is reachable above the bar, not hidden behind it.
    const lastButton = page.getByRole('button', { name: 'Send a test notification' });
    const lastBox = await lastButton.boundingBox();
    expect(lastBox!.y + lastBox!.height).toBeLessThanOrEqual(after!.y + 1);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
    expect(overflow).toBe(false);
  });

  test(`user-settings--appearance at ${view.width}: the swatches wrap inside the island, arrows move between them`, async ({ page }) => {
    await openStory(page, 'user-settings--appearance-older-server', view);
    const swatches = page.getByRole('radiogroup', { name: /ready-made colors/ });
    await expect(swatches).toBeVisible();
    const group = await swatches.boundingBox();
    const main = await page.locator('main').boundingBox();
    expect(group!.x + group!.width).toBeLessThanOrEqual(main!.x + main!.width + 1);
    // Teal (the first swatch) is the sandbox's colour; the arrow moves to Blue, and the hex field follows.
    const teal = page.getByRole('radio', { name: 'Teal' });
    await expect(teal).toBeChecked();
    await teal.focus();
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('radio', { name: 'Blue' })).toBeChecked();
    await expect(page.getByRole('textbox', { name: 'Color (hex)' })).toHaveValue('#3b82f6');
  });

  test(`user-settings--appearance at ${view.width}: at least three theme tiles across, inside the island`, async ({ page }) => {
    await openStory(page, 'user-settings--appearance', view);
    const grid = page.getByRole('radiogroup', { name: 'Dark themes' });
    await expect(grid).toBeVisible();
    const boxes = await grid.locator('[data-theme-drawing]').evaluateAll((tiles) =>
      tiles.slice(0, 3).map((tile) => tile.getBoundingClientRect().toJSON() as { y: number; right: number }),
    );
    expect(new Set(boxes.map((box) => box.y)).size).toBe(1);
    const main = await page.locator('main').boundingBox();
    expect(boxes[2].right).toBeLessThanOrEqual(main!.x + main!.width + 1);
    await grid.getByRole('radio', { name: 'Custom' }).focus();
    await page.keyboard.press('ArrowRight');
    await expect(grid.getByRole('radio', { name: 'Midnight' })).toBeChecked();
  });

  test(`user-settings--sessions-long-names at ${view.width}: long names stay in their rows, the sign-out button in reach`, async ({ page }) => {
    await openStory(page, 'user-settings--sessions-long-names', view);
    const signOut = page.getByRole('button', { name: /^Sign out of Semaphore Desktop/ });
    await expect(signOut).toBeVisible();
    const button = await signOut.boundingBox();
    const main = await page.locator('main').boundingBox();
    expect(button!.x + button!.width).toBeLessThanOrEqual(main!.x + main!.width + 1);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
    expect(overflow).toBe(false);
  });
}
