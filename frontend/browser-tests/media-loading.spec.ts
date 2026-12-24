import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

/** MediaLoading over a video: it stays inside the box, takes no clicks and leaves the browser's control bar. */
test('over a playing video it leaves the control bar and takes no clicks', async ({ page }) => {
  await openStory(page, 'kit-media-loading--video-attachments', { width: 320, height: 900 });
  await expect(page.getByRole('status', { name: 'Loading' }).first()).toBeVisible();
  const measured = await page.evaluate(() =>
    Array.from(document.querySelectorAll('video')).map((video) => {
      const box = video.getBoundingClientRect();
      video.scrollIntoView({ block: 'center' });
      const shown = video.getBoundingClientRect();
      const over = video.parentElement!.querySelector('[role="status"]')!;
      const view = over.getBoundingClientRect();
      const backing = over.firstElementChild!.getBoundingClientRect();
      return {
        clear: Math.round(shown.bottom - view.bottom) >= Math.floor(Math.min(48, box.height * 0.4)),
        inside: backing.left >= view.left - 1 && backing.right <= view.right + 1 && backing.top >= view.top - 1 && backing.bottom <= view.bottom + 1,
        pressable: document.elementFromPoint(shown.left + shown.width / 2, shown.top + shown.height / 3) === video,
      };
    }),
  );
  expect(measured).toHaveLength(3);
  for (const one of measured) expect(one).toEqual({ clear: true, inside: true, pressable: true });
});

test('the words stay inside their box at phone width', async ({ page }) => {
  await openStory(page, 'kit-media-loading--over-pictures', { width: 320, height: 900 });
  await expect(page.getByRole('status').first()).toBeVisible();
  const inside = await page.evaluate(() =>
    Array.from(document.querySelectorAll('[role="status"]')).map((over) => {
      const view = over.getBoundingClientRect();
      const backing = over.firstElementChild!.getBoundingClientRect();
      return backing.left >= view.left - 1 && backing.right <= view.right + 1 && backing.top >= view.top - 1 && backing.bottom <= view.bottom + 1;
    }),
  );
  expect(inside).toEqual([true, true, true, true]);
});
