/**
 * The classic design keeps working in a call: join, hear, mute, leave. The other specs in this folder drive the new
 * design (the default); Electron and people who switched back still use this one.
 *
 * Requires the real-LiveKit stack: scripts/run-voice-e2e.sh classic-smoke
 */
import { test, expect } from '@playwright/test';
import {
  launchParticipant,
  joinVoiceChannelClassic,
  closeParticipant,
  waitForAudioFlow,
  expectNoAudioGrowth,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';
import { setAccountNewDesign } from '../fixtures/lounge';

const POLL = { timeout: 15_000 };

test.describe('Classic design call', () => {
  let a: Participant;
  let b: Participant;

  test.afterEach(async () => {
    // Back to the default for the specs that follow.
    await Promise.all([a, b].filter(Boolean).map((p) => setAccountNewDesign(p, true).catch(() => {})));
    await Promise.all([a, b].filter(Boolean).map((p) => closeParticipant(p).catch(() => {})));
    a = b = undefined as unknown as Participant;
  });

  test('join, hear each other, mute, leave', async () => {
    a = await launchParticipant(TEST_USER, 'sample-a.wav', { classic: true });
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav', { classic: true });
    await joinVoiceChannelClassic(a, 'voice-chat');
    await joinVoiceChannelClassic(b, 'voice-chat');
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);

    const controls = a.page.getByTestId('voice-bar-controls');
    const mute = controls.getByRole('button', { name: 'Mute', exact: true });
    await mute.click();
    await expect(mute).toHaveAttribute('aria-pressed', 'true', POLL);
    await expectNoAudioGrowth(b, a);
    await mute.click();
    await expect(mute).toHaveAttribute('aria-pressed', 'false', POLL);
    await waitForAudioFlow(b, a);

    await a.page.getByRole('button', { name: 'Disconnect' }).click();
    await expect.poll(() => a.page.evaluate(() => window.__lkRoom?.state ?? 'none'), POLL).not.toBe('connected');
    await expect.poll(() => b.page.evaluate(() => window.__lkRoom!.remoteParticipants.size), POLL).toBe(0);
  });
});
