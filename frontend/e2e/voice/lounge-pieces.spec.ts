/**
 * The Lounge's call slot against real LiveKit, on the hidden community fixture
 * `/__lounge/community/:communityId` (every piece of the shell on real data; here the seeded Test Community).
 * A is on a phone (390 px), where the call bar has mute (or hold to talk), deafen, Open and Leave:
 *
 *   1. Mute and Deafen on the Lounge bar: B stops and resumes receiving A; Mute while deafened is the
 *      classic Mute (the mic opens, A stays deafened, and the bar says so); Leave ends the call;
 *   2. push-to-talk: holding the bar's hold-to-talk control transmits, letting go stops;
 *   3. a moderator's mute: the bar shows the mic unavailable with the reason (still a Tab stop; pressing it
 *      changes nothing), and A stays silent;
 *   4. B shares a screen: the call surface offers it (nothing received yet), Watch shows a decoding video,
 *      Stop watching unsubscribes it; watched again, B stops sharing: the tile goes and nothing of the share
 *      stays subscribed; Open call view goes to the classic stage;
 *   5. a join from a room card that fails shows the voice notice in the call slot with Retry; the room is
 *      deleted meanwhile, so Retry's join is refused: the notice says so, without Retry; Dismiss clears it.
 *      (Not "the room you are in is deleted": deleting a voice channel does not end its LiveKit call, #812.)
 *
 * Then, on the room cards of the left island (A joins from a card, B classic):
 *
 *   V1. joining from a card opens the room's stage (its controls, the frame's call bar gone); the server lists A;
 *       audio both ways (on the fixture and on the real community home `/community/:id`, PR 9b);
 *   V3. Leave from the card (at 1440, where the island stays beside the stage) and from the stage both end the call;
 *   V6. the call survives moving between communities in the Lounge (dock and sheet), on the fixture and on the
 *       real community home;
 *   V7. signing out mid-call from the account menu leaves the call;
 *   V8. a card joiner publishes the soundboard track like a classic one: B renders A's mic and soundboard, and
 *       opening the classic shell afterwards (its Messages screen, and Back) adds no <audio> element on B;
 *   V9. in a call, the real channel chat crossing widths (390 to 1440 and back, #848 C3) keeps the call: the same
 *       Room and <audio> elements, no new getUserMedia, audio both ways, the Lounge call bar at every width;
 *   V10. on the real channel route at 1440 px, a cold arrival is the stage's pre-join (B listed), and Join room is the
 *        only join: one token request, one getUserMedia, the server lists A, audio both ways, the stage's controls
 *        present and the frame's call bar gone (V1d);
 *   V11. arriving on the room you are already in (through the room card's name link) never joins again: the stage,
 *        with no new token, the same Room probe, the same getUserMedia count and the same <audio> elements;
 *   V12. the walk — stage, a text chat, the stage (Open call view), settings, Back, then the stage at 820, 390 and
 *        1440 px — keeps the call on both sides, audio both ways and the call's controls on screen exactly once;
 *   V13. a share continues: B's share watched on the stage decodes there, in the chat's call surface and after a
 *        return; A's own share from the stage keeps decoding on B while A goes to the chat and back;
 *   V14. the stage's controls drive the call: Mute and Deafen stop and resume what B receives, Camera publishes to B,
 *        Leave ends the call and the stage returns to pre-join;
 *   V15. a reload on the room's route recovers exactly once (one token request), and an enabled Join never appears
 *        while the recovery runs.
 *   V16. at 1440, A opens the stage's Soundboard and picks the seeded sound: B's inbound soundboard energy and bytes
 *        grow (the clip is audible), and the board stays open for the next press.
 *   V17. at 390, A opens More, then Soundboard, and plays a sound: the call is untouched (same Room and <audio>
 *        elements, no new getUserMedia) and B receives the clip.
 *   V18. at 1440, A switches the microphone in the stage's Voice settings: the live capture track swaps (its device
 *        and label change) with no token request and no rejoin, and B still hears A.
 *   V19. opening Voice settings in a call asks for no camera (no getUserMedia with video), and its microphone meter
 *        moves above 0 from the fake mic.
 *   V20. the People menu sets B to 50% (B's mic track on A reads about 0.5); "Mute for me" makes it 0, a reload
 *        keeps 0, and unmuting restores 0.5. B's own publication is untouched.
 *   V21. a moderator (the admin, whose instance role passes the community MUTE_PARTICIPANT check) server-mutes B
 *        from the People menu: B's mic is off and its bar says so, A's tile is marked; Server unmute clears both.
 *   V22. a focused share's volume control is there only when the share has audio; with audio it sets that track's
 *        volume. Headless Chromium's fake display capture usually has no audio, so that run asserts the absent case.
 *   V23. in a call on the stage, the header's connection control shows the local quality (at least two bars) and its
 *        panel shows a ping in milliseconds and the route (Direct or Relay);
 *   V24. Ctrl+Shift+D on the stage, and on a Lounge chat route during the call, opens the voice debug sheet: B's
 *        microphone is subscribed with packets rising, Export downloads JSON containing B's identity, Escape closes
 *        it, and the call is untouched (the stage's connection panel also has Open debug panel).
 *   V25. from a text chat at 1440 and the phone community list at 390, a card's Join opens the room's stage with one
 *        token request, and an enabled Join never shows while it joins;
 *   V26. a failed card join shows the notice once on the stage's pre-join; Retry joins.
 *   V27. B is in a DM call; A opens the conversation in the Lounge, sees who is in it and joins: connected, audio both
 *        ways, the call inline in the Lounge's conversation (C4 V3d).
 *   V28. A starts the call from the Lounge's conversation; the ring reaches B in the Lounge elsewhere, and the
 *        banner's Join lands on the conversation and connects, the call inline there.
 *   V29. a 1:1 at 1440: A starts the call and sees B's absent tile "Calling…"; B's banner Join brings B in: B's live
 *        tile on A, audio both ways, the inline call's controls in place of the frame's call bar, no soundboard.
 *   V30. the inline call's size: the separator's ratio is saved under semaphore_dm_stage_ratio and comes back on the
 *        next visit; full size hides the chat; hidden brings the frame's call bar back and "Show the call" the split.
 *   V31. B shares a screen: it is the focus of A's inline stage and decodes; A goes elsewhere in the Lounge (the call
 *        bar and its surface), Open call view returns to the conversation's inline call; Ctrl+Shift+D opens the
 *        voice debug sheet on the conversation.
 *   V32. a group DM at 390: A starts the call (full size on a phone), B and C read "Calling…"; C declines from the
 *        banner and C's tile reads "Not in the call" at once while B still rings; the phone's controls mute and
 *        leave.
 *   V33. a group call at 1440: B answers from the banner, C declines; B's live tile on A, C's "Not in the call", audio
 *        both ways.
 *   V34. a reload mid-DM-call: A comes back to the same conversation with the call inline and no join to press,
 *        reconnects, audio flows both ways again, and B's Room is untouched.
 *   V35. A is in a channel call and opens a DM whose call B is in: the prompt says joining moves A from the channel;
 *        Join leaves the channel call (its room drops A) and puts A in the DM call inline, audio both ways;
 *        Open call view from elsewhere returns to the conversation.
 *
 * The soundboard warm-up runs above both shells (VoiceSessionEffects → useSoundboardWarmup), so a card joiner and a
 * classic joiner (`joinVoiceChannel`) publish the same tracks, and a shell change publishes nothing late.
 *
 * Requires the real-LiveKit stack: scripts/run-voice-e2e.sh lounge-pieces
 */
import { test, expect, type Locator, type Page } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import {
  launchParticipant,
  joinVoiceChannel,
  closeParticipant,
  waitForAudioFlow,
  expectNoAudioGrowth,
  getSoundboardInbound,
  getSoundboardTrackState,
  getLocalMicDeviceId,
  listAudioInputs,
  moderatorMute,
  seedSoundboardSound,
  setMicEnabled,
  startScreenShare,
  stopScreenShare,
  watchScreenShareOf,
  watchCameraOf,
  waitForVideoFlow,
  getSubscriptionState,
  countScreenShareAudio,
  ADMIN_USER,
  TEST_USER,
  TEST_USER_2,
  type Participant,
} from '../fixtures/voice.fixture';
import { API_BASE, loginViaApi } from '../fixtures/auth.fixture';
import { createTestChannel } from '../fixtures/test-data';
import {
  LOUNGE_WHERES,
  expectCallUntouched,
  goTo,
  joinFromRoomCard,
  loungePath,
  loungeUrl,
  openFixture,
  tagCall,
  countGetUserMedia,
  type LoungeWhere,
} from '../fixtures/lounge';

// Each test launches its own participants: independent, so one failing never skips the others.

const CH = 'voice-lounge';
const ROOM2 = 'voice-lounge-2';
const PHONE = { width: 390, height: 844 };
const POLL = { timeout: 15_000 };

declare global {
  interface Window {
    /** The stage-Join sampler (V25), installed by `startEnabledJoinSampler`. */
    __stopJoinSampler?: () => boolean[];
  }
}
/** The browser's own console line for a request that failed with one of these statuses. */
const failedRequest = (...statuses: number[]) =>
  `^Failed to load resource: the server responded with a status of (${statuses.join('|')})`;

/**
 * The community fixture is on screen and loaded: the new shell with the community's header (its name as the left
 * island's heading, what the fixture's screen renders at phone width, where the left pane shows).
 */
const fixture = (page: Page) =>
  page.locator('[data-shell="lounge"]').getByRole('heading', { name: 'Test Community', level: 2 });

/** The seeded Test Community's id, for the fixture's path. */
async function testCommunityId(p: Participant): Promise<string> {
  const mine = await p.context.request.get(`${API_BASE}/community/mine`, {
    headers: { Authorization: `Bearer ${p.accessToken}` },
  });
  expect(mine.ok(), `GET /community/mine: ${mine.status()}`).toBe(true);
  const communities = (await mine.json()) as Array<{ id: string; name: string } | null>;
  const community = communities.find((x) => x?.name === 'Test Community');
  expect(community, 'the seeded Test Community').toBeDefined();
  return community!.id;
}
/**
 * Samples whether a stage join control ("Join room", "Join muted", "Listen in") is enabled, every 20 ms, from the
 * card's own Join press (armed by a capture-phase click on "Join <room>") until stopped. The cards' own Join is not
 * one of them: the stage's pre-join is what must never flash an enabled Join while a join runs, and nothing before
 * the press can belong to this join (the previous screen's pre-join may still be up).
 */
async function startEnabledJoinSampler(page: Page): Promise<void> {
  await page.evaluate(() => {
    const stageNames = /^(Join room|Join muted|Listen in)$/;
    const samples: boolean[] = [];
    let armed = false;
    const sample = () => {
      if (!armed) return;
      for (const button of document.querySelectorAll<HTMLButtonElement>('button')) {
        if (stageNames.test((button.textContent ?? '').trim()) && !button.disabled) {
          samples.push(true);
          return;
        }
      }
      samples.push(false);
    };
    document.addEventListener(
      'click',
      (e) => {
        if ((e.target as Element).closest('button[aria-label^="Join "]')) armed = true;
      },
      { capture: true },
    );
    const timer = setInterval(sample, 20);
    window.__stopJoinSampler = () => {
      clearInterval(timer);
      sample();
      return samples;
    };
  });
}

/** Stops the sampler and returns every sample (true = an enabled stage Join was on screen). */
async function enabledJoinSamples(page: Page): Promise<boolean[]> {
  return page.evaluate(() => window.__stopJoinSampler?.() ?? []);
}

/** Every LiveKit token request the page makes, from now on. */
function countTokenRequests(page: Page): { requests: string[] } {
  const requests: string[] = [];
  page.on('request', (req) => {
    if (/\/api\/livekit\/(token|dm-token)$/.test(new URL(req.url()).pathname)) requests.push(req.url());
  });
  return { requests };
}

/** The stage of one room, as a whole-hash match. */
const stageUrl = (communityId: string, channelId: string) =>
  new RegExp(`#/community/${communityId}/channel/${channelId}$`);

const callBar = (page: Page) => page.getByTestId('lounge-call-bar');
const classicBar = (page: Page) => page.getByTestId('voice-bar-controls');
const micOn = (p: Participant) =>
  p.page.evaluate(
    () =>
      (window.__lkRoom?.localParticipant as unknown as { isMicrophoneEnabled?: boolean } | undefined)?.isMicrophoneEnabled ??
      null,
  );

/** The real channel route: the Lounge's at every width since V1d. */
const channelRoute = (communityId: string, channelId: string) => `/community/${communityId}/channel/${channelId}`;

/** A channel's id from the community's list (V10 arrives before A has joined anything). */
async function channelIdByName(p: Participant, communityId: string, name: string): Promise<string> {
  const res = await p.context.request.get(`${API_BASE}/channels/community/${communityId}`, {
    headers: { Authorization: `Bearer ${p.accessToken}` },
  });
  expect(res.ok(), `GET /channels/community/${communityId}: ${res.status()}`).toBe(true);
  const channels = (await res.json()) as Array<{ id: string; name: string }>;
  const found = channels.find((channel) => channel.name === name);
  expect(found, `the seeded ${name} channel`).toBeDefined();
  return found!.id;
}

/** The seeded 1:1 between this participant and `username`, from their conversation list. */
async function dmWith(p: Participant, username: string): Promise<string> {
  const res = await p.context.request.get(`${API_BASE}/direct-messages`, {
    headers: { Authorization: `Bearer ${p.accessToken}` },
  });
  expect(res.ok(), `GET /direct-messages: ${res.status()}`).toBe(true);
  const groups = (await res.json()) as Array<{
    id: string;
    isGroup: boolean;
    members: Array<{ user?: { username?: string } }>;
  }>;
  const dm = groups.find((group) => !group.isGroup && group.members.some((member) => member.user?.username === username));
  expect(dm, `the seeded DM with ${username}`).toBeDefined();
  return dm!.id;
}

