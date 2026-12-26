import { expect, test } from '@playwright/test';
import { openStory } from './story.ts';

// The native color input behind ColourField's swatch: only a browser has it, lays it out and hovers it.
test('the color picker sits inside the hex field, previews, then chooses once', async ({ page }) => {
  await openStory(page, 'kit-colour-field--picker', { width: 390, height: 800 });
  const picker = page.getByLabel('Accent picker');
  const hex = page.getByRole('textbox', { name: 'Accent (hex)' });
  await expect(picker).toHaveAttribute('type', 'color');

  const field = (await hex.boundingBox())!;
  const swatch = (await picker.boundingBox())!;
  expect(swatch.x).toBeGreaterThanOrEqual(field.x + field.width - 1);
  expect(swatch.x + swatch.width).toBeLessThanOrEqual(390);
  expect(swatch.height).toBeGreaterThan(0);

  await picker.hover();
  await expect(page.getByRole('tooltip')).toHaveText('Pick a color');

  await picker.fill('#123456');
  await expect(hex).toHaveValue('#123456');
  await expect(page.getByText('Chosen: #3b82f6')).toBeVisible();
  await expect(page.getByText('Chosen: #123456')).toBeVisible();
});
