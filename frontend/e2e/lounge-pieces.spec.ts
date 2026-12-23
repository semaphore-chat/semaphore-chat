/**
 * The Lounge's pieces (dock, "All communities" sheet, community left island, members island, user card,
 * banners) on real data, through the hidden community fixture `/__lounge/community/:communityId`. The
 * phone-width tests also run on the real community home `/community/:communityId` (the new shell's at every width
 * since C3; at 820 px and wider it opens a channel, `lounge-wide.spec.ts`).
 *
 * Each test builds its own world (`loungeWorld`): two communities C1 and C2 owned by the seeded `testuser`,
 * and a fresh plain member N who has never been online (so presence is deterministic and N is in no private
 * channel). Assertions use roles and accessible names.
 *
 * Run: scripts/run-e2e.sh lounge-pieces
 */
import type { APIRequestContext, BrowserContext, Locator, Page, Request, Response, TestInfo } from '@playwright/test';
import { test, expect, TEST_USER, API_BASE, openSession, shot, sendSpans, sendTestMessage, createTestCommunity, generateTestName, deleteWorlds } from './fixtures';
import { loginViaApi } from './fixtures/auth.fixture';
import {
  LOUNGE_WHERES,
  NEW_SHELL_REQUEST,
  fixturePath,
  goTo,
  loungePath,
  loungeUrl,
  loungeWorld,
  openFixture,
  type FreshUser,
  type LoungeWhere,
  type LoungeWorld,
} from './fixtures/lounge';

// Not serial: each test builds its own world, so one failure never skips the others.
test.describe.configure({ timeout: 120_000 });

/** Presence and list updates are socket-driven and eventual; CI is slower than a laptop. */
const EVENTUAL = { timeout: 20_000 };

const PHONE = { width: 390, height: 844 };
const COMPACT = { width: 820, height: 900 };
const WIDE = { width: 1440, height: 900 };

const escapeRe = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const startsWith = (text: string) => new RegExp(`^${escapeRe(text)}`);

const dock = (page: Page) => page.getByRole('navigation', { name: 'Communities', exact: true });
const leftIsland = (page: Page) => page.getByRole('navigation', { name: 'Community', exact: true });
const membersIsland = (page: Page) => page.getByRole('complementary', { name: 'Members', exact: true });
/** A voice room's row in the left island, for someone who may join it and isn't in it: a button, "Join <room>". */
const roomRow = (island: Locator, room: string) => island.getByRole('button', { name: `Join ${room}`, exact: true });
const allSheet = (page: Page) => page.getByRole('dialog', { name: 'All communities', exact: true });
const communityLink = (scope: Locator, name: string) => scope.getByRole('link', { name: startsWith(name) });
const header = (page: Page, name: string) => page.getByRole('heading', { name, level: 2, exact: true });

interface Opened {
  context: BrowserContext;
  page: Page;
  /** The access token of this session's login (the session the app's sign-out revokes). */
  token: string;
}

/** N (or anyone) signed in a fresh context, on the fixture of `communityId`. */
async function sessionOnFixture(
  browser: Parameters<typeof openSession>[0],
  user: { username: string; password: string },
  viewport: { width: number; height: number },
  communityId: string,
  communityName?: string,
  opts: { onPage?: (page: Page) => void; where?: LoungeWhere } = {},
): Promise<Opened> {
  const { context, page, token } = await openSession(browser, user, viewport);
  opts.onPage?.(page);
  await openFixture(page, communityId, { communityName, where: opts.where });
  return { context, page, token };
}

/** The server's unread count of `channelId` for the holder of `token` (0 when it has no entry). */
async function serverUnreadCount(request: APIRequestContext, token: string, channelId: string): Promise<number> {
  const res = await request.get(`${API_BASE}/read-receipts/unread-counts`, { headers: { Authorization: `Bearer ${token}` } });
  if (!res.ok()) throw new Error(`GET /read-receipts/unread-counts: ${res.status()}`);
  const rows = (await res.json()) as Array<{ channelId?: string | null; unreadCount: number }>;
  return rows.find((row) => row.channelId === channelId)?.unreadCount ?? 0;
}

