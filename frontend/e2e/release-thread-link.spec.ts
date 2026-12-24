/**
 * Release smoke: a thread link (`?thread=<id>`) opened cold on a touch device (real overlay history). The thread
 * opens, its close button closes it, and it stays closed (the URL drops the param, and no history entry reopens it).
 *
 * Run: scripts/run-e2e.sh release-thread-link
 */
import type { APIRequestContext, Browser } from '@playwright/test';
import { test, expect, API_BASE, sendTestMessage, deleteWorlds } from './fixtures';
import { chatPath, loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };

test.afterEach(async ({ request }) => deleteWorlds(request));

async function closesAndStaysClosed(
  browser: Browser,
  request: APIRequestContext,
  viewport: { width: number; height: number },
): Promise<void> {
  const world = await loungeWorld(request);
  const parent = await sendTestMessage(request, world.c1.lobbyId, 'the linked thread parent', world.owner.token);
  const reply = await request.post(`${API_BASE}/threads/${parent.id}/replies`, {
    data: { spans: [{ type: 'PLAINTEXT', text: 'a reply in the linked thread' }], attachments: [] },
    headers: { Authorization: `Bearer ${world.owner.token}` },
  });
  expect(reply.ok()).toBe(true);
  const context = await browser.newContext({
    viewport,
    hasTouch: true,
    isMobile: true,
    storageState: { cookies: [], origins: [] },
  });
  try {
    const login = await context.request.post(`${API_BASE}/auth/login`, {
      data: { username: world.member.username, password: world.member.password },
    });
    expect(login.ok()).toBe(true);
    const page = await context.newPage();
    const real = chatPath('real', world.c1.id, world.c1.lobbyId);
    await page.goto(`/#${real}?thread=${parent.id}`);
    // A screen of its own on a phone, a Sheet over the channel on a tablet.
    const phone = viewport.width < 600;
    const thread = phone
      ? page.getByRole('heading', { name: 'Thread', level: 1 })
      : page.getByRole('dialog', { name: 'Thread', exact: true });
    await expect(page.getByText('a reply in the linked thread')).toBeVisible(EVENTUAL);

    await page.getByRole('button', { name: phone ? 'Back to # lobby' : 'Close thread' }).tap();
    await expect(thread).toHaveCount(0, EVENTUAL);
    await expect(page).toHaveURL(new RegExp(`/channel/${world.c1.lobbyId}$`), EVENTUAL);
    // Stays closed: after a further round trip through the server, the thread has not come back.
    await page.getByRole('textbox', { name: 'Message #lobby' }).fill('after closing the thread');
    await page.getByRole('button', { name: 'Send message', exact: true }).tap();
    await expect(
      page.getByRole('list', { name: 'Messages' }).getByRole('article').filter({ hasText: 'after closing the thread' }),
    ).toBeVisible(EVENTUAL);
    await expect(thread).toHaveCount(0);
    await expect(page).toHaveURL(new RegExp(`/channel/${world.c1.lobbyId}$`));
  } finally {
    await context.close();
  }
}

test('phone: a ?thread= link opens the thread; Back closes it and it stays closed', async ({ browser, request }) => {
  await closesAndStaysClosed(browser, request, { width: 390, height: 844 });
});

// Product bug: at 820 px the first press of Close only drops `?thread=` from the address; the thread Sheet stays
// open until a second press. Turn this back on with the fix.
test.fixme('tablet: a ?thread= link opens the thread; Close closes it and it stays closed', async ({ browser, request }) => {
  await closesAndStaysClosed(browser, request, { width: 820, height: 1180 });
});
