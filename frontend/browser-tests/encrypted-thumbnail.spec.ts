import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The thumbnail of a file of an encrypted message, as each engine's canvas makes it: WebP where it can be written,
 * else JPEG with the see-through parts white. Never anything else.
 */
test('a picture is shrunk to 640 as WebP, or as JPEG on white @engines', async ({ page }) => {
  await openStory(page, 'encrypted-files--made-thumbnail', { width: 800, height: 900 });
  await expect(page.getByText(/^image\/(webp 640x400 corner 0,0,0,0|jpeg 640x400 corner 255,255,255,255)$/)).toBeVisible();
});
