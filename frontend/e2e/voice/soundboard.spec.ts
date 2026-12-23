/**
 * Soundboard sounds as events (#1309), through real LiveKit and a real server: a press is a POST, every client in
 * the call plays the file itself, and no `soundboard` track exists. Sound is proven by the listener's own output
 * level, not by counting elements. A client that can't play the events (a token asked without `soundEvents`) still
 * gets the sound as a track.
 *
 * Requires the real-LiveKit stack: scripts/run-voice-e2e.sh soundboard
 */
import { test, expect } from '@playwright/test';
import {
  launchParticipant,
  joinVoiceChannel,
  seedSoundboardSound,
  closeParticipant,
  callControls,
  waitForAudioFlow,
  getSoundboardTrackState,
  getSoundboardInbound,
  expectSoundHeard,
  moderatorMute,
  setMicEnabled,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';
import type { VoiceTestHookWindow } from '../../src/features/voice/voiceTestHooks.types';

test.describe.configure({ mode: 'serial' });

const CH = 'voice-soundboard';

/** The sound's button on the stage's board, opening the board if needed. */
async function soundButton(p: Participant, name: string) {
  // Exact: while the sound plays, the board also has a "Stop <name>" button.
  const button = p.page.getByRole('dialog', { name: 'Soundboard' }).getByRole('button', { name, exact: true });
  if (!(await button.isVisible().catch(() => false))) {
    await callControls(p.page).getByRole('button', { name: 'Open soundboard' }).click();
  }
  await expect(button).toBeVisible({ timeout: 10_000 });
  return button;
}

/** The loudest the client's own sound player gets over the next `ms`. */
const peakLevel = (p: Participant, ms: number) =>
  p.page.evaluate(
    (duration) =>
      new Promise<number>((resolve) => {
        const read = () => (window as unknown as VoiceTestHookWindow).__lkGetSoundLevel();
        let max = read();
        const timer = setInterval(() => (max = Math.max(max, read())), 50);
        setTimeout(() => {
          clearInterval(timer);
          resolve(max);
        }, duration);
      }),
    ms,
  );

const setSoundboardVolume = (p: Participant, volume: number) =>
  p.page.evaluate((soundboardVolume) => {
    const saved = JSON.parse(localStorage.getItem('semaphore_voice_settings') ?? '{}') as object;
    localStorage.setItem('semaphore_voice_settings', JSON.stringify({ ...saved, soundboardVolume }));
    window.dispatchEvent(new CustomEvent('semaphore:voice-settings-changed'));
  }, volume);

/** The server allows one press a second. */
const afterCooldown = (p: Participant) => p.page.waitForTimeout(1_100);

test.describe('Soundboard', () => {
  let a: Participant;
  let b: Participant;
  const soundName = `e2e-tone-${Date.now()}`;

  test.beforeAll(async () => {
    a = await launchParticipant(TEST_USER, 'sample-a.wav');
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await seedSoundboardSound(a, soundName);
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);
  });

  test.afterAll(async () => {
    await Promise.all([a, b].filter(Boolean).map(closeParticipant));
  });

  test('joining publishes no soundboard track', async () => {
    expect((await getSoundboardTrackState(b, a.identity)).published).toBe(false);
    expect((await getSoundboardTrackState(a, b.identity)).published).toBe(false);
  });

  test("A's press is heard by B and by A, without a track", async () => {
    const button = await soundButton(a, soundName);
    await expectSoundHeard(b, () => expectSoundHeard(a, () => button.click()));
    expect((await getSoundboardTrackState(b, a.identity)).published).toBe(false);
  });

  test('a self-muted B can still play', async () => {
    await setMicEnabled(b, false);
    await afterCooldown(b);
    const button = await soundButton(b, soundName);
    await expectSoundHeard(a, () => button.click());
    await setMicEnabled(b, true);
    await waitForAudioFlow(a, b);
  });

  test('a server-muted B cannot play, and can after the lift', async () => {
    const button = await soundButton(b, soundName);
    await moderatorMute(a, b.identity, true, a.channelId);
    await expect(button).toBeDisabled({ timeout: 15_000 });
    await moderatorMute(a, b.identity, false, a.channelId);
    await expect(button).toBeEnabled({ timeout: 15_000 });
    await setMicEnabled(b, true);
    // The mute and its lift can take under a second, and B's last press was the test before.
    await afterCooldown(b);
    await expectSoundHeard(a, () => button.click());
  });

  test('a listener with soundboard volume 0 hears nothing', async () => {
    await setSoundboardVolume(b, 0);
    await afterCooldown(a);
    const button = await soundButton(a, soundName);
    // B shows who played it (waited for from before the press: the badge is short), and stays silent.
    const badge = b.page.getByTestId('media-tile-sound').first();
    const shown = expect(badge).toBeVisible({ timeout: 15_000 });
    await expectSoundHeard(a, () => button.click());
    await shown;
    expect(await peakLevel(b, 1_200)).toBeLessThan(0.001);
    await setSoundboardVolume(b, 100);
  });

  test('mixed call: with an old client in it, a press arrives as a track and is not played twice', async () => {
    // A rejoins as a client that can't play the events.
    await a.page.addInitScript(() => {
      (window as unknown as VoiceTestHookWindow).__lkWithoutSoundEvents = true;
    });
    await joinVoiceChannel(a, CH);
    await waitForAudioFlow(a, b);
    await afterCooldown(b);
    const button = await soundButton(b, soundName);
    // Watched from before the press and for the whole clip: A hears the track, B its own local monitor, and
    // neither one's event player may add a second copy.
    const peaks = Promise.all([peakLevel(a, 5_000), peakLevel(b, 5_000)]);
    await button.click();

    await expect
      .poll(async () => (await getSoundboardTrackState(a, b.identity)).subscribed, { timeout: 15_000 })
      .toBe(true);
    await expect
      .poll(async () => (await getSoundboardInbound(a, b.identity))?.totalAudioEnergy ?? 0, { timeout: 15_000 })
      .toBeGreaterThan(0.05);
    const [peakA, peakB] = await peaks;
    expect(peakA).toBeLessThan(0.001);
    expect(peakB).toBeLessThan(0.001);
  });
});
