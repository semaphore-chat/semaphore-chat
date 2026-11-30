import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The community left island (shell/lounge/pieces/community) in a real browser: the channel list is one
 * Tab stop with arrows, Home, End and typeahead; the voice cards' Join and Leave and the user card's
 * account menu are reached with Tab; the menu works from the keyboard and Sign out… asks first, Cancel
 * returning to the menu's button; nothing scrolls sideways at 320 px.
 */
const PHONE = { width: 320, height: 700 };
const TABLET = { width: 820, height: 1180 };

const island = (page: Page) => page.getByRole('navigation', { name: 'Couch Co-op' });
const focusedText = (page: Page) => page.evaluate(() => document.activeElement?.textContent?.trim() ?? null);
const focusedName = (page: Page) =>
  page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent?.trim() ?? null);

/** Tab until `name` has focus (at most `max` presses); returns the presses it took. */
async function tabTo(page: Page, name: string, max = 30): Promise<number> {
  for (let i = 1; i <= max; i += 1) {
    await page.keyboard.press('Tab');
    if ((await focusedName(page)) === name) return i;
  }
  throw new Error(`${name} not reached with Tab`);
}

test.describe('community-left @keyboard', () => {
  test('the channel list is one Tab stop; arrows, Home, End and typeahead move in it; Tab leaves it', async ({ page }) => {
    await openStory(page, 'community-left--five-channels', TABLET);
    const islandLinks = island(page).getByRole('link');
    // One Tab stop among the channel rows' links (the room cards' name links are separate stops, below the list).
    expect(
      await islandLinks.evaluateAll((all) => all.filter((a) => a.hasAttribute('data-lounge-row') && a.tabIndex === 0).length),
    ).toBe(1);
    await tabTo(page, 'Couch Co-op, community menu');
    await page.keyboard.press('Tab');
    // The selected channel is the Tab stop
    expect(await focusedText(page)).toBe('lfg');
    await page.keyboard.press('ArrowDown');
    expect(await focusedText(page)).toMatch(/^mods, unread, private, 1 mention/);
    await page.keyboard.press('Home');
    expect(await focusedText(page)).toBe('general');
    await page.keyboard.press('End');
    expect(await focusedText(page)).toMatch(/^staff-room, private/);
    await page.keyboard.press('c');
    expect(await focusedText(page)).toMatch(/^clips, unread, 2 mentions/);
    await page.keyboard.press('Tab');
    // Next stop after the list: the first voice card's name link, then its button.
    expect(await focusedText(page)).toBe('Squad Up');
    await page.keyboard.press('Tab');
    expect(await focusedName(page)).toBe('Leave Squad Up');
  });

  test('voice cards: the name link, Leave and Join are reached with Tab', async ({ page }) => {
    await openStory(page, 'community-left--default', TABLET);
    await tabTo(page, 'Squad Up');
    await page.keyboard.press('Tab');
    expect(await focusedName(page)).toBe('Leave Squad Up');
    await page.keyboard.press('Tab');
    expect(await focusedText(page)).toBe('AFK');
    await page.keyboard.press('Tab');
    expect(await focusedName(page)).toBe('Join AFK');
  });

  test('user card: status only; the account menu is its one control and is reached with Tab after the voice rooms', async ({ page }) => {
    await openStory(page, 'community-left--user-deafened', TABLET);
    await expect(page.getByText('Deafened')).toBeVisible();
    await tabTo(page, 'Join AFK');
    await page.keyboard.press('Tab');
    expect(await focusedName(page)).toBe('Account menu');
    expect(await page.getByRole('button', { name: /^(Mute|Deafen)$/ }).count()).toBe(0);
  });

  test('the account menu from the keyboard: Enter opens it, Escape closes it back to its button; Sign out… asks, Cancel returns', async ({ page }) => {
    await openStory(page, 'community-left--not-in-call', TABLET);
    const button = page.getByRole('button', { name: 'Account menu' });
    await button.focus();
    await page.keyboard.press('Enter');
    const menu = page.getByRole('menu', { name: 'Account menu' });
    await expect(menu).toBeVisible();
    await expect(menu.getByRole('menuitem')).toHaveText(['Settings', 'Your profile', 'Sign out…']);
    await page.keyboard.press('Escape');
    await expect(menu).toBeHidden();
    await expect(button).toBeFocused();

    await page.keyboard.press('Enter');
    await expect(menu).toBeVisible();
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    const question = page.getByRole('dialog', { name: 'Sign out?' });
    await expect(question).toBeVisible();
    await question.getByRole('button', { name: 'Cancel' }).click();
    await expect(question).toBeHidden();
    await expect(button).toBeFocused();
  });
});

