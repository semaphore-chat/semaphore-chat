/**
 * A call survives every layout change: resizing the window across the 1200 px
 * (wide / compact) and 600 px (compact / phone) breakpoints, on the room's
 * stage, must not touch the call. Asserted against real LiveKit:
 *
 *   - the same Room object (a tag set on window.__lkRoom survives),
 *   - no new getUserMedia call (the microphone is not requested again),
 *   - the same <audio> elements (remote audio is never detached and re-created):
 *     one for B's mic and one for the silent soundboard track B publishes about
 *     a second after joining, tagged only once both are there,
 *   - audio keeps flowing both ways.
 *
 * On the stage wide and compact are the same arrangement (the frame's columns
 * only differ with a right island, which the stage has none of), so what can be
 * seen to change is the phone layout. The chat screen's three arrangements in a
 * call are lounge-pieces V9.
 *
 * Before the voice session layer (Layout.tsx → VoiceSessionLayer), each layout
 * mounted its own AudioRenderer, so every breakpoint re-created the audio
 * elements and restarted the call's behaviour.
 *
 * Requires the real-LiveKit stack: scripts/run-voice-e2e.sh layout-resize
 */
import { test, expect } from '@playwright/test';
import {
  launchParticipant,
  joinVoiceChannel,
  closeParticipant,
  waitForAudioFlow,
  waitForRemoteAudioElements,
  callControls,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';
import { API_BASE } from '../fixtures/auth.fixture';
import { goTo } from '../fixtures/lounge';

test.describe.configure({ mode: 'serial' });

const CH = 'voice-chat';
const HEIGHT = 900;

declare global {
  interface Window {
    __gumCount?: number;
    __probeAudios?: HTMLAudioElement[];
  }
}

/** Counts getUserMedia calls on this page (a probe for the test only). */
function countGetUserMedia() {
  const md = navigator.mediaDevices;
  if (!md?.getUserMedia) return;
  const original = md.getUserMedia.bind(md);
  window.__gumCount = 0;
  md.getUserMedia = (constraints?: MediaStreamConstraints) => {
    window.__gumCount = (window.__gumCount ?? 0) + 1;
    return original(constraints);
  };
}

/** Which layout the stage's controls are in: a phone has More (and no room for the rest). */
async function currentLayout(p: Participant): Promise<'phone' | 'wider'> {
  const more = callControls(p.page).getByRole('button', { name: 'More', exact: true });
  return (await more.isVisible()) ? 'phone' : 'wider';
}

/** The path of the seeded text channel `general` in the community of the room `p` is in. */
async function textChannelPath(p: Participant): Promise<string> {
  const headers = { Authorization: `Bearer ${p.accessToken}` };
  const room = await p.context.request.get(`${API_BASE}/channels/${p.channelId}`, { headers });
  expect(room.ok(), `GET /channels/${p.channelId}: ${room.status()}`).toBe(true);
  const { communityId } = (await room.json()) as { communityId: string };
  const list = await p.context.request.get(`${API_BASE}/channels/community/${communityId}`, { headers });
  expect(list.ok(), `GET /channels/community/${communityId}: ${list.status()}`).toBe(true);
  const general = ((await list.json()) as Array<{ id: string; name: string }>).find((c) => c.name === 'general');
  expect(general, 'the seeded general channel').toBeDefined();
  return `/community/${communityId}/channel/${general!.id}`;
}

test.describe('Layout changes mid-call', () => {
  let a: Participant;
  let b: Participant;

  test.afterEach(async () => {
    await Promise.all([a, b].filter(Boolean).map((p) => closeParticipant(p).catch(() => {})));
    a = b = undefined as unknown as Participant;
  });

  test('resizing across 1200 and 600 px keeps the Room, the mic and the audio element', async () => {
    a = await launchParticipant(TEST_USER, 'sample-a.wav');
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await a.page.setViewportSize({ width: 1440, height: HEIGHT });
    await a.page.addInitScript(countGetUserMedia);

    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    expect(await currentLayout(a)).toBe('wider');

    // Tag what must survive: the Room object, the remote audio elements. Only
    // once B's soundboard track has its element too: it can land after audio
    // flows, and tagged before it, its (correct) new element reads as a re-created one.
    await waitForRemoteAudioElements(a, b);
    const before = await a.page.evaluate(() => {
      (window.__lkRoom as unknown as Record<string, unknown>).__probe = 'layout-resize';
      window.__probeAudios = Array.from(document.querySelectorAll('audio'));
      return {
        gum: window.__gumCount ?? -1,
        audioCount: window.__probeAudios.length,
      };
    });
    expect(before.gum).toBeGreaterThan(0);

    for (const [width, layout] of [
      [1000, 'wider'], // crosses 1200 (compact)
      [700, 'wider'], // still compact
      [390, 'phone'], // crosses 600
      [1440, 'wider'], // all the way back
    ] as const) {
      await a.page.setViewportSize({ width, height: HEIGHT });
      await expect.poll(() => currentLayout(a), { message: `layout at ${width}px` }).toBe(layout);

      const now = await a.page.evaluate(() => ({
        probe: (window.__lkRoom as unknown as Record<string, unknown> | null)?.__probe ?? null,
        state: window.__lkRoom?.state ?? 'none',
        gum: window.__gumCount ?? -1,
        audioCount: document.querySelectorAll('audio').length,
        // Every <audio> element is the one tagged before the first resize, still in the page.
        sameAudio: (() => {
          const now = Array.from(document.querySelectorAll('audio'));
          const tagged = window.__probeAudios ?? [];
          return tagged.length > 0 && now.length === tagged.length && now.every((el, i) => el === tagged[i] && el.isConnected);
        })(),
        // And none of them stopped playing.
        anyPaused: Array.from(document.querySelectorAll('audio')).some((el) => el.paused),
      }));
      expect(now, `at ${width}px`).toEqual({
        probe: 'layout-resize',
        state: 'connected',
        gum: before.gum,
        audioCount: before.audioCount,
        sameAudio: true,
        anyPaused: false,
      });

      await waitForAudioFlow(a, b);
      await waitForAudioFlow(b, a);
    }
  });

  // The control being held changes under the finger in both places: on the stage it turns from hold-to-talk into
  // a toggle; off the stage the whole call bar is rebuilt (it moves to the left column).
  for (const where of ['stage', 'call bar'] as const) test(`a touch hold-to-talk held while the layout changes ends with the mic off (${where})`, async () => {
    a = await launchParticipant(TEST_USER, 'sample-a.wav');
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await a.page.setViewportSize({ width: 1440, height: HEIGHT });
    // Push-to-talk mode: below 768 px the mic button becomes "Hold to talk".
    await a.page.evaluate(() =>
      localStorage.setItem(
        'semaphore_voice_settings',
        JSON.stringify({ inputMode: 'push_to_talk', pushToTalkKey: 'Backquote', pushToTalkKeyDisplay: '`' }),
      ),
    );
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);

    const micOn = () => a.page.evaluate(() => window.__lkRoom?.localParticipant.isMicrophoneEnabled ?? null);
    await expect.poll(micOn, { message: 'PTT starts with the mic off' }).toBe(false);

    // Phone layout: hold the mic button down.
    await a.page.setViewportSize({ width: 390, height: HEIGHT });
    if (where === 'call bar') await goTo(a.page, await textChannelPath(a));
    const controls = where === 'stage' ? callControls(a.page) : a.page.getByTestId('lounge-call-bar');
    const hold = controls.getByRole('button', { name: 'Hold to talk' });
    await expect(hold).toBeVisible();
    const box = (await hold.boundingBox())!;
    await a.page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await a.page.mouse.down();
    await expect.poll(micOn, { message: 'holding transmits' }).toBe(true);
    await waitForAudioFlow(b, a);

    // The layout changes under the finger: the control holding the pointer is
    // replaced, so its pointerup never comes. The mic must still end off, not
    // stay live with nothing held.
    await a.page.setViewportSize({ width: 1440, height: HEIGHT });
    await expect(hold).toHaveCount(0);
    if (where === 'stage') await expect.poll(() => currentLayout(a)).toBe('wider');
    await expect.poll(micOn, { message: 'the mic is released when the holding bar goes away' }).toBe(false);
    await a.page.mouse.up();
    expect(await micOn()).toBe(false);
    expect(await a.page.evaluate(() => window.__lkRoom?.state)).toBe('connected');
  });
});
