import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * "Mike's replay includes voices" where room is short (a phone with the keyboard up): the call's controls stay
 * whole, in a DM's split call and under the call bar of a channel.
 */
const SIZES = [
  { width: 390, height: 844 },
  { width: 390, height: 508 },
  { width: 360, height: 440 },
  { width: 390, height: 360 },
];

/** Every button in `root` is inside the window and every box that clips it, and is what a press there reaches. */
const whole = (page: Page, root: string) =>
  page.evaluate((selector) => {
    const buttons = Array.from(document.querySelectorAll<HTMLElement>(`${selector} button`));
    return buttons.map((button) => {
      const rect = button.getBoundingClientRect();
      let top = 0;
      let bottom = window.innerHeight;
      for (let el = button.parentElement; el; el = el.parentElement) {
        if (getComputedStyle(el).overflowY === 'visible') continue;
        const box = el.getBoundingClientRect();
        top = Math.max(top, box.top);
        bottom = Math.min(bottom, box.bottom);
      }
      const hit = document.elementFromPoint(rect.x + rect.width / 2, rect.y + rect.height / 2);
      const seen = rect.height > 0 && rect.top >= top - 0.5 && rect.bottom <= bottom + 0.5 && button.contains(hit);
      return `${button.getAttribute('aria-label') ?? button.textContent}: ${seen ? 'whole' : 'cut'}`;
    });
  }, root);

const cut = (list: string[]) => list.filter((line) => line.endsWith(': cut'));

for (const size of SIZES) {
  for (const story of ['dm-call--inline-replay-voices', 'dm-call--inline-replay-voices-two']) {
    test(`DM split call keeps its controls whole: ${story} at ${size.width}x${size.height}`, async ({ page }) => {
      await openStory(page, story, size);
      const controls = await whole(page, '[data-testid="lounge-room-controls"]');
      expect(controls.length).toBeGreaterThanOrEqual(4);
      expect(cut(controls)).toEqual([]);
      const dismiss = await page.getByRole('button', { name: 'Dismiss' }).boundingBox();
      expect(dismiss!.x + dismiss!.width).toBeLessThanOrEqual(size.width);
      expect(cut(await whole(page, '[data-testid="lounge-replay-notice"]'))).toEqual([]);
      await expect(page.getByRole('textbox')).toBeInViewport({ ratio: 1 });
    });
  }

  test(`the call bar keeps its controls whole with the notice and the keyboard: ${size.width}x${size.height}`, async ({ page }) => {
    await openStory(page, 'replay-notice--keyboard-up', size);
    const bar = await whole(page, '[aria-label^="Call in"]');
    expect(bar.length).toBeGreaterThanOrEqual(4);
    expect(cut(bar)).toEqual([]);
  });
}

// The story's keyboard covers 36% of the window: these leave about 440 and 360 px in view.
for (const size of [
  { width: 360, height: 688 },
  { width: 390, height: 563 },
]) {
  test(`the channel's composer stays whole above the notice and the bar: ${size.width}x${size.height}`, async ({ page }) => {
    await openStory(page, 'replay-notice--keyboard-up', size);
    expect(cut(await whole(page, '[aria-label^="Call in"]'))).toEqual([]);
    const composer = await page.getByRole('textbox').boundingBox();
    const notice = await page.getByTestId('lounge-replay-notice').boundingBox();
    expect(composer!.y + composer!.height).toBeLessThanOrEqual(notice!.y);
    const hit = await page.evaluate(
      ([x, y]) => document.elementFromPoint(x, y)?.closest('[role="textbox"], textarea, input') !== null,
      [composer!.x + composer!.width / 2, composer!.y + composer!.height - 2],
    );
    expect(hit).toBe(true);
  });
}
