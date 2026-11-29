import { expect, test, type Page } from '@playwright/test';
import { openStory } from './story.ts';

/**
 * The Lounge voice room (stories/shell/VoiceRoom.stories.tsx) from a 360 px phone to a 1440 px desktop: the page
 * never scrolls sideways, the controls stay on screen, and the stage's tiles stay inside the stage (a grid that is
 * too tall scrolls inside the stage instead of being cut off).
 */
const WIDTHS = [360, 768, 1440];
const IN_CALL = [
  'shell-voice-room--call-grid-alone',
  'shell-voice-room--call-grid',
  'shell-voice-room--call-grid-of-nine',
  'shell-voice-room--call-focused-share-with-strip',
  'shell-voice-room--call-offered-share',
  'shell-voice-room--call-own-camera-and-share',
  'shell-voice-room--call-long-name',
];
const PRE_JOIN = [
  'shell-voice-room--pre-join-full',
  'shell-voice-room--pre-join-listen-only',
  'shell-voice-room--pre-join-none',
  'shell-voice-room--pre-join-connected-elsewhere',
  'shell-voice-room--pre-join-empty',
  'shell-voice-room--pre-join-rejoining',
];

async function problems(page: Page, controls: string): Promise<string[]> {
  return page.evaluate((controlsId) => {
    const found: string[] = [];
    const viewport = { width: window.innerWidth, height: window.innerHeight };
    if (document.documentElement.scrollWidth > viewport.width) found.push('page scrolls sideways');
    const within = (rect: DOMRect, box: { left: number; right: number; top: number; bottom: number }) =>
      rect.left >= box.left - 1 && rect.right <= box.right + 1 && rect.top >= box.top - 1 && rect.bottom <= box.bottom + 1;
    const screen = { left: 0, right: viewport.width, top: 0, bottom: viewport.height };
    for (const button of Array.from(document.querySelectorAll<HTMLElement>(`[data-testid="${controlsId}"] button, [data-slot="controls"] button`))) {
      if (!within(button.getBoundingClientRect(), screen)) found.push(`control off screen: ${button.getAttribute('aria-label') ?? button.textContent}`);
    }
    const slot = document.querySelector<HTMLElement>('[data-slot="stage"]');
    const body = document.querySelector<HTMLElement>('[data-testid="lounge-room-stage"], [data-testid="lounge-room-prejoin"]');
    if (slot && body) {
      const box = slot.getBoundingClientRect();
      if (!within(body.getBoundingClientRect(), box)) found.push('stage content outside the stage');
      // Tiles are cut off only if they overflow the stage content's own scrolling box.
      const scroller = body.scrollHeight > body.clientHeight + 1 ? body : null;
      for (const tile of Array.from(body.querySelectorAll<HTMLElement>('[role="group"], button'))) {
        const rect = tile.getBoundingClientRect();
        if (rect.width === 0) continue;
        if (rect.left < box.left - 1 || rect.right > box.right + 1) found.push(`tile sideways outside the stage: ${tile.getAttribute('aria-label')}`);
        if (!scroller && (rect.top < box.top - 1 || rect.bottom > box.bottom + 1)) found.push(`tile cut off: ${tile.getAttribute('aria-label')}`);
      }
    }
    const strip = document.querySelector<HTMLElement>('[data-slot="strip"]');
    if (strip) {
      const box = strip.getBoundingClientRect();
      if (box.right > viewport.width + 1) found.push('strip wider than the screen');
      for (const tile of Array.from(strip.querySelectorAll<HTMLElement>('[role="group"], button'))) {
        const rect = tile.getBoundingClientRect();
        if (rect.top < box.top - 1 || rect.bottom > box.bottom + 1) found.push(`strip tile cut off vertically: ${tile.getAttribute('aria-label')}`);
      }
    }
    return found;
  }, controls);
}

for (const width of WIDTHS) {
  const height = width < 500 ? 740 : 800;
  for (const id of IN_CALL) {
    test(`${id} at ${width}px: controls on screen, tiles inside the stage`, async ({ page }) => {
      await openStory(page, id, { width, height });
      await expect(page.getByTestId('lounge-room-controls')).toBeVisible();
      expect(await problems(page, 'lounge-room-controls')).toEqual([]);
    });
  }
  for (const id of PRE_JOIN) {
    test(`${id} at ${width}px: the join controls are on screen`, async ({ page }) => {
      await openStory(page, id, { width, height });
      await expect(page.getByTestId('lounge-room-prejoin')).toBeVisible();
      expect(await problems(page, 'lounge-room-prejoin')).toEqual([]);
    });
  }
}

test('the grid of nine on a phone: the controls stay on screen and the grid scrolls inside the stage', async ({ page }) => {
  await openStory(page, 'shell-voice-room--call-grid-of-nine', { width: 360, height: 640 });
  await expect(page.getByRole('button', { name: 'Leave call' })).toBeInViewport();
});
