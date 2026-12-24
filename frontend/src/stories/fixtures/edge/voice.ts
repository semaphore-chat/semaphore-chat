/**
 * Edge-case fixture helpers for the VOICE & PERMISSIONS story area
 * (`stories/edge/voice/EdgeVoice*.stories.tsx`).
 *
 * Kept in a plain `.ts` file (components built with `createElement`, no JSX)
 * so this module never trips `react-refresh/only-export-components`.
 *
 * Three pieces:
 *
 * 1. `createMediaRoom()` — a richer variant of `fixtures/fakeRoom.ts`'s
 *    fake LiveKit `Room`. That stub returns `undefined` from every
 *    `getTrackPublication()`, which the app reads as "mic off" for every
 *    participant (so the base `VoiceConnected` story shows everyone muted).
 *    This one publishes *trackless* publications (`{ source, isMuted,
 *    track: undefined }`) per participant, exactly the fields
 *    `useParticipantTracks` / `useLocalMediaState` / `VideoTiles` read, plus
 *    `isSpeaking` (read once by `useSpeakingDetection` for remote
 *    participants) and a `metadata` JSON carrying `isDeafened` (same shape
 *    LiveKit participant metadata has in production). Every other consumer
 *    (`AudioRenderer`, `useDeafenEffect`, `useTrackSubscription`, ...)
 *    guards on `publication.track` / `instanceof RemoteTrackPublication` and
 *    skips these, so nothing tries to play audio.
 *
 *    With #443's Stage/Float/Dock redesign this room also drives the NEW
 *    voice UI: the embedded stage (`VideoTiles` in `CommunityPage` /
 *    `MobileChatPanel` whenever connected to the viewed voice channel, and
 *    the DM `StageSplit` on desktop) renders one tile per participant — an
 *    avatar tile for anyone with no camera/screen — and the desktop/tablet
 *    `FloatCard` (via `useFloatTileSelection`) picks a single active-speaker
 *    tile. Remote personas marked `speaking` are reported as LiveKit active
 *    speakers for that selection (see `createMediaRoom`).
 *
 *    Camera / screen-share publications that are actually *watched* get a
 *    stand-in `track` whose `attach(videoEl)` plays a canvas-generated
 *    MediaStream visibly labelled "SIMULATED" — there is no real remote
 *    media in the sandbox, so this is the most honest thing a static
 *    screenshot can show. Unwatched remote video renders the app's real
 *    "Click to watch" placeholder tile (no media needed at all).
 *
 *    NOT fakeable: the LOCAL speaking indicator (driven by real AudioContext
 *    analysis of a mic MediaStreamTrack).
 *
 * 2. `createControllableSocket()` + `FireServerEvent` — a fake socket.io
 *    client that remembers listeners so a story can deliver a real-shaped
 *    server event (e.g. `dmVoiceCallStarted`) through the app's own
 *    `useSocketHub` → event bus → `IncomingCallListener` path.
 *
 * 3. Permission helpers — community role presets copied verbatim from
 *    `backend/src/roles/default-roles.config.ts`, and handlers for the
 *    `/api/roles/my/{community,channel}` endpoints (channel roles are the
 *    community roles on the real backend — `getUserRolesForChannel`).
 */
import { createElement, type ReactNode } from 'react';
import { http, HttpResponse, type HttpHandler } from 'msw';
import type { LocalParticipant, Participant, RemoteParticipant, Room } from 'livekit-client';
import type {
  
  RoleDto,
  VoicePresenceUserDto,
} from '../../../api-client/types.gen';
import { SocketContext } from '../../../utils/SocketContext';
import { RoomContext } from '../../../contexts/RoomContextDef';
import { SpeakingProvider } from '../../../contexts/SpeakingContext';
import { SandboxShell } from '../SandboxShell';
import { StoryRoutes } from '../StoryRoutes';
import { makeHandlers } from '../handlers';
import { timeAgo } from '../rng';
import { buildScenario } from '../builder';
import { colorFor } from '../avatars';
import type { LadleStoryComponent } from '../screenStory';
import { VoiceSessionType, type VoiceState } from '../../../contexts/VoiceContext';
import type { Scenario, ScenarioCommunity, ScenarioUser } from '../types';