/** How many people the server lists in a DM's call. */
async function dmPresenceCount(p: Participant, dmGroupId: string): Promise<number> {
  const res = await p.context.request.get(`${API_BASE}/dm-groups/${dmGroupId}/voice-presence`, {
    headers: { Authorization: `Bearer ${p.accessToken}` },
  });
  if (!res.ok()) return -1;
  return ((await res.json()) as { count?: number }).count ?? 0;
}

/** Creates a group DM of `creator` and `others` (already launched participants) and returns its id. */
async function createGroupDm(creator: Participant, others: Participant[], name: string): Promise<string> {
  const userId = async (p: Participant) => {
    const res = await p.context.request.get(`${API_BASE}/users/profile`, {
      headers: { Authorization: `Bearer ${p.accessToken}` },
    });
    expect(res.ok(), `GET /users/profile: ${res.status()}`).toBe(true);
    const profile = (await res.json()) as { id: string };
    return profile.id;
  };
  const created = await creator.context.request.post(`${API_BASE}/direct-messages`, {
    headers: { Authorization: `Bearer ${creator.accessToken}` },
    data: { userIds: await Promise.all(others.map(userId)), isGroup: true, name },
  });
  expect(created.ok(), `POST /direct-messages: ${created.status()}`).toBe(true);
  const group = (await created.json()) as { id: string };
  return group.id;
}

/** The stage's own call controls (mute, deafen, camera, share, Leave). */
const roomControls = (page: Page) => page.getByTestId('lounge-room-controls');

/** The label of the published mic capture track (the device's name). */
const micTrackLabel = (p: Participant) =>
  p.page.evaluate(() => {
    const lp = (window.__lkRoom as unknown as {
      localParticipant?: {
        trackPublications: Map<string, { source?: string; track?: { mediaStreamTrack?: { label?: string } } }>;
      };
    } | null)?.localParticipant;
    if (!lp) return null;
    for (const [, pub] of lp.trackPublications) {
      if (pub.source === 'microphone' && pub.track?.mediaStreamTrack) return pub.track.mediaStreamTrack.label ?? null;
    }
    return null;
  });
/** The call's controls on screen: the room's own on its stage, else the frame's call bar. */
const callControls = (page: Page) =>
  page.locator('[data-testid="lounge-room-controls"], [data-testid="lounge-call-bar"]');

/** Whether `p` publishes its own screen share or camera. */
const publishes = (p: Participant, source: 'screen_share' | 'camera') =>
  p.page.evaluate((wanted) => {
    const lp = (window.__lkRoom as unknown as { localParticipant?: { trackPublications: Map<string, { source?: string }> } } | null)
      ?.localParticipant;
    return lp ? [...lp.trackPublications.values()].some((pub) => pub.source === wanted) : false;
  }, source);

/** The name the Lounge shows for a remote participant (LiveKit's name, else the identity). */
const remoteName = (viewer: Participant, identity: string) =>
  viewer.page.evaluate((id) => {
    const participant = window.__lkRoom?.remoteParticipants.get(id) as { name?: string; identity?: string } | undefined;
    return participant ? participant.name || participant.identity : null;
  }, identity);

/** The volume A's remote audio track for `identity` has, for that source (what A hears). */
const remoteAudioVolume = (viewer: Participant, identity: string, source: 'microphone' | 'screen_share_audio') =>
  viewer.page.evaluate(
    ({ id, src }) => {
      type Publication = {
        source?: string;
        track?: { getVolume?: () => number; attachedElements?: HTMLMediaElement[] };
      };
      const room = window.__lkRoom as unknown as {
        remoteParticipants: Map<string, { audioTrackPublications: Map<string, Publication> }>;
      } | null;
      const participant = room?.remoteParticipants.get(id);
      if (!participant) return null;
      for (const publication of participant.audioTrackPublications.values()) {
        if (publication.source !== src) continue;
        return publication.track?.getVolume?.() ?? publication.track?.attachedElements?.[0]?.volume ?? null;
      }
      return null;
    },
    { id: identity, src: source },
  );

/** Opens a person's menu from their People row (opening the People Sheet first when it is closed). */
async function openMemberMenu(page: Page, name: string) {
  const people = page.getByRole('dialog', { name: 'People' });
  if ((await people.count()) === 0) {
    await page.getByRole('button', { name: /^Show people, \d+$/ }).click();
  }
  await people.getByRole('button', { name: `More options for ${name}` }).click();
  const menu = page.getByRole('dialog', { name: `Options for ${name}` });
  await expect(menu).toBeVisible({ timeout: 20_000 });
  return menu;
}

/** Sets a kit Slider (a native range input) the way a drag does: the native setter, then input/change. */
async function setSlider(scope: Locator, name: string, value: number): Promise<void> {
  await scope.getByRole('slider', { name }).evaluate(
    (element, next) => {
      const input = element as HTMLInputElement;
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
      set?.call(input, String(next));
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.dispatchEvent(new Event('change', { bubbles: true }));
    },
    value,
  );
}

/** A on the Lounge fixture at phone width, in the call it already joined. */
async function toLounge(p: Participant): Promise<void> {
  await p.page.setViewportSize(PHONE);
  await goTo(p.page, `/__lounge/community/${await testCommunityId(p)}?design=lounge`);
  await expect(fixture(p.page)).toBeVisible();
  await expect(callBar(p.page)).toBeVisible();
  await expect(classicBar(p.page)).toHaveCount(0);
}

