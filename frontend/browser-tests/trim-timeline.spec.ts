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
