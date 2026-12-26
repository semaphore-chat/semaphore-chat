/**
 * What an iPhone-sized WebKit can show of the phone rules: fields at least 16 px on a touch screen (iOS zooms
 * below that), and the voice room's way back. Not iOS: no real keyboard and no zoom happen here.
 */
import { devices, expect, test } from '@playwright/test';

const { defaultBrowserType: _engine, ...iphone } = devices['iPhone 14'];
const story = (id: string) => `/?story=${id}&mode=preview`;
const fontSizes = (selector: string) => (elements: Element[]) =>
  elements.filter((element) => element.matches(selector)).map((element) => parseFloat(getComputedStyle(element).fontSize));

test.describe('on an iPhone @engines', () => {
  test.skip(({ browserName }) => browserName !== 'webkit', 'the iPhone profile is WebKit');
  test.use(iphone);

  for (const id of ['kit-kittextfield--states', 'kit-kitcomposer--states']) {
    test(`${id}: no field under 16 px`, async ({ page }) => {
      await page.goto(story(id));
      const fields = page.locator('input:not([type=file]), textarea');
      await expect(fields.first()).toBeVisible();
      const sizes = await fields.evaluateAll(fontSizes('input, textarea'));
      expect(Math.min(...sizes)).toBeGreaterThanOrEqual(16);
    });
  }

  test('a voice room you have not joined has a way back', async ({ page }) => {
    await page.goto(story('shell-voiceroom--pre-join-phone-back'));
    await expect(page.getByRole('button', { name: 'Back to the community' })).toBeInViewport();
  });
});
