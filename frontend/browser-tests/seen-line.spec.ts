import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

// A row's footer holding only the "Seen by" line: wrapping the line in a column changes the row's height.
for (const [size, width] of [['phone', 390], ['desktop', 1280]] as const) {
  test(`a row with a Seen by line keeps its height (${size})`, async ({ page }) => {
    await openStory(page, 'dm-conversation--seen-by', { width, height: 800 });
    const row = page.getByRole('article').filter({ hasText: /Seen by/ });
    await expect(row).toBeVisible();
    await expect.poll(async () => (await row.boundingBox())!.height).toBe(78);
  });
}
