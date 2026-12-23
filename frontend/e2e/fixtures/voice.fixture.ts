/**
 * Voice E2E fixtures — drive REAL multi-participant LiveKit sessions from a
 * single Playwright run, so "can A hear B" is verifiable without a second human.
 *
 * Strategy: each participant gets its OWN browser (Chromium shares launch args
 * across a browser's contexts, so distinct `--use-file-for-fake-audio-capture`
 * wavs require distinct browsers). After joining, we read the participant's real
 * LiveKit identity from the dev-only `window.__lkRoom` hook, so audio-flow
 * assertions never need to map usernames → user-ids.
 *
 * Requires the real-LiveKit stack (scripts/run-voice-e2e.sh) and the window test
 * hooks (VITE_LIVEKIT_TEST_HOOK=true).
 */

import {
  chromium,
  expect,
  request,
  type Browser,
  type BrowserContext,
  type Page,
} from '@playwright/test';
import path from 'node:path';
import { TEST_USER, TEST_USER_2, loginViaApi, setAuthToken, API_BASE, dismissNativeAppOffer, setNewDesign, turnOffNewDesign } from './auth.fixture';

export const ADMIN_USER = {
  username: 'admin',
  password: 'Admin123!@#',
  email: 'admin@test.local',
};

/**
 * Non-privileged member (InstanceRole.USER, no community mute role). Used to
 * assert moderator-mute is DENIED for an ordinary member. REST-only — a USER
 * role can't be driven through the voice-join UI the same way, so this user is
 * never a voice participant; it authenticates via the API for the 403 check.
 */
export const MEMBER_USER = {
  username: 'member',
  password: 'Member123!@#',
  email: 'member@test.local',
};

/** 4th OWNER participant for the all-pairs matrix spec. */
export const TEST_USER_3 = {
  username: 'testuser3',
  password: 'Test123!@#',
  email: 'testuser3@test.local',
};

// cwd is the frontend dir when Playwright runs; avoids __dirname (undefined under ESM).
const ASSET_DIR = path.resolve(process.cwd(), 'e2e/assets');
const BASE_URL = process.env.E2E_BASE_URL || 'http://localhost:5173';

export interface Participant {
  /** Friendly label (username) for logs. */
  name: string;
  browser: Browser;
  context: BrowserContext;
  page: Page;
  /** Real LiveKit identity (the user id), filled in by joinVoiceChannel(). */
  identity: string;
  /** Access token from API login — used for admin/moderator REST actions. */
  accessToken: string;
  /** LiveKit room id (= channel id) the participant joined; for REST actions. */
  channelId: string;
}

export interface InboundAudioSample {
  hasInboundAudio: boolean;
  bytesReceived?: number;
  packetsReceived?: number;
  totalAudioEnergy?: number;
  audioLevel?: number;
}

export interface InboundVideoSample {
  hasInboundVideo: boolean;
  subscribed: boolean;
  bytesReceived?: number;
  packetsReceived?: number;
  framesDecoded?: number;
  frameWidth?: number;
  frameHeight?: number;
  framesPerSecond?: number;
}

/** Mirrors ScreenShareSenderStats in src/features/voice/voiceDiagnostics.ts. */
export interface ScreenShareSenderStats {
  published: boolean;
  contentHint?: string;
  captureSettings?: { width?: number; height?: number; frameRate?: number };
  degradationPreference?: string;
  encodings: Array<{
    rid?: string;
    active: boolean;
    maxBitrate?: number;
    maxFramerate?: number;
    scaleResolutionDownBy?: number;
    scalabilityMode?: string;
  }>;
  outbound: Array<{
    rid?: string;
    frameWidth?: number;
    frameHeight?: number;
    framesPerSecond?: number;
    targetBitrate?: number;
    bytesSent?: number;
  }>;
  sourceFramesPerSecond?: number;
  codec?: string;
}

/** Mirrors ScreenShareRequest in src/features/voice/voiceDiagnostics.ts. */
export interface ScreenShareRequestSample {
  subscribed: boolean;
  pixelDensity?: number | 'screen';
  requestedWidth?: number;
  requestedHeight?: number;
  requestedQuality?: number;
}

export interface SubscriptionStateSample {
  identity: string;
  mic: { published: boolean; subscribed: boolean; muted: boolean };
  camera: { published: boolean; subscribed: boolean };
  screenShare: { published: boolean; subscribed: boolean };
  screenShareAudio: { published: boolean; subscribed: boolean };
}

