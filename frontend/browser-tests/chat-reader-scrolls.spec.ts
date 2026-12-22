import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The list goes to its newest message in several steps (rows are measured on the way). A reader who starts scrolling up
 * between two steps must not be thrown back to the end. The turn of the wheel is made inside the page, in the frame of
 * the list's first step, so it always falls between them.
 */
const VIEW = { width: 390, height: 700 };
const LONG = 'shell--chat-list--long-history';
const SHORT = 'shell--chat-list--missed-messages-arrive';
const TURN = 600;
/** The rows above the reader get their real heights as they come in, so the distance to the end is not exactly TURN. */
const STILL_AWAY = 300;

declare global {
  interface Window {
    turnWheelOnNextScroll: () => void;
    wheelTurned: boolean;
  }
}

const addWheel = (page: Page, now: boolean) =>
  page.addInitScript(
    ({ turn, now }) => {
      window.wheelTurned = false;
      window.turnWheelOnNextScroll = () => {
        const onScroll = (event: Event) => {
          const list = event.target;
          if (!(list instanceof HTMLElement) || list.getAttribute('aria-label') !== 'Messages') return;
          document.removeEventListener('scroll', onScroll, true);
          list.dispatchEvent(new WheelEvent('wheel', { deltaY: -turn, bubbles: true }));
          list.scrollTop -= turn;
          window.wheelTurned = true;
        };
        document.addEventListener('scroll', onScroll, true);
      };
      if (now) window.turnWheelOnNextScroll();
    },
    { turn: TURN, now },
  );

const belowEnd = (page: Page) =>
  page.evaluate(() => {
    const list = document.querySelector<HTMLElement>('[role="list"][aria-label="Messages"]')!;
    return Math.round(list.scrollHeight - list.scrollTop - list.clientHeight);
  });

/** The list has nothing left to do: the same distance from the end for longer than its steps take (150 ms each). */
async function settled(page: Page): Promise<number> {
  await page.waitForFunction(() => window.wheelTurned);
  let before = -1;
  await expect
    .poll(async () => {
      const last = before;
      before = await belowEnd(page);
      return before - last;
    }, { intervals: [400] })
    .toBe(0);
  return before;
}

for (const story of [SHORT, LONG]) {
  test(`${story}: scrolling up while the list opens keeps the reader's place`, async ({ page }) => {
    await addWheel(page, true);
    await openStory(page, story, VIEW);
    expect(await settled(page)).toBeGreaterThan(STILL_AWAY);
  });
}

test('scrolling up while the list goes to a new message keeps the reader’s place', async ({ page }) => {
  await addWheel(page, false);
  await openStory(page, LONG, VIEW);
  await expect(page.getByText('message l-199', { exact: true })).toBeInViewport();
  await expect.poll(() => belowEnd(page)).toBeLessThan(2);
  await page.evaluate(() => window.turnWheelOnNextScroll());
  await page.getByRole('button', { name: 'Receive a message' }).click();
  expect(await settled(page)).toBeGreaterThan(STILL_AWAY);
});

test('a reader who does not scroll is taken to the newest message, past rows not measured yet', async ({ page }) => {
  await openStory(page, LONG, VIEW);
  await expect.poll(() => belowEnd(page)).toBeLessThan(2);
  await page.getByRole('button', { name: 'Receive a message' }).click();
  await expect(page.getByText('message l-200', { exact: true })).toBeInViewport();
  await expect.poll(() => belowEnd(page)).toBeLessThan(2);
});
