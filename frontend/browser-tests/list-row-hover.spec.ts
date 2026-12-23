/**
 * `ListRow hoverReplaces` on a screen with both a mouse and a finger: the hidden controls lie over the row's trailing
 * content and must not take the press, not even the tap whose own hover reveals them. jsdom applies no CSS.
 * Playwright's `hasTouch` turns `hover: hover` off, so the touches are sent through CDP into a desktop page
 * (Chromium only).
 */
import { test, expect, type Page } from '@playwright/test';
import { openStory } from './story';

const STORY = 'kit-list-row--hover-replaces';
const VIEW = { width: 1280, height: 800 };

test.skip(({ browserName }) => browserName !== 'chromium', 'CDP');

/** A finger's tap: the browser makes its hover, mouse events and click of it. */
async function tap(page: Page, x: number, y: number) {
  const session = await page.context().newCDPSession(page);
  await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
  await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await session.detach();
}

/** Opens the story and returns the middle of the unfocused row's hidden Dismiss, with presses recorded. */
async function hiddenDismiss(page: Page) {
  await openStory(page, STORY, VIEW);
  expect(await page.evaluate(() => matchMedia('(hover: hover)').matches)).toBe(true);
  await page.evaluate(() => {
    let count = 0;
    document.addEventListener('pointerdown', (e) => document.body.setAttribute('data-pointer', e.pointerType), true);
    document.addEventListener('click', () => document.body.setAttribute('data-clicks', String(++count)), true);
  });
  const dismiss = page.getByRole('button', { name: 'Dismiss' }).nth(1);
  await dismiss.evaluate((button) => {
    button.addEventListener('click', () => button.setAttribute('data-pressed', ''));
  });
  const box = (await dismiss.boundingBox())!;
  return { dismiss, x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** The taps seen so far, so a test can tell that one landed before saying what it did not do. */
const clicks = (page: Page) => page.evaluate(() => Number(document.body.getAttribute('data-clicks') ?? 0));

test('a tap where the hidden Dismiss lies does not press it', async ({ page }) => {
  const { dismiss, x, y } = await hiddenDismiss(page);
  await tap(page, x, y);
  await expect.poll(() => clicks(page)).toBe(1);
  await expect(page.locator('body')).toHaveAttribute('data-pointer', 'touch');
  await expect(dismiss).not.toHaveAttribute('data-pressed');
});

test('a tap on a row already showing them presses the one under the finger', async ({ page }) => {
  const { dismiss, x, y } = await hiddenDismiss(page);
  await page.mouse.move(x, y);
  await tap(page, x, y);
  await expect(dismiss).toHaveAttribute('data-pressed', '');
});

test('the mouse still presses it: it shows on hover first', async ({ page }) => {
  const { dismiss, x, y } = await hiddenDismiss(page);
  await page.mouse.click(x, y);
  await expect(dismiss).toHaveAttribute('data-pressed', '');
});

test('after a tap on the row, the mouse presses it as before', async ({ page }) => {
  const { dismiss, x, y } = await hiddenDismiss(page);
  await tap(page, x, y);
  await expect.poll(() => clicks(page)).toBe(1);
  await page.mouse.move(x - 2, y);
  await page.mouse.click(x, y);
  await expect(dismiss).toHaveAttribute('data-pressed', '');
});
