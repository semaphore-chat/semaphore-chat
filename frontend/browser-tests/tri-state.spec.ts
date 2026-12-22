import { expect, test } from '@playwright/test';
import { tokens } from '../src/theme/generated/tokens.ts';
import { openStory } from './story.ts';

/** What jsdom cannot show of TriState: the sizes the media queries give, the wrap at 320px and the focus ring. */
const radios = (page: import('@playwright/test').Page) => page.getByRole('radio');
const boxes = (page: import('@playwright/test').Page) =>
  radios(page).evaluateAll((els) =>
    els.map((el) => {
      const rect = el.getBoundingClientRect();
      return { width: rect.width, height: rect.height, right: rect.right };
    }),
  );

test('on a phone every segment is at least a 44px touch target, inside a 320px screen', async ({ page }) => {
  await openStory(page, 'kit-tri-state--long-label', { width: 320, height: 700 });
  for (const box of await boxes(page)) {
    expect(box.width).toBeGreaterThanOrEqual(44);
    expect(box.height).toBeGreaterThanOrEqual(44);
    expect(box.right).toBeLessThanOrEqual(320);
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
});

test('on the desktop the segments are dense', async ({ page }) => {
  await openStory(page, 'kit-tri-state--dense', { width: 1440, height: 900 });
  for (const box of await boxes(page)) {
    expect(box.height).toBe(tokens.control.sm);
    expect(box.width).toBe(tokens.control.md);
  }
});

test('keyboard focus draws a ring, and the arrows move it and the value', async ({ page }) => {
  await openStory(page, 'kit-tri-state--states', { width: 1440, height: 900 });
  await page.keyboard.press('Tab');
  const focused = page.locator('[role="radio"]:focus');
  await expect(focused).toHaveAttribute('aria-label', 'Deny');
  await expect(focused).toHaveCSS('outline-width', `${tokens.border.focus}px`);
  await page.keyboard.press('ArrowRight');
  await expect(focused).toHaveAttribute('aria-label', 'Inherit');
  await expect(focused).toHaveAttribute('aria-checked', 'true');
});

test('a blocked segment says why on hover', async ({ page }) => {
  await openStory(page, 'kit-tri-state--states', { width: 1440, height: 900 });
  await page.getByRole('radiogroup', { name: 'Pin messages' }).getByRole('radio', { name: 'Deny' }).hover();
  await expect(page.getByRole('tooltip')).toHaveText("You can't deny this to a role at or above yours.");
});

test('the arrows reach a blocked segment, which says why and keeps the value', async ({ page }) => {
  await openStory(page, 'kit-tri-state--states', { width: 1440, height: 900 });
  const group = page.getByRole('radiogroup', { name: 'Pin messages' });
  await group.getByRole('radio', { name: 'Inherit' }).focus();
  await page.keyboard.press('ArrowLeft');
  await expect(group.getByRole('radio', { name: 'Deny' })).toBeFocused();
  await expect(group.getByRole('radio', { name: 'Inherit' })).toHaveAttribute('aria-checked', 'true');
  await expect(page.getByRole('tooltip')).toHaveText("You can't deny this to a role at or above yours.");
});

test('a touch on a blocked segment shows why', async ({ browser }) => {
  const context = await browser.newContext({ hasTouch: true, isMobile: true });
  const page = await context.newPage();
  await openStory(page, 'kit-tri-state--states', { width: 390, height: 844 });
  await page.getByRole('radiogroup', { name: 'Pin messages' }).getByRole('radio', { name: 'Deny' }).tap({ force: true });
  const line = page.getByRole('radiogroup', { name: 'Pin messages' }).locator('..').getByRole('status');
  expect((await line.boundingBox())?.width).toBeGreaterThan(tokens.control.lg);
  await context.close();
});