// ─────────────────────────────────────────────────────────────────────────
// Scenario
// ─────────────────────────────────────────────────────────────────────────

/**
 * 30 users, and EVERY user a member of community-1 (the builder picks a
 * random 6..N subset, too few for a 25-person voice channel that should
 * only contain community members).
 */
function withAllUsersInFirstCommunity(scenario: Scenario): Scenario {
  const community = scenario.communities[0];
  const memberRole = scenario.rolesByCommunity[community.id].find((r) => r.name === 'Member')!;
  const existing = scenario.membershipsByCommunity[community.id];
  const missing = scenario.users.filter((u) => !community.memberIds.includes(u.id));
  const added = missing.map((u, i) => ({
    id: `membership-${community.id}-x${i}`,
    userId: u.id,
    communityId: community.id,
    joinedAt: timeAgo(60 * 24 * (10 + i)),
    roles: [memberRole],
    user: u as never,
  }));
  return {
    ...scenario,
    communities: scenario.communities.map((c, i) =>
      i === 0 ? { ...c, memberIds: [...c.memberIds, ...missing.map((u) => u.id)] } : c,
    ),
    membershipsByCommunity: { ...scenario.membershipsByCommunity, [community.id]: [...existing, ...added] },
  };
}

export const edgeVoiceScenario: Scenario = withAllUsersInFirstCommunity(
  buildScenario({ seed: 'edge-voice', userCount: 30, meOverrides: { role: 'OWNER' } }),
);
export const edgeCommunity: ScenarioCommunity = edgeVoiceScenario.communities[0];
export const edgeGeneral = edgeCommunity.channels.find((c) => c.name === 'general')!;
export const edgeVoiceChannel = edgeCommunity.channels.find((c) => c.type === 'VOICE')!;

/** Other users (never `me`), in a stable order, first `n`. */
export function others(scenario: Scenario, n: number): ScenarioUser[] {
  return scenario.users.slice(0, n);
}

// ─────────────────────────────────────────────────────────────────────────
// Voice presence (REST shape — `VoicePresenceUserDto`)
// ─────────────────────────────────────────────────────────────────────────

export interface VoicePersona {
  user: ScenarioUser;
  /** Mic publication present + unmuted. Default true. */
  micOn?: boolean;
  speaking?: boolean;
  deafened?: boolean;
  /** Server-muted by a moderator (REST presence / WS only — not in LiveKit metadata). */
  serverMuted?: boolean;
  camera?: boolean;
  screen?: boolean;
}

/** REST voice-presence rows for a channel, mirroring what the backend's Redis-backed presence returns. */
export function withChannelPresence(scenario: Scenario, channelId: string, personas: VoicePersona[]): Scenario {
  const list: VoicePresenceUserDto[] = personas.map((p, i) => ({
    id: p.user.id,
    username: p.user.username,
    displayName: p.user.displayName ?? undefined,
    avatarUrl: p.user.avatarUrl ?? undefined,
    joinedAt: timeAgo(90 - i * 3),
    isDeafened: !!p.deafened,
    isServerMuted: !!p.serverMuted,
  }));
  return { ...scenario, voicePresenceByChannel: { ...scenario.voicePresenceByChannel, [channelId]: list } };
}

// ─────────────────────────────────────────────────────────────────────────
// Fake LiveKit room with media state
// ─────────────────────────────────────────────────────────────────────────

type Handler = (...args: unknown[]) => void;

