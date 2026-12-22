import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * #839: messages missed during a disconnect go in above a newest message that came in live, so the newest row does not
 * change. A reader at the bottom must stay there; one who scrolled up must not be moved.
 */
const STORY = 'shell--chat-list--missed-messages-arrive';
const VIEW = { width: 390, height: 700 };

const row = (page: Page, n: number) => page.getByText(`message m-${n}`, { exact: true });
const deliver = (page: Page) => page.getByRole('button', { name: 'Deliver missed messages' }).click();
const belowEnd = (page: Page) =>
  page.evaluate(() => {
    const list = document.querySelector<HTMLElement>('[role="list"][aria-label="Messages"]')!;
    return Math.round(list.scrollHeight - list.scrollTop - list.clientHeight);
  });

test('a reader at the newest message stays there when missed messages arrive above it', async ({ page }) => {
  await openStory(page, STORY, VIEW);
  await expect(row(page, 61)).toBeInViewport();
  await expect.poll(() => belowEnd(page)).toBeLessThan(2);
  await deliver(page);
  await expect(row(page, 60)).toBeInViewport();
  await expect.poll(() => belowEnd(page)).toBeLessThan(2);
});

test('a reader who scrolled up is not moved', async ({ page }) => {
  await openStory(page, STORY, VIEW);
  await expect(row(page, 61)).toBeInViewport();
  const box = (await page.getByRole('list', { name: 'Messages' }).boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -600);
  await expect.poll(() => belowEnd(page)).toBeGreaterThan(300);
  const scrollTop = () => page.evaluate(() => document.querySelector('[role="list"][aria-label="Messages"]')!.scrollTop);
  const before = await scrollTop();
  await deliver(page);
  await expect.poll(() => belowEnd(page)).toBeGreaterThan(1000);
  expect(Math.abs((await scrollTop()) - before)).toBeLessThan(2);
});