/**
 * Augment the in-browser `Window` with the dev/test hooks exposed by
 * `VoiceTestHooks` (mirrors voiceTestHooks.types.ts). This makes
 * `page.evaluate(() => window.__lkRoom...)` type-clean in every voice spec that
 * imports from this fixture.
 */
declare global {
  interface Window {
    __lkRoom: {
      state: string;
      name?: string;
      localParticipant: {
        identity: string;
        trackPublications: Map<string, unknown>;
      };
      remoteParticipants: Map<string, unknown>;
      simulateScenario: (s: string) => Promise<void> | void;
    } | null;
    __lkGetInboundAudio: (identity: string) => Promise<InboundAudioSample | undefined>;
    __lkForceResubscribeMic: (identity: string) => void;
    __lkCaptureDiagnostics: () => Promise<unknown>;
    __lkGetLocalMicDeviceId: () => string | null;
    __lkEnableMic: () => Promise<string>;
    __lkSetMic: (enabled: boolean) => Promise<void>;
    __lkSetCamera: (enabled: boolean) => Promise<void>;
    __lkSetScreenShare: (
      enabled: boolean,
      opts?: { audio?: boolean; resolution?: string; fps?: number },
    ) => Promise<void>;
    __lkGetScreenShareSender: () => Promise<ScreenShareSenderStats>;
    __lkGetScreenShareRequest: (identity: string) => ScreenShareRequestSample | undefined;
    __lkSetScreenShareQuality: (
      identity: string,
      quality: 'low' | 'medium' | 'high',
    ) => Promise<boolean>;
    __lkSwitchMic: (deviceId: string) => Promise<void>;
    __lkWatchCamera: (identity: string) => void;
    __lkUnwatchCamera: (identity: string) => void;
    __lkWatchScreenShare: (identity: string) => void;
    __lkUnwatchScreenShare: (identity: string) => void;
    __lkGetInboundVideo: (
      identity: string,
      source?: 'camera' | 'screenshare',
    ) => Promise<InboundVideoSample | undefined>;
    __lkGetSubscriptionState: (identity: string) => SubscriptionStateSample | undefined;
  }
}

/**
 * Launch a dedicated browser for one participant, with a distinct fake-audio
 * file, log it in via API, and land it on the app home (authenticated).
 */
export async function launchParticipant(
  creds: { username: string; password: string },
  wavFile: string,
  /**
   * A user agent of its own, e.g. to sign one user in twice. Written when a
   * login replaced the user's session with the same user agent; since #563
   * only one with the same X-Device-Id is replaced, so this is no longer
   * needed, but harmless.
   */
  opts: {
    userAgent?: string;
    /** Switch the account back to the classic design (Electron, and people who switched back). */
    classic?: boolean;
  } = {},
): Promise<Participant> {
  // Fake media so getUserMedia returns a deterministic audio source. getUserMedia
  // needs a secure context — satisfied by running against http://localhost:<port>
  // (browsers treat localhost as potentially-trustworthy without TLS). See
  // frontend/e2e/voice/README.md.
  const browser = await chromium.launch({
    args: [
      '--use-fake-device-for-media-stream',
      '--use-fake-ui-for-media-stream',
      '--autoplay-policy=no-user-gesture-required',
      `--use-file-for-fake-audio-capture=${path.join(ASSET_DIR, wavFile)}`,
    ],
  });
  const context = await browser.newContext({
    baseURL: BASE_URL,
    permissions: ['microphone', 'camera'],
    ...(opts.userAgent ? { userAgent: opts.userAgent } : {}),
  });
  await dismissNativeAppOffer(context);
  const page = await context.newPage();

  // API login → set cookie + localStorage (matches the proven auth.fixture path).
  const { accessToken } = await loginViaApi(context.request, creds);
  // The design is the account's setting. The new design is the default; it is set anyway, so that a classic
  // spec that ran before (and failed to put it back) cannot send these specs to the old one.
  if (opts.classic) await turnOffNewDesign(context, accessToken);
  else await setNewDesign(context, accessToken, true);
  await page.goto('/');
  await setAuthToken(page, accessToken);
  await page.reload();

  return {
    name: creds.username,
    browser,
    context,
    page,
    identity: '',
    accessToken,
    channelId: '',
  };
}

/**
 * The room's card in the new design: "Join <room>", or "<room>, open the room" when this device is already in its
 * call or is getting it back after a reload.
 */
const roomCard = (page: Page, channelName: string) =>
  page
    .getByRole('button', { name: `Join ${channelName}`, exact: true })
    .or(page.getByRole('button', { name: `${channelName}, open the room`, exact: true }));

