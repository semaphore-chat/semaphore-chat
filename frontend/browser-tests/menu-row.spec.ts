import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

/** The Menu's row entry (#1356) with real focus: one stop for Up and Down, Left and Right inside it. @keyboard */
test('the quick reaction row is one stop, and Left and Right move inside it @keyboard', async ({ page }) => {
  await openStory(page, 'kit-menu--reaction-row', { width: 1280, height: 800 });
  const item = (name: string) => page.getByRole('menuitemcheckbox', { name });
  await expect(item('Remove your thumbs up reaction')).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(item('React with heart')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('menuitem', { name: 'Reply' })).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(item('React with heart')).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  await expect(item('React with party')).toBeFocused();
});
