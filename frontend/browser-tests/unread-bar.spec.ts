import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The unread bar against real layout, where virtua scrolls and measures: it shows while the unread divider is above
 * the view, and goes once a press has brought the divider on screen.
 */
const VIEWS = [
  { width: 390, height: 700 },
  { width: 1280, height: 800 },
];

const bar = (page: Page) => page.getByRole('region', { name: 'Unread messages' });
const divider = (page: Page) => page.getByRole('separator', { name: 'New' });
const jump = (page: Page) => bar(page).getByRole('button', { name: /new messages/ });

for (const view of VIEWS) {
  test(`a press goes to the first unread message and the bar goes (${view.width}px)`, async ({ page }) => {
    await openStory(page, 'channel-chat--unread-above', view);
    await expect(jump(page)).toHaveAccessibleName(/^34 new messages since /);
    await jump(page).click();
    await expect(divider(page)).toBeInViewport();
    await expect(bar(page)).toHaveCount(0);
    await expect(page.getByText('numbered message 7', { exact: true })).toBeInViewport();
  });

  test(`a first unread message that is not loaded is loaded and shown (${view.width}px)`, async ({ page }) => {
    await openStory(page, 'channel-chat--unread-not-loaded', view);
    await expect(jump(page)).toHaveAccessibleName('34 new messages');
    await jump(page).click();
    await expect(divider(page)).toBeInViewport();
    await expect(bar(page)).toHaveCount(0);
  });

  test(`scrolling up to the divider takes the bar away (${view.width}px)`, async ({ page }) => {
    await openStory(page, 'channel-chat--unread-above', view);
    await expect(bar(page)).toBeVisible();
    await page.getByRole('list', { name: 'Messages' }).hover();
    await expect
      .poll(async () => {
        await page.mouse.wheel(0, -400);
        return bar(page).count();
      })
      .toBe(0);
    await expect(divider(page)).toHaveCount(1);
  });

  test(`Mark as read takes the bar and the divider away (${view.width}px)`, async ({ page }) => {
    await openStory(page, 'channel-chat--unread-above', view);
    await bar(page).getByRole('button', { name: 'Mark as read' }).click();
    await expect(bar(page)).toHaveCount(0);
    await jumpToDividerPlace(page);
    await expect(divider(page)).toHaveCount(0);
  });
}

/** Scrolls up to where the divider was (the list is virtual: a row far away is not in the page). */
async function jumpToDividerPlace(page: Page) {
  const first = page.getByText('numbered message 7', { exact: true });
  await page.getByRole('list', { name: 'Messages' }).hover();
  await expect
    .poll(async () => {
      await page.mouse.wheel(0, -400);
      return first.count();
    })
    .toBe(1);
}