/** The stage's own call controls: mute, deafen, camera, share, soundboard, Leave. */
export const callControls = (page: Page) => page.getByRole('group', { name: 'Call controls' });

/**
 * Navigate the participant into the seeded "Test Community" and press a VOICE room's card, which joins the call
 * and opens its stage. Resolves once `window.__lkRoom` reports `connected`, and records the participant's real
 * LiveKit identity + the room/channel id.
 *
 * `channelName` defaults to `voice-chat`; each heavy spec passes its OWN seeded
 * channel (voice-reconnect / voice-mute / voice-video) so server-side room state
 * never bleeds between specs (see seed-e2e.ts).
 */
export async function joinVoiceChannel(
  p: Participant,
  channelName = 'voice-chat',
): Promise<void> {
  const { page } = p;
  await page.goto('/');

  // The dock's community link; its name can carry a mention count.
  await page
    .getByRole('navigation', { name: 'Communities' })
    .getByRole('link', { name: /^Test Community/ })
    .click();
  await roomCard(page, channelName).click();

  await recordCall(p);
}

/** The same join in the classic design (the classic smoke and the shell-switch spec). */
export async function joinVoiceChannelClassic(
  p: Participant,
  channelName = 'voice-chat',
): Promise<void> {
  const { page } = p;
  await page.goto('/');

  // Enter the community, then the voice channel (auto-joins voice).
  await page.getByRole('button', { name: 'Test Community' }).first().click();
  await page.getByRole('button', { name: channelName }).first().click();

  await recordCall(p);
}

/**
 * Join a DM's call from the conversation's header, and wait for the Room. A hash navigation when the app is
 * already loaded, so what a spec installed in the page stays.
 */
export async function joinDmCall(p: Participant, dmGroupId: string): Promise<void> {
  await p.page.goto(`/#/direct-messages/${dmGroupId}`);
  // "Join call" while someone else is in it (the prompt under the header has one too), else "Start call".
  await p.page.getByRole('button', { name: /^(Start|Join) call$/ }).first().click();
  await expect
    .poll(() => p.page.evaluate(() => window.__lkRoom?.state ?? 'none'), {
      timeout: 30_000,
      message: `${p.name} never reached connected state in the DM call`,
    })
    .toBe('connected');
  p.identity = await p.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
}

/** Wait for the real Room to be connected, and record who and where this participant is. */
async function recordCall(p: Participant): Promise<void> {
  const { page } = p;
  // Wait for the real Room to be connected via the dev window hook.
  await expect
    .poll(
      () => page.evaluate(() => window.__lkRoom?.state ?? 'none'),
      { timeout: 30_000, message: `${p.name} never reached connected state` },
    )
    .toBe('connected');

  p.identity = await page.evaluate(() => window.__lkRoom!.localParticipant.identity);

  // Capture the channel id (needed for moderator REST actions and presence
  // reads) from the connected Room's name: a channel's LiveKit room is named
  // after its id. Not from the URL: opening the community first lands on its
  // default text channel (`/channel/<general>`), and on a slow runner the URL
  // can still show that channel after the Room is connected, so moderator
  // actions went to the wrong room (500) and presence reads came back empty.
  // Keep the name the poll saw: a second read could race a room being cleared and come back empty.
  let roomName = '';
  await expect
    .poll(
      async () => {
        roomName = await page.evaluate(() => window.__lkRoom?.name ?? '');
        return roomName;
      },
      { timeout: 10_000, message: `${p.name} channelId never resolved after join` },
    )
    .toBeTruthy();
  p.channelId = roomName;
}

/**
 * Read parsed inbound audio stats for a remote participant on `from`'s page —
 * i.e. "what is `from` receiving from `remote`".
 */
export async function getInboundAudioStats(
  from: Participant,
  remoteIdentity: string,
): Promise<InboundAudioSample | undefined> {
  return from.page.evaluate(
    (id) => window.__lkGetInboundAudio(id),
    remoteIdentity,
  );
}

/**
 * Assert that audio is actively flowing from `remote` to `from`: bytesReceived
 * strictly increases across two samples AND totalAudioEnergy > 0. These metrics
 * advance even if the <audio> element is paused by autoplay policy, so the
 * assertion is robust in headless/containerized runs.
 */
