import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

/** A browser drops focus from a field as it is disabled; jsdom does not. */
for (const send of ['Enter', 'button'] as const) {
  test(`a wrong password sent with ${send} leaves focus in the password field`, async ({ page }) => {
    await openStory(page, 'user-settings--sessions-show-code-refused', { width: 1440, height: 900 });
    await page.getByRole('button', { name: 'Show code' }).click();
    const dialog = page.getByRole('dialog');
    const field = dialog.locator('input[name="password"]');
    await expect(field).toBeFocused();
    await page.keyboard.type('wrong password');
    if (send === 'Enter') await page.keyboard.press('Enter');
    else await dialog.getByRole('button', { name: 'Show code' }).click();
    await expect(dialog.getByText('Wrong password', { exact: true })).toBeVisible();
    await expect(field).toBeFocused();
  });
}