class Emitter {
  private handlers = new Map<string, Set<Handler>>();
  /**
   * Events whose latest payload is replayed to every new listener (shortly
   * after it subscribes). Used for `activeSpeakersChanged`: the real Room
   * emits it whenever the speaker set changes, but in a static story nothing
   * ever changes, so a late subscriber (the float card mounts after the
   * layout) would otherwise never learn who's talking.
   */
  private sticky = new Map<string, unknown[]>();
  on = (event: string, handler: Handler): this => {
    if (!this.handlers.has(event)) this.handlers.set(event, new Set());
    this.handlers.get(event)!.add(handler);
    const replay = this.sticky.get(event);
    if (replay) {
      setTimeout(() => {
        if (this.handlers.get(event)?.has(handler)) handler(...replay);
      }, 50);
    }
    return this;
  };
  setSticky = (event: string, ...args: unknown[]): void => {
    this.sticky.set(event, args);
  };
  off = (event: string, handler: Handler): this => {
    this.handlers.get(event)?.delete(handler);
    return this;
  };
  once = (event: string, handler: Handler): this => this.on(event, handler);
}

/**
 * A stand-in video "track": `attach(videoEl)` plays a canvas-drawn stream
 * clearly labelled as simulated (no real media exists in the sandbox).
 */
function simulatedVideoTrack(label: string, kind: 'camera' | 'screen', key: string) {
  let stream: MediaStream | null = null;
  let timer: ReturnType<typeof setInterval> | null = null;
  const draw = (ctx: CanvasRenderingContext2D, w: number, h: number, tick: number) => {
    const c1 = colorFor(key);
    const c2 = colorFor(`${key}:2`);
    const g = ctx.createLinearGradient(0, 0, w, h);
    g.addColorStop(0, kind === 'screen' ? '#1e2230' : c1);
    g.addColorStop(1, kind === 'screen' ? '#2d3448' : c2);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, w, h);
    if (kind === 'screen') {
      // A crude "desktop": window chrome + code-ish lines.
      ctx.fillStyle = '#3b4258';
      ctx.fillRect(40, 40, w - 80, 28);
      ctx.fillStyle = '#12151f';
      ctx.fillRect(40, 68, w - 80, h - 120);
      for (let i = 0; i < 9; i++) {
        ctx.fillStyle = ['#7aa2f7', '#9ece6a', '#e0af68', '#bb9af7'][i % 4];
        ctx.fillRect(64, 92 + i * 22, 80 + ((i * 97) % (w - 260)), 8);
      }
    } else {
      ctx.fillStyle = 'rgba(255,255,255,0.25)';
      ctx.beginPath();
      ctx.arc(w / 2, h * 0.42, h * 0.2, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillRect(w / 2 - h * 0.3, h * 0.66, h * 0.6, h * 0.4);
    }
    ctx.fillStyle = 'rgba(0,0,0,0.55)';
    ctx.fillRect(0, h - 34, w, 34);
    ctx.fillStyle = '#fff';
    ctx.font = '600 16px Roboto, Arial, sans-serif';
    ctx.fillText(`SIMULATED ${kind === 'screen' ? 'SCREEN SHARE' : 'CAMERA'} · ${label}`, 12, h - 12);
    // A moving dot so captureStream keeps emitting frames.
    ctx.fillStyle = '#ff5252';
    ctx.beginPath();
    ctx.arc(w - 18, 18, 6 + (tick % 2), 0, Math.PI * 2);
    ctx.fill();
  };
  return {
    kind: 'video',
    attach(el: HTMLMediaElement) {
      if (!stream) {
        const canvas = document.createElement('canvas');
        canvas.width = 640;
        canvas.height = 360;
        const ctx = canvas.getContext('2d')!;
        let tick = 0;
        draw(ctx, canvas.width, canvas.height, tick);
        timer = setInterval(() => draw(ctx, canvas.width, canvas.height, ++tick), 250);
        stream = canvas.captureStream(4);
      }
      el.muted = true;
      el.srcObject = stream;
      return el;
    },
    detach(el?: HTMLMediaElement) {
      if (el) el.srcObject = null;
      if (timer) clearInterval(timer);
      timer = null;
      stream = null;
      return el ? [el] : [];
    },
  };
}

interface FakePublication {
  source: string;
  kind: 'audio' | 'video';
  trackSid: string;
  trackName: string;
  isMuted: boolean;
  isSubscribed: boolean;
  track: ReturnType<typeof simulatedVideoTrack> | undefined;
}

