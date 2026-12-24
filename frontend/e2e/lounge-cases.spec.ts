/**
 * Touch-target sizes of the new design on a phone: the chat's controls and the community home's dock.
 *
 * Run: scripts/run-e2e.sh lounge-cases
 */
import type { Page } from '@playwright/test';
import { test, expect, API_BASE, deleteWorlds } from './fixtures';
import { chatPath, loungeWorld } from './fixtures/lounge';

test.describe.configure({ timeout: 120_000 });

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message #lobby' });

test.afterEach(async ({ request }) => deleteWorlds(request));

test.describe('The Lounge edges', () => {
  test('on a touch phone the chat controls are full-size touch targets @smoke', async ({ browser, request }) => {
    const world = await loungeWorld(request);
    const context = await browser.newContext({
      viewport: { width: 412, height: 915 },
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
      await page.goto(`/#${chatPath('real', world.c1.id, world.c1.lobbyId)}`);
      await composer(page).fill('a thumb-sized send');
      // The kit's `control.md`, its touch minimum.
      const minimum = 40;
      for (const name of ['Back to the community', 'More', 'Send message']) {
        const box = await page.getByRole('button', { name, exact: true }).boundingBox();
        expect(box, name).not.toBeNull();
        expect(Math.round(box!.width), `${name} width`).toBeGreaterThanOrEqual(minimum);
        expect(Math.round(box!.height), `${name} height`).toBeGreaterThanOrEqual(minimum);
      }

      // The community home's dock, the phone's main navigation.
      await page.getByRole('button', { name: 'Back to the community' }).tap();
      const dock = page.getByRole('navigation', { name: 'Communities', exact: true });
      for (const target of [
        dock.getByRole('button', { name: 'All communities', exact: true }),
        dock.getByRole('link', { name: new RegExp(`^${world.c1.name}`) }),
      ]) {
        const box = await target.boundingBox();
        expect(box).not.toBeNull();
        expect(Math.round(box!.width), 'dock width').toBeGreaterThanOrEqual(minimum);
        expect(Math.round(box!.height), 'dock height').toBeGreaterThanOrEqual(minimum);
      }
    } finally {
      await context.close();
    }
  });
});
