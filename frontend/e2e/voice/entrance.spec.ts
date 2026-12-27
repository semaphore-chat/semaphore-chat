/**
 * Entrance sounds through real LiveKit and a real server: B picks a sound, and B's joining plays it once for A and
 * for B. Coming back (a reload, a dropped network) within the server's five minutes plays nothing; another channel
 * is a new entrance. "Played" is what each client's own player started (`__lkGetSoundStarts`), and the first join
 * also proves it was heard by the output level.
 *
 * Requires the real-LiveKit stack: scripts/run-voice-e2e.sh entrance
 */
import { test, expect } from '@playwright/test';
import {
  launchParticipant,
  joinVoiceChannel,
  seedSoundboardSound,
  closeParticipant,
  waitForAudioFlow,
  forceReconnect,
  callControls,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';
import { API_BASE } from '../fixtures/auth.fixture';
import type { VoiceTestHookWindow } from '../../src/features/voice/voiceTestHooks.types';

const CH = 'voice-entrance';
const OTHER_CH = 'voice-entrance-2';
const SLOW_MIC_CH = 'voice-entrance-slow-mic';
/** Longer than the server takes to send an entrance after LiveKit's join (1 s), so it arrives before the call is set. */
const MIC_DELAY_MS = 3_000;

const starts = (p: Participant) =>
  p.page.evaluate(() => (window as unknown as VoiceTestHookWindow).__lkGetSoundStarts?.() ?? 0);

/** The loudest the client's own sound player gets, sampled until `done` says so or the time is up. */
const listen = (p: Participant, ms: number) =>
  p.page.evaluate(
    (duration) =>
      new Promise<number>((resolve) => {
        const read = () => (window as unknown as VoiceTestHookWindow).__lkGetSoundLevel();
        let max = 0;
        const timer = setInterval(() => (max = Math.max(max, read())), 50);
        setTimeout(() => {
          clearInterval(timer);
          resolve(max);
        }, duration);
      }),
    ms,
  );

/** Long enough for a sound the server would send: it waits 1 s after a join before it plays. */
const settle = (p: Participant) => p.page.waitForTimeout(5_000);

// Serial, and no retries: the server is silent for five minutes after someone leaves a channel, so a second attempt
// against the same stack could never pass.
test.describe.configure({ mode: 'serial', retries: 0 });

test.describe('Entrance sounds', () => {
  let a: Participant;
  let b: Participant;

  test.beforeAll(async () => {
    a = await launchParticipant(TEST_USER, 'sample-a.wav');
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    const sound = await seedSoundboardSound(a, `e2e-entrance-${Date.now()}`);
    const picked = await b.context.request.put(`${API_BASE}/soundboard/community/${sound.communityId}/entrance`, {
      headers: { Authorization: `Bearer ${b.accessToken}` },
      data: { soundId: sound.soundId },
    });
    expect(picked.ok(), `PUT entrance failed: ${picked.status()} ${await picked.text()}`).toBeTruthy();
  });

  test.afterAll(async () => {
    await Promise.all([a, b].filter(Boolean).map(closeParticipant));
  });

  test("B's joining plays B's sound once for both, and coming back plays nothing", async () => {
    // Longer than a normal test: three waits for a sound that must not come.
    test.setTimeout(180_000);
    await joinVoiceChannel(a, CH);
    await settle(a);
    expect(await starts(a)).toBe(0);

    const heardByA = listen(a, 8_000);
    await joinVoiceChannel(b, CH);
    await expect.poll(() => starts(a), { timeout: 15_000 }).toBe(1);
    await expect.poll(() => starts(b), { timeout: 15_000 }).toBe(1);
    expect(await heardByA).toBeGreaterThan(0.01);
    await waitForAudioFlow(a, b);
    await settle(a);
    expect(await starts(a)).toBe(1);
    expect(await starts(b)).toBe(1);

    // A reload: B comes back, and nobody hears the entrance again.
    await b.page.reload();
    await joinVoiceChannel(b, CH);
    await waitForAudioFlow(a, b);
    await settle(a);
    expect(await starts(a)).toBe(1);
    expect(await starts(b)).toBe(0);

    // B's connection drops and comes back: a full reconnect, a new LiveKit session. (Not `setOffline`: the dev
    // server's client reloads the page when its socket comes back, which is the case above again.)
    await forceReconnect(b, 'full-reconnect');
    await expect
      .poll(() => b.page.evaluate(() => window.__lkRoom?.state ?? 'none'), { timeout: 30_000 })
      .toBe('connected');
    await waitForAudioFlow(a, b);
    await settle(a);
    expect(await starts(a)).toBe(1);
    expect(await starts(b)).toBe(0);
  });

  test('moving to another channel plays it once, there', async () => {
    // The server allows one entrance per person in 10 s; the test before ended well after that.
    await joinVoiceChannel(b, OTHER_CH);
    await expect.poll(() => starts(b), { timeout: 15_000 }).toBe(1);
    await settle(b);
    expect(await starts(b)).toBe(1);
    expect(await starts(a)).toBe(1);
  });

  test('with a microphone that opens slowly, the joiner still hears their own entrance once', async () => {
    await b.context.addInitScript((delay) => {
      const open = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
      navigator.mediaDevices.getUserMedia = async (constraints) => {
        await new Promise((resolve) => setTimeout(resolve, delay));
        const win = window as unknown as { slowedMics?: number };
        win.slowedMics = (win.slowedMics ?? 0) + 1;
        return open(constraints);
      };
    }, MIC_DELAY_MS);
    // Out of the last call first, so the reload rejoins nothing. The server allows one entrance per person in 10 s,
    // and the test before waited out 5 of them.
    await callControls(b.page).getByRole('button', { name: 'Leave call' }).click();
    await b.page.waitForTimeout(6_000);
    await b.page.reload();
    await joinVoiceChannel(b, SLOW_MIC_CH);
    await expect.poll(() => starts(b), { timeout: 15_000 }).toBe(1);
    expect(await b.page.evaluate(() => (window as unknown as { slowedMics?: number }).slowedMics)).toBeGreaterThan(0);
    await settle(b);
    expect(await starts(b)).toBe(1);
  });

  test("the call's soundboard opens the dialog, which stays open and saves", async () => {
    await callControls(a.page).getByRole('button', { name: 'Open soundboard' }).click();
    const board = a.page.getByRole('dialog', { name: 'Soundboard' });
    await board.getByRole('button', { name: 'Entrance sound' }).click();
    const dialog = a.page.getByRole('dialog', { name: 'Entrance sound' });
    await expect(dialog).toBeVisible();
    await expect(board).toBeHidden();
    await dialog.getByRole('combobox', { name: 'Entrance sound' }).click();
    const saved = a.page.waitForResponse((res) => res.url().endsWith('/entrance') && res.request().method() === 'PUT');
    await a.page.getByRole('option', { name: /e2e-entrance-/ }).first().click();
    expect((await saved).ok()).toBeTruthy();
    await expect(dialog.getByRole('button', { name: 'Play' })).toBeEnabled();
    await dialog.getByRole('button', { name: 'Close' }).click();
    await expect(dialog).toBeHidden();
  });
});