export async function waitForAudioFlow(
  from: Participant,
  remote: Participant,
  opts: { timeout?: number } = {},
): Promise<void> {
  const timeout = opts.timeout ?? 25_000;
  const first = await getInboundAudioStats(from, remote.identity);
  const startBytes = first?.bytesReceived ?? 0;

  await expect
    .poll(
      async () => {
        const s = await getInboundAudioStats(from, remote.identity);
        if (!s || !s.hasInboundAudio) return false;
        const bytesGrew = (s.bytesReceived ?? 0) > startBytes;
        const hasEnergy = (s.totalAudioEnergy ?? 0) > 0;
        return bytesGrew && hasEnergy;
      },
      {
        timeout,
        message: `audio did not flow from ${remote.name} → ${from.name}`,
      },
    )
    .toBe(true);
}

/**
 * Wait until `listener` has its full set of `<audio>` elements for `remote`, the only other participant in the
 * call: one, for the mic. Soundboard sounds are played by each client (#1309), so no other track is published.
 */
export async function waitForRemoteAudioElements(listener: Participant, remote: Participant): Promise<void> {
  await expect
    .poll(
      () =>
        listener.page.evaluate((id) => {
          type Pub = { source: string; track?: { attachedElements: HTMLMediaElement[] } };
          const room = window.__lkRoom as unknown as {
            remoteParticipants: Map<string, { identity: string; audioTrackPublications: Map<string, Pub> }>;
          } | null;
          const out = { mic: -1, audioElements: document.querySelectorAll('audio').length };
          room?.remoteParticipants.forEach((participant) => {
            if (participant.identity !== id) return;
            participant.audioTrackPublications.forEach((pub) => {
              const attached = pub.track ? pub.track.attachedElements.filter((el) => el.isConnected).length : 0;
              if (pub.source === 'microphone') out.mic = attached;
            });
          });
          return out;
        }, remote.identity),
      { timeout: 15_000, message: `${listener.name} never rendered one <audio> for ${remote.name}'s mic` },
    )
    .toEqual({ mic: 1, audioElements: 1 });
}

/**
 * Run `press` and prove `listener` hears a soundboard sound from the events: the output level of its own sound
 * player rises. A silent or dropped clip fails; an `<audio>` element count could not tell.
 */
export async function expectSoundHeard(listener: Participant, press: () => Promise<unknown>): Promise<void> {
  const heard = listener.page.waitForFunction(
    () => (window as unknown as { __lkGetSoundLevel(): number }).__lkGetSoundLevel() > 0.02,
    undefined,
    { timeout: 15_000, polling: 50 },
  );
  await press();
  await heard;
}

/**
 * Assert audio is NOT flowing from `remote` to `from` — used after a mute. We
 * can't assert totalAudioEnergy decreasing (it's cumulative/monotonic), so we
 * assert inbound bytes don't meaningfully grow across a settle window. A small
 * tolerance absorbs trailing RTCP/keepalive bytes.
 */
export async function expectNoAudioGrowth(
  from: Participant,
  remote: Participant,
  opts: { settleMs?: number; toleranceBytes?: number } = {},
): Promise<void> {
  const settleMs = opts.settleMs ?? 3_000;
  const toleranceBytes = opts.toleranceBytes ?? 2_000;

  // Let the mute propagate and any in-flight packets drain before sampling.
  await from.page.waitForTimeout(1_500);
  const before = (await getInboundAudioStats(from, remote.identity))?.bytesReceived ?? 0;
  await from.page.waitForTimeout(settleMs);
  const after = (await getInboundAudioStats(from, remote.identity))?.bytesReceived ?? 0;

  const grew = after - before;
  expect(
    grew,
    `expected no audio from ${remote.name} → ${from.name} after mute, but ` +
      `bytesReceived grew by ${grew} over ${settleMs}ms (tolerance ${toleranceBytes})`,
  ).toBeLessThanOrEqual(toleranceBytes);
}

/** Mute/unmute a participant's own mic (local-mute path). */
export async function setMicEnabled(p: Participant, enabled: boolean): Promise<void> {
  await p.page.evaluate((e) => window.__lkSetMic(e), enabled);
}

/**
 * Moderator-mute another participant via the backend REST endpoint
 * (POST /api/livekit/channels/:channelId/mute-participant). The acting user must
 * be authorized for MUTE_PARTICIPANT — InstanceRole.OWNER bypasses community RBAC
 * (rbac.guard.ts), so the seeded `admin` user qualifies.
 */
export async function moderatorMute(
  admin: Participant,
  targetIdentity: string,
  mute: boolean,
  channelId: string,
): Promise<void> {
  const res = await admin.context.request.post(
    `${API_BASE}/livekit/channels/${channelId}/mute-participant`,
    {
      headers: { Authorization: `Bearer ${admin.accessToken}` },
      data: { participantIdentity: targetIdentity, mute },
    },
  );
  if (!res.ok()) {
    throw new Error(
      `moderatorMute(${targetIdentity}, ${mute}) failed: ${res.status()} ${await res.text()}`,
    );
  }
}

