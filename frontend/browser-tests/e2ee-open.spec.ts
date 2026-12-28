import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

const VIEW = { width: 390, height: 700 };

/** Where the row is drawn, to a tenth of a pixel. */
const top = (page: Page, row: string) =>
  page.evaluate((id) => Math.round(document.querySelector(`[data-row="${id}"]`)!.getBoundingClientRect().top * 10) / 10, row);

const listTop = (page: Page) =>
  page.evaluate(() => document.querySelector<HTMLElement>('[role="list"][aria-label="Messages"]')!.scrollTop);

/** The list has nothing left to do: the same scroll position for a while. */
async function settled(page: Page): Promise<void> {
  let before = -1;
  await expect
    .poll(async () => {
      const last = before;
      before = await listTop(page);
      return before - last;
    }, { intervals: [400] })
    .toBe(0);
}

test('rows above the reader that open at once move the first visible row 0 px @engines', async ({ page }) => {
  await openStory(page, 'e2ee--open--waiting-rows-above', VIEW);
  await expect(page.getByText('message 59', { exact: true })).toBeInViewport();
  await settled(page);
  // Scroll up, as a reader does, until the first row below the waiting ones is at the top of the list
  const list = page.getByRole('list', { name: 'Messages' });
  await list.hover();
  for (let turn = 0; turn < 60; turn++) {
    const at = await page.evaluate(() => {
      const list = document.querySelector('[role="list"][aria-label="Messages"]')!;
      const row = document.querySelector('[data-row="m-36"]');
      return row ? row.getBoundingClientRect().top - list.getBoundingClientRect().top : null;
    });
    if (at !== null && at >= 0) break;
    await page.mouse.wheel(0, -100);
    await page.waitForTimeout(50);
  }
  await settled(page);
  // A scroll that arrived late can show a waiting row too: back down until the last one is above the list
  const lastWaitingShows = () =>
    page.evaluate(() => {
      const list = document.querySelector('[role="list"][aria-label="Messages"]')!;
      const row = document.querySelector('[data-row="m-34"]');
      return row !== null && row.getBoundingClientRect().bottom > list.getBoundingClientRect().top;
    });
  for (let turn = 0; turn < 20 && (await lastWaitingShows()); turn++) {
    await page.mouse.wheel(0, 20);
    await settled(page);
  }
  expect(await lastWaitingShows()).toBe(false);
  const waiting = await page.evaluate(() => {
    const height = (id: string) => document.querySelector(`[data-row="${id}"]`)?.getBoundingClientRect().height;
    return { waiting: height('m-34'), oneLine: height('m-37') };
  });
  console.log(`a waiting row is ${waiting.waiting} px high, a row of one line ${waiting.oneLine} px`);
  const before = await top(page, 'm-36');

  await page.getByRole('button', { name: 'Open the waiting rows' }).click();
  await expect(page.locator('[data-row="m-34"]')).toContainText('opened 34');
  await settled(page);
  const moved = (await top(page, 'm-36')) - before;
  console.log(`the first visible row moved ${moved} px`);
  expect(moved).toBe(0);
});

test('a page of 50 opens, and how long it takes @engines', async ({ page, browserName }) => {
  await openStory(page, 'e2ee--open--a-page-of-fifty', VIEW);
  await page.getByRole('button', { name: 'Open two pages of 50' }).click();
  const result = page.getByRole('status');
  await expect(result).toContainText('opened 100');
  console.log(`${browserName}: ${await result.textContent()}`);
});
