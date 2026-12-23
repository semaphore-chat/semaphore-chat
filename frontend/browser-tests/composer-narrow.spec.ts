import { expect, test, type Locator, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The composer in a narrow box, in a real browser (jsdom lays nothing out): the text takes a row of its own above the
 * buttons, the placeholder stays one line, and the thread beside its channel is wide enough to write in.
 */
const measure = (field: Locator) =>
  field.evaluate((el: HTMLTextAreaElement) => {
    const box = el.closest('.MuiInputBase-root')!;
    const pill = box.parentElement!;
    const buttons = [...pill.querySelectorAll('button')].map((b) => b.getBoundingClientRect());
    const rect = el.getBoundingClientRect();
    return {
      text: rect.width,
      height: rect.height,
      pill: pill.getBoundingClientRect().width,
      pad: rect.top - pill.getBoundingClientRect().top - (pill.getBoundingClientRect().bottom - rect.bottom),
      stacked: buttons.length > 0 && buttons.every((b) => b.top >= rect.bottom),
    };
  });

test('a narrow box gives the text its own row, and the placeholder stays one line', async ({ page }) => {
  await openStory(page, 'kit-composer--narrow', { width: 1440, height: 900 });
  const fields = page.locator('textarea:not([aria-hidden])');
  await expect(fields).toHaveCount(7);
  const all = [];
  for (let i = 0; i < 7; i += 1) all.push(await measure(fields.nth(i)));
  // The first six are under the limit, the last (400 px) keeps one row. The inline editor (the fifth) has no buttons.
  const inline = all[4];
  expect(Math.abs(inline.pad)).toBeLessThan(1);
  for (const narrow of all.slice(0, 6).filter((box) => box !== inline)) {
    expect(narrow.stacked).toBe(true);
    expect(narrow.text).toBeGreaterThan(narrow.pill - 30);
  }
  expect(all[6].stacked).toBe(false);
  expect(all[6].text).toBeGreaterThan(150);
  // A placeholder longer than the box is one line.
  expect(all[1].height).toBe(all[0].height);
});

const thread = (page: Page) => page.getByRole('complementary', { name: 'Thread' });

for (const width of [1200, 1280, 1440]) {
  test(`${width} px: the thread is 400 px, its box has room for text, and the channel stays usable`, async ({ page }) => {
    await openStory(page, 'channel-chat--thread-open', { width, height: 800 });
    const field = thread(page).getByRole('textbox', { name: 'Reply in thread' });
    await expect(field).toBeVisible();
    expect((await thread(page).boundingBox())!.width).toBe(400);
    expect((await measure(field)).text).toBeGreaterThan(150);
    expect((await measure(page.locator('main textarea:not([aria-hidden])'))).text).toBeGreaterThan(150);
  });
}
