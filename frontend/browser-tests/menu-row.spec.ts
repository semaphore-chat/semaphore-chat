import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

/** The Menu's row entry (#1356) with real focus: one stop for Up and Down, Left and Right inside it. @keyboard */
test('the quick reaction row is one stop, and Left and Right move inside it @keyboard', async ({ page }) => {
  await openStory(page, 'kit-menu--reaction-row', { width: 1280, height: 800 });
  const item = (name: string) => page.getByRole('menuitemcheckbox', { name });
  // Never on the row: a stray Enter must not react. (The kit story's Reply shows its key, which is in its name.)
  await expect(page.getByRole('menuitem', { name: 'Reply R', exact: true })).toBeFocused();
  await page.keyboard.press('Home');
  await expect(item('Remove your thumbs up reaction')).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(item('React with heart')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('menuitem', { name: 'Reply R', exact: true })).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(item('React with heart')).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  await expect(item('React with party')).toBeFocused();
});

test('a held Enter on a message row opens its menu and chooses nothing in it @keyboard', async ({ page }) => {
  await openStory(page, 'channel-chat--phone', { width: 1280, height: 800 });
  const row = page.getByRole('article').filter({ hasText: 'you in?' });
  await row.focus();
  // Down without a release: every keydown after the first is a repeat.
  for (let i = 0; i < 4; i++) await page.keyboard.down('Enter');
  await page.keyboard.up('Enter');
  await expect(page.getByRole('menu')).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Reply', exact: true })).toBeFocused();
});
