import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * Touch targets (#941): on a coarse pointer an icon button, a colour swatch and an alert's actions take a press
 * over at least 44 by 44, without looking bigger, and no two of those areas overlap. jsdom has neither layout nor
 * media queries.
 */
test.use({ hasTouch: true, isMobile: true });

const MINIMUM = 44;

/** Each target's hit area: the element, or its `::after` when that reaches further. */
async function hitAreas(page: Page) {
  return page.evaluate(() => {
    const targets = document.querySelectorAll<HTMLElement>('#ladle-root :is([data-kit-hit], input[type="radio"], [role="alert"] button, [role="status"] button)');
    return Array.from(targets).map((el) => {
      const box = el.getBoundingClientRect();
      const after = getComputedStyle(el, '::after');
      const has = after.content !== 'none' && after.position === 'absolute';
      const side = (value: string) => (has ? Math.max(0, -parseFloat(value)) : 0);
      return {
        name: el.getAttribute('aria-label') ?? el.textContent ?? '',
        left: box.left - side(after.left),
        right: box.right + side(after.right),
        top: box.top - side(after.top),
        bottom: box.bottom + side(after.bottom),
        drawn: box.height,
      };
    });
  });
}

for (const story of [
  'kit-list-row--small-actions',
  'kit-colour-field--default',
  'kit-alert--with-actions',
  'kit-alert--secondary-action',
  'kit-alert--secondary-action-long',
  'kit-alert--one-line',
]) {
  test(`${story}: every target is at least ${MINIMUM} by ${MINIMUM} and none overlap`, async ({ page }) => {
    await openStory(page, story, { width: 390, height: 900 });
    expect(await page.evaluate(() => window.matchMedia('(pointer: coarse)').matches)).toBe(true);
    const areas = await hitAreas(page);
    expect(areas.length).toBeGreaterThan(1);
    expect(areas.filter((a) => a.right - a.left < MINIMUM - 0.5 || a.bottom - a.top < MINIMUM - 0.5)).toEqual([]);
    const overlapping = areas.flatMap((a, i) =>
      areas
        .slice(i + 1)
        .filter((b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 0.5 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 0.5)
        .map((b) => `${a.name} / ${b.name}`),
    );
    expect(overlapping).toEqual([]);
  });
}

/**
 * A press just inside every button's drawn edge is that button's: no other control's touch area reaches over it (rows
 * stacked 32 or 40 apart, where the later row would win). Returns "button: edge -> what takes the press".
 */
async function stolenEdges(page: Page) {
  return page.evaluate(() => {
    const stolen: string[] = [];
    let checked = 0;
    const name = (el: Element | null) => el?.closest('button, a')?.getAttribute('aria-label') ?? el?.closest('button, a')?.textContent ?? el?.tagName ?? 'nothing';
    for (const el of Array.from(document.querySelectorAll<HTMLElement>('#ladle-root [data-kit-hit], #ladle-root [data-kit-button]'))) {
      el.scrollIntoView({ block: 'center', inline: 'center' });
      const box = el.getBoundingClientRect();
      if (box.width === 0 || getComputedStyle(el).visibility === 'hidden') continue;
      const x = box.left + box.width / 2;
      const y = box.top + box.height / 2;
      // Only what can be pressed at all (not under a bar pinned over the page, or in a hidden pane).
      if (!el.contains(document.elementFromPoint(x, y))) continue;
      checked++;
      const edges = { top: [x, box.top + 1], bottom: [x, box.bottom - 1], left: [box.left + 1, y], right: [box.right - 1, y] } as const;
      for (const [edge, [px, py]] of Object.entries(edges)) {
        const hit = document.elementFromPoint(px, py);
        if (!el.contains(hit)) stolen.push(`${name(el)}: ${edge} -> ${name(hit)}`);
      }
    }
    return { checked, stolen };
  });
}

for (const [story, width] of [
  ['kit-list-row--stacked-actions', 390],
  ['community-settings--channels', 390],
  ['community-settings--soundboard', 390],
  ['channel-chat--phone', 820],
  ['channel-chat--phone', 1180],
] as const) {
  test(`${story} at ${width}: the edge of every button is its own`, async ({ page }) => {
    await openStory(page, story, { width, height: 900 });
    await expect(page.locator('#ladle-root [data-kit-hit]').first()).toBeVisible();
    // Loaded: nothing still says it is loading.
    await expect(page.locator('#ladle-root [role="status"][aria-label^="Loading"]')).toHaveCount(0);
    const { checked, stolen } = await stolenEdges(page);
    expect(checked).toBeGreaterThan(1);
    expect(stolen).toEqual([]);
  });
}

test('the drawn size is unchanged: a small button is still control.sm tall', async ({ page }) => {
  await openStory(page, 'kit-list-row--small-actions', { width: 390, height: 900 });
  const areas = await hitAreas(page);
  expect(Math.round(areas[0].drawn)).toBe(32);
});

test('long device names wrap instead of being cut, at a phone width', async ({ page }) => {
  await openStory(page, 'kit-list-row--wrapping', { width: 390, height: 900 });
  const cut = await page.evaluate(() => {
    const name = Array.from(document.querySelectorAll('#ladle-root span')).find((s) => s.childNodes[0]?.textContent?.startsWith('Mozilla Firefox'))!;
    return { cut: name.scrollWidth > name.clientWidth, lines: Math.round(name.getBoundingClientRect().height / parseFloat(getComputedStyle(name).lineHeight)) };
  });
  expect(cut.cut).toBe(false);
  expect(cut.lines).toBeGreaterThan(1);
});

test('the settings content is a centred column in a wide window', async ({ page }) => {
  await openStory(page, 'kit-settings-layout--community', { width: 1600, height: 900 });
  const widths = await page.evaluate(() => {
    const main = document.querySelector('main')!;
    const body = main.querySelector<HTMLElement>('[data-kit-settings-body]')!;
    const style = getComputedStyle(body);
    return { island: main.clientWidth, content: body.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight), left: parseFloat(style.paddingLeft), right: parseFloat(style.paddingRight) };
  });
  expect(widths.island).toBeGreaterThan(900);
  expect(Math.round(widths.content)).toBe(820 - 2 * 24);
  expect(widths.left).toBeCloseTo(widths.right, 0);
});

for (const story of ['instance-admin--invites', 'instance-admin--communities']) {
  test(`${story}: a table section takes the island's width, so no column needs a sideways scroll`, async ({ page }) => {
    await openStory(page, story, { width: 1600, height: 900 });
    const table = page.getByRole('region', { name: /invites|communities/i });
    await expect(table).toBeVisible();
    const sizes = await table.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
    expect(sizes.scroll).toBeLessThanOrEqual(sizes.client);
    expect(sizes.client).toBeGreaterThan(820);
  });
}