/** The "N online" count of the left island's header. */
async function aroundCount(page: Page): Promise<number> {
  const text = await leftIsland(page).getByText(/^\d+ online$/).textContent();
  return Number.parseInt(text ?? '', 10);
}

// Drop the communities this test's worlds created so the shared `testuser` does not pile them up
test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge pieces on the community fixture', () => {
  test("with the new design off the fixture is the old shell's Page not found, and nothing of the new shell loads", async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openSession(browser, world.member, WIDE, 'off');
    try {
      const urls: string[] = [];
      page.on('request', (req: Request) => urls.push(req.url()));
      await page.goto('/#/');
      await page.reload();
      await expect(page.getByTestId('shortcut-announcer')).toBeAttached(EVENTUAL);

      await page.goto(`/#${fixturePath(world.c1.id)}`);
      await expect(page.getByText('Page not found')).toBeVisible(EVENTUAL);
      await expect(page.getByTestId('shortcut-announcer')).toBeAttached();
      await expect(page.locator('[data-shell="lounge"]')).toHaveCount(0);
      await shot(page, testInfo, 'p1-fixture-is-not-found-with-the-design-off');

      expect(urls.length).toBeGreaterThan(0);
      expect(urls.filter((url) => NEW_SHELL_REQUEST.test(url))).toEqual([]);
    } finally {
      await context.close();
    }
  });

  test('the dock and the All sheet list your real communities, the current one marked', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    // The positive control of P1: opening the fixture with the design on does load what NEW_SHELL_REQUEST matches
    // (a renamed chunk or module path would otherwise let P1 pass without testing anything).
    const urls: string[] = [];
    const wide = await sessionOnFixture(browser, world.member, WIDE, world.c1.id, world.c1.name, {
      onPage: (page) => page.on('request', (req: Request) => urls.push(req.url())),
    });
    try {
      const { page } = wide;
      expect(urls.filter((url) => NEW_SHELL_REQUEST.test(url)).length, 'the fixture loads the new shell').toBeGreaterThan(0);
      const bar = dock(page);
      await expect(communityLink(bar, world.c1.name)).toBeVisible(EVENTUAL);
      await expect(communityLink(bar, world.c2.name)).toBeVisible();
      await expect(communityLink(bar, world.c1.name)).toHaveAttribute('aria-current', 'page');
      await expect(communityLink(bar, world.c2.name)).not.toHaveAttribute('aria-current', 'page');

      const all = bar.getByRole('button', { name: 'All communities', exact: true });
      await all.click();
      const sheet = allSheet(page);
      await expect(sheet).toBeVisible();
      await expect(communityLink(sheet, world.c1.name)).toHaveAttribute('aria-current', 'page');
      await expect(communityLink(sheet, world.c2.name)).toBeVisible();
      await expect(communityLink(sheet, world.c2.name)).not.toHaveAttribute('aria-current', 'page');
      // Wide has no user card, no foot of account rows in the sheet: those are the phone's.
      await expect(sheet.getByRole('button', { name: 'Sign out…' })).toHaveCount(0);
      await shot(page, testInfo, 'p2-all-sheet-wide');
      await page.keyboard.press('Escape');
      await expect(sheet).toHaveCount(0);
      await expect(all).toBeFocused();
    } finally {
      await wide.context.close();
    }
  });

  for (const where of LOUNGE_WHERES) {
    test(`at 390 px the dock and the All sheet list your communities, the current one marked, with the phone's foot (${where})`, async ({
      browser,
      request,
    }, testInfo) => {
      const world = await loungeWorld(request);
      const phone = await sessionOnFixture(browser, world.member, PHONE, world.c1.id, world.c1.name, { where });
      try {
        const { page } = phone;
        const bar = dock(page);
        await expect(communityLink(bar, world.c1.name)).toHaveAttribute('aria-current', 'page', EVENTUAL);
        await expect(communityLink(bar, world.c2.name)).toBeVisible();
        await expect(communityLink(bar, world.c2.name)).toHaveAttribute('href', `#${loungePath(where, world.c2.id)}`);
        await bar.getByRole('button', { name: 'All communities', exact: true }).click();
        const sheet = allSheet(page);
        await expect(sheet).toBeVisible();
        await expect(communityLink(sheet, world.c1.name)).toHaveAttribute('aria-current', 'page');
        await expect(communityLink(sheet, world.c2.name)).toBeVisible();
        await expect(communityLink(sheet, world.c2.name)).toHaveAttribute('href', `#${loungePath(where, world.c2.id)}`);
        await expect(sheet.getByRole('link', { name: /^Notifications/ })).toHaveAttribute('href', '#/notifications');
        await expect(sheet.getByRole('link', { name: 'Settings', exact: true })).toBeVisible();
        await expect(sheet.getByRole('link', { name: 'Your profile', exact: true })).toBeVisible();
        await expect(sheet.getByRole('button', { name: 'Sign out…', exact: true })).toBeVisible();
        await shot(page, testInfo, `p2-all-sheet-phone-${where}`);
      } finally {
        await phone.context.close();
      }
    });
  }

  test("the left island shows the server's channels and rooms; a private channel stays hidden from a member; only the owner's community menu has Community settings @smoke", async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const elsewhere = await createTestCommunity(request, { name: generateTestName('lng-away') }, world.owner.token);

    const member = await sessionOnFixture(browser, world.member, WIDE, world.c1.id, world.c1.name);
    const owner = await sessionOnFixture(browser, TEST_USER, WIDE, world.c1.id, world.c1.name);
    try {
      const left = leftIsland(member.page);
      await expect(left.getByRole('link', { name: startsWith('lobby') })).toBeVisible(EVENTUAL);
      // A voice room is a row that joins on a press (#1111), not a link: N may join, so it says "Join hangout".
      await expect(roomRow(left, 'hangout')).toBeVisible();
      await expect(left.getByRole('link', { name: startsWith('staff') })).toHaveCount(0);
      await expect(left.getByText(/^\d+ online$/)).toBeVisible(EVENTUAL);
      expect(await aroundCount(member.page)).toBeGreaterThanOrEqual(1);
      await member.page.getByRole('button', { name: `${world.c1.name}, community menu` }).click();
      await expect(member.page.getByRole('menuitem', { name: 'Leave community' })).toBeVisible();
      await expect(member.page.getByRole('menuitem', { name: 'Community settings' })).toHaveCount(0);
      await member.page.keyboard.press('Escape');
      await shot(member.page, testInfo, 'p3-member-left-island');

      const ownerLeft = leftIsland(owner.page);
      await expect(ownerLeft.getByRole('link', { name: startsWith('staff') })).toBeVisible(EVENTUAL);
      await owner.page.getByRole('button', { name: `${world.c1.name}, community menu` }).click();
      await expect(owner.page.getByRole('menuitem', { name: 'Community settings' })).toBeVisible();
      await shot(owner.page, testInfo, 'p3-owner-community-menu');

      // A community N is not in.
      await openFixture(member.page, elsewhere.id);
      await expect(member.page.getByRole('heading', { name: "You're not a member of this community" })).toBeVisible(EVENTUAL);
      await member.page.getByRole('button', { name: 'Go to your communities' }).click();
      await expect(member.page).toHaveURL(/#\/communities(\?.*)?$/);
    } finally {
      await member.context.close();
      await owner.context.close();
    }
  });

  /**
   * N mentions the owner in C2's `lobby`, the owner being on C1. With `warm`, N posts a plain message there first and
   * the dock shows "new messages", so the mention only increments an existing unread entry.
   */
  async function mentionScenario(
    { browser, request }: { browser: Parameters<typeof openSession>[0]; request: APIRequestContext },
    testInfo: TestInfo,
    warm: boolean,
  ): Promise<void> {
    const world = await loungeWorld(request);
    const owner = await sessionOnFixture(browser, TEST_USER, WIDE, world.c1.id, world.c1.name);
    try {
      const { page } = owner;
      await expect(communityLink(dock(page), world.c2.name)).toBeVisible(EVENTUAL);
      await expect(communityLink(dock(page), world.c2.name)).not.toHaveAccessibleName(/mention/);
      let loads = 0;
      page.on('load', () => (loads += 1));

      if (warm) {
        await sendTestMessage(request, world.c2.lobbyId, 'hello', world.member.token);
        await expect(communityLink(dock(page), world.c2.name)).toHaveAccessibleName(`${world.c2.name}, new messages`, EVENTUAL);
      }
      await sendSpans(
        request,
        world.c2.lobbyId,
        [
          { type: 'USER_MENTION', userId: world.owner.id, text: `@${TEST_USER.username}` },
          { type: 'PLAINTEXT', text: ' lunch?' },
        ],
        world.member.token,
      );

      await expect(communityLink(dock(page), world.c2.name)).toHaveAccessibleName(`${world.c2.name}, 1 mention`, EVENTUAL);
      await dock(page).getByRole('button', { name: 'All communities', exact: true }).click();
      const row = communityLink(allSheet(page), world.c2.name);
      await expect(row).toHaveAccessibleName(/1 mention/, EVENTUAL);
      await expect(row.getByText('1 mention', { exact: true })).toBeVisible();
      await shot(page, testInfo, 'p4-mention-badges');
      expect(loads, 'no page load happened').toBe(0);
    } finally {
      await owner.context.close();
    }
  }

  test('a mention in another community badges the dock and the sheet without a reload (the channel already has an unread entry)', async ({ browser, request }, testInfo) => {
    await mentionScenario({ browser, request }, testInfo, true);
  });

  // Issue #817: the mention is the FIRST message of a channel the owner has no unread entry for. The refetch the
  // message handler starts for the new entry used to overwrite the notification handler's mention increment.
  test('a first message that mentions you badges the dock as a mention, not as "new messages"', async ({
    browser,
    request,
  }, testInfo) => {
    await mentionScenario({ browser, request }, testInfo, false);
  });

  for (const where of LOUNGE_WHERES) {
    test(`new messages bold a channel row; reading it in the Lounge chat clears it, and Back returns to that row (390 px, ${where})`, async ({
      browser,
      request,
    }, testInfo) => {
      const world = await loungeWorld(request);
      const owner = await sessionOnFixture(browser, TEST_USER, PHONE, world.c1.id, world.c1.name, { where });
      try {
        const { page } = owner;
        const lobby = () => leftIsland(page).getByRole('link', { name: startsWith('lobby') });
        await expect(lobby()).toBeVisible(EVENTUAL);
        await expect(lobby()).not.toHaveAccessibleName(/unread/);

        await sendTestMessage(request, world.c1.lobbyId, 'anyone around?', world.member.token);
        await expect(lobby()).toHaveAccessibleName(/unread/, EVENTUAL);
        await shot(page, testInfo, `p5-unread-row-${where}`);

        await lobby().click();
        // A channel opens the Lounge chat (the real route's at phone width since 10c-2b; on the fixture, the chat
        // fixture); its header's Back returns.
        await expect(page.getByRole('heading', { name: '# lobby', level: 1 })).toBeVisible(EVENTUAL);
        await expect(page.getByRole('article').filter({ hasText: 'anyone around?' })).toBeVisible(EVENTUAL);
        await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
        await page.getByRole('button', { name: 'Back to the community' }).click();
        await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
        await expect(header(page, world.c1.name)).toBeVisible(EVENTUAL);
        await expect(lobby()).toBeFocused(EVENTUAL);
        await expect(lobby()).not.toHaveAccessibleName(/unread/, EVENTUAL);
        // The row is cleared in the cache the moment the message is seen; the server must record the read too, even
        // though Back came within the read's 1 s debounce (it was dropped, and the next refetch of the counts, e.g.
        // a mention from a test running alongside, brought "unread" back).
        await expect.poll(() => serverUnreadCount(request, world.owner.token, world.c1.lobbyId), EVENTUAL).toBe(0);
        await expect(page).toHaveURL(loungeUrl(where, world.c1.id));
        await shot(page, testInfo, `p5-back-on-the-row-${where}`);
      } finally {
        await owner.context.close();
      }
    });
  }

  test('members and presence: a newcomer moves from Offline to Online when they sign in, and "N online" follows', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const owner = await sessionOnFixture(browser, TEST_USER, WIDE, world.c1.id, world.c1.name);
    let newcomer: Opened | undefined;
    try {
      const { page } = owner;
      const members = membersIsland(page);
      const row = (scope: Locator, state: 'offline' | 'online') =>
        scope.getByRole('button', { name: new RegExp(`^${escapeRe(world.member.username)}\\s*, ${state}`) });
      /** A group of the members island: its h3 and the rows under it (the heading's parent holds both). */
      const group = (title: 'Online' | 'Offline', scope: Locator = members) =>
        scope.getByRole('heading', { name: new RegExp(`^${title} — \\d+$`), level: 3 }).locator('xpath=..');
      await expect(row(group('Offline'), 'offline')).toBeVisible(EVENTUAL);
      await expect(row(members, 'online')).toHaveCount(0);
      // C1 has exactly two members, the owner (online, this page) and N (never online).
      await expect.poll(() => aroundCount(page).catch(() => -1), { ...EVENTUAL, message: '"1 online": only the owner' }).toBe(1);
      await shot(page, testInfo, 'p6-newcomer-offline');

      newcomer = await sessionOnFixture(browser, world.member, WIDE, world.c1.id, world.c1.name);
      await expect(row(group('Online'), 'online')).toBeVisible(EVENTUAL);
      await expect(row(members, 'offline')).toHaveCount(0);
      await expect.poll(() => aroundCount(page), { ...EVENTUAL, message: '"2 online": the owner and N' }).toBe(2);
      await shot(page, testInfo, 'p6-newcomer-online');

      // Below wide the members are a Sheet, opened from the centre's Members button.
      await page.setViewportSize(COMPACT);
      await expect(membersIsland(page)).toHaveCount(0);
      await page.getByRole('button', { name: 'Members', exact: true }).click();
      const sheet = page.getByRole('dialog', { name: 'Members', exact: true });
      await expect(sheet).toBeVisible();
      await expect(row(group('Online', sheet), 'online')).toBeVisible();
      await shot(page, testInfo, 'p6-members-sheet-compact');
    } finally {
      await newcomer?.context.close();
      await owner.context.close();
    }
  });

  for (const [label, viewport, where] of [
    ['390', PHONE, 'fixture'],
    ['1440', WIDE, 'fixture'],
    ['390', PHONE, 'real'],
  ] as const) {
    test(`the dock and the All sheet move between communities inside the Lounge, and the frame stays mounted (${label} px, ${where})`, async ({
      browser,
      request,
    }, testInfo) => {
      const world = await loungeWorld(request);
      const { context, page } = await sessionOnFixture(browser, world.member, viewport, world.c1.id, world.c1.name, { where });
      try {
        await expect(communityLink(dock(page), world.c2.name)).toBeVisible(EVENTUAL);
        // The frame's pieces carry an expando: a remount would lose it.
        await page.evaluate(() => {
          const mark = (selector: string, key: string) => {
            const el = document.querySelector(selector) as (HTMLElement & Record<string, unknown>) | null;
            if (el) el[key] = true;
          };
          mark('nav[aria-label="Communities"]', '__keptDock');
          mark('nav[aria-label="Community"]', '__keptLeft');
        });
        const kept = () =>
          page.evaluate(() => ({
            dock: !!(document.querySelector('nav[aria-label="Communities"]') as unknown as Record<string, unknown> | null)?.__keptDock,
            left: !!(document.querySelector('nav[aria-label="Community"]') as unknown as Record<string, unknown> | null)?.__keptLeft,
          }));
        expect(await kept()).toEqual({ dock: true, left: true });

        // The dock to C2, from the keyboard (a click would focus the link anyway): focus must survive the move.
        await communityLink(dock(page), world.c2.name).focus();
        await page.keyboard.press('Enter');
        await expect(page).toHaveURL(loungeUrl(where, world.c2.id), EVENTUAL);
        await expect(header(page, world.c2.name)).toBeVisible(EVENTUAL);
        await expect(communityLink(dock(page), world.c2.name)).toHaveAttribute('aria-current', 'page');
        await expect(communityLink(dock(page), world.c2.name)).toBeFocused();
        await expect(
          page.locator('[data-kit-live-slot] [aria-live="polite"]', { hasText: world.c2.name }).first(),
        ).toBeAttached(EVENTUAL);
        expect(await kept(), 'the dock and the left island were not remounted').toEqual({ dock: true, left: true });
        await shot(page, testInfo, `p7-dock-to-c2-${label}-${where}`);

        // The All sheet back to C1.
        await dock(page).getByRole('button', { name: 'All communities', exact: true }).click();
        await communityLink(allSheet(page), world.c1.name).click();
        await expect(page).toHaveURL(loungeUrl(where, world.c1.id), EVENTUAL);
        await expect(allSheet(page)).toHaveCount(0);
        await expect(header(page, world.c1.name)).toBeVisible(EVENTUAL);
        await expect(communityLink(dock(page), world.c1.name)).toHaveAttribute('aria-current', 'page');
        expect(await kept(), 'still not remounted after the sheet').toEqual({ dock: true, left: true });
      } finally {
        await context.close();
      }
    });
  }

  /**
   * Confirms the sign-out question and checks what a signed-out session looks like: the server ended it (the session's
   * access token and refresh cookie, captured before, are refused when replayed from a fresh request context), the
   * browser is on the login page and stays there across a reload, and nothing of the preview outlives it.
   */
  async function confirmSignOutAndExpectEnded(
    session: Opened,
    question: Locator,
    user: FreshUser,
    world: LoungeWorld,
    fresh: () => Promise<APIRequestContext>,
  ): Promise<void> {
    const { context, page, token } = session;
    const refreshCookie = (await context.cookies()).find((cookie) => cookie.name === 'refresh_token')?.value;
    expect(refreshCookie, 'the session has a refresh cookie before signing out').toBeTruthy();

    // The server's answer, not a timeout: on a slow logout the app navigates anyway and owes the server call.
    const logout = page.waitForResponse((res: Response) => res.url().endsWith('/api/auth/logout') && res.request().method() === 'POST');
    await question.getByRole('button', { name: 'Sign out', exact: true }).click();
    expect((await logout).ok(), 'the server confirmed the logout').toBe(true);

    await expect(page).toHaveURL(/#\/login/, EVENTUAL);
    await expect.poll(() => page.evaluate(() => sessionStorage.getItem('semaphore-design-preview')), EVENTUAL).toBeNull();

    // Replayed from a context that never saw the logout's Set-Cookie: only the server can refuse them.
    const replay = await fresh();
    try {
      const refresh = await replay.post(`${API_BASE}/auth/refresh`, { headers: { cookie: `refresh_token=${refreshCookie}` } });
      expect(refresh.status(), 'the old refresh token is refused after sign-out').toBe(401);
      const profile = await replay.get(`${API_BASE}/users/profile`, { headers: { Authorization: `Bearer ${token}` } });
      expect(profile.status(), 'the old access token is refused after sign-out').toBe(401);
    } finally {
      await replay.dispose();
    }

    // A reload stays on the login page: let the page settle (any silent refresh it makes has answered), then look.
    const refreshes: number[] = [];
    const onResponse = (res: Response) => {
      if (res.url().endsWith('/api/auth/refresh')) refreshes.push(res.status());
    };
    page.on('response', onResponse);
    await page.reload();
    await expect(page.getByLabel(/^Username/)).toBeVisible(EVENTUAL);
    await page.waitForLoadState('networkidle');
    page.off('response', onResponse);
    expect(refreshes.filter((status) => status < 400), 'no silent refresh succeeded after the reload').toEqual([]);
    await expect(page).toHaveURL(/#\/login/);
    await expect(page.getByLabel(/^Username/)).toBeVisible();

    // Signing in again (same context) and opening the fixture path: the preview was forgotten. (The account's new
    // design is turned off first, so only a preview could still show the fixture.)
    const again = await loginViaApi(context.request, user);
    const off = await context.request.patch(`${API_BASE}/appearance-settings`, {
      headers: { Authorization: `Bearer ${again.accessToken}` },
      data: { newDesign: false },
    });
    expect(off.ok(), `PATCH appearance-settings: ${off.status()}`).toBe(true);
    await page.goto('/');
    await goTo(page, fixturePath(world.c1.id));
    await expect(page.getByText('Page not found')).toBeVisible(EVENTUAL);
    await expect(page.locator('[data-shell="lounge"]')).toHaveCount(0);
  }

  test('signing out from the user card ends the session', async ({ browser, request, playwright }, testInfo) => {
    const world = await loungeWorld(request);
    const fresh = () => playwright.request.newContext();
    const compact = await sessionOnFixture(browser, world.member, COMPACT, world.c1.id, world.c1.name);
    try {
      const { page } = compact;
      await page.getByRole('button', { name: 'Account menu', exact: true }).click();
      await page.getByRole('menuitem', { name: 'Sign out…' }).click();
      const question = page.getByRole('dialog', { name: 'Sign out?' });
      await expect(question).toBeVisible();
      await shot(page, testInfo, 'p8-sign-out-question');
      await confirmSignOutAndExpectEnded(compact, question, world.member, world, fresh);
    } finally {
      await compact.context.close();
    }

    // The phone's way: the All sheet's foot.
    const phone = await sessionOnFixture(browser, world.member, PHONE, world.c1.id, world.c1.name);
    try {
      const { page } = phone;
      await dock(page).getByRole('button', { name: 'All communities', exact: true }).click();
      await allSheet(page).getByRole('button', { name: 'Sign out…', exact: true }).click();
      const question = page.getByRole('dialog', { name: 'Sign out?' });
      await expect(question).toBeVisible();
      await confirmSignOutAndExpectEnded(phone, question, world.member, world, fresh);
    } finally {
      await phone.context.close();
    }
  });

  test('at 390, 820 and 1440 px every piece is placed and the page never scrolls', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await sessionOnFixture(browser, world.member, PHONE, world.c1.id, world.c1.name);
    try {
      const expectNoPageScroll = async (step: string) => {
        const size = await page.evaluate(() => ({
          scrollWidth: document.documentElement.scrollWidth,
          innerWidth: window.innerWidth,
          scrollHeight: document.documentElement.scrollHeight,
          innerHeight: window.innerHeight,
        }));
        expect(size.scrollWidth, `${step}: no horizontal scroll`).toBeLessThanOrEqual(size.innerWidth);
        expect(size.scrollHeight, `${step}: no vertical scroll`).toBeLessThanOrEqual(size.innerHeight);
      };
      const centre = page.getByTestId('lounge-fixture-centre');
      const card = page.getByRole('button', { name: 'Account menu', exact: true });

      for (const [width, viewport] of [
        [390, PHONE],
        [820, COMPACT],
        [1440, WIDE],
      ] as const) {
        await page.setViewportSize(viewport);
        await expect(dock(page)).toBeVisible(EVENTUAL);
        await expect(communityLink(dock(page), world.c1.name)).toBeVisible();
        await expect(leftIsland(page)).toBeVisible();
        await expect(header(page, world.c1.name)).toBeVisible();
        await expect(leftIsland(page).getByRole('heading', { name: 'Voice rooms', level: 2 })).toBeVisible();
        await expect(roomRow(leftIsland(page), 'hangout')).toBeVisible();
        if (width === 390) {
          await expect(centre).toBeHidden();
          await expect(card).toBeHidden();
        } else {
          await expect(centre).toBeVisible();
          await expect(page.getByRole('heading', { name: world.c1.name, level: 1 })).toBeVisible();
          await expect(card).toBeVisible();
        }
        if (width === 1440) await expect(membersIsland(page)).toBeVisible();
        else await expect(membersIsland(page)).toHaveCount(0);
        await expectNoPageScroll(`${width} px`);
        await shot(page, testInfo, `p9-${width}`);
      }
    } finally {
      await context.close();
    }
  });

  test('offline shows the kit banner, and it clears when the connection is back', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await sessionOnFixture(browser, world.member, WIDE, world.c1.id, world.c1.name);
    try {
      const banner = page.locator('[data-shell="lounge"]').getByText(/You're offline/);
      await expect(banner).toHaveCount(0);

      await context.setOffline(true);
      await expect(banner).toBeVisible(EVENTUAL);
      // The old shell's chip is not drawn while the new shell is shown.
      await expect(page.locator('.MuiChip-root')).toHaveCount(0);
      await shot(page, testInfo, 'p10-offline');

      await context.setOffline(false);
      await expect(banner).toHaveCount(0, EVENTUAL);
    } finally {
      await context.setOffline(false).catch(() => {});
      await context.close();
    }
  });

  // ---- The real community home (PR 9b) -----------------------------------------------------------------------

  // Since C3 the real home is the new shell's at 820 px too: its centre opens a text channel beside the list. With the
  // design off it is still the old shell's touch layout.
  test('at 820 px the real path is the new shell with the new design on (a channel beside the list), the old one without', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await openSession(browser, world.member, COMPACT);
    try {
      await page.goto(`/#/community/${world.c1.id}?design=lounge`);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
      await expect(page).toHaveURL(new RegExp(`#/community/${world.c1.id}/channel/[^/?]+$`), EVENTUAL);
      await expect(page.getByRole('heading', { name: /^# /, level: 1 })).toBeVisible(EVENTUAL);
      await expect(communityLink(leftIsland(page), 'lobby')).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Switch community' })).toHaveCount(0);
      await shot(page, testInfo, 'r1-real-path-820-lounge');

      // The preview off for this tab: the old shell's touch layout, its community header and categorised channel list.
      await page.goto(`/#/community/${world.c1.id}?design=classic`);
      await expect(page.getByRole('button', { name: 'Switch community' })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'lobby', exact: true })).toBeVisible(EVENTUAL);
      await expect(page.locator('[data-shell="lounge"]')).toHaveCount(0);
    } finally {
      await context.close();
    }
  });

  test('/community/create at 390 px with the new design on is the new shell\'s create screen, not a community', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await sessionOnFixture(browser, TEST_USER, PHONE, world.c1.id, world.c1.name, { where: 'real' });
    try {
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
      await dock(page).getByRole('button', { name: 'All communities', exact: true }).click();
      await allSheet(page).getByRole('link', { name: 'Create a community', exact: true }).click();
      await expect(page).toHaveURL(/#\/community\/create$/, EVENTUAL);
      await expect(page.getByRole('textbox', { name: /Community name/ })).toBeVisible(EVENTUAL);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached();
      await expect(page.getByText("You're not a member of this community")).toHaveCount(0);
      await shot(page, testInfo, 'r2-create-is-lounge');
    } finally {
      await context.close();
    }
  });

  test('at 390 px the header\'s "N online" opens the members Sheet, and Escape returns focus to it (real path)', async ({
    browser,
    request,
  }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await sessionOnFixture(browser, TEST_USER, PHONE, world.c1.id, world.c1.name, { where: 'real' });
    try {
      const button = leftIsland(page).getByRole('button', { name: /^\d+ online, show members$/ });
      await expect(button).toBeVisible(EVENTUAL);
      await button.click();
      const sheet = page.getByRole('dialog', { name: 'Members', exact: true });
      await expect(sheet).toBeVisible();
      // The owner is online and holds the community's admin role: her group is named for it.
      await expect(sheet.getByRole('heading', { name: 'Community Admin — 1', level: 3, exact: true })).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'r3-members-sheet');
      await page.keyboard.press('Escape');
      await expect(sheet).toHaveCount(0);
      await expect(button).toBeFocused();
    } finally {
      await context.close();
    }
  });

  test('the classic Home tab returns to the community last opened in the Lounge (390 px)', async ({ browser, request }, testInfo) => {
    const world = await loungeWorld(request);
    const { context, page } = await sessionOnFixture(browser, world.member, PHONE, world.c1.id, world.c1.name, { where: 'real' });
    try {
      // A cold deep link landed on the Lounge home; the dock moves to C2 inside it.
      await communityLink(dock(page), world.c2.name).click();
      await expect(page).toHaveURL(loungeUrl('real', world.c2.id), EVENTUAL);
      await expect(header(page, world.c2.name)).toBeVisible(EVENTUAL);

      // Only a debug page is still the old shell's, with its bottom nav.
      await goTo(page, '/debug/notifications');
      await expect(page.locator('[data-shell="lounge"]')).toHaveCount(0, EVENTUAL);
      await page.getByRole('button', { name: 'Home', exact: true }).click();
      await expect(page).toHaveURL(loungeUrl('real', world.c2.id), EVENTUAL);
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
      await expect(header(page, world.c2.name)).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'r4-home-tab-back-to-c2');
    } finally {
      await context.close();
    }
  });
});
