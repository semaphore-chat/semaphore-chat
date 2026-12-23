/**
 * A small screen share and a viewer that can't decode H.264, against real
 * LiveKit (#1537). The share is H.264 with a VP8 backup the SFU asks for only
 * when such a viewer subscribes. With two simulcast layers (what livekit-client
 * publishes below 960 px) it never asks, and the viewer gets no picture; the app
 * publishes those shares without simulcast.
 *
 * Requires the real-LiveKit stack: scripts/run-voice-e2e.sh
 */
import { test, expect } from '@playwright/test';
import {
  launchParticipant,
  joinVoiceChannel,
  closeParticipant,
  startScreenShare,
  stopScreenShare,
  watchScreenShareOf,
  getInboundVideoStats,
  getScreenShareSender,
  getSubscriptionState,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';

/**
 * Runs in the viewer's page before the app: take H.264 out of every video
 * transceiver's codec preferences, so neither offer nor answer names it (as in
 * a browser built without it).
 */
function withoutH264(): void {
  const proto = RTCPeerConnection.prototype;
  const codecs = RTCRtpReceiver.getCapabilities('video')!.codecs.filter(
    (c) => c.mimeType.toLowerCase() !== 'video/h264',
  );
  for (const method of ['createOffer', 'createAnswer'] as const) {
    const original = proto[method] as (...args: unknown[]) => Promise<RTCSessionDescriptionInit>;
    proto[method] = function (this: RTCPeerConnection, ...args: unknown[]) {
      for (const t of this.getTransceivers()) {
        if (t.receiver.track.kind === 'video') t.setCodecPreferences(codecs);
      }
      return original.apply(this, args);
    } as never;
  }
}

/** The codec of the screen share `viewer` receives from `identity`, from getStats. */
async function inboundCodec(viewer: Participant, identity: string): Promise<string | undefined> {
  return viewer.page.evaluate(async (id) => {
    type Pub = { source: string; track?: { getRTCStatsReport(): Promise<RTCStatsReport | undefined> } };
    const remote = window.__lkRoom?.remoteParticipants.get(id) as
      | { trackPublications: Map<string, Pub> }
      | undefined;
    for (const pub of remote?.trackPublications.values() ?? []) {
      if (pub.source !== 'screen_share') continue;
      const report = await pub.track?.getRTCStatsReport();
      let codec: string | undefined;
      report?.forEach((s) => {
        if (s.type === 'inbound-rtp' && s.framesDecoded > 0) codec = report.get(s.codecId)?.mimeType;
      });
      return codec;
    }
    return undefined;
  }, identity);
}

test.describe('A small screen share over real LiveKit', () => {
  let sharer: Participant;
  let viewer: Participant;

  test.beforeAll(async () => {
    sharer = await launchParticipant(TEST_USER, 'sample-a.wav');
    viewer = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await viewer.context.addInitScript(withoutH264);
    await joinVoiceChannel(sharer, 'voice-video');
    await joinVoiceChannel(viewer, 'voice-video');
  });

  test.afterAll(async () => {
    await Promise.all([sharer, viewer].filter(Boolean).map(closeParticipant));
  });

  test('a viewer without H.264 gets decoded VP8 frames', async () => {
    const started = await startScreenShare(sharer, { resolution: '480p', fps: 30 });
    test.skip(!started, 'Headless Chromium screen capture is unavailable in this env.');

    const sender = await getScreenShareSender(sharer);
    const { width = 0, height = 0 } = sender.captureSettings ?? {};
    expect(Math.max(width, height)).toBeGreaterThan(0);
    expect(Math.max(width, height)).toBeLessThan(960);
    await expect
      .poll(
        async () => (await getSubscriptionState(viewer, sharer.identity))?.screenShare.published ?? false,
        { timeout: 15_000, message: 'screenshare publication never propagated' },
      )
      .toBe(true);
    await watchScreenShareOf(viewer, sharer.identity);

    await expect
      .poll(async () => (await getInboundVideoStats(viewer, sharer.identity))?.framesDecoded ?? 0, {
        timeout: 30_000,
        message: 'a viewer without H.264 never decoded a frame of the small share',
      })
      .toBeGreaterThan(10);
    expect((await inboundCodec(viewer, sharer.identity))?.toLowerCase()).toBe('video/vp8');
    // The premise: the share itself is H.264 (so VP8 is the backup), sent as one stream.
    const sending = await getScreenShareSender(sharer);
    expect(sending.codec?.toLowerCase()).toBe('video/h264');
    expect(sending.encodings).toHaveLength(1);

    await stopScreenShare(sharer);
  });
});
