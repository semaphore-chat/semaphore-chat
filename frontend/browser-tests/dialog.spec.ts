import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

/** Only a browser lays out: what stays in view when a Dialog's content is taller than the screen. */
test('scroll="body" keeps the title and the actions in view while the content scrolls', async ({ page }) => {
  const viewport = { width: 1280, height: 600 };
  await openStory(page, 'kit-dialog--long-content', viewport);
  const dialog = page.getByRole('dialog', { name: 'Who can see #memes?' });
  const save = dialog.getByRole('button', { name: 'Save changes' });
  await expect(save).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByRole('heading', { name: 'Who can see #memes?' })).toBeInViewport({ ratio: 1 });
  const last = dialog.getByText('Role 40', { exact: true });
  await expect(last).not.toBeInViewport();

  await last.scrollIntoViewIfNeeded();
  await expect(last).toBeInViewport();
  await expect(save).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByRole('heading', { name: 'Who can see #memes?' })).toBeInViewport({ ratio: 1 });
});
