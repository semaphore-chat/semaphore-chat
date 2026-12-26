import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/** TrimTimeline: dragging by mouse and by finger, which jsdom cannot lay out. The story is a 2 minute buffer, 1:00 to 2:00. */
const STORY = 'shell--loungereplay--trim-ready';

const slider = (page: Page, which: 'start' | 'end') => page.getByRole('slider', { name: `Trim ${which} time` });
const seconds = async (page: Page, which: 'start' | 'end') => Number(await slider(page, which).getAttribute('aria-valuenow'));

test('@engines a mouse drags both handles, and a focused handle takes the arrows', async ({ page }) => {
  await openStory(page, STORY, { width: 900, height: 900 });
  const track = page.getByTestId('trim-track');
  await track.scrollIntoViewIfNeeded();
  const box = (await track.boundingBox())!;
  const x = (at: number) => box.x + (at / 120) * box.width;
  const y = box.y + box.height / 2;
  await page.mouse.move(x(60), y);
  await page.mouse.down();
  await page.mouse.move(x(30), y, { steps: 5 });
  await page.mouse.up();
  expect(Math.abs((await seconds(page, 'start')) - 30)).toBeLessThanOrEqual(1);
  // Past the gutter: as far as it goes
  await page.mouse.move(x(120), y);
  await page.mouse.down();
  await page.mouse.move(0, y, { steps: 5 });
  await page.mouse.up();
  expect(await seconds(page, 'end')).toBe((await seconds(page, 'start')) + 1);
  await expect(slider(page, 'end')).toBeFocused();
  await page.keyboard.press('End');
  expect(await seconds(page, 'end')).toBe(120);
});

test.describe('on a phone', () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });

  test('a finger takes a handle from 20 px away and drags it without scrolling the page', async ({ page, browserName }) => {
    test.skip(browserName !== 'chromium', 'real touch input needs the Chrome protocol');
    await openStory(page, STORY, { width: 390, height: 844 });
    const track = page.getByTestId('trim-track');
    await track.scrollIntoViewIfNeeded();
    const box = (await track.boundingBox())!;
    const x = (at: number) => box.x + (at / 120) * box.width;
    const y = box.y + box.height / 2;
    const scrolled = () =>
      track.evaluate((element) => {
        let total = window.scrollY;
        for (let parent = element.parentElement; parent; parent = parent.parentElement) total += parent.scrollTop;
        return total;
      });
    const before = await scrolled();
    const cdp = await page.context().newCDPSession(page);
    const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', px?: number, py = y) =>
      cdp.send('Input.dispatchTouchEvent', { type, touchPoints: px === undefined ? [] : [{ x: px, y: py }] });
    const grab = x(60) - 20;
    await touch('touchStart', grab);
    for (let step = 1; step <= 6; step += 1) await touch('touchMove', grab - step * 15, y + step * 20);
    await touch('touchEnd');
    const moved = Math.round((90 / box.width) * 120);
    expect(Math.abs((await seconds(page, 'start')) - (60 - moved))).toBeLessThanOrEqual(1);
    expect(await scrolled()).toBe(before);
  });
});

/** Every ruler label's box, left to right: none may touch the next. */
async function rulerGaps(page: Page) {
  return page.getByTestId('trim-ruler').evaluateAll((rulers) =>
    rulers.flatMap((ruler) => {
      const boxes = Array.from(ruler.children, (mark) => mark.firstElementChild!.getBoundingClientRect());
      return boxes.slice(1).map((box, i) => box.left - boxes[i]!.right);
    }),
  );
}

test('@engines ruler labels of a 10 minute buffer never touch, at any width', async ({ page }) => {
  // Twelve story loads
  test.slow();
  for (const story of ['shell--loungereplay--trim-long-buffer', 'kit--trim-timeline--narrow']) {
    for (const width of [320, 390, 600, 700, 900, 1280]) {
      await openStory(page, story, { width, height: 900 });
      await expect.poll(async () => Math.min(...(await rulerGaps(page))), { message: `${story} at ${width}` }).toBeGreaterThanOrEqual(4);
    }
  }
});

test('@engines the dialog is wide for the trim, with its controls centred', async ({ page }) => {
  await openStory(page, 'shell--loungereplay--trim-ready', { width: 1280, height: 900 });
  const dialog = (await page.getByRole('dialog').boundingBox())!;
  expect(dialog.width).toBe(1000);
  const first = (await page.getByRole('button', { name: 'Jump to start of selection' }).boundingBox())!;
  const last = (await page.getByRole('button', { name: 'Refresh preview' }).boundingBox())!;
  const before = first.x - dialog.x;
  const after = dialog.x + dialog.width - (last.x + last.width);
  expect(Math.abs(before - after)).toBeLessThanOrEqual(2);
});