function mediaParticipant(persona: VoicePersona, watched: { camera: boolean; screen: boolean }): Participant {
  const emitter = new Emitter();
  const { user } = persona;
  const name = user.displayName || user.username;
  const pubs = new Map<string, FakePublication>();
  const mk = (source: string, kind: 'audio' | 'video', track?: FakePublication['track']): FakePublication => ({
    source,
    kind,
    trackSid: `TR_${user.id}_${source}`,
    trackName: source,
    isMuted: false,
    isSubscribed: !!track,
    track,
  });
  if (persona.micOn !== false) pubs.set('microphone', mk('microphone', 'audio'));
  if (persona.camera) {
    pubs.set('camera', mk('camera', 'video', watched.camera ? simulatedVideoTrack(name, 'camera', user.id) : undefined));
  }
  if (persona.screen) {
    pubs.set(
      'screen_share',
      mk('screen_share', 'video', watched.screen ? simulatedVideoTrack(name, 'screen', `${user.id}:screen`) : undefined),
    );
  }
  const bySid = (kind?: 'audio' | 'video') =>
    new Map(Array.from(pubs.values()).filter((p) => !kind || p.kind === kind).map((p) => [p.trackSid, p]));

  return {
    identity: user.id,
    name,
    metadata: persona.deafened ? JSON.stringify({ isDeafened: true }) : undefined,
    isSpeaking: !!persona.speaking,
    audioTrackPublications: bySid('audio'),
    videoTrackPublications: bySid('video'),
    // Left empty on purpose: `useTrackSubscription` iterates this to call
    // `setSubscribed()` on real RemoteTrackPublications — none exist here.
    trackPublications: new Map(),
    getTrackPublication: (source: string) => pubs.get(source),
    getTrackPublications: () => [],
    setMicrophoneEnabled: async () => undefined,
    setCameraEnabled: async () => undefined,
    on: emitter.on,
    off: emitter.off,
    once: emitter.once,
  } as unknown as Participant;
}

/**
 * A fake connected Room. `watched` lists remote user ids whose camera /
 * screen share the viewer is watching (must match `voiceState.watchingCameras`
 * / `watchingScreenShares`). The local participant's own video is always
 * "attached" (that's how the real app behaves: local tiles show by default).
 *
 * Active speakers: the remote personas marked `speaking` (in order) are
 * delivered as LiveKit's `activeSpeakersChanged` event to whoever subscribes
 * — only the float card's `useFloatTileSelection` does, to pick the
 * active-speaker tile. (The local user is excluded, matching the float
 * card's anti-flap rule, and because local speaking isn't fakeable anyway.)
 */
export function createMediaRoom(
  me: VoicePersona,
  remotes: VoicePersona[],
  watched: { cameras?: string[]; screens?: string[] } = {},
  /** The local participant's LiveKit ConnectionQuality (voice bar signal bars). */
  connectionQuality: 'excellent' | 'good' | 'poor' | 'lost' | 'unknown' = 'excellent',
): Room {
  const emitter = new Emitter();
  const remoteParticipants = new Map<string, RemoteParticipant>();
  remotes
    .filter((p) => p.user.id !== me.user.id)
    .forEach((p) =>
      remoteParticipants.set(
        p.user.id,
        mediaParticipant(p, {
          camera: !!watched.cameras?.includes(p.user.id),
          screen: !!watched.screens?.includes(p.user.id),
        }) as unknown as RemoteParticipant,
      ),
    );
  const speakers = remotes
    .filter((p) => p.speaking && p.user.id !== me.user.id)
    .map((p) => remoteParticipants.get(p.user.id)!);
  if (speakers.length > 0) emitter.setSticky('activeSpeakersChanged', speakers);
  const localParticipant = mediaParticipant(me, { camera: true, screen: true }) as unknown as LocalParticipant;
  (localParticipant as unknown as { connectionQuality: string }).connectionQuality = connectionQuality;
  return {
    localParticipant,
    remoteParticipants,
    on: emitter.on,
    off: emitter.off,
    once: emitter.once,
  } as unknown as Room;
}