/**
 * Attempt a moderator-mute as an arbitrary user given only credentials, and
 * return the raw HTTP status WITHOUT throwing — for asserting authorization
 * outcomes (e.g. a non-privileged member should get 403). Uses a standalone API
 * request context, so the actor never needs a browser or to join voice.
 */
export async function tryModeratorMuteAs(
  creds: { username: string; password: string },
  targetIdentity: string,
  mute: boolean,
  channelId: string,
): Promise<number> {
  const ctx = await request.newContext({ baseURL: BASE_URL });
  try {
    const { accessToken } = await loginViaApi(ctx, creds);
    const res = await ctx.post(
      `${API_BASE}/livekit/channels/${channelId}/mute-participant`,
      {
        headers: { Authorization: `Bearer ${accessToken}` },
        data: { participantIdentity: targetIdentity, mute },
      },
    );
    return res.status();
  } finally {
    await ctx.dispose();
  }
}

/** Enable/disable the local camera (fake video source in headless Chromium). */
export async function setCameraEnabled(p: Participant, enabled: boolean): Promise<void> {
  await p.page.evaluate((e) => window.__lkSetCamera(e), enabled);
}

/** List this participant's audio input devices (deviceId + label). */
export async function listAudioInputs(
  p: Participant,
): Promise<Array<{ deviceId: string; label: string }>> {
  return p.page.evaluate(async () => {
    const devices = await navigator.mediaDevices.enumerateDevices();
    return devices
      .filter((d) => d.kind === 'audioinput')
      .map((d) => ({ deviceId: d.deviceId, label: d.label }));
  });
}

/** The deviceId of the local mic's active capture track (null if unpublished). */
export async function getLocalMicDeviceId(p: Participant): Promise<string | null> {
  return p.page.evaluate(() => window.__lkGetLocalMicDeviceId());
}

/** Switch the active mic capture device live (PR #351 — no rejoin). */
export async function switchMic(p: Participant, deviceId: string): Promise<void> {
  await p.page.evaluate((id) => window.__lkSwitchMic(id), deviceId);
}

/**
 * Start local screen share. Returns true if a ScreenShare publication actually
 * appears (headless desktop capture is not always available); callers may skip
 * with a logged reason when false rather than fail on an env limitation.
 *
 * `opts.audio` additionally requests tab/system audio (a ScreenShareAudio
 * publication) via the app's real capture constraints. Best-effort: headless
 * Chromium's fake display capture usually has no capturable audio, so callers
 * must treat the audio publication as optional (check getSubscriptionState).
 */
export async function startScreenShare(
  p: Participant,
  opts: { audio?: boolean; resolution?: string; fps?: number } = {},
): Promise<boolean> {
  try {
    await p.page.evaluate(
      (o) => window.__lkSetScreenShare(true, o),
      { audio: opts.audio ?? false, resolution: opts.resolution, fps: opts.fps },
    );
  } catch {
    return false;
  }
  return p.page
    .evaluate(
      () =>
        new Promise<boolean>((resolve) => {
          const room = window.__lkRoom!;
          const has = () => {
            for (const [, pub] of room.localParticipant.trackPublications) {
              if ((pub as { source?: string }).source === 'screen_share') return true;
            }
            return false;
          };
          if (has()) return resolve(true);
          const t = setInterval(() => {
            if (has()) {
              clearInterval(t);
              resolve(true);
            }
          }, 250);
          setTimeout(() => {
            clearInterval(t);
            resolve(has());
          }, 6_000);
        }),
    )
    .catch(() => false);
}

/** Stop local screen share. */
export async function stopScreenShare(p: Participant): Promise<void> {
  await p.page.evaluate(() => window.__lkSetScreenShare(false));
}

/** Subscribe `viewer` to a remote's screen share (the "open the tile" path). */
export async function watchScreenShareOf(viewer: Participant, remoteIdentity: string): Promise<void> {
  await viewer.page.evaluate((id) => window.__lkWatchScreenShare(id), remoteIdentity);
}

/** The local screen share's negotiated encodings and per-layer outbound-rtp stats. */
export async function getScreenShareSender(p: Participant): Promise<ScreenShareSenderStats> {
  return p.page.evaluate(() => window.__lkGetScreenShareSender());
}

/** What `viewer` requests from the SFU for `remoteIdentity`'s screen share. */
export async function getScreenShareRequest(
  viewer: Participant,
  remoteIdentity: string,
): Promise<ScreenShareRequestSample | undefined> {
  return viewer.page.evaluate((id) => window.__lkGetScreenShareRequest(id), remoteIdentity);
}

