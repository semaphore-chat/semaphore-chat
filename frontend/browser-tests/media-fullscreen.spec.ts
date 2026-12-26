/** The full screen player can pause the picture, and the tile has no play button: it plays on after leaving. */
import { expect, test } from '@playwright/test';

test('a picture paused in full screen plays on in the tile @engines', async ({ page }) => {
  await page.goto('/?story=kit-media-tile--full-screen-button&mode=preview');
  const video = page.locator('video');
  const paused = () => video.evaluate((element: HTMLVideoElement) => element.paused);
  await expect.poll(paused).toBe(false);
  await video.hover();
  await page.getByRole('button', { name: 'Full screen' }).click();
  await expect.poll(() => page.evaluate(() => document.fullscreenElement?.tagName ?? null)).toBe('VIDEO');
  await video.evaluate((element: HTMLVideoElement) => element.pause());
  await page.evaluate(() => document.exitFullscreen());
  await expect.poll(paused).toBe(false);
});
