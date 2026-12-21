import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * A window under 480 px high is a phone whatever its width (design guide, Layouts): a phone on its side keeps the
 * one-pane phone layout, with the other pane mounted but hidden and inert and the dock as the bar under the pane.
 */
const PHONE_LANDSCAPE = { width: 800, height: 360 };

test('800x360 uses the phone layout: one pane shows and the channel list stays hidden and inert', async ({ page }) => {
  await openStory(page, 'kit-three-islands--chat', PHONE_LANDSCAPE);
  const nav = page.locator('nav[aria-label="Channels"]');
  // The hidden pane is still mounted.
  await expect(nav).toHaveCount(1);
  await expect(nav).toBeHidden();
  await expect(page.getByRole('main', { name: 'general in Couch Co-op' })).toBeVisible();

  const state = await page.evaluate(() => {
    const left = document.querySelector('nav[aria-label="Channels"]')!;
    const main = document.querySelector('main')!;
    const dock = document.querySelector('nav[aria-label="Pinned communities"]')!;
    const mainRect = main.getBoundingClientRect();
    const dockRect = dock.getBoundingClientRect();
    return {
      leftHidden: !!left.closest('[hidden]'),
      leftInert: !!left.closest('[inert]'),
      dockUnderMain: dockRect.top >= mainRect.bottom - 1,
      dockAtBottom: window.innerHeight - dockRect.bottom <= 16,
    };
  });
  expect(state).toEqual({ leftHidden: true, leftInert: true, dockUnderMain: true, dockAtBottom: true });
});
