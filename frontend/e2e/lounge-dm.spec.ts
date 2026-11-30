/**
 * A conversation on the Lounge (C4 I2b), `/direct-messages/:dmGroupId`, on real data and the real hooks: the inbox
 * opens it, a message sent there reaches the other person's conversation live, and switching to another conversation
 * carries nothing over (no draft, no typing line, no list from the last one). A DM call is not here: a DM's call shows
 * inline in its Lounge conversation (C4 V3d), and the voice suite (`lounge-pieces`, the DM tests) covers it.
 *
 * Each test builds its own world (`loungeWorld`): the seeded `testuser` (the owner), a fresh member N and another
 * fresh user F. The owner has a DM with N; N has one with F.
 *
 * Run: scripts/run-e2e.sh lounge-dm
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, API_BASE, TEST_USER, openSession, shot, deleteWorlds } from './fixtures';
import { loungeWorld, registerFreshUser, type LoungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };

const escapeRe = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const hashUrl = (path: string) => new RegExp(`#${escapeRe(path)}$`);
/** The conversation's message list: the inbox beside it shows every preview too, so text is scoped to the rows. */
const messages = (page: Page) => page.getByRole('list', { name: 'Messages' });
const row = (page: Page, text: string) => messages(page).getByRole('article').filter({ hasText: text });

interface DmWorld extends LoungeWorld {
  /** The owner's conversation with the member. */
  ownerDmId: string;
  /** The owner's other conversation (with F), to switch to. */
  ownerOtherDmId: string;
  /** The member's conversation with F. */
  friendDmId: string;
  friend: { id: string; username: string; token: string };
  /** The owner as the rows and the header name them (display name, else username). */
  ownerName: string;
}

async function createDm(request: APIRequestContext, token: string, userIds: string[]): Promise<string> {
  const created = await request.post(`${API_BASE}/direct-messages`, { data: { userIds, isGroup: false }, headers: { Authorization: `Bearer ${token}` } });
  if (!created.ok()) throw new Error(`POST /direct-messages: ${created.status()} ${await created.text()}`);
  return (await created.json()).id as string;
}

async function sendDm(request: APIRequestContext, token: string, dmGroupId: string, text: string): Promise<void> {
  const sent = await request.post(`${API_BASE}/messages/dm`, {
    data: { directMessageGroupId: dmGroupId, spans: [{ type: 'PLAINTEXT', text }], attachments: [] },
    headers: { Authorization: `Bearer ${token}` },
  });
  if (!sent.ok()) throw new Error(`POST /messages/dm: ${sent.status()} ${await sent.text()}`);
}