// ─────────────────────────────────────────────────────────────────────────
// Controllable fake socket
// ─────────────────────────────────────────────────────────────────────────

export interface ControllableSocket {
  on: (event: string, handler: Handler) => void;
  off: (event: string, handler: Handler) => void;
  once: (event: string, handler: Handler) => void;
  emit: (event: string, ...args: unknown[]) => void;
  connected: boolean;
  id: string;
  /** Deliver a server → client event to every registered listener. Returns how many listeners got it. */
  fire: (event: string, payload: unknown) => number;
  listenerCount: (event: string) => number;
}

/** `VoiceProvider` seed for "connected to this community voice channel". */
export function channelVoiceState(
  channel: { id: string; name: string; communityId: string; isPrivate?: boolean },
  extra: Partial<VoiceState> = {},
): Partial<VoiceState> {
  return {
    isConnected: true,
    // Pin the float card's collapsed state (otherwise lazily restored from
    // localStorage, i.e. whatever the last story/drag left behind).
    pipCollapsed: false,
    contextType: VoiceSessionType.Channel,
    currentChannelId: channel.id,
    channelName: channel.name,
    communityId: channel.communityId,
    isPrivate: !!channel.isPrivate,
    createdAt: timeAgo(25),
    ...extra,
  };
}

/** `VoiceProvider` seed for "connected to this DM's call". */
export function dmVoiceState(dmGroupId: string, dmGroupName: string, extra: Partial<VoiceState> = {}): Partial<VoiceState> {
  return {
    isConnected: true,
    pipCollapsed: false,
    contextType: VoiceSessionType.Dm,
    currentDmGroupId: dmGroupId,
    dmGroupName,
    ...extra,
  };
}

// ─────────────────────────────────────────────────────────────────────────
// Story assembly
// ─────────────────────────────────────────────────────────────────────────

export interface EdgeScreenOptions {
  path: string;
  voiceState?: Partial<VoiceState>;
  room?: Room;
  socket?: ControllableSocket;
  /** Rendered next to the routes, INSIDE the fake room/socket providers. */
  overlay?: ReactNode;
  extraHandlers?: HttpHandler[];
}

/**
 * Like `defineScreen`, but optionally shadows `AuthenticatedShell`'s
 * RoomContext (null in the sandbox) with a fake room and its SocketContext
 * with a controllable socket — both must sit in `SandboxShell`'s children
 * slot to be *inside* the real providers.
 */
/**
 * `useVoicePresenceHeartbeat` POSTs these every ~30s while connected (and
 * once on mount); the base handlers don't cover them. Shapes per
 * `voice-presence.controller.ts` / `dm-voice-presence.controller.ts`.
 */
const voiceHeartbeatHandlers: HttpHandler[] = [
  http.post('/api/channels/:channelId/voice-presence/refresh', ({ params }) =>
    HttpResponse.json(
      { success: true, message: 'Presence refreshed successfully', channelId: String(params.channelId) },
      { status: 201 },
    )),
  http.post('/api/dm-groups/:dmGroupId/voice-presence/refresh', ({ params }) =>
    HttpResponse.json(
      { success: true, message: 'DM presence refreshed successfully', dmGroupId: String(params.dmGroupId) },
      { status: 201 },
    )),
];

export function defineEdgeScreen(scenario: Scenario, options: EdgeScreenOptions): LadleStoryComponent {
  const { path, voiceState, room, socket, overlay, extraHandlers } = options;
  const Story: LadleStoryComponent = () => {
    let tree: ReactNode = createElement(
      'div',
      { style: { display: 'contents' } },
      createElement(StoryRoutes),
      overlay ?? null,
    );
    if (room) {
      // A second SpeakingProvider, INSIDE the fake room, so speaking state is
      // computed from it (AuthenticatedShell's one sits above and sees null).
      tree = createElement(
        RoomContext.Provider,
        { value: { room, setRoom: () => {}, getRoom: () => room } },
        createElement(SpeakingProvider, null, tree),
      );
    }
    if (socket) {
      tree = createElement(SocketContext.Provider, { value: { socket: socket as never, isConnected: true } }, tree);
    }
    return createElement(SandboxShell, { path, voiceState }, tree);
  };
  // The classic voice screens.
  Story.msw = makeHandlers(scenario, {
    extraHandlers: [...(extraHandlers ?? []), ...voiceHeartbeatHandlers],
  });
  Story.path = path;
  return Story;
}