/** Cap the simulcast layer `viewer` receives `remoteIdentity`'s screen share at. */
export async function setScreenShareQuality(
  viewer: Participant,
  remoteIdentity: string,
  quality: 'low' | 'medium' | 'high',
): Promise<boolean> {
  return viewer.page.evaluate(
    ({ id, q }) => window.__lkSetScreenShareQuality(id, q),
    { id: remoteIdentity, q: quality },
  );
}

/** Subscribe `viewer` to a remote's camera (the "open the tile" path). */
export async function watchCameraOf(viewer: Participant, remoteIdentity: string): Promise<void> {
  await viewer.page.evaluate((id) => window.__lkWatchCamera(id), remoteIdentity);
}

/** Inbound video stats for a remote's camera/screenshare on `from`'s page. */
export async function getInboundVideoStats(
  from: Participant,
  remoteIdentity: string,
  source: 'camera' | 'screenshare' = 'screenshare',
): Promise<InboundVideoSample | undefined> {
  return from.page.evaluate(
    ({ id, src }) => window.__lkGetInboundVideo(id, src),
    { id: remoteIdentity, src: source },
  );
}

/** Per-source subscription snapshot of `remoteIdentity` on `from`'s page. */
export async function getSubscriptionState(
  from: Participant,
  remoteIdentity: string,
): Promise<SubscriptionStateSample | undefined> {
  return from.page.evaluate((id) => window.__lkGetSubscriptionState(id), remoteIdentity);
}

/**
 * Count ScreenShareAudio publications across ALL remote participants in `p`'s
 * room, split into published vs subscribed. The "non-watcher silence" invariant
 * is `subscribed === 0` for a participant who never opened any share — it must
 * hold room-wide, not just against one sharer, so this inspects the raw
 * `window.__lkRoom` state rather than a single getSubscriptionState() snapshot.
 */
export async function countScreenShareAudio(
  p: Participant,
): Promise<{ published: number; subscribed: number }> {
  return p.page.evaluate(() => {
    const counts = { published: 0, subscribed: 0 };
    const room = window.__lkRoom;
    if (!room) return counts;
    for (const [, participant] of room.remoteParticipants) {
      const pubs = (participant as {
        audioTrackPublications: Map<string, { source?: string; isSubscribed?: boolean }>;
      }).audioTrackPublications;
      for (const [, pub] of pubs) {
        if (pub.source !== 'screen_share_audio') continue;
        counts.published += 1;
        if (pub.isSubscribed) counts.subscribed += 1;
      }
    }
    return counts;
  });
}

/** Assert video IS flowing from `remote` to `from` (subscribed + bytes grow). */
export async function waitForVideoFlow(
  from: Participant,
  remote: Participant,
  source: 'camera' | 'screenshare' = 'screenshare',
  opts: { timeout?: number } = {},
): Promise<void> {
  const timeout = opts.timeout ?? 25_000;
  const first = await getInboundVideoStats(from, remote.identity, source);
  const startBytes = first?.bytesReceived ?? 0;

  await expect
    .poll(
      async () => {
        const s = await getInboundVideoStats(from, remote.identity, source);
        if (!s || !s.hasInboundVideo) return false;
        return (s.bytesReceived ?? 0) > startBytes;
      },
      { timeout, message: `${source} video did not flow from ${remote.name} → ${from.name}` },
    )
    .toBe(true);
}

/**
 * Assert `from` is NOT receiving `remote`'s video — the autoSubscribe:false
 * "no bytes to a non-watcher" guarantee: the publication is unsubscribed AND no
 * inbound video bytes accrue over a settle window.
 */
export async function expectNoVideoToNonWatcher(
  from: Participant,
  remote: Participant,
  source: 'camera' | 'screenshare' = 'screenshare',
  opts: { settleMs?: number; toleranceBytes?: number } = {},
): Promise<void> {
  const settleMs = opts.settleMs ?? 3_000;
  const toleranceBytes = opts.toleranceBytes ?? 1_000;

  const sub = await getSubscriptionState(from, remote.identity);
  const subscribed = source === 'screenshare' ? sub?.screenShare.subscribed : sub?.camera.subscribed;
  expect(
    subscribed,
    `${from.name} should NOT be subscribed to ${remote.name}'s ${source}, but is`,
  ).toBeFalsy();

  const before = (await getInboundVideoStats(from, remote.identity, source))?.bytesReceived ?? 0;
  await from.page.waitForTimeout(settleMs);
  const after = (await getInboundVideoStats(from, remote.identity, source))?.bytesReceived ?? 0;
  const grew = after - before;
  expect(
    grew,
    `${from.name} received ${grew} ${source} bytes from ${remote.name} despite not ` +
      `watching (tolerance ${toleranceBytes}) — autoSubscribe gating leaked video`,
  ).toBeLessThanOrEqual(toleranceBytes);
}