async function dmWorld(request: APIRequestContext): Promise<DmWorld> {
  const world = await loungeWorld(request);
  const friend = await registerFreshUser(request);
  const profile = (await (await request.get(`${API_BASE}/users/profile`, { headers: { Authorization: `Bearer ${world.owner.token}` } })).json()) as {
    username: string;
    displayName?: string | null;
  };
  const ownerDmId = await createDm(request, world.owner.token, [world.member.id]);
  await sendDm(request, world.owner.token, ownerDmId, 'are you coming friday?');
  const ownerOtherDmId = await createDm(request, world.owner.token, [friend.id]);
  await sendDm(request, world.owner.token, ownerOtherDmId, 'the other friday plan');
  const friendDmId = await createDm(request, world.member.token, [friend.id]);
  await sendDm(request, friend.token, friendDmId, 'the other conversation');
  return { ...world, ownerDmId, ownerOtherDmId, friendDmId, friend: { id: friend.id, username: friend.username, token: friend.token }, ownerName: profile.displayName || profile.username };
}

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge conversation', () => {
  test('the inbox opens it; a message reaches the other person live; another conversation starts clean', async ({ browser, request }, testInfo) => {
    const world = await dmWorld(request);
    const member = await openSession(browser, world.member, WIDE);
    const owner = await openSession(browser, TEST_USER, WIDE);
    try {
      // N opens the owner's conversation from the inbox.
      await member.page.goto('/#/direct-messages?design=lounge');
      await expect(member.page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
      const inbox = member.page.getByRole('navigation', { name: 'Inbox', exact: true });
      const ownerRow = inbox.getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)}`) });
      await expect(ownerRow).toBeVisible(EVENTUAL);
      await ownerRow.click();
      await expect(member.page).toHaveURL(hashUrl(`/direct-messages/${world.ownerDmId}`), EVENTUAL);
      await expect(member.page.getByRole('heading', { name: world.ownerName, level: 1 })).toBeVisible(EVENTUAL);
      await expect(row(member.page, 'are you coming friday?')).toBeVisible(EVENTUAL);
      // The inbox is beside it, this conversation's row current.
      await expect(ownerRow).toHaveAttribute('aria-current', /.*/);

      // The owner opens the same conversation: N's new message arrives live.
      await owner.page.goto(`/#/direct-messages/${world.ownerDmId}?design=lounge`);
      await expect(owner.page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
      await expect(owner.page.getByRole('heading', { name: world.member.username, level: 1 })).toBeVisible(EVENTUAL);
      const field = member.page.getByRole('textbox', { name: 'Message' });
      await field.fill('on my way');
      await member.page.getByRole('button', { name: 'Send message' }).click();
      await expect(row(member.page, 'on my way')).toBeVisible(EVENTUAL);
      await expect(row(owner.page, 'on my way')).toBeVisible(EVENTUAL);
      expect(await member.page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)).toBe(false);
      await shot(member.page, testInfo, 'i2b-conversation-wide');

      // The owner types in this conversation but sends nothing: the member sees the typing line in it.
      const ownerField = owner.page.getByRole('textbox', { name: 'Message' });
      await ownerField.pressSequentially('still thinking about friday');
      await expect(member.page.getByText(/is typing/)).toBeVisible(EVENTUAL);

      // The owner switches conversation; the typing line is gone for the member, and nothing of the first
      // conversation (its message above all) shows in the one the owner switched to.
      const ownerInbox = owner.page.getByRole('navigation', { name: 'Inbox', exact: true });
      await ownerInbox.getByRole('link', { name: new RegExp(`^${escapeRe(world.friend.username)}`) }).click();
      await expect(owner.page).toHaveURL(hashUrl(`/direct-messages/${world.ownerOtherDmId}`), EVENTUAL);
      await expect(owner.page.getByRole('heading', { name: world.friend.username, level: 1 })).toBeVisible(EVENTUAL);
      await expect(member.page.getByText(/is typing/)).toHaveCount(0, EVENTUAL);
      await expect(row(owner.page, 'the other friday plan')).toBeVisible(EVENTUAL);
      await expect(row(owner.page, 'are you coming friday?')).toHaveCount(0);
      // The first conversation keeps no draft from the typing either.
      await expect(owner.page.getByRole('textbox', { name: 'Message' })).toHaveValue('');

      // A draft in this conversation; then the other one from the inbox. Nothing of the first comes with it.
      await field.fill('a draft for the first conversation');
      await inbox.getByRole('link', { name: new RegExp(`^${escapeRe(world.friend.username)}`) }).click();
      await expect(member.page).toHaveURL(hashUrl(`/direct-messages/${world.friendDmId}`), EVENTUAL);
      await expect(member.page.getByRole('heading', { name: world.friend.username, level: 1 })).toBeVisible(EVENTUAL);
      await expect(row(member.page, 'the other conversation')).toBeVisible(EVENTUAL);
      await expect(member.page.getByRole('textbox', { name: 'Message' })).toHaveValue('');
      // The draft must be nowhere on the page: not in the conversation, not even a preview.
      await expect(member.page.getByText('a draft for the first conversation')).toHaveCount(0);
      await expect(member.page.getByText(/is typing/)).toHaveCount(0);
      // The first conversation's draft is still its own.
      await inbox.getByRole('link', { name: new RegExp(`^${escapeRe(world.ownerName)}`) }).click();
      await expect(member.page.getByRole('textbox', { name: 'Message' })).toHaveValue('a draft for the first conversation');
    } finally {
      await member.context.close();
      await owner.context.close();
    }
  });
});
