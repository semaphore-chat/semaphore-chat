/**
 * The clip library on the Lounge (#848): Settings > Clips on the real server (empty), then over a clip list (a clip
 * only comes from recording a screen share on a real media server, which this stack has none of, so the clip
 * routes are answered here): make it public, delete it after the question, and another person's public clips on
 * their profile. Capturing needs that recording too, so it has no spec here.
 *
 * Run: scripts/run-e2e.sh lounge-clips
 */
import type { APIRequestContext, Page } from '@playwright/test';
import { test, expect, API_BASE, openSession, shot } from './fixtures';
import { registerFreshUser, type FreshUser } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const EVENTUAL = { timeout: 20_000 };
const WIDE = { width: 1440, height: 900 };

const auth = (token: string) => ({ Authorization: `Bearer ${token}` });

async function newDesignUser(request: APIRequestContext): Promise<FreshUser> {
  const user = await registerFreshUser(request);
  const res = await request.patch(`${API_BASE}/appearance-settings`, { headers: auth(user.token), data: { newDesign: true } });
  expect(res.ok(), `PATCH appearance-settings: ${res.status()}`).toBe(true);
  return user;
}

const clip = (isPublic: boolean) => ({
  id: 'e2e-clip',
  fileId: 'e2e-file',
  channelId: null,
  durationSeconds: 90,
  isPublic,
  capturedAt: '2026-03-05T15:30:00.000Z',
  downloadUrl: '/file/e2e-file',
  sizeBytes: 2048,
  filename: 'e2e-replay.mp4',
});

/** The clip routes, over one clip in memory. */
async function serveOneClip(page: Page): Promise<{ calls: string[] }> {
  const state = { calls: [] as string[], isPublic: false, deleted: false };
  await page.route(/\/api\/livekit\/clips(\/.*)?$/, async (route) => {
    const request = route.request();
    const method = request.method();
    state.calls.push(`${method} ${new URL(request.url()).pathname}`);
    if (method === 'PUT') {
      state.isPublic = (request.postDataJSON() as { isPublic: boolean }).isPublic;
      return route.fulfill({ json: clip(state.isPublic) });
    }
    if (method === 'DELETE') {
      state.deleted = true;
      return route.fulfill({ json: { success: true } });
    }
    return route.fulfill({ json: state.deleted ? [] : [clip(state.isPublic)] });
  });
  return state;
}

test.describe('The Lounge clip library', () => {
  test('Settings > Clips: an empty library from the server', async ({ browser, request }, testInfo) => {
    const user = await newDesignUser(request);
    const { page, context } = await openSession(browser, user, WIDE);
    try {
      await page.goto('/#/settings/clips');
      await expect(page.locator('[data-shell="lounge"]')).toBeAttached(EVENTUAL);
      await expect(page.getByRole('heading', { name: 'Clips', level: 2 })).toBeVisible(EVENTUAL);
      await expect(page.getByText('No clips yet')).toBeVisible(EVENTUAL);
      await shot(page, testInfo, 'clips-empty');
    } finally {
      await context.close();
    }
  });

  test('a clip can be made public and deleted after the question', async ({ browser, request }, testInfo) => {
    const user = await newDesignUser(request);
    const { page, context } = await openSession(browser, user, WIDE);
    try {
      const server = await serveOneClip(page);
      await page.goto('/#/settings/clips');
      await expect(page.getByRole('heading', { name: 'e2e-replay.mp4' })).toBeVisible(EVENTUAL);
      // Nothing of the video is asked for before Play.
      await expect(page.locator('video')).toHaveCount(0);
      // The preview is as wide as its card's other rows, at 16:9.
      const tile = await page.getByRole('button', { name: 'Play video e2e-replay.mp4' }).boundingBox();
      const row = await page.getByRole('heading', { name: 'e2e-replay.mp4' }).locator('..').boundingBox();
      expect(Math.abs(tile!.width - row!.width)).toBeLessThanOrEqual(1);
      expect(Math.abs(tile!.width / tile!.height - 16 / 9)).toBeLessThan(0.05);

      await page.getByRole('switch', { name: 'Visible on profile' }).click();
      await expect(page.getByText('Clip is now visible on your profile').first()).toBeVisible(EVENTUAL);
      await expect(page.getByRole('switch', { name: 'Visible on profile' })).toHaveAttribute('aria-checked', 'true');
      await shot(page, testInfo, 'clips-one');

      await page.getByRole('button', { name: 'Delete e2e-replay.mp4' }).click();
      const dialog = page.getByRole('dialog', { name: 'Delete Clip' });
      await expect(dialog).toBeVisible();
      expect(server.calls.filter((call) => call.startsWith('DELETE'))).toEqual([]);
      await dialog.getByRole('button', { name: 'Delete' }).click();
      await expect(page.getByText('No clips yet')).toBeVisible(EVENTUAL);
      expect(server.calls.filter((call) => call.startsWith('DELETE'))).toHaveLength(1);
    } finally {
      await context.close();
    }
  });

  test("another person's profile shows their public clips, read only", async ({ browser, request }, testInfo) => {
    const user = await newDesignUser(request);
    const other = await registerFreshUser(request);
    const { page, context } = await openSession(browser, user, WIDE);
    try {
      // From the server first: they have none.
      const answered = page.waitForResponse((res) => res.url().includes(`/livekit/clips/user/${other.id}`), EVENTUAL);
      await page.goto(`/#/profile/${other.id}`);
      await answered;
      await expect(page.getByRole('button', { name: 'Message' })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('heading', { name: 'Public clips' })).toHaveCount(0);
      await expect(page.getByText('No clips yet')).toHaveCount(0);

      await serveOneClip(page);
      await page.reload();
      await expect(page.getByRole('heading', { name: 'e2e-replay.mp4' })).toBeVisible(EVENTUAL);
      await expect(page.getByRole('button', { name: 'Download e2e-replay.mp4' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Delete e2e-replay.mp4' })).toHaveCount(0);
      await expect(page.getByRole('switch')).toHaveCount(0);
      await shot(page, testInfo, 'clips-profile');
    } finally {
      await context.close();
    }
  });
});
