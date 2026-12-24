/**
 * A call survives leaving its stage: going to another page (the friends page), coming back and resizing must not
 * touch the call. Its behaviour still runs there: deafen, a moderator's mute, push-to-talk and the presence
 * heartbeat. Against real LiveKit:
 *
 *   1. to another page and back, then across widths: same Room, no new getUserMedia, same <audio> elements,
 *      audio both ways;
 *   2. deafened on another page, a newcomer is not heard;
 *   3. muted by a moderator on another page, the mic stays off;
 *   4. push-to-talk works on another page;
 *   5. 100 s on another page: still listed in voice presence (TTL 90 s) (@slow).
 *
 * A shell that will not load during a call is AppShell.test.tsx's (the chunk is already here once a call runs).
 *
 * Requires the real-LiveKit stack: scripts/run-voice-e2e.sh call-survives
 */
import { test, expect, type Page } from '@playwright/test';
import {
  launchParticipant,
  joinVoiceChannel,
  callControls,
  closeParticipant,
  waitForAudioFlow,
  expectNoAudioGrowth,
  moderatorMute,
  setMicEnabled,
  ADMIN_USER,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';
import { API_BASE } from '../fixtures/auth.fixture';
import { goTo, countGetUserMedia, tagCall, expectCallUntouched } from '../fixtures/lounge';

test.describe.configure({ mode: 'serial' });

const CH = 'voice-chat';
const HEIGHT = 900;
const POLL = { timeout: 15_000 };

const shell = (page: Page) => page.locator('[data-shell="lounge"]');
/** The controls of your own room's stage: absent on any other page, where the call bar stands in. */
const stageControls = (page: Page) => page.getByTestId('lounge-room-controls');
const micOn = (p: Participant) =>
  p.page.evaluate(
    () => (window.__lkRoom?.localParticipant as unknown as { isMicrophoneEnabled?: boolean } | undefined)?.isMicrophoneEnabled ?? null,
  );

/** A page that is not the call's, by an in-app navigation (the call stays on this document). */
async function offStage(page: Page): Promise<void> {
  await goTo(page, '/friends');
  await expect(stageControls(page)).toHaveCount(0);
}

/** Back to the call's stage (`hash` is where the join left the page). */
async function toStage(page: Page, hash: string): Promise<void> {
  await goTo(page, hash);
  await expect(stageControls(page)).toBeVisible();
}

const hashOf = (page: Page) => new URL(page.url()).hash.slice(1);

test.describe('The call away from its stage', () => {
  let a: Participant;
  let b: Participant;
  let c: Participant;

  test.beforeEach(async () => {
    a = await launchParticipant(TEST_USER, 'sample-a.wav');
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await a.page.setViewportSize({ width: 1440, height: HEIGHT });
  });

  test.afterEach(async () => {
    await Promise.all([a, b, c].filter(Boolean).map((p) => closeParticipant(p).catch(() => {})));
    a = b = c = undefined as unknown as Participant;
  });

  test('to another page, back and across widths: the same Room, mic and audio', async () => {
    test.setTimeout(240_000);
    await a.page.addInitScript(countGetUserMedia);
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    const stage = hashOf(a.page);
    const before = await tagCall(a, b);
    expect(before.gum).toBeGreaterThan(0);

    await offStage(a.page);
    await expectCallUntouched(a, before, 'on another page');
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);

    await toStage(a.page, stage);
    await expectCallUntouched(a, before, 'back on the stage');

    for (const width of [1000, 700, 390, 1440]) {
      await a.page.setViewportSize({ width, height: HEIGHT });
      await expect(shell(a.page)).toBeAttached();
      await expectCallUntouched(a, before, `at ${width}px`);
      await waitForAudioFlow(a, b);
      await waitForAudioFlow(b, a);
    }
  });

  test('off the stage, deafen silences a newcomer and a moderator mute holds', async () => {
    test.setTimeout(240_000);
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await waitForAudioFlow(b, a);
    const stage = hashOf(a.page);

    // A deafens on the stage, leaves the stage, then C joins.
    const deafen = callControls(a.page).getByRole('button', { name: 'Deafen', exact: true });
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'true', POLL);
    await offStage(a.page);

    c = await launchParticipant(ADMIN_USER, 'sample-c.wav');
    await joinVoiceChannel(c, CH);
    await expect.poll(() => a.page.evaluate(() => window.__lkRoom?.remoteParticipants.size ?? 0), POLL).toBe(2);
    // Deafen plays everyone at volume 0 (the media still arrives): C's track, which
    // arrived while the stage was not on screen, must be silenced too.
    const playedVolumeOfC = () =>
      a.page.evaluate((identity) => {
        type Publication = { source: string; track?: unknown };
        const participant = window.__lkRoom?.remoteParticipants.get(identity) as
          | { audioTrackPublications: Map<string, Publication> }
          | undefined;
        const publication = participant && [...participant.audioTrackPublications.values()].find((p) => p.source === 'microphone');
        const track = publication?.track as unknown as { getVolume?: () => number | undefined; attachedElements?: HTMLMediaElement[] } | undefined;
        if (!track) return null;
        return track.getVolume?.() ?? track.attachedElements?.[0]?.volume ?? null;
      }, c.identity);
    await expect.poll(playedVolumeOfC, { ...POLL, message: 'C is played at volume 0 while A is deafened' }).toBe(0);
    expect(await micOn(a)).toBe(false);

    // Undeafen on the stage, with the mic on.
    await toStage(a.page, stage);
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'false', POLL);
    if (!(await micOn(a))) await setMicEnabled(a, true);
    await expect.poll(() => micOn(a), POLL).toBe(true);
    await waitForAudioFlow(b, a);

    // On another page, the moderator (C, an instance owner) mutes A.
    await offStage(a.page);
    await moderatorMute(c, a.identity, true, a.channelId);
    await expect.poll(() => micOn(a), { ...POLL, message: "the moderator's mute turns A's mic off" }).toBe(false);
    await expectNoAudioGrowth(b, a);
    // A cannot undo it there: the server mute is enforced off the stage.
    await setMicEnabled(a, true).catch(() => {});
    await expectNoAudioGrowth(b, a);

    await moderatorMute(c, a.identity, false, a.channelId);
  });

  test('push-to-talk works off the stage', async () => {
    test.setTimeout(180_000);
    await a.page.evaluate(() =>
      localStorage.setItem(
        'semaphore_voice_settings',
        JSON.stringify({ inputMode: 'push_to_talk', pushToTalkKey: 'Backquote', pushToTalkKeyDisplay: '`' }),
      ),
    );
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await expect.poll(() => micOn(a), { ...POLL, message: 'PTT starts with the mic off' }).toBe(false);

    await offStage(a.page);
    await a.page.keyboard.down('Backquote');
    await expect.poll(() => micOn(a), { ...POLL, message: 'holding the key transmits' }).toBe(true);
    await waitForAudioFlow(b, a);
    await a.page.keyboard.up('Backquote');
    await expect.poll(() => micOn(a), { ...POLL, message: 'letting go stops' }).toBe(false);
  });

  test('100 s off the stage keeps A in voice presence @slow', async () => {
    test.slow();
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);

    const presenceListsA = async () => {
      const res = await b.context.request.get(`${API_BASE}/channels/${a.channelId}/voice-presence`, {
        headers: { Authorization: `Bearer ${b.accessToken}` },
      });
      if (!res.ok()) throw new Error(`presence: ${res.status()} ${await res.text()}`);
      const body = (await res.json()) as { users: Array<{ id: string }> };
      return body.users.some((user) => user.id === a.identity);
    };
    await expect.poll(presenceListsA, POLL).toBe(true);

    await offStage(a.page);
    // The duration is what is under test: longer than the presence TTL (90 s), so
    // only the heartbeat (VoiceSessionEffects, no stage mounted) can keep A listed.
    await a.page.waitForTimeout(100_000);
    expect(await presenceListsA()).toBe(true);
    expect(await a.page.evaluate(() => window.__lkRoom?.state)).toBe('connected');
    await waitForAudioFlow(b, a);
  });
});
