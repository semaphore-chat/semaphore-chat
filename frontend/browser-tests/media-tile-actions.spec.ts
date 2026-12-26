import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * MediaTile's corner actions, which need a real browser: shown on hover and keyboard focus with a mouse, always on
 * touch, a 44 px target there, and clear of the chips, marks and name.
 */
const STORY = 'kit-media-tile--corner-actions';

const opacity = (page: Page, name: string, nth = 0) =>
  page
    .getByRole('button', { name, exact: true })
    .nth(nth)
    .evaluate((el) => getComputedStyle(el.closest('[data-kit-reveal]')!).opacity);

test.describe('with a mouse', () => {
  test('hidden at rest, shown on hover and on keyboard focus; a muted speaker stays', async ({ page }) => {
    await openStory(page, STORY, { width: 800, height: 600 });
    await page.mouse.move(0, 0);
    expect(await opacity(page, 'Stop watching')).toBe('0');
    expect(await opacity(page, 'Stream volume')).toBe('0');
    expect(await opacity(page, 'Stream volume, muted')).toBe('1');
    await page.getByRole('group', { name: "dropbear's screen" }).hover();
    expect(await opacity(page, 'Stop watching')).toBe('1');
    expect(await opacity(page, 'Stream volume')).toBe('1');
    await page.mouse.move(0, 0);
    await page.keyboard.press('Tab');
    await expect(page.getByRole('button', { name: 'Stop watching' }).first()).toBeFocused();
    expect(await opacity(page, 'Stop watching')).toBe('1');
  });
});

test.describe('on touch', () => {
  test.use({ hasTouch: true, isMobile: true });

  for (const width of [390, 768]) {
    test(`at ${width}px: always shown, 44 px to press, over nothing else`, async ({ page }) => {
      await openStory(page, STORY, { width, height: 900 });
      expect(await opacity(page, 'Stop watching')).toBe('1');
      expect(await opacity(page, 'Stream volume')).toBe('1');
      const found = await page.evaluate(() => {
        const problems: string[] = [];
        for (const tile of Array.from(document.querySelectorAll<HTMLElement>('[role="group"]'))) {
          const buttons = Array.from(tile.querySelectorAll<HTMLElement>('button'));
          // The chips, the name and the status marks.
          const others = Array.from(
            tile.querySelectorAll<HTMLElement>('[data-testid="media-tile-detail"], span[aria-hidden="true"], [role="img"]'),
          ).filter((el) => el.getClientRects().length > 0 && !el.closest('button'));
          for (const button of buttons) {
            const box = button.getBoundingClientRect();
            const name = button.getAttribute('aria-label');
            for (const other of others) {
              const o = other.getBoundingClientRect();
              if (Math.min(box.right, o.right) - Math.max(box.left, o.left) > 0.5 && Math.min(box.bottom, o.bottom) - Math.max(box.top, o.top) > 0.5) {
                problems.push(`${name} covers ${other.textContent || other.getAttribute('aria-label')}`);
              }
            }
            const x = box.left + box.width / 2;
            const y = box.top + box.height / 2;
            for (const [dx, dy] of [[-21, 0], [21, 0], [0, -21], [0, 21]]) {
              if (!button.contains(document.elementFromPoint(x + dx, y + dy))) problems.push(`${name}: under 44 px at ${dx},${dy}`);
            }
          }
          if (buttons.length !== 2) problems.push(`buttons: ${buttons.length}`);
        }
        return problems;
      });
      expect(found).toEqual([]);
    });
  }
});
