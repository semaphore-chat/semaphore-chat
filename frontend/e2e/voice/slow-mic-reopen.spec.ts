import { test, expect } from '@playwright/test';
import {
  closeParticipant,
  getInboundAudioStats,
  launchParticipant,
  waitForAudioFlow,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';
import { API_BASE } from '../fixtures/auth.fixture';

/**
 * Every join opens the mic twice: LiveKit publishes it, then the app binds it to the 'default' device, which stops
 * that track and opens a new one. When the second open took between about 200 and 500 ms (a headset, a loaded
 * machine), the voice-activity gate had started on the stopped track, heard silence, and disabled the new one: in a
 * DM call nobody heard that user again, with the mic shown as on (#1014). A community channel recovered by accident,
 * when its soundboard track was published, so this is a DM call.
 */
const REOPEN_DELAY_MS = 350;

test.describe('A mic that is slow to open again on join', () => {
  let a: Participant;
  let b: Participant;

  test.afterEach(async () => {
    await Promise.all([a, b].filter(Boolean).map((p) => closeParticipant(p).catch(() => {})));
  });

  /** Join the DM's call from its header, and wait for the Room. */
  async function joinDmCall(p: Participant, dmGroupId: string): Promise<void> {
    await p.page.goto(`/#/direct-messages/${dmGroupId}`);
    await p.page.getByLabel(/^(Start|Join) voice call$/).getByRole('button').click();
    await expect
      .poll(() => p.page.evaluate(() => window.__lkRoom?.state ?? 'none'), {
        timeout: 30_000,
        message: `${p.name} joins the DM call`,
      })
      .toBe('connected');
    p.identity = await p.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
  }

  test('is still heard in a DM call seconds after the join', async () => {
    test.setTimeout(120_000);
    a = await launchParticipant(TEST_USER, 'sample-a.wav');
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    const res = await b.context.request.get(`${API_BASE}/direct-messages`, {
      headers: { Authorization: `Bearer ${b.accessToken}` },
    });
    expect(res.ok(), `GET /direct-messages: ${res.status()}`).toBe(true);
    const groups = (await res.json()) as Array<{
      id: string;
      isGroup: boolean;
      members: Array<{ user?: { username?: string } }>;
    }>;
    const dm = groups.find((g) => !g.isGroup && g.members.some((m) => m.user?.username === TEST_USER.username));
    expect(dm, 'the seeded DM between A and B').toBeDefined();

    // B's second mic open is slow, in the page already loaded: joining is a hash navigation.
    await b.page.evaluate((delay) => {
      const media = navigator.mediaDevices;
      const open = media.getUserMedia.bind(media);
      const w = window as unknown as { __micOpens: number };
      w.__micOpens = 0;
      media.getUserMedia = async (constraints) => {
        w.__micOpens += 1;
        if (w.__micOpens > 1) await new Promise((resolve) => setTimeout(resolve, delay));
        return open(constraints);
      };
    }, REOPEN_DELAY_MS);

    await joinDmCall(b, dm!.id);
    await expect
      .poll(() => b.page.evaluate(() => (window as unknown as { __micOpens: number }).__micOpens), {
        message: 'B opens the mic a second time to bind it to the default device',
      })
      .toBeGreaterThan(1);

    // Past the second open, the gate's start delay (200 ms) and its hold-open (300 ms): what B sends from here on is
    // what the call gets.
    await b.page.waitForTimeout(2_000);
    await joinDmCall(a, dm!.id);
    await waitForAudioFlow(a, b);
    // `waitForAudioFlow` can be met by one early burst; B's mic keeps being heard.
    const before = await getInboundAudioStats(a, b.identity);
    await expect
      .poll(
        async () =>
          ((await getInboundAudioStats(a, b.identity))?.totalAudioEnergy ?? 0) > (before?.totalAudioEnergy ?? 0),
        { timeout: 10_000, message: "A keeps hearing B's mic" },
      )
      .toBe(true);
    await waitForAudioFlow(b, a);
  });
});