test('the account stories: the menu open, and the sign-out question over the screen', async ({ page }) => {
  await openStory(page, 'community-left--account-menu', TABLET);
  await expect(page.getByRole('menu', { name: 'Account menu' })).toBeVisible();
  await openStory(page, 'community-left--sign-out-question', TABLET);
  const question = page.getByRole('dialog', { name: 'Sign out?' });
  await expect(question).toBeVisible();
  await expect(question.getByRole('button', { name: 'Sign out' })).toBeVisible();
  await expect(page.getByRole('menu')).toHaveCount(0);
});

for (const story of ['community-left--default', 'community-left--long-names', 'community-left--voice-rooms', 'members-island--long-status']) {
  test(`${story}: no horizontal scroll at 320 px`, async ({ page }) => {
    await openStory(page, story, PHONE);
    const overflow = await page.evaluate(() => ({
      page: document.documentElement.scrollWidth - document.documentElement.clientWidth,
      islands: Array.from(document.querySelectorAll('nav:not([aria-label="Pinned communities"]), aside, [role="dialog"]')).map(
        (el) => (el as HTMLElement).scrollWidth - (el as HTMLElement).clientWidth,
      ),
    }));
    expect(overflow.page).toBeLessThanOrEqual(0);
    for (const extra of overflow.islands) expect(extra).toBeLessThanOrEqual(0);
  });
}

test('the user card stays at the foot of the island while 200 channels scroll', async ({ page }) => {
  await openStory(page, 'community-left--two-hundred-channels', TABLET);
  const settings = page.getByRole('button', { name: 'Account menu' });
  const before = await settings.boundingBox();
  // The island's body scrolls; its footer (the user card) does not.
  await island(page).evaluate((nav) => (nav.firstElementChild as HTMLElement).scrollBy(0, 2000));
  expect(await island(page).evaluate((nav) => (nav.firstElementChild as HTMLElement).scrollTop)).toBeGreaterThan(0);
  const after = await settings.boundingBox();
  expect(after?.y).toBeCloseTo(before?.y ?? 0, 0);
  const navBox = await island(page).boundingBox();
  expect((after?.y ?? 0) + (after?.height ?? 0)).toBeLessThanOrEqual((navBox?.y ?? 0) + (navBox?.height ?? 0));
});

test('resizing across the phone breakpoint keeps the island: its scroll position and the focused channel stay', async ({ page }) => {
  await openStory(page, 'community-left--two-hundred-channels', { width: 1300, height: 800 });
  const body = () => island(page).evaluate((nav) => (nav.firstElementChild as HTMLElement).scrollTop);
  await island(page).evaluate((nav) => {
    (nav.firstElementChild as HTMLElement).scrollTop = 600;
  });
  await page.getByRole('link', { name: /^channel-40\b/ }).focus();
  const before = await body();
  expect(before).toBeGreaterThan(0);
  for (const width of [900, 390, 1300]) {
    await page.setViewportSize({ width, height: 800 });
    expect(await page.evaluate(() => document.activeElement?.textContent ?? '')).toMatch(/^channel-40\b/);
    expect(await body()).toBeGreaterThan(0);
  }
});