// ─────────────────────────────────────────────────────────────────────────
// Permissions
// ─────────────────────────────────────────────────────────────────────────

type Action = RoleDto['actions'][number];

/** `DEFAULT_MEMBER_ROLE` (backend/src/roles/default-roles.config.ts). */
export const MEMBER_ACTIONS: Action[] = [
  'READ_COMMUNITY', 'READ_CHANNEL', 'READ_MEMBER', 'READ_MESSAGE', 'CREATE_MESSAGE', 'ATTACH_FILES',
  'JOIN_CHANNEL', 'SPEAK', 'VIDEO', 'SCREEN_SHARE',
  'CREATE_REACTION', 'DELETE_REACTION', 'READ_ALIAS_GROUP', 'READ_ALIAS_GROUP_MEMBER', 'CAPTURE_REPLAY',
  'READ_SOUNDBOARD_SOUND',
];

/** `DEFAULT_ADMIN_ROLE` ("Community Admin"). */
export const ADMIN_ACTIONS: Action[] = [
  'UPDATE_COMMUNITY', 'DELETE_COMMUNITY', 'READ_COMMUNITY', 'CREATE_CHANNEL', 'UPDATE_CHANNEL', 'DELETE_CHANNEL',
  'READ_CHANNEL', 'JOIN_CHANNEL', 'SPEAK', 'VIDEO', 'SCREEN_SHARE', 'MANAGE_CHANNEL_PERMISSIONS',
  'MANAGE_WEBHOOKS', 'CREATE_MEMBER', 'UPDATE_MEMBER', 'DELETE_MEMBER', 'READ_MEMBER',
  'CREATE_MESSAGE', 'ATTACH_FILES', 'DELETE_MESSAGE', 'READ_MESSAGE', 'CREATE_ROLE', 'UPDATE_ROLE', 'DELETE_ROLE', 'READ_ROLE',
  'CREATE_INVITE', 'DELETE_INVITE', 'CREATE_ALIAS_GROUP', 'UPDATE_ALIAS_GROUP', 'DELETE_ALIAS_GROUP',
  'READ_ALIAS_GROUP', 'CREATE_ALIAS_GROUP_MEMBER', 'DELETE_ALIAS_GROUP_MEMBER', 'READ_ALIAS_GROUP_MEMBER',
  'UPDATE_ALIAS_GROUP_MEMBER', 'MANAGE_EMOJIS', 'CREATE_REACTION', 'DELETE_REACTION', 'CAPTURE_REPLAY',
  'BAN_USER', 'KICK_USER', 'TIMEOUT_USER', 'UNBAN_USER', 'PIN_MESSAGE', 'UNPIN_MESSAGE', 'DELETE_ANY_MESSAGE',
  'VIEW_BAN_LIST', 'VIEW_MODERATION_LOGS', 'MUTE_PARTICIPANT', 'CREATE_SOUNDBOARD_SOUND',
  'DELETE_SOUNDBOARD_SOUND', 'READ_SOUNDBOARD_SOUND',
];

/** Nest's default RbacGuard rejection (guard returns false → ForbiddenException). */
export function forbidden(method: 'get' | 'post', path: string): HttpHandler {
  return http[method](path, () =>
    HttpResponse.json({ message: 'Forbidden resource', error: 'Forbidden', statusCode: 403 }, { status: 403 }));
}

// ─────────────────────────────────────────────────────────────────────────
// Messages + message-actions interaction
// ─────────────────────────────────────────────────────────────────────────