test.describe('The Lounge call bar, call surface and room cards', () => {
  let a: Participant;
  let b: Participant;
  let c: Participant;
  const consoleErrors: string[] = [];
  /** Errors a step causes on purpose: the app's own logging of a failed join, and the browser's failed-request line. */
  let expectedErrors: RegExp | null = null;

  test.afterEach(async () => {
    await Promise.all([a, b, c].filter(Boolean).map((p) => closeParticipant(p).catch(() => {})));
    a = b = c = undefined as unknown as Participant;
    const unexpected = consoleErrors.filter((text) => !expectedErrors?.test(text));
    expect(unexpected, 'console.error on A').toEqual([]);
    consoleErrors.length = 0;
    expectedErrors = null;
  });

  async function launchA(): Promise<Participant> {
    const p = await launchParticipant(TEST_USER, 'sample-a.wav');
    p.page.on('console', (message) => {
      if (message.type() === 'error') consoleErrors.push(message.text());
    });
    return p;
  }

  test('1: mute and deafen on the Lounge bar stop and resume what B receives; Leave ends the call', async () => {
    test.setTimeout(180_000);
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await waitForAudioFlow(b, a);
    await toLounge(a);
    await expect(callBar(a.page)).toContainText(CH);

    const mute = callBar(a.page).getByRole('button', { name: 'Mute', exact: true });
    await mute.click();
    await expect(mute).toHaveAttribute('aria-pressed', 'true', POLL);
    await expect.poll(() => micOn(a), POLL).toBe(false);
    await expectNoAudioGrowth(b, a);
    await mute.click();
    await expect(mute).toHaveAttribute('aria-pressed', 'false', POLL);
    await waitForAudioFlow(b, a);

    const deafen = callBar(a.page).getByRole('button', { name: 'Deafen', exact: true });
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'true', POLL);
    await expect(callBar(a.page).getByText('Deafened', { exact: true })).toBeVisible();
    // Deafen also mutes (as on the classic bar): B stops receiving A.
    await expect.poll(() => micOn(a), POLL).toBe(false);
    await expectNoAudioGrowth(b, a);
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'false', POLL);
    await expect.poll(() => micOn(a), { ...POLL, message: 'undeafen restores the mic that was on' }).toBe(true);
    await waitForAudioFlow(b, a);

    // Mute while deafened is the classic Mute: it opens the mic and leaves A deafened. Both buttons and the
    // line say so, and Deafen is right there to undeafen.
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'true', POLL);
    await expect.poll(() => micOn(a), POLL).toBe(false);
    await mute.click();
    await expect.poll(() => micOn(a), { ...POLL, message: 'Mute while deafened opens the mic' }).toBe(true);
    await expect(mute).toHaveAttribute('aria-pressed', 'false', POLL);
    await expect(deafen).toHaveAttribute('aria-pressed', 'true');
    await expect(callBar(a.page).getByText('Deafened · your mic is on', { exact: true })).toBeVisible();
    await waitForAudioFlow(b, a);
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'false', POLL);
    await expect(callBar(a.page).getByText('Deafened · your mic is on', { exact: true })).toHaveCount(0);

    await callBar(a.page).getByRole('button', { name: 'Leave call' }).click();
    await expect.poll(() => a.page.evaluate(() => window.__lkRoom?.state ?? 'none'), POLL).not.toBe('connected');
    await expect(callBar(a.page)).toHaveCount(0);
    await expect(fixture(a.page)).toBeVisible();
  });

  test('2: push-to-talk: holding the bar control transmits, letting go stops', async () => {
    test.setTimeout(180_000);
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await a.page.evaluate(() =>
      localStorage.setItem(
        'semaphore_voice_settings',
        JSON.stringify({ inputMode: 'push_to_talk', pushToTalkKey: 'Backquote', pushToTalkKeyDisplay: '`' }),
      ),
    );
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await expect.poll(() => micOn(a), { ...POLL, message: 'PTT starts with the mic off' }).toBe(false);
    await toLounge(a);

    const hold = callBar(a.page).getByRole('button', { name: 'Hold to talk' });
    await expect(callBar(a.page).getByText('Hold the mic to talk', { exact: true })).toBeVisible();
    const box = (await hold.boundingBox())!;
    await a.page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await a.page.mouse.down();
    await expect.poll(() => micOn(a), { ...POLL, message: 'holding transmits' }).toBe(true);
    await waitForAudioFlow(b, a);
    // Slide off while holding: still transmitting (the control holds the pointer).
    await a.page.mouse.move(box.x - 150, box.y - 300, { steps: 6 });
    expect(await micOn(a)).toBe(true);
    await a.page.mouse.up();
    await expect.poll(() => micOn(a), { ...POLL, message: 'letting go stops' }).toBe(false);
    await expectNoAudioGrowth(b, a);
  });

  test("3: a moderator's mute: the bar shows the mic blocked with the reason, and A stays silent", async () => {
    test.setTimeout(180_000);
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    c = await launchParticipant(ADMIN_USER, 'sample-c.wav');
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await joinVoiceChannel(c, CH);
    await waitForAudioFlow(b, a);
    await toLounge(a);

    await moderatorMute(c, a.identity, true, a.channelId);
    const mute = callBar(a.page).getByRole('button', { name: 'Mute', exact: true });
    await expect(mute).toHaveAttribute('aria-disabled', 'true', POLL);
    await expect(callBar(a.page).getByText('Muted by a moderator', { exact: true })).toBeVisible();
    await expect.poll(() => micOn(a), POLL).toBe(false);
    // Still a Tab stop with its name; pressing it says why and opens nothing.
    await mute.focus();
    await expect(mute).toBeFocused();
    await mute.press('Enter');
    // The press says why, through the kit's announcer (its polite live region keeps the text).
    await expect(
      a.page.locator('[data-kit-live-slot] [aria-live="polite"]', { hasText: 'Muted by a moderator' }),
    ).toHaveCount(1, POLL);
    // Playwright counts aria-disabled as not enabled; the user can still tap it.
    await mute.click({ force: true });
    expect(await micOn(a)).toBe(false);
    await setMicEnabled(a, true).catch(() => {});
    await expectNoAudioGrowth(b, a);

    await moderatorMute(c, a.identity, false, a.channelId);
    await expect(mute).not.toHaveAttribute('aria-disabled', 'true', POLL);
  });

  test('4: a peer shares a screen: offered, Watch decodes it, Stop watching unsubscribes, the share ending takes its tile, Open call view goes to the stage', async () => {
    test.setTimeout(180_000);
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(a, CH);
    await joinVoiceChannel(b, CH);
    await toLounge(a);

    const started = await startScreenShare(b);
    // Locally a missing headless capture skips; in CI it must not hide the surface's coverage.
    if (process.env.CI) expect(started, 'headless screen capture in CI').toBe(true);
    test.skip(!started, 'Headless screen capture is unavailable in this env.');

    const surface = a.page.getByTestId('lounge-call-surface');
    const watch = surface.getByRole('button', { name: /^Watch .+'s screen$/ });
    await expect(watch).toBeVisible(POLL);
    // Offered, not received: nothing is watched by itself.
    expect((await getSubscriptionState(a, b.identity))?.screenShare.subscribed).toBe(false);

    await watch.click();
    const video = surface.locator('video');
    await expect
      .poll(() => video.evaluate((el: HTMLVideoElement) => el.videoWidth).catch(() => 0), {
        timeout: 25_000,
        message: 'the shared screen decodes in the call surface',
      })
      .toBeGreaterThan(0);

    await surface.getByRole('button', { name: 'Stop watching' }).click();
    await expect
      .poll(async () => (await getSubscriptionState(a, b.identity))?.screenShare.subscribed, {
        ...POLL,
        message: 'Stop watching unsubscribes the share',
      })
      .toBe(false);
    await expect(video).toHaveCount(0);
    // Still published: offered again.
    await expect(watch).toBeVisible();

    // Watched again, then B stops sharing: the tile and the surface go, and nothing of the share (picture or
    // its audio) is left subscribed on A.
    await watch.click();
    await expect
      .poll(() => video.evaluate((el: HTMLVideoElement) => el.videoWidth).catch(() => 0), { timeout: 25_000 })
      .toBeGreaterThan(0);
    await stopScreenShare(b);
    await expect(video).toHaveCount(0, POLL);
    await expect(surface).toHaveCount(0, POLL);
    await expect
      .poll(async () => (await getSubscriptionState(a, b.identity))?.screenShare.subscribed ?? false, {
        ...POLL,
        message: 'nothing of the ended share stays subscribed',
      })
      .toBe(false);
    await expect.poll(async () => (await countScreenShareAudio(a)).subscribed, POLL).toBe(0);
    await expect(callBar(a.page)).toBeVisible();

    // The room's name on the bar is the Open call view control: the real route's stage (V1d), not a classic view.
    await callBar(a.page).getByRole('button', { name: /^Open call view, / }).click();
    await expect(a.page).toHaveURL(new RegExp(`#/community/[^/]+/channel/${a.channelId}`));
    await expect(fixture(a.page)).toHaveCount(0);
    await expect(a.page.locator('[data-shell="lounge"]')).toBeAttached();
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(a.page)).toHaveCount(0);
    await expect.poll(() => a.page.evaluate(() => window.__lkRoom?.state ?? 'none')).toBe('connected');
  });

  // Not "the room you are in is deleted": deleting a voice channel leaves its LiveKit call running (the
  // backend never deletes the room), so there is nothing for the bar to show yet. Issue #812.
  test('5: a failed join from a room card shows the notice in the call slot; Retry to a room deleted meanwhile says it is gone', async () => {
    test.setTimeout(180_000);
    a = await launchA();
    c = await launchParticipant(ADMIN_USER, 'sample-c.wav');
    const communityId = await testCommunityId(c);
    const name = `lounge-temp-${Date.now()}`;
    const channel = await createTestChannel(c.context.request, communityId, { name, type: 'VOICE' }, c.accessToken);
    const deleteChannel = () =>
      c.context.request.delete(`${API_BASE}/channels/${channel.id}`, { headers: { Authorization: `Bearer ${c.accessToken}` } });

    // The join path logs each failed join (voiceActions), and the browser each failed request: the two failures
    // this step causes (the 503, then the server refusing a room that is gone) are expected.
    expectedErrors = new RegExp(
      `Failed to join voice channel: \\{(statusCode: 503, message: Unavailable|message: Channel not found)|${failedRequest(503, 403, 404)}`,
    );
    try {
      // The temporary room's card: the fixture is opened after the room exists.
      await a.page.setViewportSize(PHONE);
      await openFixture(a.page, communityId, { communityName: 'Test Community' });
      const join = a.page.locator('[data-shell="lounge"]').getByRole('button', { name: `Join ${name}`, exact: true });
      await expect(join).toBeVisible({ timeout: 20_000 });

      // The first join fails on the server (a 503 from the token endpoint): a failure Retry can help.
      const token = '**/api/livekit/token';
      await a.page.route(token, (route) =>
        route.fulfill({ status: 503, contentType: 'application/json', body: JSON.stringify({ statusCode: 503, message: 'Unavailable' }) }),
      );
      await join.click();
      const notice = a.page.getByTestId('lounge-voice-notice');
      await expect(notice).toBeVisible(POLL);
      await expect(notice).toContainText('Voice server error');
      await expect(a.page.getByTestId('voice-notice')).toHaveCount(0);
      await expect(callBar(a.page)).toHaveCount(0);

      // The room is deleted meanwhile; Retry joins it for real and the server says it is gone.
      const res = await deleteChannel();
      expect(res.ok(), `DELETE channel: ${res.status()}`).toBe(true);
      await a.page.unroute(token);
      await notice.getByRole('button', { name: 'Retry' }).click();
      await expect(notice).not.toContainText('Voice server error', { timeout: 20_000 });
      await expect(notice).toBeVisible();
      expect(await a.page.evaluate(() => window.__lkRoom?.state ?? 'none')).not.toBe('connected');
      // Nothing to retry for a room that is gone (as the classic notice).
      await expect(notice.getByRole('button', { name: 'Retry' })).toHaveCount(0);
      await expect(callBar(a.page)).toHaveCount(0);
      await notice.getByRole('button', { name: 'Dismiss' }).click();
      await expect(notice).toHaveCount(0);
    } finally {
      await deleteChannel().catch(() => {});
    }
  });
  // ---- The room cards of the left island ------------------------------------------------------------------

  const shell = (page: Page) => page.locator('[data-shell="lounge"]');
  /** The room's row once this device is in its call: it says "<room>, open the room" (it no longer joins). */
  const youAreHereRow = (page: Page, room: string) => shell(page).getByRole('button', { name: `${room}, open the room`, exact: true });
  const joinButton = (page: Page, room: string) => shell(page).getByRole('button', { name: `Join ${room}`, exact: true });
  const state = (p: Participant) => p.page.evaluate(() => window.__lkRoom?.state ?? 'none');

  /** Whether `viewer` (a classic participant) is told that `who` is in the room: the server's voice presence. */
  const roomLists = async (viewer: Participant, who: Participant): Promise<boolean> => {
    const res = await viewer.context.request.get(`${API_BASE}/channels/${who.channelId}/voice-presence`, {
      headers: { Authorization: `Bearer ${viewer.accessToken}` },
    });
    if (!res.ok()) throw new Error(`voice-presence: ${res.status()} ${await res.text()}`);
    const body = (await res.json()) as { users: Array<{ id: string }> };
    return body.users.some((user) => user.id === who.identity);
  };

  async function communityIdByName(p: Participant, name: string): Promise<string> {
    const mine = await p.context.request.get(`${API_BASE}/community/mine`, { headers: { Authorization: `Bearer ${p.accessToken}` } });
    expect(mine.ok(), `GET /community/mine: ${mine.status()}`).toBe(true);
    const found = ((await mine.json()) as Array<{ id: string; name: string } | null>).find((x) => x?.name === name);
    expect(found, `the seeded ${name}`).toBeDefined();
    return found!.id;
  }

  /**
   * A on the real community home at `viewport`, in no call; B (classic) is in `room` already. At compact and wide the
   * home's centre redirects to a text channel, so the URL is not asserted: the left island's room cards are what the
   * tests press.
   */
  async function aOnRealHomeWithBInRoom(room: string, viewport = PHONE): Promise<string> {
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(b, room);
    await a.page.setViewportSize(viewport);
    const id = await testCommunityId(a);
    await openFixture(a.page, id, { communityName: 'Test Community', where: 'real' });
    return id;
  }

  /** A on Test Community (the fixture, or the real home) at `viewport`, in no call; B (classic) is in `room` already. */
  async function aOnFixtureWithBInRoom(room: string, viewport = PHONE, where: LoungeWhere = 'fixture'): Promise<string> {
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(b, room);
    await a.page.setViewportSize(viewport);
    const id = await testCommunityId(a);
    await openFixture(a.page, id, { communityName: 'Test Community', where });
    await expect(a.page).toHaveURL(loungeUrl(where, id), { timeout: 20_000 });
    return id;
  }

  for (const where of LOUNGE_WHERES) {
    test(`V1: joining from a card opens the room's stage, and the server lists A (${where})`, async () => {
      test.setTimeout(180_000);
      const id = await aOnFixtureWithBInRoom(CH, PHONE, where);
      await expect(youAreHereRow(a.page, CH)).toHaveCount(0);

      await joinFromRoomCard(a, CH);
      await expect(a.page).toHaveURL(stageUrl(id, a.channelId), { timeout: 20_000 });
      expect(await state(a)).toBe('connected');
      // The stage is the room's own: its controls, and the frame's call bar left out.
      await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
      await expect(a.page.getByTestId('lounge-room-stage')).toBeVisible();
      await expect(callBar(a.page)).toHaveCount(0);
      await expect.poll(() => roomLists(b, a), { timeout: 20_000, message: "the server's voice presence lists A" }).toBe(true);
      await waitForAudioFlow(b, a);
      await waitForAudioFlow(a, b);
    });
  }

  test("V3: in the room, its row only opens the stage (no Leave on it); the stage's Leave ends the call", async () => {
    test.setTimeout(180_000);
    // At 1440 the left island stays beside the stage, so the room's row is still there after the join.
    await aOnFixtureWithBInRoom(CH, { width: 1440, height: 900 });

    await joinFromRoomCard(a, CH);
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(youAreHereRow(a.page, CH)).toHaveCount(1, POLL);
    await expect(shell(a.page).getByRole('button', { name: `Leave ${CH}`, exact: true })).toHaveCount(0);
    // A press on the row of the room you are in keeps the call.
    await youAreHereRow(a.page, CH).click();
    expect(await state(a)).toBe('connected');
    await expect(roomControls(a.page)).toBeVisible();

    await roomControls(a.page).getByRole('button', { name: 'Leave call' }).click();
    await expect.poll(() => state(a), POLL).not.toBe('connected');
    await expect(youAreHereRow(a.page, CH)).toHaveCount(0, POLL);
    await expect(joinButton(a.page, CH)).toBeVisible(POLL);
    await expect(roomControls(a.page)).toHaveCount(0, POLL);
  });

  test('V25: a card\'s Join opens the stage with one token request and never an enabled Join (a text chat at 1440, the phone list at 390)', async () => {
    test.setTimeout(240_000);
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(b, CH);
    const id = await testCommunityId(a);
    const roomId = await channelIdByName(a, id, CH);
    const tokens = countTokenRequests(a.page);

    const joinFromCard = async (step: string) => {
      // The previous screen (the last leg's pre-join) is gone before the card is on screen.
      await expect(a.page.getByTestId('lounge-room-prejoin'), step).toHaveCount(0);
      await startEnabledJoinSampler(a.page);
      await joinButton(a.page, CH).click();
      await expect(a.page, step).toHaveURL(stageUrl(id, roomId), { timeout: 20_000 });
      await expect(roomControls(a.page), step).toBeVisible({ timeout: 20_000 });
      // The call's own controls mean the join is over: sampling stops there, not at LiveKit's connected.
      await expect(
        roomControls(a.page).getByRole('button', { name: 'Leave call' }),
        step,
      ).toBeVisible({ timeout: 20_000 });
      const samples = await enabledJoinSamples(a.page);
      // Sampling ran across the whole join, and no sample saw an enabled stage Join.
      expect(samples.length, step).toBeGreaterThan(1);
      expect(samples.filter(Boolean), `${step}: an enabled stage Join shown during the join`).toEqual([]);
      await expect.poll(() => state(a), { ...POLL, message: `${step}: the join connects` }).toBe('connected');
    };

    // At 1440, from a text channel's chat.
    await a.page.setViewportSize({ width: 1440, height: 900 });
    await openFixture(a.page, id, { communityName: 'Test Community', where: 'real' });
    await shell(a.page).getByRole('navigation', { name: 'Community', exact: true }).getByRole('link').first().click();
    await expect(a.page.getByRole('textbox', { name: /^Message #/ })).toBeVisible({ timeout: 20_000 });
    await joinFromCard('from the chat at 1440');
    expect(tokens.requests, 'one token request for the join from the chat').toHaveLength(1);

    // Out of the call and back to the phone's community list (at 390 the left island is the community home).
    await roomControls(a.page).getByRole('button', { name: 'Leave call' }).click();
    await expect.poll(() => state(a), POLL).not.toBe('connected');
    await a.page.setViewportSize(PHONE);
    await goTo(a.page, `/community/${id}`);
    await expect(joinButton(a.page, CH)).toBeVisible({ timeout: 20_000 });
    // The phone community home is on screen (its heading is the left island's), not the stage that was up before.
    await expect(
      shell(a.page).getByRole('heading', { name: 'Test Community', level: 2, exact: true }),
    ).toBeVisible({ timeout: 20_000 });
    await joinFromCard('from the phone community list');
    expect(tokens.requests, 'one token request for the join from the phone list').toHaveLength(2);
  });

  test("V26: a failed join from a card shows the notice once on the stage's pre-join, and Retry joins", async () => {
    test.setTimeout(180_000);
    const id = await aOnFixtureWithBInRoom(CH);
    const roomId = await channelIdByName(a, id, CH);
    // The app logs each failed join (voiceActions): the one this step causes is expected.
    expectedErrors = new RegExp(`Failed to join voice channel: \\{statusCode: 503, message: Unavailable|${failedRequest(503)}`);

    const token = '**/api/livekit/token';
    await a.page.route(token, (route) =>
      route.fulfill({ status: 503, contentType: 'application/json', body: JSON.stringify({ statusCode: 503, message: 'Unavailable' }) }),
    );
    await joinButton(a.page, CH).click();

    // The card's Join went to the stage at once; the failure leaves it on the room's pre-join.
    await expect(a.page).toHaveURL(stageUrl(id, roomId), { timeout: 20_000 });
    await expect(a.page.getByTestId('lounge-room-prejoin')).toBeVisible({ timeout: 20_000 });
    await expect(a.page.getByTestId('lounge-room-stage')).toHaveCount(0);
    const notice = a.page.getByTestId('lounge-voice-notice');
    await expect(notice).toHaveCount(1, { timeout: 20_000 });
    await expect(notice).toContainText('Voice server error');
    // Said once, in the call slot: no toast, no classic notice.
    await expect(a.page.getByTestId('voice-notice')).toHaveCount(0);
    await expect(a.page.locator('[data-kit-toast-region]').getByText(/voice|join/i)).toHaveCount(0);
    expect(await state(a)).not.toBe('connected');
    // The stage's own Join is usable again, and it is the only join on screen.
    await expect(a.page.getByRole('button', { name: 'Join room' })).toBeEnabled(POLL);
    await expect(notice).toHaveCount(1);

    await a.page.unroute(token);
    await notice.getByRole('button', { name: 'Retry' }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'Retry joins' }).toBe('connected');
    await expect(a.page.getByTestId('lounge-room-stage')).toBeVisible({ timeout: 20_000 });
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(a.page.getByTestId('lounge-voice-notice')).toHaveCount(0, POLL);
    await expect(callBar(a.page)).toHaveCount(0);
    // Nothing of the failure surfaced elsewhere meanwhile.
    await expect(a.page.getByTestId('voice-notice')).toHaveCount(0);
    await expect(a.page.locator('[data-kit-toast-region]').getByText(/voice|join/i)).toHaveCount(0);
  });

  for (const where of LOUNGE_WHERES) {
    test(`V6: the call survives moving between communities in the Lounge (${where})`, async () => {
      test.setTimeout(240_000);
      a = await launchA();
      b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
      await joinVoiceChannel(b, ROOM2);
      await a.page.setViewportSize(PHONE);
      // A probe on this page only: counts getUserMedia from here on (the page is not reloaded below).
      await a.page.evaluate(countGetUserMedia);
      const testId = await testCommunityId(a);
      const secondId = await communityIdByName(a, 'Second Community');
      await openFixture(a.page, testId, { communityName: 'Test Community', where });
      await joinFromRoomCard(a, ROOM2);
      await waitForAudioFlow(a, b);
      await waitForAudioFlow(b, a);

      // The card's join opened the room's stage; back to the community's home for the moves (a phone stage has no
      // dock and no island). On the fixture that home keeps the dock on the fixture's own links.
      await goTo(a.page, loungePath(where, testId));
      await expect(
        shell(a.page).getByRole('heading', { name: 'Test Community', level: 2, exact: true }),
      ).toBeVisible({ timeout: 20_000 });
      await expect(callBar(a.page)).toBeVisible();

      // Both published their soundboard tracks (A from the card, B from the classic page): tag both sides.
      const before = await tagCall(a, b);
      const onB = await tagCall(b, a);
      expect(before.gum).toBeGreaterThan(0);
      await a.page.evaluate(() => {
        (document.querySelector('nav[aria-label="Communities"]') as unknown as Record<string, unknown>).__keptDock = true;
      });

      const dock = a.page.getByRole('navigation', { name: 'Communities', exact: true });
      const dockLink = (name: string) => dock.getByRole('link', { name: new RegExp(`^${name}`) });
      const moves: Array<{ via: 'dock' | 'sheet'; name: string; id: string }> = [
        { via: 'dock', name: 'Second Community', id: secondId },
        { via: 'sheet', name: 'Test Community', id: testId },
        { via: 'dock', name: 'Second Community', id: secondId },
        { via: 'sheet', name: 'Test Community', id: testId },
        { via: 'dock', name: 'Second Community', id: secondId },
      ];
      for (const [i, move] of moves.entries()) {
        const step = `move ${i + 1}: ${move.via} to ${move.name}`;
        if (move.via === 'dock') {
          await dockLink(move.name).click();
        } else {
          await dock.getByRole('button', { name: 'All communities', exact: true }).click();
          await a.page
            .getByRole('dialog', { name: 'All communities', exact: true })
            .getByRole('link', { name: new RegExp(`^${move.name}`) })
            .click();
        }
        await expect(a.page, step).toHaveURL(loungeUrl(where, move.id), { timeout: 20_000 });
        await expect(
          shell(a.page).getByRole('heading', { name: move.name, level: 2, exact: true }),
          step,
        ).toBeVisible({ timeout: 20_000 });
        await expect(callBar(a.page), step).toBeVisible();
        await expectCallUntouched(a, before, step);
        await expectCallUntouched(b, onB, `${step} (on B)`);
        await waitForAudioFlow(b, a);
        expect(
          await a.page.evaluate(() => !!(document.querySelector('nav[aria-label="Communities"]') as unknown as Record<string, unknown>)?.__keptDock),
          `${step}: the dock was not remounted`,
        ).toBe(true);
      }

      // One channel tap into the Lounge chat and Back: the screen change publishes nothing late, so B keeps its elements.
      const firstChannel = shell(a.page).getByRole('navigation', { name: 'Community', exact: true }).getByRole('link').first();
      await firstChannel.click();
      await expect(a.page.getByRole('textbox', { name: /^Message #/ })).toBeVisible({ timeout: 20_000 });
      await a.page.goBack();
      await expect(shell(a.page).getByRole('heading', { name: 'Second Community', level: 2, exact: true })).toBeVisible({ timeout: 20_000 });
      await expect(callBar(a.page)).toBeVisible();
      await expectCallUntouched(a, before, 'after a channel tap and Back');
      await waitForAudioFlow(b, a);
      await expectCallUntouched(b, onB, 'after a channel tap and Back (on B)');
    });
  }

  test('V9: in a call, crossing widths in the Lounge chat keeps the call (390 → 820 → 1440 → 1000 → 500 → 1440 → 390)', async () => {
    test.setTimeout(240_000);
    const id = await aOnFixtureWithBInRoom(CH, PHONE, 'real');
    // A probe on this page only: counts getUserMedia from here on (the page is not reloaded below).
    await a.page.evaluate(countGetUserMedia);
    await joinFromRoomCard(a, CH);
    await expect(a.page).toHaveURL(stageUrl(id, a.channelId), { timeout: 20_000 });
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    const before = await tagCall(a, b);
    const onB = await tagCall(b, a);
    expect(before.gum).toBeGreaterThan(0);

    // The stage at a phone has no left island: back to the community's home, then into a text channel's chat.
    await goTo(a.page, `/community/${id}`);
    await expect(
      shell(a.page).getByRole('heading', { name: 'Test Community', level: 2, exact: true }),
    ).toBeVisible({ timeout: 20_000 });

    // Into a text channel's chat on the real route: since C3 it is the new shell's at every width, so no resize below
    // swaps shells, and the call bar stays in the frame's call slot.
    await shell(a.page).getByRole('navigation', { name: 'Community', exact: true }).getByRole('link').first().click();
    await expect(a.page.getByRole('textbox', { name: /^Message #/ })).toBeVisible({ timeout: 20_000 });
    const chatUrl = a.page.url();
    expect(chatUrl).toMatch(/#\/community\/[^/]+\/channel\/[^/?]+$/);

    for (const width of [820, 1440, 1000, 500, 1440, 390]) {
      const step = `the chat at ${width}px`;
      await a.page.setViewportSize({ width, height: 900 });
      await expect(shell(a.page), step).toBeAttached();
      await expect(a.page.getByRole('textbox', { name: /^Message #/ }), step).toBeVisible({ timeout: 20_000 });
      await expect(callBar(a.page), step).toBeVisible();
      await expect(classicBar(a.page), step).toHaveCount(0);
      expect(a.page.url(), step).toBe(chatUrl);
      await expectCallUntouched(a, before, step);
      await waitForAudioFlow(b, a);
      await waitForAudioFlow(a, b);
      await expectCallUntouched(b, onB, `${step} (on B)`);
    }
    // After the last width settles, the call is still the one tagged before the first resize.
    await expectCallUntouched(a, before, 'after every width');
  });

  test('V8: a card joiner publishes the soundboard track once; opening the classic shell adds no <audio> element on B', async () => {
    test.setTimeout(180_000);
    await aOnFixtureWithBInRoom(CH);
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);

    // B renders exactly one element for A's mic and one for A's soundboard track (waitForRemoteAudioElements, in
    // tagCall): before the warm-up moved above the shells, a card joiner never published the soundboard track.
    const onB = await tagCall(b, a);
    const soundboardTracks = (p: Participant) =>
      p.page.evaluate(() => {
        const lp = (window.__lkRoom as unknown as {
          localParticipant: { trackPublications: Map<string, { trackName?: string }> };
        } | null)?.localParticipant;
        return lp ? [...lp.trackPublications.values()].filter((pub) => pub.trackName === 'soundboard').length : -1;
      });
    expect(await soundboardTracks(a), "A's soundboard publications").toBe(1);

    // A opens a classic page (with the classic voice bar) and stays there while audio flows. Not a channel tap: on
    // the fixture (since 10c-1) and on the real route at phone width (since 10c-2b) a text channel opens the Lounge
    // chat, which keeps the Lounge call bar; /direct-messages is the Lounge inbox since I1a, /friends its Friends page
    // since I3.
    await goTo(a.page, '/profile/edit');
    await expect(fixture(a.page)).toHaveCount(0, { timeout: 20_000 });
    await expect(classicBar(a.page)).toBeVisible({ timeout: 20_000 });
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);
    expect(await soundboardTracks(a), "A's soundboard publications in the classic shell").toBe(1);
    await expectCallUntouched(b, onB, 'A in the classic chat (on B)');

    // And back to the Lounge: the stage of the room (the card's join opened it), with its own controls.
    await a.page.goBack();
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(a.page)).toHaveCount(0);
    await waitForAudioFlow(b, a);
    expect(await soundboardTracks(a), "A's soundboard publications back in the Lounge").toBe(1);
    await expectCallUntouched(b, onB, 'A back in the Lounge (on B)');
  });

  test('V7: signing out mid-call from the account menu leaves the call', async () => {
    test.setTimeout(180_000);
    await aOnFixtureWithBInRoom(CH, { width: 820, height: 900 });
    // Signing out ends the session on purpose: requests still in flight or made on the login page get the server's
    // 401, which the browser logs (the browser's line only; the app logs nothing).
    expectedErrors = new RegExp(failedRequest(401));
    await joinFromRoomCard(a, CH);
    await expect.poll(() => roomLists(b, a), { timeout: 20_000, message: 'B lists A before the sign-out' }).toBe(true);
    await waitForAudioFlow(b, a);

    await a.page.getByRole('button', { name: 'Account menu', exact: true }).click();
    await a.page.getByRole('menuitem', { name: 'Sign out…' }).click();
    const question = a.page.getByRole('dialog', { name: 'Sign out?' });
    await expect(question).toBeVisible();
    await question.getByRole('button', { name: 'Sign out', exact: true }).click();

    await expect(a.page).toHaveURL(/#\/login/, { timeout: 20_000 });
    // Deterministic: the saved connection a page load would rejoin from is gone at once.
    expect(await a.page.evaluate(() => localStorage.getItem('semaphore_voice_connection')), 'no saved voice connection').toBeNull();
    await expect.poll(() => state(a), { timeout: 20_000, message: 'A left the call' }).not.toBe('connected');
    await expect.poll(() => roomLists(b, a), { timeout: 20_000, message: "B's list drops A" }).toBe(false);

    // Signing back in does not rejoin: nothing of the call was saved. A rejoin would start once the profile and
    // the LiveKit connection info are loaded (useVoiceRecovery), and would ask for a token: wait for those, then
    // for the page to settle, and check no token was asked for.
    const tokenRequests: string[] = [];
    a.page.on('request', (req) => {
      if (/\/api\/livekit\/(token|dm-token)$/.test(new URL(req.url()).pathname)) tokenRequests.push(req.url());
    });
    await loginViaApi(a.context.request, TEST_USER);
    const connectionInfo = a.page.waitForResponse((res) => new URL(res.url()).pathname === '/api/livekit/connection-info', {
      timeout: 20_000,
    });
    const profile = a.page.waitForResponse((res) => new URL(res.url()).pathname === '/api/users/profile', { timeout: 20_000 });
    await a.page.goto('/');
    await Promise.all([connectionInfo, profile]);
    // Signed in again, on the old shell's home (820 px is its mobile layout). Nothing of the previous session's
    // community is remembered, so the sidebar offers none.
    await expect(a.page.getByRole('button', { name: /^choose a community$/i })).toBeVisible({ timeout: 20_000 });
    // Settled: the network goes idle within seconds when no call starts. A started call keeps it busy, so the wait
    // is bounded and the token check below names the failure.
    await a.page.waitForLoadState('networkidle', { timeout: 15_000 }).catch(() => {});
    await expect(a.page).not.toHaveURL(/#\/login/);
    expect(tokenRequests, 'no join was started after signing back in').toEqual([]);
    expect(await state(a)).not.toBe('connected');
    expect(await roomLists(b, a)).toBe(false);
  });

  // ---- V1d: the room on the real channel route ---------------------------------------------------------

  test('V10: a cold arrival on the real route at 1440 px is the stage pre-join; Join room is the only join', async () => {
    test.setTimeout(240_000);
    a = await launchA();
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(b, CH);
    const communityId = await testCommunityId(a);
    const channelId = await channelIdByName(a, communityId, CH);
    await a.page.setViewportSize({ width: 1440, height: 900 });
    const tokens: string[] = [];
    a.page.on('request', (req) => {
      if (/\/api\/livekit\/(token|dm-token)$/.test(new URL(req.url()).pathname)) tokens.push(req.url());
    });

    await a.page.goto(`/#${channelRoute(communityId, channelId)}?design=lounge`);
    await expect(a.page.locator('[data-shell="lounge"]')).toBeAttached({ timeout: 20_000 });
    // Counts getUserMedia from here on: nothing before the press has asked for the microphone.
    await a.page.evaluate(countGetUserMedia);
    await expect(a.page).toHaveURL(new RegExp(`#${channelRoute(communityId, channelId).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`));
    // The stage's pre-join: the room's name, B listed, and a Join button. Nothing joins by itself.
    await expect(a.page.getByTestId('lounge-room-prejoin')).toBeVisible({ timeout: 20_000 });
    await expect(a.page.getByRole('heading', { name: CH, level: 1 })).toBeVisible();
    await expect(a.page.getByText('1 here', { exact: true })).toBeVisible({ timeout: 20_000 });
    expect(await state(a), 'nothing joined on arrival').not.toBe('connected');
    expect(tokens, 'no token before the press').toEqual([]);
    expect(await a.page.evaluate(() => window.__gumCount), 'no microphone before the press').toBe(0);

    await a.page.getByRole('button', { name: 'Join room', exact: true }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'Join room joins' }).toBe('connected');
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    a.channelId = await a.page.evaluate(() => window.__lkRoom?.name ?? '');
    expect(a.channelId).toBe(channelId);

    // The in-call stage: its own controls, never the frame's call bar.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(a.page)).toHaveCount(0);
    await expect.poll(() => roomLists(b, a), { timeout: 20_000, message: 'the server lists A' }).toBe(true);
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);
    expect(tokens, 'one token request for the stage join').toHaveLength(1);
    // One join: the stage asks for the microphone (the default-device switch reacquires it, as a classic join does),
    // and the one token proves no second join ran.
    expect(await a.page.evaluate(() => window.__gumCount), 'the stage join acquired the microphone').toBeGreaterThan(0);
  });

  test('V11: arriving on the room you are already in never joins again', async () => {
    test.setTimeout(240_000);
    const communityId = await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await a.page.evaluate(countGetUserMedia);
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    const before = await tagCall(a, b);
    const onB = await tagCall(b, a);
    const tokens: string[] = [];
    a.page.on('request', (req) => {
      if (/\/api\/livekit\/(token|dm-token)$/.test(new URL(req.url()).pathname)) tokens.push(req.url());
    });

    // The card's join already opened the stage. Leave it, and come back through the room's row: arriving on the room
    // you are in is the stage, with no new token.
    await goTo(a.page, `/community/${communityId}`);
    // The community home replaces itself with a text channel. Click only after that, or it replaces the room instead.
    await expect(a.page).toHaveURL(new RegExp(`/community/${communityId}/channel/`), { timeout: 20_000 });
    await expect(youAreHereRow(a.page, CH)).toBeVisible({ timeout: 20_000 });
    await youAreHereRow(a.page, CH).click();
    await expect(a.page).toHaveURL(new RegExp(`#${channelRoute(communityId, a.channelId).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`));
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(a.page)).toHaveCount(0);
    await expectCallUntouched(a, before, 'the stage of the call you are in');
    await expectCallUntouched(b, onB, 'the stage of the call you are in (on B)');
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);
    expect(tokens, 'the room you are in asks for no token').toEqual([]);
  });

  test('V12: the walk — stage, chat, stage, settings, Back, then the stage at 820, 390 and 1440 px', async () => {
    test.setTimeout(360_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await a.page.evaluate(countGetUserMedia);
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    const before = await tagCall(a, b);
    const onB = await tagCall(b, a);
    const step = async (name: string) => {
      await expect(callControls(a.page), name).toHaveCount(1, { timeout: 20_000 });
      await expectCallUntouched(a, before, name);
      await expectCallUntouched(b, onB, `${name} (on B)`);
      await waitForAudioFlow(b, a);
      await waitForAudioFlow(a, b);
    };

    await step('the stage at 1440');
    // A text channel's chat, in the same frame.
    await shell(a.page).getByRole('navigation', { name: 'Community', exact: true }).getByRole('link').first().click();
    await expect(a.page.getByRole('textbox', { name: /^Message #/ })).toBeVisible({ timeout: 20_000 });
    await step('the chat at 1440');
    // Open call view: back on the stage, still the same call.
    await callBar(a.page).getByRole('button', { name: /^Open call view, / }).click();
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await step('the stage again');
    // Settings, and Back to where they were opened from (the stage).
    await a.page.getByRole('button', { name: 'Account menu', exact: true }).click();
    await a.page.getByRole('menuitem', { name: 'Settings' }).click();
    await expect(a.page).toHaveURL(/#\/settings$/, { timeout: 20_000 });
    await step('settings');
    await shell(a.page).getByRole('button', { name: 'Back', exact: true }).click();
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(a.page).toHaveURL(/\/channel\//);
    await step('Back to the stage');
    for (const width of [820, 390, 1440]) {
      await a.page.setViewportSize({ width, height: 900 });
      await expect(roomControls(a.page), `the stage at ${width}px`).toBeVisible({ timeout: 20_000 });
      await step(`the stage at ${width}px`);
    }
  });

  test("V13: a share continues across the stage's chat and the stage, and A's own share keeps decoding on B", async () => {
    test.setTimeout(360_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await a.page.evaluate(countGetUserMedia);
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    const before = await tagCall(a, b);
    const onB = await tagCall(b, a);
    const videoWidth = (locator: ReturnType<Page['locator']>) =>
      locator.evaluate((el: HTMLVideoElement) => el.videoWidth).catch(() => 0);
    const subscribedTo = async (viewer: Participant, sharer: Participant) =>
      (await getSubscriptionState(viewer, sharer.identity))?.screenShare.subscribed ?? false;

    // B shares; A watches it on the stage.
    const started = await startScreenShare(b);
    // Locally a missing headless capture must not hide the rest: the one assertion is soft, and nothing runs on.
    expect.soft(started, 'headless screen capture started B\'s share').toBe(true);
    if (!started) return;
    const watch = a.page.getByRole('button', { name: /^Watch .+'s screen$/ }).filter({ visible: true }).first();
    await expect(watch).toBeVisible({ timeout: 20_000 });
    await watch.click();
    const stageVideo = a.page.locator('[data-testid="lounge-room-stage"] video');
    await expect.poll(() => videoWidth(stageVideo), { timeout: 25_000, message: 'the stage decodes B\'s share' }).toBeGreaterThan(0);
    expect(await subscribedTo(a, b), 'A watches B\'s share').toBe(true);

    // A goes to the chat: the call surface shows the watched share, still subscribed and decoding.
    await shell(a.page).getByRole('navigation', { name: 'Community', exact: true }).getByRole('link').first().click();
    await expect(a.page.getByRole('textbox', { name: /^Message #/ })).toBeVisible({ timeout: 20_000 });
    const surfaceVideo = a.page.getByTestId('lounge-call-surface').locator('video');
    await expect.poll(() => videoWidth(surfaceVideo), { timeout: 25_000, message: 'the call surface decodes B\'s share' }).toBeGreaterThan(0);
    expect(await subscribedTo(a, b), 'the subscription survives the chat').toBe(true);
    await expectCallUntouched(a, before, 'the chat with the share');
    await expectCallUntouched(b, onB, 'the chat with the share (on B)');

    // Across widths and back to the stage: still watched and decoding.
    for (const width of [820, 390]) {
      await a.page.setViewportSize({ width, height: 900 });
      await expect(a.page.getByTestId('lounge-call-surface'), `the chat at ${width}px`).toBeVisible({ timeout: 20_000 });
      expect(await subscribedTo(a, b), `the subscription at ${width}px`).toBe(true);
    }
    await callBar(a.page).getByRole('button', { name: /^Open call view, / }).click();
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect.poll(() => videoWidth(stageVideo), { timeout: 25_000, message: 'the stage decodes it again' }).toBeGreaterThan(0);
    expect(await subscribedTo(a, b), 'still watched back on the stage').toBe(true);
    await expectCallUntouched(a, before, 'the stage with the share');
    await expectCallUntouched(b, onB, 'the stage with the share (on B)');

    // Back at a width with the community's list, A starts its own share on the stage through its control.
    await a.page.setViewportSize({ width: 1440, height: 900 });
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    // This stack runs no replay recorder, so A's share can't start (503) or stop (404) a replay.
    expectedErrors = new RegExp(
      `\\[ReplayBuffer\\] Failed to start replay buffer: .*the replay recorder isn't running|\\[ReplayBuffer\\] Failed to stop replay buffer: .*No active replay found|${failedRequest(503)}|${failedRequest(404)}`,
    );
    await roomControls(a.page).getByRole('button', { name: 'Share your screen' }).click();
    let sharing = true;
    try {
      await expect.poll(() => publishes(a, 'screen_share'), { timeout: 20_000 }).toBe(true);
    } catch {
      sharing = false;
    }
    // As above: a missing headless capture is soft, and nothing runs on.
    expect.soft(sharing, "the stage's Share started A's screen share (headless capture)").toBe(true);
    if (!sharing) return;
    await watchScreenShareOf(b, a.identity);
    await waitForVideoFlow(b, a, 'screenshare');
    expect(await subscribedTo(b, a), 'B watches A\'s share').toBe(true);

    // A goes to the chat and back: B keeps decoding it throughout.
    await shell(a.page).getByRole('navigation', { name: 'Community', exact: true }).getByRole('link').first().click();
    await expect(a.page.getByRole('textbox', { name: /^Message #/ })).toBeVisible({ timeout: 20_000 });
    expect(await subscribedTo(b, a), 'B keeps A\'s share while A is in the chat').toBe(true);
    await waitForVideoFlow(b, a, 'screenshare');
    await expectCallUntouched(a, before, 'the chat with A sharing');
    await callBar(a.page).getByRole('button', { name: /^Open call view, / }).click();
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    expect(await subscribedTo(b, a), 'B keeps A\'s share after A returns').toBe(true);
    await waitForVideoFlow(b, a, 'screenshare');
  });

  test('V14: the stage controls drive the call: Mute, Deafen, Camera and Leave', async () => {
    test.setTimeout(240_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage: its controls drive the call.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    const controls = roomControls(a.page);

    const mute = controls.getByRole('button', { name: 'Mute', exact: true });
    await mute.click();
    await expect(mute).toHaveAttribute('aria-pressed', 'true', POLL);
    await expect.poll(() => micOn(a), POLL).toBe(false);
    await expectNoAudioGrowth(b, a);
    await mute.click();
    await expect(mute).toHaveAttribute('aria-pressed', 'false', POLL);
    await waitForAudioFlow(b, a);

    const deafen = controls.getByRole('button', { name: 'Deafen', exact: true });
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'true', POLL);
    await expect.poll(() => micOn(a), POLL).toBe(false);
    await expectNoAudioGrowth(b, a);
    await deafen.click();
    await expect(deafen).toHaveAttribute('aria-pressed', 'false', POLL);
    await expect.poll(() => micOn(a), { ...POLL, message: 'undeafen restores the mic' }).toBe(true);
    await waitForAudioFlow(b, a);

    await controls.getByRole('button', { name: 'Turn camera on', exact: true }).click();
    await expect.poll(() => publishes(a, 'camera'), { timeout: 20_000, message: 'the camera is published' }).toBe(true);
    await watchCameraOf(b, a.identity);
    await waitForVideoFlow(b, a, 'camera');
    expect((await getSubscriptionState(b, a.identity))?.camera.subscribed, 'B watches A\'s camera').toBe(true);

    await controls.getByRole('button', { name: 'Leave call' }).click();
    await expect.poll(() => state(a), POLL).not.toBe('connected');
    await expect(a.page.getByTestId('lounge-room-prejoin')).toBeVisible({ timeout: 20_000 });
    await expect(roomControls(a.page)).toHaveCount(0);
    await expect(callBar(a.page)).toHaveCount(0);
  });

  test('V15: a reload on the room\'s route recovers once, and no enabled Join appears while it does', async () => {
    test.setTimeout(240_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await joinFromRoomCard(a, CH);
    // The card's join opened the room's stage: the reload below is on the room's route.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await waitForAudioFlow(a, b);

    // The recovery's token request waits on `gate`, so the rejoining stage is observable.
    const tokens: string[] = [];
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    await a.page.route(
      (url) => /\/api\/livekit\/(token|dm-token)$/.test(url.pathname),
      async (route) => {
        tokens.push(route.request().url());
        await gate;
        await route.continue();
      },
    );
    await a.page.reload();
    await expect(a.page.locator('[data-shell="lounge"]')).toBeAttached({ timeout: 20_000 });
    // The recovery has started (its token request is held): the stage is the room joining again, or the pre-join
    // saying it reconnects. Either way there is no Join to press while it runs.
    await expect.poll(() => tokens.length, { timeout: 30_000, message: 'the recovery asks for a token' }).toBe(1);
    await expect(
      a.page.getByTestId('lounge-room-controls').or(a.page.getByTestId('lounge-room-prejoin')),
    ).toBeVisible({ timeout: 30_000 });

    const enabledJoin = () =>
      a.page.evaluate(() =>
        Array.from(document.querySelectorAll('button')).some(
          (button) =>
            /^(Join room|Join muted|Listen in)$/.test((button.textContent ?? '').trim()) && !(button as HTMLButtonElement).disabled,
        ),
      );
    const samples: boolean[] = [];
    for (let i = 0; i < 8; i += 1) {
      samples.push(await enabledJoin());
      await a.page.waitForTimeout(75);
    }
    expect(samples, 'no enabled Join while the recovery runs').toEqual(Array(8).fill(false));

    release();
    await expect.poll(() => state(a), { timeout: 60_000, message: 'the recovery reconnects' }).toBe('connected');
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(a.page)).toHaveCount(0);
    await expect.poll(() => roomLists(b, a), { timeout: 20_000, message: 'the server lists A again' }).toBe(true);
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);
    expect(tokens, 'one token request for the recovery').toHaveLength(1);
  });

  test("V16: at 1440, the stage's Soundboard plays a seeded sound to B", async () => {
    test.setTimeout(240_000);
    const soundName = `lounge-tone-${Date.now()}`;
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await seedSoundboardSound(a, soundName);
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });

    // The warmed-up track is on B before anyone picks anything: its clip is what must accrue energy.
    await expect
      .poll(async () => (await getSoundboardTrackState(b, a.identity)).subscribed, {
        timeout: 20_000,
        message: "B subscribed to A's soundboard track",
      })
      .toBe(true);
    const before = await getSoundboardInbound(b, a.identity);
    const beforeEnergy = before?.totalAudioEnergy ?? 0;
    const beforeBytes = before?.bytesReceived ?? 0;

    const controls = roomControls(a.page);
    await controls.getByRole('button', { name: 'Open soundboard' }).click();
    const board = a.page.getByRole('dialog', { name: 'Soundboard' });
    const sound = board.getByRole('button', { name: soundName });
    await expect(sound).toBeVisible({ timeout: 20_000 });
    await sound.click();
    // Picking leaves the board open (a second clip is one press away).
    await expect(board).toBeVisible();

    await expect
      .poll(
        async () => {
          const s = await getSoundboardInbound(b, a.identity);
          if (!s) return false;
          return s.totalAudioEnergy - beforeEnergy > 0.05 && s.bytesReceived - beforeBytes > 1_000;
        },
        { timeout: 20_000, message: `${a.name} → ${b.name}: the stage's soundboard clip carried no signal` },
      )
      .toBe(true);
  });

  test('V17: at 390, More then Soundboard plays without touching the call, and B receives it', async () => {
    test.setTimeout(240_000);
    const soundName = `lounge-phone-tone-${Date.now()}`;
    await aOnRealHomeWithBInRoom(CH, PHONE);
    await seedSoundboardSound(a, soundName);
    await a.page.evaluate(countGetUserMedia);
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    const before = await tagCall(a, b);
    const onB = await tagCall(b, a);

    const controls = roomControls(a.page);
    await controls.getByRole('button', { name: 'More', exact: true }).click();
    const more = a.page.getByRole('dialog', { name: 'More' });
    await expect(more).toBeVisible({ timeout: 20_000 });
    await more.getByRole('button', { name: 'Soundboard' }).click();
    const board = a.page.getByRole('dialog', { name: 'Soundboard' });
    const sound = board.getByRole('button', { name: soundName });
    await expect(sound).toBeVisible({ timeout: 20_000 });

    const onA = await getSoundboardInbound(b, a.identity);
    const beforeEnergy = onA?.totalAudioEnergy ?? 0;
    const beforeBytes = onA?.bytesReceived ?? 0;
    await sound.click();
    await expect
      .poll(
        async () => {
          const s = await getSoundboardInbound(b, a.identity);
          if (!s) return false;
          return s.totalAudioEnergy - beforeEnergy > 0.05 && s.bytesReceived - beforeBytes > 1_000;
        },
        { timeout: 20_000, message: `${a.name} → ${b.name}: the phone soundboard clip carried no signal` },
      )
      .toBe(true);

    // The board was opened from the stage's controls, not from the call: the call itself is the one tagged.
    await expectCallUntouched(a, before, 'A after playing a sound from More');
    await expectCallUntouched(b, onB, 'B after A played a sound from More');
  });

  test('V18: at 1440, switching the microphone in Voice settings swaps the live track; B still hears A', async () => {
    test.setTimeout(240_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect
      .poll(() => getLocalMicDeviceId(a), { timeout: 15_000, message: 'the mic was never published' })
      .not.toBeNull();

    // Need >=2 distinct real inputs to switch between (default is not a second device); if the browser exposes one,
    // skip with a reason rather than fail — the picker wiring is unit-tested (RoomVoiceSettings.test.tsx).
    const inputs = await listAudioInputs(a);
    const distinct = inputs.filter((input) => input.deviceId && input.deviceId !== 'default');
    test.skip(
      distinct.length < 2,
      `Need >=2 distinct audio inputs to switch between; this env has ${distinct.length}. ` +
        '(The switch wiring is covered by RoomVoiceSettings.test.tsx.)',
    );

    const beforeDevice = await getLocalMicDeviceId(a);
    const beforeLabel = await micTrackLabel(a);
    const target = distinct.find((input) => input.deviceId !== beforeDevice) ?? distinct[0];

    // A switch is not a rejoin: count token requests from here on.
    const tokens: string[] = [];
    await a.page.route(
      (url) => /\/api\/livekit\/(token|dm-token)$/.test(url.pathname),
      async (route) => {
        tokens.push(route.request().url());
        await route.continue();
      },
    );

    await roomControls(a.page).getByRole('button', { name: 'Voice settings' }).click();
    const panel = a.page.getByRole('dialog', { name: 'Voice settings' });
    await expect(panel).toBeVisible({ timeout: 20_000 });
    await panel.getByRole('combobox', { name: 'Microphone' }).click();
    // Pick by the option's own text (the device label), skipping the disabled "disconnected" entry if one is
    // listed: two devices may share a label in some environments.
    const optionIndex = await a.page.evaluate((label) => {
      const options = Array.from(document.querySelectorAll('[role="option"]'));
      return options.findIndex(
        (option) => option.textContent?.trim() === label && option.getAttribute('aria-disabled') !== 'true',
      );
    }, target.label);
    expect(optionIndex, `an option named ${target.label}`).toBeGreaterThanOrEqual(0);
    await a.page.getByRole('option').nth(optionIndex).click();

    // The active capture track is the chosen device now: a new track, same call.
    await expect
      .poll(() => getLocalMicDeviceId(a), {
        timeout: 10_000,
        message: 'the published mic device did not change after the switch',
      })
      .toBe(target.deviceId);
    // The capture track is a new one: the published track's label (the device's name) changed.
    const afterLabel = await micTrackLabel(a);
    expect(afterLabel, 'the published track has a label').toBeTruthy();
    expect(afterLabel).not.toBe(beforeLabel);
    expect(await a.page.evaluate(() => window.__lkRoom?.state ?? 'none')).toBe('connected');
    expect(tokens, 'no token request for a device switch').toEqual([]);

    // The meter follows the restarted track on the same publication (RoomEvent.ActiveDeviceChanged).
    const meter = panel.getByRole('meter', { name: 'Microphone level' });
    await expect
      .poll(async () => Number((await meter.getAttribute('aria-valuenow')) ?? 0), {
        timeout: 20_000,
        message: 'the microphone meter never rose above 0 after the device switch',
      })
      .toBeGreaterThan(0);

    // B keeps hearing A: the switch replaced the capture, not the call.
    await waitForAudioFlow(b, a);
  });

  test('V19: opening Voice settings asks for no camera, and its meter moves with the fake mic', async () => {
    test.setTimeout(240_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await a.page.evaluate(countGetUserMedia);
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    const before = await a.page.evaluate(() => ({
      gum: window.__gumCount ?? -1,
      video: window.__gumVideoCount ?? -1,
    }));
    expect(before.gum, 'getUserMedia probe installed').toBeGreaterThan(0);

    await roomControls(a.page).getByRole('button', { name: 'Voice settings' }).click();
    const panel = a.page.getByRole('dialog', { name: 'Voice settings' });
    await expect(panel).toBeVisible({ timeout: 20_000 });

    // The meter reads the published mic, so it moves with what the call sends.
    const meter = panel.getByRole('meter', { name: 'Microphone level' });
    await expect
      .poll(async () => Number((await meter.getAttribute('aria-valuenow')) ?? 0), {
        timeout: 20_000,
        message: 'the microphone meter never rose above 0',
      })
      .toBeGreaterThan(0);

    const after = await a.page.evaluate(() => ({
      gum: window.__gumCount ?? -1,
      video: window.__gumVideoCount ?? -1,
    }));
    expect(after.video, 'opening settings asked for no camera').toBe(before.video);
    expect(after.gum, 'opening settings opened no device at all').toBe(before.gum);
  });

  // ---- V2d: per-person volume and the voice user menu ------------------------------------------------

  test("V20: the People menu sets B's volume; mute, reload and unmute agree", async () => {
    test.setTimeout(300_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });

    const bName = await remoteName(a, b.identity);
    expect(bName, 'B is on A\'s stage').toBeTruthy();

    let menu = await openMemberMenu(a.page, bName!);
    await setSlider(menu, 'User volume', 50);
    await expect
      .poll(() => remoteAudioVolume(a, b.identity, 'microphone'), { ...POLL, message: "A hears B at 50%" })
      .toBeCloseTo(0.5, 1);

    await menu.getByRole('checkbox', { name: 'Mute for me' }).click();
    await expect
      .poll(() => remoteAudioVolume(a, b.identity, 'microphone'), { ...POLL, message: '"Mute for me" is 0' })
      .toBe(0);

    // A reload keeps the muted value (the stored volume is re-applied on resubscribe) ...
    await a.page.reload();
    await expect.poll(() => state(a), { timeout: 60_000, message: 'A recovers into the call' }).toBe('connected');
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect
      .poll(() => remoteAudioVolume(a, b.identity, 'microphone'), { ...POLL, message: 'the reload keeps 0' })
      .toBe(0);

    // ... and unmuting restores what the mute replaced.
    menu = await openMemberMenu(a.page, bName!);
    await expect(menu.getByRole('checkbox', { name: 'Mute for me' }), 'the menu shows the stored mute').toBeChecked();
    await menu.getByRole('checkbox', { name: 'Mute for me' }).click();
    await expect
      .poll(() => remoteAudioVolume(a, b.identity, 'microphone'), { ...POLL, message: 'unmute restores 50%' })
      .toBeCloseTo(0.5, 1);

    // Nothing of B's own publication changed: A's per-person volume is what A hears.
    expect(
      await b.page.evaluate(() => {
        const lp = window.__lkRoom?.localParticipant;
        if (!lp) return false;
        return [...lp.trackPublications.values()].some(
          (publication) => publication.source === 'microphone' && !publication.isMuted && !!publication.track,
        );
      }),
      "B's mic publication is untouched",
    ).toBe(true);
  });

  test('V21: a moderator server-mutes B from the People menu; B is blocked and A marks the tile; unmute clears both', async () => {
    test.setTimeout(300_000);
    a = await launchParticipant(ADMIN_USER, 'sample-c.wav');
    a.page.on('console', (message) => {
      if (message.type() === 'error') consoleErrors.push(message.text());
    });
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    await joinVoiceChannel(b, CH);
    const communityId = await testCommunityId(a);
    const channelId = await channelIdByName(a, communityId, CH);
    await a.page.setViewportSize({ width: 1440, height: 900 });
    await a.page.goto(`/#${channelRoute(communityId, channelId)}?design=lounge`);
    await expect(a.page.getByTestId('lounge-room-prejoin')).toBeVisible({ timeout: 20_000 });
    await a.page.getByRole('button', { name: 'Join room', exact: true }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A joins from the stage' }).toBe('connected');
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    a.channelId = channelId;
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await waitForAudioFlow(b, a);

    const bName = await remoteName(a, b.identity);
    expect(bName, "B is on A's stage").toBeTruthy();
    let menu = await openMemberMenu(a.page, bName!);
    const serverMute = menu.getByRole('button', { name: 'Server mute' });
    await expect(serverMute).toBeVisible({ timeout: 20_000 });
    await serverMute.click();

    await expect.poll(() => micOn(b), { ...POLL, message: 'the server mute blocks B' }).toBe(false);
    await expect(b.page.getByText('Server Muted — contact a moderator')).toHaveCount(1, POLL);
    const stage = a.page.getByTestId('lounge-room-stage');
    await expect(stage.getByLabel('Server muted')).toBeVisible(POLL);

    menu = await openMemberMenu(a.page, bName!);
    await menu.getByRole('button', { name: 'Server unmute' }).click();
    await expect(b.page.getByText('Server Muted — contact a moderator')).toHaveCount(0, POLL);
    await expect(stage.getByLabel('Server muted')).toHaveCount(0, POLL);
  });

  test('V22: the focused share volume is there only with share audio, and sets that track', async () => {
    test.setTimeout(300_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(b, a);
    await waitForAudioFlow(a, b);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });

    const started = await startScreenShare(b, { audio: true });
    expect.soft(started, "headless screen capture started B's share").toBe(true);
    if (!started) return;
    const watch = a.page.getByRole('button', { name: /^Watch .+'s screen$/ }).filter({ visible: true }).first();
    await expect(watch).toBeVisible({ timeout: 20_000 });
    await watch.click();
    const stage = a.page.getByTestId('lounge-room-stage');
    const volume = stage.getByRole('button', { name: /^Stream volume for / });

    // A share with audio appears a little after the tile: give the publication up to 5 s before deciding.
    await expect
      .poll(async () => (await countScreenShareAudio(a)).published, { timeout: 5_000 })
      .toBeGreaterThan(0)
      .catch(() => {});
    const audio = await countScreenShareAudio(a);
    // Headless Chromium's fake display capture has no capturable audio, so the share publishes none and only
    // the absent case is reachable here.
    if (audio.published === 0) {
      // eslint-disable-next-line no-console -- says which V22 branch ran in the CI log
      console.log('V22 branch: absent (no ScreenShareAudio publication)');
      test.info().annotations.push({
        type: 'headless screen share audio',
        description: 'no ScreenShareAudio publication; asserted the control is absent',
      });
      const resampled = await countScreenShareAudio(a);
      expect(resampled.published, 'a second sample still sees no ScreenShareAudio publication').toBe(0);
      await expect(volume).toHaveCount(0);
      return;
    }

    // eslint-disable-next-line no-console -- says which V22 branch ran in the CI log
    console.log(`V22 branch: present (${audio.published} ScreenShareAudio publication(s))`);
    await expect(volume).toBeVisible(POLL);
    await volume.click();
    const panel = a.page.getByRole('dialog', { name: /^Stream volume for / });
    await expect(panel.getByRole('slider', { name: 'Stream volume' })).toBeVisible(POLL);
    await setSlider(panel, 'Stream volume', 30);
    await expect
      .poll(() => remoteAudioVolume(a, b.identity, 'screen_share_audio'), { ...POLL, message: "A hears B's share at 30%" })
      .toBeCloseTo(0.3, 1);
  });

  test('V23: the stage header reports the connection quality, and its panel a ping and the route', async () => {
    test.setTimeout(240_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });

    const control = a.page.getByTestId('lounge-connection-quality');
    await expect(control).toBeVisible({ timeout: 20_000 });
    await expect
      .poll(async () => Number(await control.getAttribute('data-bars')), {
        timeout: 15_000,
        message: 'the header never reported at least good quality',
      })
      .toBeGreaterThanOrEqual(2);

    await a.page.getByRole('button', { name: /^Connection: / }).click();
    const panel = a.page.getByRole('dialog', { name: 'Connection' });
    await expect(panel).toBeVisible({ timeout: 10_000 });
    await expect(panel).toContainText(/Ping: \d+ ms/, { timeout: 10_000 });
    await expect(panel).toContainText(/Route: (Direct|Relay)/, { timeout: 10_000 });
  });

  test('V24: Ctrl+Shift+D opens the voice debug sheet on the stage and in a chat, Export downloads it, Escape closes it', async () => {
    test.setTimeout(300_000);
    await aOnRealHomeWithBInRoom(CH, { width: 1440, height: 900 });
    await joinFromRoomCard(a, CH);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    const before = await tagCall(a, b);
    const onB = await tagCall(b, a);

    // The card's join opened the stage.
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });

    // The stage's own controls replace the call bar, so the shortcut is mounted by the frame there.
    await a.page.keyboard.press('Control+Shift+KeyD');
    const sheet = a.page.getByRole('dialog', { name: 'Voice debug' });
    await expect(sheet).toBeVisible({ timeout: 20_000 });

    // B's row: the mic is subscribed and its inbound packets rise between two reads.
    const bRow = sheet.getByRole('region', { name: /, inbound audio$/ });
    await expect(bRow).toContainText('subscribed', { timeout: 15_000 });
    const packets = sheet.getByTestId(`voice-debug-packets-${b.identity}`);
    const packetsOf = async () => {
      const text = (await packets.textContent()) ?? '';
      return Number(/^(\d+)/.exec(text)?.[1] ?? -1);
    };
    await expect
      .poll(packetsOf, { timeout: 20_000, message: `${b.name}'s inbound packets never arrived` })
      .toBeGreaterThan(0);
    const seen = await packetsOf();
    await expect
      .poll(packetsOf, { timeout: 20_000, message: `${b.name}'s inbound packets never rose` })
      .toBeGreaterThan(seen);

    // Export: one JSON download, naming B.
    const [download] = await Promise.all([
      a.page.waitForEvent('download', { timeout: 30_000 }),
      sheet.getByRole('button', { name: 'Export' }).click(),
    ]);
    expect(download.suggestedFilename()).toMatch(/^voice-diagnostics-\d+\.json$/);
    const downloaded = await download.path();
    expect(downloaded, 'the diagnostics download has a file').toBeTruthy();
    const diagnostics = await readFile(downloaded!, 'utf8');
    expect(diagnostics).toContain(b.identity);

    await a.page.keyboard.press('Escape');
    await expect(sheet).toBeHidden({ timeout: 10_000 });
    await expectCallUntouched(a, before, 'A after the debug sheet on the stage');
    await expectCallUntouched(b, onB, 'B after A opened the debug sheet');

    // Anywhere in the Lounge: the same shortcut in a text channel's chat keeps the call and opens the same sheet.
    await shell(a.page).getByRole('navigation', { name: 'Community', exact: true }).getByRole('link').first().click();
    await expect(a.page.getByRole('textbox', { name: /^Message #/ })).toBeVisible({ timeout: 20_000 });
    await a.page.keyboard.press('Control+Shift+KeyD');
    const chatSheet = a.page.getByRole('dialog', { name: 'Voice debug' });
    await expect(chatSheet).toBeVisible({ timeout: 20_000 });
    await expect(chatSheet.getByRole('region', { name: /, inbound audio$/ })).toContainText('subscribed');
    await a.page.keyboard.press('Escape');
    await expect(chatSheet).toBeHidden({ timeout: 10_000 });
    await expectCallUntouched(a, before, 'the chat with the debug sheet');
    await expectCallUntouched(b, onB, 'the chat with the debug sheet (on B)');
    await waitForAudioFlow(b, a);
  });

  test('V27: B is in a DM call; A opens the conversation in the Lounge, sees the call and joins it', async () => {
    test.setTimeout(240_000);
    // B starts the call before A is online, so A arrives to the call already running, not to its ring.
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    const dmGroupId = await dmWith(b, TEST_USER.username);
    await b.page.goto(`/#/direct-messages/${dmGroupId}`);
    await b.page.getByLabel('Start voice call').getByRole('button').click();
    await expect.poll(() => state(b), { timeout: 30_000, message: 'B starts the DM call' }).toBe('connected');
    b.identity = await b.page.evaluate(() => window.__lkRoom!.localParticipant.identity);

    a = await launchA();
    await a.page.setViewportSize({ width: 1440, height: 900 });
    await a.page.goto(`/#/direct-messages/${dmGroupId}?design=lounge`);
    await expect(shell(a.page)).toBeAttached({ timeout: 20_000 });
    // The server lists B in the call; the screen's prompt says who is in it.
    await expect
      .poll(() => dmPresenceCount(a, dmGroupId), { timeout: 20_000, message: "B is in the DM's call" })
      .toBe(1);
    await expect(a.page.getByText('1 in the call')).toBeVisible({ timeout: 20_000 });
    await expect(a.page.getByRole('button', { name: 'Join call' }).last()).toBeVisible();

    await a.page.getByRole('button', { name: 'Join call' }).last().click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A joins the DM call' }).toBe('connected');
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    // The call is inline in the Lounge's conversation (C4 V3d): the shell stays.
    await expect(shell(a.page)).toBeAttached();
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(a.page).toHaveURL(new RegExp(`#/direct-messages/${dmGroupId}$`));
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
  });

  test('V28: Start call in the Lounge rings B there; the banner joins the conversation and connects', async () => {
    test.setTimeout(240_000);
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    a = await launchA();
    const dmGroupId = await dmWith(a, TEST_USER_2.username);

    // B is in the Lounge, elsewhere in the app.
    await b.page.setViewportSize({ width: 1440, height: 900 });
    await openFixture(b.page, await testCommunityId(b));
    await expect(fixture(b.page)).toBeVisible();

    // A opens the conversation and starts its call from the header.
    await a.page.setViewportSize({ width: 1440, height: 900 });
    await a.page.goto(`/#/direct-messages/${dmGroupId}?design=lounge`);
    await expect(shell(a.page)).toBeAttached({ timeout: 20_000 });
    await a.page.getByRole('button', { name: 'Start call', exact: true }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A starts the DM call' }).toBe('connected');
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);

    // B's banner rings here; Join takes B to the conversation and answers the call.
    const banner = b.page.getByRole('status').filter({ hasText: /is calling/ }).first();
    await expect(banner).toBeVisible({ timeout: 30_000 });
    await banner.getByRole('button', { name: 'Join' }).click();
    await expect(b.page).toHaveURL(new RegExp(`#/direct-messages/${dmGroupId}$`), { timeout: 20_000 });
    await expect.poll(() => state(b), { timeout: 30_000, message: 'B joins from the banner' }).toBe('connected');
    b.identity = await b.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    // The call is inline in B's Lounge conversation (C4 V3d).
    await expect(shell(b.page)).toBeAttached();
    await expect(roomControls(b.page)).toBeVisible({ timeout: 20_000 });
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
  });

  /** The inline call's stage in the conversation (the room's stage element, inside the conversation's main). */
  const inlineStage = (page: Page) => page.getByTestId('lounge-room-stage');

  /**
   * `tagCall` for a DM call: a DM publishes no soundboard track, so once audio flows from `remote` (its mic's <audio>
   * element is in place) the Room and the <audio> elements are tagged for `expectCallUntouched`.
   */
  async function tagDmCall(p: Participant, remote: Participant): Promise<{ gum: number; audioCount: number }> {
    await waitForAudioFlow(p, remote);
    // The mic half of `waitForRemoteAudioElements` (a DM has no soundboard): the element the mic renders must be
    // in the document before it is tagged, or the late, correct one looks re-created.
    await expect
      .poll(
        () =>
          p.page.evaluate((id) => {
            type Pub = { source: string; track?: { attachedElements: HTMLMediaElement[] } };
            const room = window.__lkRoom as unknown as {
              remoteParticipants: Map<string, { identity: string; audioTrackPublications: Map<string, Pub> }>;
            } | null;
            let mic = -1;
            room?.remoteParticipants.forEach((participant) => {
              if (participant.identity !== id) return;
              participant.audioTrackPublications.forEach((pub) => {
                if (pub.source !== 'microphone') return;
                mic = pub.track ? pub.track.attachedElements.filter((el) => el.isConnected).length : 0;
              });
            });
            return mic;
          }, remote.identity),
        { ...POLL, message: `${p.name} never rendered an <audio> for ${remote.name}'s mic` },
      )
      .toBeGreaterThan(0);
    await expect
      .poll(() => p.page.evaluate(() => document.querySelectorAll('audio').length), POLL)
      .toBeGreaterThan(0);
    return p.page.evaluate(() => {
      (window.__lkRoom as unknown as Record<string, unknown>).__probe = 'shell-switch';
      window.__probeAudios = Array.from(document.querySelectorAll('audio'));
      return { gum: window.__gumCount ?? -1, audioCount: window.__probeAudios.length };
    });
  }

  /**
   * A starts a 1:1 call with B from the Lounge's conversation at `width`; B, in the Lounge elsewhere, answers from
   * the banner. Both end on the conversation with the call inline.
   */
  async function startAndAnswerDmCall(width: number): Promise<string> {
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    a = await launchA();
    const dmGroupId = await dmWith(a, TEST_USER_2.username);
    await b.page.setViewportSize({ width: 1440, height: 900 });
    await openFixture(b.page, await testCommunityId(b));
    await expect(fixture(b.page)).toBeVisible();

    await a.page.setViewportSize({ width, height: 900 });
    await a.page.goto(`/#/direct-messages/${dmGroupId}?design=lounge`);
    await expect(shell(a.page)).toBeAttached({ timeout: 20_000 });
    await a.page.getByRole('button', { name: 'Start call', exact: true }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A starts the DM call' }).toBe('connected');
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);

    const banner = b.page.getByRole('status').filter({ hasText: /is calling/ }).first();
    await expect(banner).toBeVisible({ timeout: 30_000 });
    await banner.getByRole('button', { name: 'Join' }).click();
    await expect.poll(() => state(b), { timeout: 30_000, message: 'B joins from the banner' }).toBe('connected');
    b.identity = await b.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    return dmGroupId;
  }

  test('V29: a 1:1 in the Lounge: "Calling…" until B answers, then B on the inline stage, audio both ways, no call bar', async () => {
    test.setTimeout(240_000);
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    a = await launchA();
    const dmGroupId = await dmWith(a, TEST_USER_2.username);
    await b.page.setViewportSize({ width: 1440, height: 900 });
    await openFixture(b.page, await testCommunityId(b));
    await expect(fixture(b.page)).toBeVisible();

    await a.page.setViewportSize({ width: 1440, height: 900 });
    await a.page.goto(`/#/direct-messages/${dmGroupId}?design=lounge`);
    await expect(shell(a.page)).toBeAttached({ timeout: 20_000 });
    await a.page.getByRole('button', { name: 'Start call', exact: true }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A starts the DM call' }).toBe('connected');
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);

    // Inline, in the Lounge: B is an absent tile being called; the call's controls replace the frame's call bar.
    await expect(inlineStage(a.page).getByText('Calling…')).toBeVisible({ timeout: 20_000 });
    await expect(roomControls(a.page)).toBeVisible();
    await expect(callBar(a.page)).toHaveCount(0);
    await expect(a.page.getByRole('button', { name: 'Open soundboard' })).toHaveCount(0);
    await expect(a.page.getByRole('button', { name: 'Start call', exact: true })).toHaveCount(0);

    const banner = b.page.getByRole('status').filter({ hasText: /is calling/ }).first();
    await expect(banner).toBeVisible({ timeout: 30_000 });
    await banner.getByRole('button', { name: 'Join' }).click();
    await expect.poll(() => state(b), { timeout: 30_000, message: 'B joins from the banner' }).toBe('connected');
    b.identity = await b.page.evaluate(() => window.__lkRoom!.localParticipant.identity);

    // B is in: no absent tile left on A, B's own inline call has A, and audio flows both ways.
    await expect(inlineStage(a.page).getByText('Calling…')).toHaveCount(0, { timeout: 20_000 });
    await expect(inlineStage(a.page).getByText('Not in the call')).toHaveCount(0);
    await expect(a.page.getByText('2 here')).toBeVisible({ timeout: 20_000 });
    await expect(roomControls(b.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(b.page)).toHaveCount(0);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
  });

  test('V30: the inline call\'s size: the saved split, full size, hidden with the call bar back, and Show the call', async () => {
    test.setTimeout(240_000);
    const dmGroupId = await startAndAnswerDmCall(1440);
    const before = await tagDmCall(a, b);
    const separator = a.page.getByRole('separator', { name: 'Resize the call' });
    await expect(separator).toBeVisible({ timeout: 20_000 });

    // The keyboard's End: the largest share, saved under the old DM page's key.
    await separator.focus();
    await a.page.keyboard.press('End');
    await expect(separator).toHaveAttribute('aria-valuenow', '75');
    await expect
      .poll(() => a.page.evaluate(() => localStorage.getItem('semaphore_dm_stage_ratio')))
      .toBe('0.75');

    // Elsewhere and back (Open call view): the next visit opens at the saved split.
    const communityId = await testCommunityId(a);
    await a.page.evaluate((hash) => {
      window.location.hash = hash;
    }, `#/community/${communityId}`);
    await expect(callBar(a.page)).toBeVisible({ timeout: 20_000 });
    await callBar(a.page).getByRole('button', { name: /^Open call view, / }).click();
    await expect(a.page).toHaveURL(new RegExp(`#/direct-messages/${dmGroupId}$`));
    await expect(separator).toHaveAttribute('aria-valuenow', '75', { timeout: 20_000 });

    // Full size: the chat is not seen; back to the split.
    const composer = a.page.getByRole('textbox', { name: 'Message', exact: true });
    await expect(composer).toBeVisible();
    await a.page.getByRole('button', { name: 'Make the call full size' }).click();
    await expect(composer).toBeHidden();
    await a.page.getByRole('button', { name: 'Show the call with the chat' }).click();
    await expect(composer).toBeVisible();

    // Hidden: the frame's call bar is back; Show the call brings the split back and the bar goes.
    await a.page.getByRole('button', { name: 'Hide the call' }).click();
    await expect(callBar(a.page)).toBeVisible({ timeout: 10_000 });
    await expect(separator).toBeHidden();
    await a.page.getByRole('button', { name: 'Show the call' }).click();
    await expect(separator).toBeVisible();
    await expect(callBar(a.page)).toHaveCount(0);
    await expectCallUntouched(a, before, 'A after resizing the inline call');
    await waitForAudioFlow(b, a);
  });

  test('V31: a share is the focus of the inline stage; the call bar elsewhere leads back; Ctrl+Shift+D on the conversation', async () => {
    test.setTimeout(300_000);
    const dmGroupId = await startAndAnswerDmCall(1440);
    const before = await tagDmCall(a, b);
    const videoWidth = (locator: ReturnType<Page['locator']>) =>
      locator.evaluate((el: HTMLVideoElement) => el.videoWidth).catch(() => 0);

    const started = await startScreenShare(b);
    expect.soft(started, "headless screen capture started B's share").toBe(true);
    if (started) {
      const watch = a.page.getByRole('button', { name: /^Watch .+'s screen$/ }).filter({ visible: true }).first();
      await expect(watch).toBeVisible({ timeout: 20_000 });
      await watch.click();
      // The watched share is the focus: the stage's one video, decoding.
      const stageVideo = a.page.locator('[data-testid="lounge-room-stage"] video');
      await expect
        .poll(() => videoWidth(stageVideo), { timeout: 25_000, message: "the inline stage decodes B's share" })
        .toBeGreaterThan(0);
      await expect(a.page.getByTestId('lounge-room-strip')).toBeVisible();
    }

    // Elsewhere in the Lounge: the frame's call bar (and the share in its surface); Open call view comes back.
    const communityId = await testCommunityId(a);
    await a.page.evaluate((hash) => {
      window.location.hash = hash;
    }, `#/community/${communityId}`);
    await expect(callBar(a.page)).toBeVisible({ timeout: 20_000 });
    if (started) await expect(a.page.getByTestId('lounge-call-surface')).toBeVisible({ timeout: 20_000 });
    await callBar(a.page).getByRole('button', { name: /^Open call view, / }).click();
    await expect(a.page).toHaveURL(new RegExp(`#/direct-messages/${dmGroupId}$`));
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(a.page)).toHaveCount(0);

    // The debug sheet on the conversation: the frame hosts it while the inline controls stand in for the bar.
    await a.page.keyboard.press('Control+Shift+KeyD');
    const sheet = a.page.getByRole('dialog', { name: 'Voice debug' });
    await expect(sheet).toBeVisible({ timeout: 20_000 });
    await expect(sheet.getByRole('region', { name: /, inbound audio$/ })).toContainText('subscribed', { timeout: 15_000 });
    await a.page.keyboard.press('Escape');
    await expect(sheet).toBeHidden({ timeout: 10_000 });
    await expectCallUntouched(a, before, 'A after the share, the walk and the debug sheet');
    await waitForAudioFlow(b, a);
  });

  test('V32: a group call at 390: "Calling…" for both, C declines and reads "Not in the call" at once; mute and leave', async () => {
    test.setTimeout(300_000);
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    c = await launchParticipant(ADMIN_USER, 'sample-c.wav');
    a = await launchA();
    const userId = async (p: Participant) => {
      const res = await p.context.request.get(`${API_BASE}/users/profile`, {
        headers: { Authorization: `Bearer ${p.accessToken}` },
      });
      expect(res.ok(), `GET /users/profile: ${res.status()}`).toBe(true);
      return ((await res.json()) as { id: string }).id;
    };
    const created = await a.context.request.post(`${API_BASE}/direct-messages`, {
      headers: { Authorization: `Bearer ${a.accessToken}` },
      data: { userIds: [await userId(b), await userId(c)], isGroup: true, name: 'V32 group' },
    });
    expect(created.ok(), `POST /direct-messages: ${created.status()}`).toBe(true);
    const dmGroupId = ((await created.json()) as { id: string }).id;

    // C is in the Lounge elsewhere, where the ring's banner has Join and Decline.
    await c.page.setViewportSize({ width: 1440, height: 900 });
    await openFixture(c.page, await testCommunityId(c));
    await expect(fixture(c.page)).toBeVisible();

    await a.page.setViewportSize(PHONE);
    await a.page.goto(`/#/direct-messages/${dmGroupId}?design=lounge`);
    await expect(shell(a.page)).toBeAttached({ timeout: 20_000 });
    await a.page.getByRole('button', { name: 'Start call', exact: true }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A starts the group call' }).toBe('connected');

    // A phone opens the call full size: the chat is not seen, and both members are being called.
    await expect(a.page.getByRole('button', { name: 'Show the call with the chat' })).toBeVisible({ timeout: 20_000 });
    await expect(inlineStage(a.page).getByText('Calling…')).toHaveCount(2, { timeout: 20_000 });

    // C declines from the banner: C's tile stops ringing at once; B is still being called.
    const banner = c.page.getByRole('status').filter({ hasText: /is calling/ }).first();
    await expect(banner).toBeVisible({ timeout: 30_000 });
    await banner.getByRole('button', { name: 'Decline' }).click();
    await expect(inlineStage(a.page).getByText('Not in the call')).toHaveCount(1, { timeout: 10_000 });
    await expect(inlineStage(a.page).getByText('Calling…')).toHaveCount(1);
    expect(await state(a), 'a group call goes on after a decline').toBe('connected');

    // The phone's controls: mute, then Leave.
    const controls = roomControls(a.page);
    const mute = controls.getByRole('button', { name: 'Mute' });
    await expect(mute).toHaveAttribute('aria-pressed', 'false');
    await mute.click();
    await expect.poll(() => micOn(a), POLL).toBe(false);
    await controls.getByRole('button', { name: 'Leave call' }).click();
    await expect.poll(() => state(a), { timeout: 20_000, message: 'A left' }).not.toBe('connected');
    await expect(roomControls(a.page)).toHaveCount(0, { timeout: 20_000 });
  });

  test('V33: a group call at 1440: B answers from the banner, C declines; B\'s live tile, C\'s "Not in the call", audio both ways', async () => {
    test.setTimeout(300_000);
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    c = await launchParticipant(ADMIN_USER, 'sample-c.wav');
    a = await launchA();
    const dmGroupId = await createGroupDm(a, [b, c], 'V33 group');

    // B and C are in the Lounge elsewhere: the ring's banner has Join and Decline.
    for (const p of [b, c]) {
      await p.page.setViewportSize({ width: 1440, height: 900 });
      await openFixture(p.page, await testCommunityId(p));
      await expect(fixture(p.page)).toBeVisible();
    }

    await a.page.setViewportSize({ width: 1440, height: 900 });
    await a.page.goto(`/#/direct-messages/${dmGroupId}?design=lounge`);
    await expect(shell(a.page)).toBeAttached({ timeout: 20_000 });
    await a.page.getByRole('button', { name: 'Start call', exact: true }).click();
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A starts the group call' }).toBe('connected');
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    await expect(inlineStage(a.page).getByText('Calling…')).toHaveCount(2, { timeout: 20_000 });

    // B answers from the banner: in the conversation, in the call.
    const bBanner = b.page.getByRole('status').filter({ hasText: /is calling/ }).first();
    await expect(bBanner).toBeVisible({ timeout: 30_000 });
    await bBanner.getByRole('button', { name: 'Join' }).click();
    await expect.poll(() => state(b), { timeout: 30_000, message: 'B joins from the banner' }).toBe('connected');
    b.identity = await b.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    await expect(b.page).toHaveURL(new RegExp(`#/direct-messages/${dmGroupId}$`), { timeout: 20_000 });
    await expect(roomControls(b.page)).toBeVisible({ timeout: 20_000 });

    // C declines: its tile stops ringing at once and says so; B's tile is the live one.
    const cBanner = c.page.getByRole('status').filter({ hasText: /is calling/ }).first();
    await expect(cBanner).toBeVisible({ timeout: 30_000 });
    await cBanner.getByRole('button', { name: 'Decline' }).click();
    await expect(inlineStage(a.page).getByText('Not in the call')).toHaveCount(1, { timeout: 10_000 });
    await expect(inlineStage(a.page).getByText('Calling…')).toHaveCount(0, { timeout: 20_000 });
    const bTile = inlineStage(a.page).getByLabel(/^Test User 2(, speaking)?$/);
    await expect(bTile).toBeVisible({ timeout: 20_000 });
    await expect(inlineStage(a.page).getByLabel(/^Admin User, not in the call$/)).toBeVisible();
    expect(await state(a), 'the group call goes on after a decline and a join').toBe('connected');

    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
  });

  test('V34: a reload mid-call returns A to the DM call inline, audio flows again both ways, and B\'s call is untouched', async () => {
    test.setTimeout(300_000);
    const dmGroupId = await startAndAnswerDmCall(1440);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    await a.page.evaluate(countGetUserMedia);
    await b.page.evaluate(countGetUserMedia);
    const beforeB = await tagDmCall(b, a);

    // Hold A's recovery token, so the saved call coming back is observable before it connects.
    const tokens: string[] = [];
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    await a.page.route(
      (url) => /\/api\/livekit\/(token|dm-token)$/.test(url.pathname),
      async (route) => {
        tokens.push(route.request().url());
        await gate;
        await route.continue();
      },
    );
    await a.page.reload();
    await expect(shell(a.page)).toBeAttached({ timeout: 20_000 });
    await expect.poll(() => tokens.length, { timeout: 30_000, message: 'the recovery asks for a DM token' }).toBe(1);

    // The saved call is coming back to this conversation: its stage (or the "Rejoining…" prompt), and no join to
    // press while it does. The route is the same DM and not the inbox.
    await expect(a.page.getByTestId('lounge-room-stage').or(a.page.getByText('Rejoining…'))).toBeVisible({
      timeout: 30_000,
    });
    await expect(a.page).toHaveURL(new RegExp(`#/direct-messages/${dmGroupId}$`));
    const enabledCallPress = () =>
      a.page.evaluate(() =>
        Array.from(document.querySelectorAll('button')).some(
          (button) =>
            /^(Start call|Join call|Start video call|Join with video)$/.test((button.textContent ?? '').trim()) &&
            !(button as HTMLButtonElement).disabled,
        ),
      );
    const samples: boolean[] = [];
    for (let i = 0; i < 8; i += 1) {
      samples.push(await enabledCallPress());
      await a.page.waitForTimeout(75);
    }
    expect(samples, 'no enabled Start/Join while the recovery runs').toEqual(Array(8).fill(false));
    expect(await state(a), 'A is not connected while its recovery token is held').not.toBe('connected');

    release();
    await expect.poll(() => state(a), { timeout: 60_000, message: 'the recovery reconnects' }).toBe('connected');
    await expect.poll(() => a.page.evaluate(() => window.__lkRoom?.name ?? ''), POLL).toBe(dmGroupId);
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(inlineStage(a.page)).toBeVisible();
    await expect(callBar(a.page)).toHaveCount(0);
    expect(tokens, 'one token request for the recovery').toHaveLength(1);

    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);
    // B kept its Room and its connection: a new audio element for A is expected (A is a new LiveKit session with a
    // new track SID), and B still hears A.
    await expectCallUntouched(b, beforeB, 'B after A reloaded and rejoined', { audioElementReplaced: true });
    await expect(shell(b.page)).toBeAttached();
    await expect(roomControls(b.page)).toBeVisible();
  });

  test('V35: joining a DM call from a channel call moves A, the channel room drops A, and Open call view returns to the DM', async () => {
    test.setTimeout(300_000);
    // B starts a call with A before A is online, so A arrives to a running call, not a ring.
    b = await launchParticipant(TEST_USER_2, 'sample-b.wav');
    const dmGroupId = await dmWith(b, TEST_USER.username);
    await b.page.goto(`/#/direct-messages/${dmGroupId}`);
    await b.page.getByLabel('Start voice call').getByRole('button').click();
    await expect.poll(() => state(b), { timeout: 30_000, message: 'B starts the DM call' }).toBe('connected');
    b.identity = await b.page.evaluate(() => window.__lkRoom!.localParticipant.identity);

    // A joins the channel from its room card, as the other card tests do.
    a = await launchA();
    await a.page.setViewportSize({ width: 1440, height: 900 });
    const communityId = await testCommunityId(a);
    await openFixture(a.page, communityId, { communityName: 'Test Community' });
    await expect(fixture(a.page)).toBeVisible();
    await joinFromRoomCard(a, CH);
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    expect(await state(a), 'A is in the channel call').toBe('connected');

    // The conversation's prompt: B's call, and what joining does to A's channel call. (The header's own Join call
    // carries the same sentence as its visually hidden description, so read the prompt's hint from its button.)
    await goTo(a.page, `/direct-messages/${dmGroupId}`);
    await expect(a.page.getByText('1 in the call')).toBeVisible({ timeout: 20_000 });
    const joinCall = a.page.getByRole('button', { name: 'Join call' }).last();
    const hintId = await joinCall.getAttribute('aria-describedby');
    expect(hintId, 'the prompt describes what Join call moves you from').toBeTruthy();
    const hint = a.page.locator(`[id="${hintId}"]`);
    await expect(hint).toHaveText(`Joining moves you from ${CH}`);
    await expect(hint).toBeVisible();

    await joinCall.click();
    // A left the channel (its room drops A) and is in the DM's call, inline with B.
    await expect.poll(() => state(a), { timeout: 30_000, message: 'A joins the DM call' }).toBe('connected');
    await expect.poll(() => a.page.evaluate(() => window.__lkRoom?.name ?? ''), POLL).toBe(dmGroupId);
    a.identity = await a.page.evaluate(() => window.__lkRoom!.localParticipant.identity);
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(inlineStage(a.page)).toBeVisible();
    await expect(callBar(a.page)).toHaveCount(0);
    await expect
      .poll(() => roomLists(b, a), { timeout: 20_000, message: `the ${CH} room drops A` })
      .toBe(false);
    await waitForAudioFlow(a, b);
    await waitForAudioFlow(b, a);

    // Open call view from elsewhere in the Lounge returns to the conversation.
    await goTo(a.page, `/community/${communityId}`);
    await expect(callBar(a.page)).toBeVisible({ timeout: 20_000 });
    await callBar(a.page).getByRole('button', { name: /^Open call view, / }).click();
    await expect(a.page).toHaveURL(new RegExp(`#/direct-messages/${dmGroupId}$`));
    await expect(roomControls(a.page)).toBeVisible({ timeout: 20_000 });
    await expect(callBar(a.page)).toHaveCount(0);
  });
});