export interface SoundboardTrackState {
  published: boolean;
  subscribed: boolean;
  hasTrack: boolean;
}

export interface SoundboardInboundSample {
  bytesReceived: number;
  totalAudioEnergy: number;
  audioLevel?: number;
}

/**
 * State of `remoteIdentity`'s SOUNDBOARD publication as seen by `from`.
 * Soundboard tracks are published as Source.Unknown and identified purely by
 * `trackName === 'soundboard'` (LiveKit's Source enum is fixed), so this walks
 * the raw `__lkRoom` state like countScreenShareAudio() does.
 */
export async function getSoundboardTrackState(
  from: Participant,
  remoteIdentity: string,
): Promise<SoundboardTrackState> {
  return from.page.evaluate((id) => {
    const out = { published: false, subscribed: false, hasTrack: false };
    const room = window.__lkRoom;
    if (!room) return out;
    for (const [, participant] of room.remoteParticipants) {
      const p = participant as {
        identity: string;
        audioTrackPublications: Map<
          string,
          { trackName?: string; isSubscribed?: boolean; track?: unknown }
        >;
      };
      if (p.identity !== id) continue;
      for (const [, pub] of p.audioTrackPublications) {
        if (pub.trackName !== 'soundboard') continue;
        out.published = true;
        out.subscribed = !!pub.isSubscribed;
        out.hasTrack = !!pub.track;
      }
    }
    return out;
  }, remoteIdentity);
}

/**
 * Inbound RTP stats for `remoteIdentity`'s soundboard track on `from`'s page —
 * "is `from` actually RECEIVING soundboard audio". totalAudioEnergy is the
 * decisive signal: the warmed-up track carries silence (≈0 energy), so energy
 * only accrues while a clip is actually playing.
 */
export async function getSoundboardInbound(
  from: Participant,
  remoteIdentity: string,
): Promise<SoundboardInboundSample | undefined> {
  return from.page.evaluate(async (id) => {
    const room = window.__lkRoom;
    if (!room) return undefined;
    for (const [, participant] of room.remoteParticipants) {
      const p = participant as {
        identity: string;
        audioTrackPublications: Map<
          string,
          {
            trackName?: string;
            track?: { getRTCStatsReport?: () => Promise<RTCStatsReport | undefined> };
          }
        >;
      };
      if (p.identity !== id) continue;
      for (const [, pub] of p.audioTrackPublications) {
        if (pub.trackName !== 'soundboard') continue;
        if (!pub.track || typeof pub.track.getRTCStatsReport !== 'function') return undefined;
        try {
          const report = await pub.track.getRTCStatsReport();
          if (!report) return undefined;
          let out: { bytesReceived: number; totalAudioEnergy: number; audioLevel?: number } | undefined;
          report.forEach((stat) => {
            const s = stat as {
              type: string;
              kind?: string;
              mediaType?: string;
              bytesReceived?: number;
              totalAudioEnergy?: number;
              audioLevel?: number;
            };
            if (s.type === 'inbound-rtp' && (s.kind === 'audio' || s.mediaType === 'audio')) {
              out = {
                bytesReceived: s.bytesReceived ?? 0,
                totalAudioEnergy: s.totalAudioEnergy ?? 0,
                audioLevel: s.audioLevel,
              };
            }
          });
          return out;
        } catch {
          return undefined;
        }
      }
    }
    return undefined;
  }, remoteIdentity);
}

export interface SeededSoundboardSound {
  communityId: string;
  soundId: string;
  fileId: string;
}

/** A 16-bit PCM mono WAV of a sine tone (RIFF/WAVE, no dependencies). */
function makeToneWav(durationSec = 1.6, freq = 440, sampleRate = 24000): Buffer {
  const numSamples = Math.floor(durationSec * sampleRate);
  const dataSize = numSamples * 2;
  const buf = Buffer.alloc(44 + dataSize);
  buf.write('RIFF', 0);
  buf.writeUInt32LE(36 + dataSize, 4);
  buf.write('WAVE', 8);
  buf.write('fmt ', 12);
  buf.writeUInt32LE(16, 16); // fmt chunk size
  buf.writeUInt16LE(1, 20); // PCM
  buf.writeUInt16LE(1, 22); // mono
  buf.writeUInt32LE(sampleRate, 24);
  buf.writeUInt32LE(sampleRate * 2, 28); // byte rate
  buf.writeUInt16LE(2, 32); // block align
  buf.writeUInt16LE(16, 34); // bits per sample
  buf.write('data', 36);
  buf.writeUInt32LE(dataSize, 40);
  for (let i = 0; i < numSamples; i++) {
    const v = Math.round(Math.sin((2 * Math.PI * freq * i) / sampleRate) * 0.8 * 32767);
    buf.writeInt16LE(v, 44 + i * 2);
  }
  return buf;
}

