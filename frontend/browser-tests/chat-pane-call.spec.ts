import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The ChatPane call slot in a real browser (#848 C4, V3b): the split separator drags with a pointer and moves with the
 * arrow keys, the call keeps between a quarter and three quarters of the height, `full` covers the conversation (which
 * is hidden and inert but laid out), and `hidden` shows nothing of the call.
 */
const DESKTOP = { width: 900, height: 800 };
const PHONE = { width: 390, height: 844 };

const separator = (page: Page) => page.getByRole('separator', { name: 'Resize the call' });
const box = (page: Page, selector: string) =>
  page.evaluate((s) => {
    const r = document.querySelector(s)!.getBoundingClientRect();
    return { top: r.top, height: r.height, bottom: r.bottom, width: r.width };
  }, selector);
const callBox = (page: Page) => box(page, '[data-testid="chat-pane-call"]');
/** The area the ratio divides: from the call's top to the composer's bottom (everything under the header). */
const area = async (page: Page) =>
  page.evaluate(() => {
    const call = document.querySelector('[data-testid="chat-pane-call"]')!;
    const below = call.parentElement!.getBoundingClientRect();
    return { top: below.top, height: below.height };
  });
const ratioNow = async (page: Page) => Number(await separator(page).getAttribute('aria-valuenow'));

test('split: the call is above the separator, the list and composer below it', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-split', DESKTOP);
  const call = await callBox(page);
  const sep = await separator(page).boundingBox();
  const list = await page.getByRole('textbox', { name: 'Message aiko' }).boundingBox();
  expect(sep).not.toBeNull();
  expect(call.bottom).toBeLessThanOrEqual(sep!.y + 1);
  expect(sep!.y + sep!.height).toBeLessThanOrEqual(list!.y);
  // Half and half of what is under the header (the separator takes its own 16 px).
  const a = await area(page);
  expect(Math.abs(call.height / a.height - 0.5)).toBeLessThan(0.03);
  await expect(separator(page)).toHaveAttribute('aria-orientation', 'horizontal');
  await expect(separator(page)).toHaveAttribute('aria-valuenow', '50');
});

test('split: dragging the separator with the pointer resizes the call, and it stops at 25% and 75%', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-split', DESKTOP);
  const a = await area(page);
  const sep = (await separator(page).boundingBox())!;
  const x = sep.x + sep.width / 2;
  await page.mouse.move(x, sep.y + sep.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, a.top + a.height * 0.65, { steps: 8 });
  await page.mouse.up();
  expect(Math.abs((await ratioNow(page)) - 65)).toBeLessThanOrEqual(2);
  const dragged = await callBox(page);
  expect(Math.abs(dragged.height / a.height - 0.65)).toBeLessThan(0.04);

  // Far past the bottom, then far past the top: held at the limits.
  const sep2 = (await separator(page).boundingBox())!;
  await page.mouse.move(x, sep2.y + sep2.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, a.top + a.height - 2, { steps: 6 });
  expect(await ratioNow(page)).toBe(75);
  await page.mouse.move(x, a.top + 2, { steps: 6 });
  expect(await ratioNow(page)).toBe(25);
  await page.mouse.up();
  const smallest = await callBox(page);
  expect(Math.abs(smallest.height / a.height - 0.25)).toBeLessThan(0.03);
});

test('split: the separator takes the keyboard, Up and Down in 5% steps, and keeps the focus ring visible', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-split', DESKTOP);
  await page.keyboard.press('Tab');
  // Tab to the separator: the first stops are the header's Back and the call's controls' own buttons.
  await separator(page).focus();
  await expect(separator(page)).toBeFocused();
  const before = await callBox(page);
  await page.keyboard.press('ArrowDown');
  expect(await ratioNow(page)).toBe(55);
  expect((await callBox(page)).height).toBeGreaterThan(before.height);
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  expect(await ratioNow(page)).toBe(45);
  for (let i = 0; i < 8; i += 1) await page.keyboard.press('ArrowUp');
  expect(await ratioNow(page)).toBe(25);
  await page.keyboard.press('End');
  expect(await ratioNow(page)).toBe(75);
  // The focus look: the grip is in the accent with a ring (a shadow on its pseudo element).
  const ring = await page.evaluate(() => getComputedStyle(document.querySelector('[role="separator"][aria-label="Resize the call"]')!, '::after').boxShadow);
  expect(ring).not.toBe('none');
});

