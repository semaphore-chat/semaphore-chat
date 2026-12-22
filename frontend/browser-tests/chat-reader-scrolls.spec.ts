import { devices, expect, test, type Page } from '@playwright/test';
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

/** Inputs that do not scroll the list away, or only just. */
type Input = 'jitter' | 'nested' | 'sideways' | 'upward' | 'slow';

/** Makes the input in the frame of the list's first step, like `addWheel`. */
const addInput = (page: Page, input: Input) =>
  page.addInitScript((input) => {
    window.wheelTurned = false;
    const touch = (target: Element, type: string, x: number, y: number) => {
      const event = new Event(type, { bubbles: true });
      Object.defineProperty(event, 'touches', { value: type === 'touchend' ? [] : [{ clientX: x, clientY: y }] });
      target.dispatchEvent(event);
    };
    const wheel = (target: Element, deltaY: number) =>
      target.dispatchEvent(new WheelEvent('wheel', { deltaY, bubbles: true }));
    const onScroll = (event: Event) => {
      const list = event.target;
      if (!(list instanceof HTMLElement) || list.getAttribute('aria-label') !== 'Messages') return;
      document.removeEventListener('scroll', onScroll, true);
      window.wheelTurned = true;
      const row = list.querySelector('[data-message-id]')!;
      if (input === 'jitter') {
        wheel(list, -1);
        list.scrollTop -= 1;
      } else if (input === 'nested') {
        const box = document.createElement('div');
        box.style.cssText = 'position:absolute;top:0;width:50px;height:20px;overflow:auto';
        box.innerHTML = '<div style="height:500px"></div>';
        row.append(box);
        box.scrollTop = 200;
        wheel(box, -100);
      } else if (input === 'sideways' || input === 'upward') {
        const [x, y] = input === 'sideways' ? [100, 296] : [198, 200];
        touch(row, 'touchstart', 200, 300);
        touch(row, 'touchmove', x, y);
        touch(row, 'touchend', x, y);
      } else {
        let steps = 40;
        const step = () => {
          wheel(list, -10);
          list.scrollTop -= 10;
          if (--steps > 0) requestAnimationFrame(step);
        };
        step();
      }
    };
    document.addEventListener('scroll', onScroll, true);
  }, input);

for (const input of ['jitter', 'nested', 'sideways', 'upward'] as const) {
  test(`${input} input while the list opens: it still ends at the newest message and follows`, async ({ page }) => {
    await addInput(page, input);
    await openStory(page, LONG, VIEW);
    expect(await settled(page)).toBeLessThan(2);
    await page.getByRole('button', { name: 'Receive a message' }).click();
    await expect(page.getByText('message l-200', { exact: true })).toBeInViewport();
    await expect.poll(() => belowEnd(page)).toBeLessThan(2);
  });
}

test('a slow scroll up in small steps while the list opens keeps the reader’s place', async ({ page }) => {
  await addInput(page, 'slow');
  await openStory(page, LONG, VIEW);
  expect(await settled(page)).toBeGreaterThan(STILL_AWAY);
});

// On iOS virtua holds its position corrections back while the reader scrolls (writing the position stops the scroll),
// unless a scroll of its own is under way. Starting one for a reader of an idle list would switch that off.
test('a flick on an iPhone in an idle list moves nothing under the finger', async ({ playwright, browserName, baseURL }) => {
  test.skip(browserName !== 'chromium', 'starts its own WebKit: once is enough');
  const browser = await playwright.webkit.launch();
  try {
    const page = await browser.newPage({ ...devices['iPhone 14'], baseURL });
    await openStory(page, LONG, VIEW);
    await expect.poll(() => belowEnd(page)).toBeLessThan(2);
    const idleSince = await page.evaluate(() => performance.now());
    await page.waitForFunction((since) => performance.now() - since > 1000, idleSince);
    const moves = await page.evaluate(async () => {
      const list = document.querySelector<HTMLElement>('[role="list"][aria-label="Messages"]')!;
      const count = { scrollBy: 0, overflow: 0 };
      // Only while the flick is moving: after a stall of the machine, virtua takes it for over and rightly applies
      // what it held back.
      let steppedAt = 0;
      const moving = () => performance.now() - steppedAt < 100;
      const scrollBy = list.scrollBy.bind(list);
      list.scrollBy = ((options: ScrollToOptions) => {
        if (moving()) count.scrollBy += 1;
        scrollBy(options);
      }) as typeof list.scrollBy;
      const styles = new MutationObserver(() => {
        if (list.style.overflowY === 'hidden' && moving()) count.overflow += 1;
      });
      styles.observe(list, { attributes: true, attributeFilter: ['style'] });
      const touch = (type: string, y: number) => {
        const event = new Event(type, { bubbles: true });
        Object.defineProperty(event, 'touches', { value: type === 'touchend' ? [] : [{ clientX: 100, clientY: y }] });
        list.dispatchEvent(event);
      };
      const frame = () => new Promise(requestAnimationFrame);
      touch('touchstart', 100);
      for (let i = 1; i <= 40; i++) {
        // The finger for the first steps, then the momentum of the flick.
        if (i <= 8) touch('touchmove', 100 + i * 40);
        if (i === 9) touch('touchend', 420);
        list.scrollTop -= 60;
        steppedAt = performance.now();
        await frame();
        await frame();
      }
      styles.disconnect();
      return count;
    });
    expect(moves).toEqual({ scrollBy: 0, overflow: 0 });
  } finally {
    await browser.close();
  }
});