/**
 * Seed a soundboard sound in the seeded Test Community through the real APIs, as `p` (an OWNER: the create bypasses
 * community RBAC). A synthesized 1.6s tone is uploaded with a multipart `/file-upload`, then
 * `POST /soundboard/community/:id` names it. `name` must be unique per community
 * (`@@unique([communityId, name])`), so callers add a timestamp.
 */
export async function seedSoundboardSound(
  p: Participant,
  name: string,
  options: { emoji?: string; communityName?: string } = {},
): Promise<SeededSoundboardSound> {
  const headers = { Authorization: `Bearer ${p.accessToken}` };
  const communitiesRes = await p.context.request.get(`${API_BASE}/community`, { headers });
  expect(communitiesRes.ok(), `GET /community failed: ${communitiesRes.status()}`).toBeTruthy();
  const communities = (await communitiesRes.json()) as Array<{ id: string; name: string }>;
  const community = communities.find((c) => c.name === (options.communityName ?? 'Test Community'));
  expect(community, 'the seeded Test Community').toBeTruthy();

  const uploadRes = await p.context.request.post(`${API_BASE}/file-upload`, {
    headers,
    multipart: {
      file: {
        name: 'e2e-tone.wav',
        mimeType: 'audio/wav',
        buffer: makeToneWav(),
      },
      resourceType: 'SOUNDBOARD_SOUND',
      resourceId: community!.id,
    },
  });
  expect(uploadRes.ok(), `file-upload failed: ${uploadRes.status()} ${await uploadRes.text()}`).toBeTruthy();
  const uploaded = (await uploadRes.json()) as { id: string };

  const createRes = await p.context.request.post(`${API_BASE}/soundboard/community/${community!.id}`, {
    headers,
    data: { name, emoji: options.emoji ?? '🔊', fileId: uploaded.id },
  });
  expect(createRes.ok(), `soundboard create failed: ${createRes.status()} ${await createRes.text()}`).toBeTruthy();
  const sound = (await createRes.json()) as { id: string; fileId: string };
  return { communityId: community!.id, soundId: sound.id, fileId: sound.fileId };
}

/** Trigger a deterministic LiveKit reconnect on a participant (PR #352 repro). */
export async function forceReconnect(
  p: Participant,
  scenario: 'signal-reconnect' | 'full-reconnect' | 'force-tcp' = 'signal-reconnect',
): Promise<void> {
  await p.page.evaluate(
    (s) => window.__lkRoom?.simulateScenario(s),
    scenario,
  );
}

/** Manually force-resubscribe a remote participant's mic (PR #352 recovery). */
export async function forceResubscribeMic(p: Participant, remoteIdentity: string): Promise<void> {
  await p.page.evaluate(
    (id) => window.__lkForceResubscribeMic(id),
    remoteIdentity,
  );
}

/** Capture the full diagnostics snapshot (same JSON as the panel's Export). */
export async function captureDiagnostics(p: Participant): Promise<unknown> {
  return p.page.evaluate(() => window.__lkCaptureDiagnostics());
}

/**
 * Tear down a participant's browser. First disconnect the LiveKit room and wait
 * for the server to drop the session, so the next spec's room starts clean — an
 * abrupt browser close leaves a ghost participant server-side that can corrupt a
 * shared room (the cross-spec contamination this harness avoids by also using a
 * dedicated channel per heavy spec).
 */
export async function closeParticipant(p: Participant): Promise<void> {
  try {
    await p.page.evaluate(
      () =>
        (window.__lkRoom as unknown as { disconnect?: () => Promise<void> } | null)?.disconnect?.(),
    );
    await p.page
      .waitForFunction(() => (window.__lkRoom?.state ?? 'disconnected') === 'disconnected', null, {
        timeout: 5_000,
      })
      .catch(() => {});
  } catch {
    // Page may already be gone; fall through to hard close.
  }
  await p.context.close();
  await p.browser.close();
}

export { TEST_USER, TEST_USER_2 };