test('split: a long chat scrolls inside its own part, the call keeps its height', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-split-long-chat', DESKTOP);
  const before = await callBox(page);
  const list = (await separator(page).boundingBox())!;
  await page.mouse.move(list.x + list.width / 2, list.y + list.height + 150);
  await page.mouse.wheel(0, 2000);
  await expect
    .poll(() => page.evaluate(() => Array.from(document.querySelectorAll<HTMLElement>('div')).some((d) => d.scrollTop > 100)))
    .toBe(true);
  expect((await callBox(page)).height).toBe(before.height);
});

test('full: the call fills the pane under the header; the list and composer are hidden and inert', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-full', DESKTOP);
  await expect(separator(page)).toHaveCount(0);
  const call = await callBox(page);
  const header = await page.getByRole('heading', { name: '# lobby' }).boundingBox();
  expect(call.top).toBeGreaterThanOrEqual(header!.y);
  const composer = page.getByLabel('Message aiko');
  await expect(composer).toBeHidden();
  expect(await composer.evaluate((el) => !!el.closest('[inert]'))).toBe(true);
  // The call reaches the pane's bottom edge (where the composer would be).
  const pane = await page.evaluate(() => {
    const c = document.querySelector('[data-testid="chat-pane-call"]')!.parentElement!.getBoundingClientRect();
    return { top: c.top, bottom: c.bottom };
  });
  expect(Math.abs(call.top - pane.top)).toBeLessThan(1);
  expect(Math.abs(call.bottom - pane.bottom)).toBeLessThan(1);
  // Tab never lands in the hidden conversation.
  for (let i = 0; i < 6; i += 1) {
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => !!document.activeElement?.closest('[inert]'))).toBe(false);
  }
});

test('hidden: nothing of the call shows, and the conversation has the whole pane', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-hidden', DESKTOP);
  await expect(page.getByTestId('chat-pane-call')).toBeHidden();
  await expect(page.getByRole('group', { name: 'aiko' })).toHaveCount(0);
  await expect(separator(page)).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: 'Message aiko' })).toBeVisible();
});

test('split at 390 px: no sideways scroll, and the separator is at least 16 px tall to grab', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-split', PHONE);
  expect(await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
  expect((await separator(page).boundingBox())!.height).toBeGreaterThanOrEqual(16);
});

const activeName = (page: Page) =>
  page.evaluate(() => {
    const el = document.activeElement as HTMLElement | null;
    return { body: el === document.body, label: el?.getAttribute('aria-label') ?? el?.textContent?.trim() ?? '', inert: !!el?.closest('[inert],[hidden]') };
  });

test('focus: the call going hidden moves a focused call button to the composer, not to the body', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-size-keys', DESKTOP);
  await page.getByRole('button', { name: 'Mute' }).focus();
  await page.keyboard.press('Alt+3');
  await expect(page.getByTestId('chat-pane-call')).toBeHidden();
  const now = await activeName(page);
  expect(now.body).toBe(false);
  expect(now.inert).toBe(false);
  await expect(page.getByLabel('Message aiko')).toBeFocused();
});

test('focus: full parks the focus on the call, and going back restores the conversation element', async ({ page }) => {
  await openStory(page, 'kit-chat-pane--call-size-keys', DESKTOP);
  const composer = page.getByLabel('Message aiko');
  await composer.focus();
  await page.keyboard.press('Alt+2');
  await expect(composer).toBeHidden();
  const parked = await activeName(page);
  expect(parked.body).toBe(false);
  expect(parked.inert).toBe(false);
  expect(await page.evaluate(() => document.activeElement?.getAttribute('data-testid'))).toBe('chat-pane-call');
  await page.keyboard.press('Alt+1');
  await expect(composer).toBeFocused();
});
