import { expect, test, type Locator, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The tooltips controls bring themselves (frontend/src/kit/overlays/useTooltip.tsx), for what jsdom cannot show:
 * real hit-testing of a disabled button and of an icon's unpainted parts, `:focus-visible`, and a pointer that
 * really moves between neighbours.
 */
const DESKTOP = { width: 1440, height: 900 };

const tooltips = (page: Page) => page.getByRole('tooltip');
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

async function box(target: Locator) {
  const rect = await target.boundingBox();
  expect(rect).not.toBeNull();
  return rect!;
}

/** Waits past the show delay, on the page's clock, to assert that nothing came. */
const pastDelay = (page: Page) => page.evaluate(() => new Promise((done) => setTimeout(done, 800)));

test.describe('control tooltips', { tag: '@keyboard' }, () => {
  test.beforeEach(async ({ page }) => {
    await openStory(page, 'kit-icon-button--tooltip-playground', DESKTOP);
    await expect(tooltips(page)).toHaveCount(0);
  });

  test('hovering a button shows its label after the delay, and leaving hides it', async ({ page }) => {
    await button(page, 'Mute').hover();
    // Not at once: there is a delay.
    expect(await tooltips(page).count()).toBe(0);
    await expect(tooltips(page)).toHaveText('Mute');
    await page.mouse.move(0, 0);
    await expect(tooltips(page)).toHaveCount(0);
  });

  test('a disabled button says what it is, and a click reaches neither it nor its parent', async ({ page }) => {
    const target = button(page, 'Delete channel');
    await expect(target).toBeDisabled();
    const rect = await box(target);
    const x = rect.x + rect.width / 2;
    const y = rect.y + rect.height / 2;
    await page.mouse.move(x, y);
    await expect(tooltips(page)).toHaveText('Delete channel');
    await page.mouse.click(x, y);
    await expect(page.getByTestId('presses')).toHaveText('button 0, parent 0');
    await expect(tooltips(page)).toHaveText('Delete channel');
    // The parent is clickable: the same press beside the button reaches it.
    await page.mouse.click(rect.x - 4, y);
    await expect(page.getByTestId('presses')).toHaveText('button 0, parent 1');
  });

  // The corner of the box, and the inside of the body (lock and pin): neither has a stroke under it.
  const SPOTS = [
    { where: 'corner', fx: 1.5 / 24, fy: 1.5 / 24 },
    { where: 'inside the outline', fx: 8 / 24, fy: 14.5 / 24 },
  ];
  for (const { where, fx, fy } of SPOTS) {
    test(`a labelled icon and a tipped one say their words at the ${where}`, async ({ page }) => {
      const lock = page.getByRole('img', { name: 'Private channel' });
      for (const [icon, words] of [
        [lock, 'Private channel'],
        // The decorative-to-assistive-technology icon with a `tip`, beside it.
        [lock.locator('xpath=following-sibling::*[1]'), 'Pinned'],
      ] as const) {
        const rect = await box(icon);
        await page.mouse.move(rect.x + rect.width * fx, rect.y + rect.height * fy);
        await expect(tooltips(page)).toHaveText(words);
        await page.mouse.move(0, 0);
        await expect(tooltips(page)).toHaveCount(0);
      }
    });
  }

  test('a click that opens a menu leaves no tooltip, even as the pointer moves in the button', async ({ page }) => {
    const more = button(page, 'More');
    await more.hover();
    await expect(tooltips(page)).toHaveText('More');
    const rect = await box(more);
    await more.click();
    await expect(page.getByRole('menu', { name: 'More' })).toBeVisible();
    await expect(tooltips(page)).toHaveCount(0);
    await page.mouse.move(rect.x + 4, rect.y + rect.height / 2);
    await page.mouse.move(rect.x + rect.width - 4, rect.y + rect.height / 2);
    await pastDelay(page);
    await expect(tooltips(page)).toHaveCount(0);
  });

  test('Tab shows it, Escape hides it', async ({ page }) => {
    await page.keyboard.press('Tab');
    await expect(button(page, 'Mute')).toBeFocused();
    await expect(tooltips(page)).toHaveText('Mute');
    await page.keyboard.press('Escape');
    await expect(tooltips(page)).toHaveCount(0);
    await page.keyboard.press('Tab');
    await expect(tooltips(page)).toHaveText('Deafen');
  });

  for (const how of ['click', 'Enter'] as const) {
    test(`a sheet opened by ${how} focuses Close with no tooltip`, async ({ page }) => {
      const members = button(page, 'Members');
      if (how === 'click') await members.click();
      else {
        await members.focus();
        await page.keyboard.press('Enter');
      }
      await expect(button(page, 'Close')).toBeFocused();
      await pastDelay(page);
      await expect(tooltips(page)).toHaveCount(0);
      // So the first Escape closes the sheet.
      await page.keyboard.press('Escape');
      await expect(page.getByRole('dialog', { name: 'Members' })).toHaveCount(0);
    });
  }

  test('one Escape closes the sheet and the tooltip of an icon under the resting pointer', async ({ page }) => {
    await button(page, 'Members').click();
    await expect(button(page, 'Close')).toBeFocused();
    await page.getByRole('img', { name: 'Text channel' }).hover();
    await expect(tooltips(page)).toHaveText('Text channel');
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog', { name: 'Members' })).toHaveCount(0);
    await expect(tooltips(page)).toHaveCount(0);
  });

  test('a button a press moved away and disabled says its name again on the next hover', async ({ page }) => {
    const move = button(page, 'Move Beta up');
    await move.hover();
    await expect(tooltips(page)).toHaveText('Move Beta up');
    await move.click();
    await expect(move).toBeDisabled();
    await page.mouse.move(0, 0);
    await expect(tooltips(page)).toHaveCount(0);
    await move.hover({ force: true });
    await expect(tooltips(page)).toHaveText('Move Beta up');
  });

  test('moving between neighbours never leaves two tooltips', async ({ page }) => {
    // Counts the panels after every DOM change, so a moment with two is not missed.
    await page.evaluate(() => {
      const w = window as unknown as { mostTooltips: number };
      w.mostTooltips = 0;
      new MutationObserver(() => {
        w.mostTooltips = Math.max(w.mostTooltips, document.querySelectorAll('[role="tooltip"]').length);
      }).observe(document.body, { childList: true, subtree: true });
    });
    for (const name of ['Mute', 'Deafen', 'Mute', 'Deafen']) {
      await button(page, name).hover();
      await expect(tooltips(page)).toHaveText(name);
    }
    expect(await page.evaluate(() => (window as unknown as { mostTooltips: number }).mostTooltips)).toBe(1);
  });
});
