import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * #839: an open thread gets the replies it missed during a disconnect, in above one that came in live. A reader at
 * the end stays there; one who scrolled up is not moved. Both designs: the classic drawer, the Lounge thread.
 */
const THREADS = [
  { design: 'classic', story: 'thread-open--thread-missed-replies', view: { width: 1280, height: 800 } },
  { design: 'Lounge', story: 'channel-chat--thread-missed-replies', view: { width: 390, height: 700 } },
];

const text = (page: Page, n: number) => page.getByText(`reply ${n}`, { exact: true });
/** The thread's scroller: the one around its replies. */
const scroller = (page: Page) =>
  text(page, 1).evaluateHandle((row) => {
    let el: HTMLElement | null = row.parentElement;
    while (el && !(el.scrollHeight > el.clientHeight && /auto|scroll/.test(getComputedStyle(el).overflowY))) {
      el = el.parentElement;
    }
    return el!;
  });
/** The classic drawer's end marker sits above its bottom padding. */
const AT_END = 20;
const send = (page: Page, event: string) => page.evaluate((name) => window.dispatchEvent(new Event(name)), event);

for (const { design, story, view } of THREADS) {
  const open = async (page: Page) => {
    await openStory(page, story, view);
    // The story opens the thread with a scripted click, which can take over 5 s on a slow machine.
    await expect(text(page, 1)).toBeVisible({ timeout: 15_000 });
    // The Lounge list is virtual: its first row is there only near the top, where the thread opens.
    const list = await scroller(page);
    const scrollTop = () => list.evaluate((el) => el.scrollTop);
    const belowEnd = () => list.evaluate((el) => Math.round(el.scrollHeight - el.scrollTop - el.clientHeight));
    /** Waits until the scroll stands still. */
    const still = async () => {
      let before = -1;
      await expect
        .poll(async () => {
          const last = before;
          before = await scrollTop();
          return before - last;
        }, { intervals: [250] })
        .toBe(0);
      return before;
    };
    const wheel = async (by: number, until: () => Promise<void>) => {
      const box = (await list.asElement()!.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      // On a slow machine the thread may still be going somewhere, over the first turn of the wheel.
      await expect(async () => {
        await page.mouse.wheel(0, by);
        await until();
      }).toPass({ timeout: 10_000 });
    };
    return { scrollTop, belowEnd, still, wheel };
  };

  test(`${design}: a reader at the end of the thread stays there`, async ({ page }) => {
    const { belowEnd, still, wheel } = await open(page);
    await still();
    await wheel(2000, () => expect.poll(belowEnd, { timeout: 1_000 }).toBeLessThan(AT_END));
    await still();
    await send(page, 'story:live-reply');
    await expect(text(page, 37)).toBeInViewport();
    await still();
    await send(page, 'story:reconnect');
    await expect(text(page, 36)).toBeInViewport();
    await expect(text(page, 37)).toBeInViewport();
    await expect.poll(belowEnd).toBeLessThan(AT_END);
  });

  test(`${design}: a reader who scrolled up is not moved, and finds the missed replies below`, async ({ page }) => {
    const { belowEnd, still, wheel } = await open(page);
    await still();
    await wheel(2000, () => expect.poll(belowEnd, { timeout: 1_000 }).toBeLessThan(AT_END));
    await still();
    await send(page, 'story:live-reply');
    await expect(text(page, 37)).toBeInViewport();
    await still();
    await wheel(-600, () => expect.poll(belowEnd, { timeout: 1_000 }).toBeGreaterThan(300));
    const before = await still();
    const fromEnd = await belowEnd();
    await send(page, 'story:reconnect');
    await expect.poll(belowEnd).toBeGreaterThan(fromEnd + 100);
    expect(Math.abs((await still()) - before)).toBeLessThan(2);
    await wheel(3000, () => expect.poll(belowEnd, { timeout: 1_000 }).toBeLessThan(AT_END));
    await expect(text(page, 36)).toBeInViewport();
    await expect(text(page, 37)).toBeInViewport();
  });
}
