import { expect, test } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { openStory } from './story.ts';

/** MediaLoading over a video: it stays inside the box, takes no clicks and covers it until there are controls. */
test('before the first frame it covers the box, with no controls, and takes no clicks', async ({ page }) => {
  await openStory(page, 'kit-media-loading--video-attachments', { width: 320, height: 900 });
  await expect(page.getByTestId('media-loading').first()).toBeVisible();
  const measured = await page.evaluate(() =>
    Array.from(document.querySelectorAll('video')).map((video) => {
      const box = video.getBoundingClientRect();
      video.scrollIntoView({ block: 'center' });
      const shown = video.getBoundingClientRect();
      const over = video.parentElement!.querySelector('[data-testid="media-loading"]')!;
      const view = over.getBoundingClientRect();
      const backing = over.firstElementChild!.getBoundingClientRect();
      return {
        covers: Math.abs(shown.bottom - view.bottom) <= 1 && !video.controls && box.height > 0,
        inside: backing.left >= view.left - 1 && backing.right <= view.right + 1 && backing.top >= view.top - 1 && backing.bottom <= view.bottom + 1,
        pressable: document.elementFromPoint(shown.left + shown.width / 2, shown.top + shown.height / 3) === video,
      };
    }),
  );
  expect(measured).toHaveLength(3);
  for (const one of measured) expect(one).toEqual({ covers: true, inside: true, pressable: true });
});

test('the words stay inside their box at phone width', async ({ page }) => {
  await openStory(page, 'kit-media-loading--over-pictures', { width: 320, height: 900 });
  await expect(page.getByTestId('media-loading').first()).toBeVisible();
  const inside = await page.evaluate(() =>
    Array.from(document.querySelectorAll('[data-testid="media-loading"]')).map((over) => {
      const view = over.getBoundingClientRect();
      const backing = over.firstElementChild!.getBoundingClientRect();
      return backing.left >= view.left - 1 && backing.right <= view.right + 1 && backing.top >= view.top - 1 && backing.bottom <= view.bottom + 1;
    }),
  );
  expect(inside).toEqual([true, true, true, true]);
});

/** Longer than the 5 s after which a video that is not playing counts as held back; under the 10 s for controls. */
const GAP_MS = 8_000;

test('@engines a response that goes quiet keeps the view until there is a picture', async ({ page }) => {
  const clip = readFileSync(new URL('./fixtures/slow.webm', import.meta.url));
  const server = createServer((_request, response) => {
    response.writeHead(200, { 'Content-Type': 'video/webm', 'Content-Length': clip.length, 'Cache-Control': 'no-store' });
    response.write(clip.subarray(0, 64));
    const timer = setTimeout(() => response.end(clip.subarray(64)), GAP_MS);
    response.on('close', () => clearTimeout(timer));
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  try {
    const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}/slow.webm`;
    await page.addInitScript((value) => Object.assign(window, { slowVideoUrl: value }), url);
    await openStory(page, 'kit-media-loading--press-to-play', { width: 390, height: 600 });
    await page.getByRole('button', { name: 'Play video slow.mp4' }).click();
    const view = page.getByTestId('media-loading');
    const video = page.locator('video');
    await expect(view).toBeVisible();
    // Every 100 ms until the first frame: the view was never gone and no controls came early.
    const seen = await video.evaluate(
      (element: HTMLVideoElement) =>
        new Promise<{ gaps: number; waited: number }>((resolve) => {
          const start = performance.now();
          let gaps = 0;
          const look = setInterval(() => {
            const waited = performance.now() - start;
            if (element.readyState >= 2 || waited > 20_000) {
              clearInterval(look);
              resolve({ gaps, waited });
            } else if (!element.parentElement!.querySelector('[data-testid="media-loading"]') || element.controls) {
              gaps += 1;
            }
          }, 100);
        }),
    );
    expect(seen.gaps).toBe(0);
    expect(seen.waited).toBeGreaterThan(6_000);
    await expect(view).toHaveCount(0);
    await expect(video).toHaveAttribute('controls', '');
  } finally {
    server.closeAllConnections();
    server.close();
  }
});
