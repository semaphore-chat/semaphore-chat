import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The community left island (shell/lounge/pieces/community) in a real browser: the channel list is one
 * Tab stop with arrows, Home, End and typeahead; the voice rooms' rows and the user card's
 * account menu are reached with Tab; the menu works from the keyboard and Sign out… asks first, Cancel
 * returning to the menu's button; nothing scrolls sideways at 320 px.
 */
const PHONE = { width: 320, height: 700 };
const TABLET = { width: 820, height: 1180 };
// Menus, not sheets: below wide the row's actions are a sheet.
const WIDE = { width: 1440, height: 900 };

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
    // One Tab stop among the channel rows' links (the voice rooms' rows are separate stops, below the list).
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
    // Next stop after the list: the first voice room's row (you are in it: it opens the room), then the next room's.
    expect(await focusedName(page)).toBe('Squad Up, open the room');
    await page.keyboard.press('Tab');
    expect(await focusedName(page)).toBe('Join AFK');
  });

  test("voice rooms: each room's row is one Tab stop; the people under it are not", async ({ page }) => {
    await openStory(page, 'community-left--default', TABLET);
    await tabTo(page, 'Squad Up, open the room');
    await page.keyboard.press('Tab');
    expect(await focusedName(page)).toBe('Join AFK');
    await page.keyboard.press('Shift+Tab');
    expect(await focusedName(page)).toBe('Squad Up, open the room');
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
    await expect(menu.getByRole('menuitem')).toHaveText(['Settings', 'Keyboard shortcuts', 'Your profile', 'Sign out…']);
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

test.describe('community-left channel actions', () => {
  const row = (page: Page, id: string) => page.locator(`[data-lounge-row="${id}"]`);

  test('@keyboard Shift+F10 and the Menu key open the row menu beside it; Escape gives focus back', async ({ page }) => {
    await openStory(page, 'community-left--channel-menu-read', WIDE);
    const menu = page.getByRole('menu', { name: 'general channel menu' });
    await expect(menu).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(menu).toBeHidden();
    const lfg = row(page, 'ch-lfg');
    for (const key of ['Shift+F10', 'ContextMenu']) {
      await lfg.focus();
      await page.keyboard.press(key);
      const opened = page.getByRole('menu', { name: 'lfg channel menu' });
      await expect(opened).toBeVisible();
      const [rowBox, menuBox] = [await lfg.boundingBox(), await opened.boundingBox()];
      expect(menuBox!.y).toBeGreaterThanOrEqual(rowBox!.y);
      await page.keyboard.press('Escape');
      await expect(opened).toBeHidden();
      await expect(lfg).toBeFocused();
    }
  });

  test('a right-click opens the menu at the pointer and does not follow the link', async ({ page }) => {
    await openStory(page, 'community-left--channel-menu-read', WIDE);
    // The story opens its own menu after it renders: an Escape before that closes nothing.
    await expect(page.getByRole('menu', { name: 'general channel menu' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toBeHidden();
    // The closing layer's backdrop would take the press until it has faded.
    await expect(page.locator('.MuiModal-root')).toHaveCount(0);
    const url = page.url();
    const box = (await row(page, 'ch-memes').boundingBox())!;
    await page.mouse.click(box.x + 30, box.y + 10, { button: 'right' });
    const menu = page.getByRole('menu', { name: 'memes channel menu' });
    await expect(menu).toBeVisible();
    const menuBox = (await menu.boundingBox())!;
    expect(Math.abs(menuBox.x - (box.x + 30))).toBeLessThan(16);
    expect(page.url()).toBe(url);
  });

  test('a muted row is dimmed and not bold, and keeps its mention badge', async ({ page }) => {
    await openStory(page, 'community-left--channels-muted', WIDE);
    const look = (name: string) =>
      island(page)
        .getByRole('link', { name: new RegExp(`^${name}\\b`) })
        .evaluate((link) => {
          const line = link.querySelector('span span') ?? link;
          const style = getComputedStyle(line);
          return { color: style.color, weight: style.fontWeight };
        });
    const [muted, plain, unread] = [await look('lfg'), await look('general'), await look('memes')];
    expect(muted.color).not.toBe(plain.color);
    expect(muted.color).not.toBe(unread.color);
    expect(Number(muted.weight)).toBeLessThan(Number(unread.weight));
    await expect(island(page).getByRole('link', { name: /^clips ?, 2 mentions, muted$/ })).toBeVisible();
  });
});

test.describe('community-left channel actions on touch', () => {
  test.use({ hasTouch: true, isMobile: true });

  test('a long press opens the sheet and does not follow the link', async ({ page }) => {
    await openStory(page, 'community-left--channel-menu-read', PHONE);
    const sheet = page.getByRole('dialog', { name: '#general' });
    await expect(sheet).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(sheet).toBeHidden();
    // The closing layer's backdrop would take the press until it has faded.
    await expect(page.locator('.MuiModal-root')).toHaveCount(0);
    const url = page.url();
    const box = (await page.locator('[data-lounge-row="ch-memes"]').boundingBox())!;
    const point = { x: box.x + 40, y: box.y + box.height / 2 };
    const session = await page.context().newCDPSession(page);
    await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
    const opened = page.getByRole('dialog', { name: '#memes' });
    await expect(opened).toBeVisible();
    await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await expect(opened).toBeVisible();
    expect(page.url()).toBe(url);
  });
});
