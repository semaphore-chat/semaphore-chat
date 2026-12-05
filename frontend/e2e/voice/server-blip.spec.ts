/**
 * Server-side blips mid-call: does the web client come back by itself?
 *
 * Two participants in a call, then the LiveKit server is frozen for 45 s
 * (`docker pause`), or killed (its rooms gone) and answered by a
 * "503 no available server" stand-in for 20 s before it starts again: the
 * shape of the 2026-12-05 outage, when node `ace` restarted. Both must hear
 * each other again afterwards, and the server must list both in the channel's
 * voice presence (what everyone else's sidebar shows).
 *
 * The browsers can't run docker, so the faults come from scripts/voice-fault.sh
 * on the host, asked through files under frontend/test-results/voice-fault
 * (inside the checkout, which the Playwright container mounts at the same
 * path). Without that daemon running the spec skips. To run it:
 *
 *   scripts/voice-fault.sh frontend/test-results/voice-fault <stack>-livekit -p 7882:7880 &
 *   VOICE_E2E_PLAYWRIGHT=docker scripts/run-voice-e2e.sh server-blip
 *
 * (<stack> is run-voice-e2e.sh's E2E_STACK; the daemon waits for LiveKit to
 * answer, so start it once the stack is up.)
 */
import { test, expect } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import {
  launchParticipant,
  joinVoiceChannel,
  waitForAudioFlow,
  captureDiagnostics,
  closeParticipant,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';

const FAULT_DIR = path.resolve(process.cwd(), 'test-results/voice-fault');
const daemonUp = () => fs.existsSync(path.join(FAULT_DIR, 'ready'));

test.describe.configure({ mode: 'serial' });

/** Asks the host for a fault; resolves once it is over (for a restart, once LiveKit answers). */
async function fault(verb: 'pause' | 'restart', secs: number): Promise<void> {
  const id = `${Date.now()}${Math.floor(Math.random() * 1000)}`;
  const tmp = path.join(FAULT_DIR, `tmp-${id}`);
  fs.writeFileSync(tmp, `${verb} ${secs}\n`);
  fs.renameSync(tmp, path.join(FAULT_DIR, `req-${id}`));
  const done = path.join(FAULT_DIR, `done-${id}`);
  await expect
    .poll(() => fs.existsSync(done), {
      timeout: (secs + 120) * 1000,
      intervals: [200],
      message: `the fault daemon never finished ${verb} ${secs}`,
    })
    .toBe(true);
  expect(fs.readFileSync(done, 'utf8').trim()).toBe('ok');
}

/** The server's voice presence for the channel, as `p` reads it. */
async function presenceIds(p: Participant): Promise<string[]> {
  return p.page.evaluate(async ({ channelId, signInToken }) => {
    // The page's current token: a refresh during the fault may have replaced the sign-in one.
    const token = localStorage.getItem('accessToken') || signInToken;
    const res = await fetch(`/api/channels/${channelId}/voice-presence`, {
      headers: token ? { Authorization: `Bearer ${token}` } : {},
      credentials: 'include',
    });
    if (!res.ok) return [`HTTP ${res.status}`];
    const body = (await res.json()) as { users: { id: string }[] };
    return body.users.map((u) => u.id);
  }, { channelId: p.channelId, signInToken: p.accessToken });
}

async function voiceState(p: Participant) {
  return p.page.evaluate(() => ({
    room: window.__lkRoom?.state ?? 'none',
  }));
}

test.describe('server-side blips', () => {
  test.skip(!daemonUp(), 'needs scripts/voice-fault.sh on the host (see the header)');
  test.setTimeout(6 * 60_000);

  let a: Participant;
  let b: Participant;

  test.beforeEach(async () => {
    a = await launchParticipant(TEST_USER, 'sample-a.wav');
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(a, 'voice-reconnect');
    await joinVoiceChannel(b, 'voice-reconnect');
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
  });

  test.afterEach(async () => {
    const testInfo = test.info();
    if (testInfo.status !== testInfo.expectedStatus) {
      for (const p of [a, b]) {
        if (!p) continue;
        const diag = await captureDiagnostics(p).catch((e) => String(e));
        await testInfo.attach(`${p.name}-diagnostics.json`, {
          body: JSON.stringify(diag, null, 2),
          contentType: 'application/json',
        });
        console.warn(`${p.name}:`, JSON.stringify(await voiceState(p).catch(() => null)));
      }
    }
    await Promise.all([a, b].filter(Boolean).map(closeParticipant));
  });

  async function expectRecovered(deadlineMs: number) {
    for (const p of [a, b]) {
      await expect
        .poll(async () => (await voiceState(p)).room, {
          timeout: deadlineMs,
          message: `${p.name}'s room never came back to connected`,
        })
        .toBe('connected');
    }
    await waitForAudioFlow(a, b, { timeout: 60_000 });
    await waitForAudioFlow(b, a, { timeout: 60_000 });
    // What everyone else sees: both in the channel's voice presence.
    await expect
      .poll(async () => (await presenceIds(a)).sort().join(','), {
        timeout: 60_000,
        message: 'the server does not list both in the channel',
      })
      .toBe([a.identity, b.identity].sort().join(','));
  }

  test('a 45 s server freeze: both come back', async () => {
    await fault('pause', 45);
    await expectRecovered(120_000);
  });

  test('a server restart behind 503s, rooms gone: both come back', async () => {
    await fault('restart', 20);
    await expectRecovered(120_000);
  });
});
