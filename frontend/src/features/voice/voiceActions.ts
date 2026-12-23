// LiveKit (livekit-client) is heavyweight (~large chunk with hls.js-adjacent
// media deps) and previously loaded eagerly for every user via this static
// import, even users who never join voice. Only TYPES are imported here now
// — the runtime module is dynamically imported inside connectToLiveKitRoom(),
// the single place a Room is constructed, so the bytes only download when a
// user actually joins a voice/DM call (see PR-11 bundle splitting).
import type { Room, DisconnectReason, Track, VideoCaptureOptions, AudioCaptureOptions } from "livekit-client";
import {
  VoiceSessionType,
  VoiceActionType,
  VoiceEndReason,
  VoiceFailureKind,
  type VoiceAction,
  type VoiceJoinTarget,
  type VoiceState,
} from "../../contexts/VoiceContext";
import { livekitControllerGenerateToken, livekitControllerGenerateDmToken, voicePresenceControllerJoinPresence, voicePresenceControllerLeavePresence, voicePresenceControllerRefreshPresence, voicePresenceControllerUpdateDeafenState, dmVoicePresenceControllerUpdateDmDeafenState, soundboardControllerPlaySound, soundboardControllerStopSound } from "../../api-client/sdk.gen";
import { queryClient } from "../../queryClient";

import { getScreenShareSettings, DEFAULT_SCREEN_SHARE_SETTINGS } from "../../utils/screenShareState";
import { getScreenShareAudioConfig } from "../../utils/screenShareResolution";
import { getMicPublishDefaults, type MicQuality } from "../../utils/voiceQuality";
import { publishScreenShare } from "./screenSharePublish";
import { logger } from "../../utils/logger";
import { isElectron } from "../../utils/platform";
import { getCachedItem, setCachedItem, removeCachedItem } from "../../utils/storage";
import { getAccessToken, getAccessTokenUserId } from "../../utils/tokenService";
import { fetchWithSession } from "../../utils/authenticatedFetch";
import { getApiUrl } from "../../config/env";
import { playSound, Sounds } from "../../hooks/useSound";
import { setUpdateDeferred } from "../../utils/swUpdate";
import { cancelVoiceReconnect } from "./reconnectControl";
import { chooseCallMicMuted, getCallMicChoice, isCallMicMuted, resetCallMicChoice, setCallMicMuted, setMicTurnedOff } from "./callMic";
import { classifyJoinFailure, joinErrorMessage } from "./joinFailure";
import { recordJoinAttempt, recentlyMediaUnreachable, setJoinAttemptIce, type JoinAttempt } from "./joinAttemptLog";
import { reportJoinFailure } from "./joinFailureReport";
import { getIceSummary } from "./iceSummary";
import { TRACK_SOURCE } from "./livekitEvents";
import { soundEvents, soundEventPlayer } from "./soundEventPlayer";
import { soundboardGrantAllows } from "./soundboardGrant";
import { ErrorCode } from "@semaphore-chat/shared";
import { getSoundboardVolume } from "./soundboardVolume";
import { isVoiceTestHookEnabled, type VoiceTestHookWindow } from "./voiceTestHooks.types";
import { DEVICE_PREFERENCES_CHANGED_EVENT } from './devicePreferencesEvent';

// Storage key must match useDeviceSettings.ts
const DEVICE_PREFERENCES_KEY = 'semaphore_device_preferences';
// Storage key must match useVoiceSettings.ts
const VOICE_SETTINGS_KEY = 'semaphore_voice_settings';
// Storage key for voice connection recovery
const VOICE_CONNECTION_KEY = 'semaphore_voice_connection';
// Connection state expires after 5 minutes (used for recovery on page refresh)
const CONNECTION_EXPIRY_MS = 5 * 60 * 1000;
/** How long a hang-up waits for the REST presence leave before aborting it. */
export const LEAVE_REST_TIMEOUT_MS = 3000;
/** How long a join waits for the REST presence registration before moving on. */
export const JOIN_PRESENCE_TIMEOUT_MS = 5000;
/** How long a join waits for the microphone before joining muted. */
export const MIC_ENABLE_TIMEOUT_MS = 5000;
/** How long a join waits for the LiveKit token before failing. */
export const TOKEN_REQUEST_TIMEOUT_MS = 15_000;
/** When to read the ICE path during a connect: LiveKit closes the peer connections at 15 s. */
export const ICE_DURING_CONNECT_MS = [5_000, 12_000];
/** How long after a reconnect the microphone may take to come back (LiveKit's publish timeout is 10 s). */
export const MIC_RESTORE_WAIT_MS = 12_000;

// =============================================================================
// PENDING JOIN (one join at a time; a hang-up cancels it)
// =============================================================================

/**
 * The join in flight, if any. Only one runs at a time: a second join while
 * one is pending (a double-click on a channel row) is ignored, and a hang-up
 * while "Connecting…" cancels it (`room.disconnect()` aborts `room.connect()`).
 */
export interface PendingJoin {
  /** 'user' = a join the user started; 'rejoin' = an automatic rejoin after a drop. */
  kind: 'user' | 'rejoin';
  channelId?: string;
  dmGroupId?: string;
  cancelled: boolean;
  /** The Room being connected, once constructed. */
  room: Room | null;
  /** Aborted with the join, to stop a request it is waiting on. */
  abort: AbortController;
}

let pendingJoin: PendingJoin | null = null;

/** Thrown inside a join once it has been cancelled; never escapes the join. */
class JoinCancelledError extends Error {
  constructor() {
    super('Voice join cancelled');
    this.name = 'JoinCancelledError';
  }
}

export function getPendingJoin(): PendingJoin | null {
  return pendingJoin;
}

/**
 * Claim the single join slot. Returns null when a join is already pending
 * (the caller should do nothing), except that a user join takes over from an
 * automatic rejoin (cancelling it): the user picked where they want to be.
 */
export function beginJoin(target: Omit<PendingJoin, 'cancelled' | 'room' | 'abort'>): PendingJoin | null {
  if (pendingJoin) {
    if (target.kind === 'user' && pendingJoin.kind === 'rejoin') {
      cancelPendingJoin();
    } else {
      logger.info('[Voice] A join is already in progress; ignoring this one');
      return null;
    }
  }
  pendingJoin = { ...target, cancelled: false, room: null, abort: new AbortController() };
  return pendingJoin;
}

export function endJoin(join: PendingJoin): void {
  if (pendingJoin === join) {
    pendingJoin = null;
  }
}

/** Cancel the pending join, if any (aborting its room.connect()). */
export function cancelPendingJoin(): PendingJoin | null {
  const join = pendingJoin;
  if (!join) return null;
  pendingJoin = null;
  join.cancelled = true;
  join.abort.abort();
  if (join.room) {
    logger.info('[Voice] Cancelling the pending join');
    void join.room.disconnect().catch(() => {});
  }
  return join;
}

function throwIfCancelled(join: PendingJoin | undefined): void {
  if (join?.cancelled) {
    throw new JoinCancelledError();
  }
}

/**
 * A LiveKit token request with a time limit (and stopped with its join): on a dead network it would otherwise
 * hold the only join slot until a hang-up. The timeout is a TypeError like any other unreachable API, so it
 * classifies as ServerUnreachable and an automatic rejoin goes on. Rejects even if `request` ignores the signal.
 */
async function requestVoiceToken<T>(join: PendingJoin, request: (signal: AbortSignal) => Promise<T>): Promise<T> {
  const controller = new AbortController();
  const abort = () => controller.abort();
  const timer = setTimeout(abort, TOKEN_REQUEST_TIMEOUT_MS);
  join.abort.signal.addEventListener('abort', abort);
  const aborted = new Promise<never>((_, reject) => {
    controller.signal.addEventListener('abort', () => reject(new TypeError('The voice token request timed out')));
  });
  try {
    // `aborted` listens first, so it wins over the request's own abort error.
    return await Promise.race([request(controller.signal), aborted]);
  } finally {
    clearTimeout(timer);
    join.abort.signal.removeEventListener('abort', abort);
  }
}

// =============================================================================
// MICROPHONE INTENT (for a mic enable that settles after its timeout)
// =============================================================================

/**
 * The mic state the user last asked for per room (toggle / undeafen). A join
 * whose mic enable times out tells the user they joined muted; if the enable
 * then succeeds late, the mic is turned off again unless the user has since
 * unmuted on purpose.
 */
const micIntent = new WeakMap<Room, boolean>();

function noteMicIntent(room: Room, enabled: boolean): void {
  micIntent.set(room, enabled);
}

interface DevicePreferences {
  audioInputDeviceId: string;
  audioOutputDeviceId: string;
  videoInputDeviceId: string;
}

interface VoiceSettings {
  inputMode: 'voice_activity' | 'push_to_talk';
  pushToTalkKey: string;
  pushToTalkKeyDisplay: string;
  echoCancellation?: boolean;
  noiseSuppression?: boolean;
  autoGainControl?: boolean;
  voiceIsolation?: boolean;
  micQuality?: MicQuality;
}

// Exported for use by useVoiceRecovery hook
export interface SavedVoiceConnection {
  /**
   * The signed-in user who was connected. Recovery ignores a record of
   * another user, or one without this field (saved before it existed).
   */
  userId?: string;
  contextType: VoiceSessionType;
  channelId?: string;
  channelName?: string;
  communityId?: string;
  isPrivate?: boolean;
  createdAt?: string;
  dmGroupId?: string;
  dmGroupName?: string;
  /**
   * Mic was off when last seen (joined muted, or muted since), so a recovery
   * rejoin keeps it off. Absent in records saved before this field existed:
   * treated as unmuted (the old behaviour).
   */
  micMuted?: boolean;
  timestamp: number;
}

function saveConnectionState(connection: Omit<SavedVoiceConnection, 'timestamp' | 'userId'>) {
  const savedConnection: SavedVoiceConnection = {
    ...connection,
    userId: getAccessTokenUserId() ?? undefined,
    timestamp: Date.now(),
  };
  setCachedItem(VOICE_CONNECTION_KEY, savedConnection);
  logger.info('[Voice] Saved connection state for recovery:', savedConnection);
}

/**
 * Keep the saved connection's mic state current (it changes after the join:
 * mute toggles, deafen, push-to-talk, server mute). Keeps the original
 * timestamp; no-op when nothing is saved.
 */
function updateSavedMicMuted(micMuted: boolean) {
  const saved = getCachedItem<SavedVoiceConnection>(VOICE_CONNECTION_KEY);
  if (!saved || saved.micMuted === micMuted) return;
  setCachedItem(VOICE_CONNECTION_KEY, { ...saved, micMuted });
}

/** The call's mic state, for a rejoin (dropped call) and a recovery rejoin (reload). */
function rememberMicMuted(muted: boolean) {
  setCallMicMuted(muted);
  updateSavedMicMuted(muted);
}

/** A mute or unmute pressed while there is no working mic: the rejoin applies it. */
function chooseMicMuted(muted: boolean) {
  chooseCallMicMuted(muted);
  updateSavedMicMuted(muted);
}

/** No room, a dead one, or a rejoin still under way: the mic can't say what the user wants. */
function isRejoining(room: Room | null, state: VoiceState): boolean {
  return !room || room.state === 'disconnected' || !!state.reconnect;
}

/** LiveKit protocol `TrackSource.MICROPHONE` (canPublishSources holds protocol values). */
const PROTOCOL_TRACK_SOURCE_MICROPHONE = 2;

/**
 * Whether the token lets this participant publish a microphone. The backend
 * (publishGrantFor) sends `canPublish: false` with no SPEAK, or a
 * `canPublishSources` list without MICROPHONE when only some sources are
 * allowed. Unknown permissions count as allowed.
 */
export function canPublishMicrophone(
  permissions: { canPublish?: boolean; canPublishSources?: readonly number[] } | undefined,
): boolean {
  if (!permissions) return true;
  if (permissions.canPublish === false) return false;
  const sources = permissions.canPublishSources;
  if (sources && sources.length > 0 && !sources.includes(PROTOCOL_TRACK_SOURCE_MICROPHONE)) return false;
  return true;
}

function clearConnectionState() {
  removeCachedItem(VOICE_CONNECTION_KEY);
  logger.info('[Voice] Cleared saved connection state');
}

export function getSavedConnection(): SavedVoiceConnection | null {
  const saved = getCachedItem<SavedVoiceConnection>(VOICE_CONNECTION_KEY);
  if (!saved) return null;

  const age = Date.now() - saved.timestamp;
  if (age > CONNECTION_EXPIRY_MS) {
    logger.info('[Voice] Saved connection expired (age:', age, 'ms)');
    removeCachedItem(VOICE_CONNECTION_KEY);
    return null;
  }

  return saved;
}

export { clearConnectionState as clearSavedConnection };

function getAudioCaptureOptions(): AudioCaptureOptions {
  const settings = getCachedItem<VoiceSettings>(VOICE_SETTINGS_KEY);
  return {
    echoCancellation: settings?.echoCancellation ?? true,
    noiseSuppression: settings?.noiseSuppression ?? true,
    autoGainControl: settings?.autoGainControl ?? true,
    voiceIsolation: settings?.voiceIsolation ?? false,
  };
}

/**
 * Room options. Exported for tests.
 *
 * - adaptiveStream: subscribers ask the SFU for the simulcast layer that fits
 *   the element a video is rendered in, and pause video nobody can see, so
 *   tiles get low layers and a focused share the top one
 *   (screenShareViewQuality.ts covers a share larger than the viewer's screen).
 * - dynacast: publishers stop encoding layers nobody subscribes to, so the
 *   uncapped top layer of a screen share costs nothing until someone watches it.
 * - publishDefaults: the mic bitrate/DTX/RED from Settings → Voice & Video.
 *   Screen shares pass their own encoding (screenSharePublish.ts).
 */
export function getRoomOptions() {
  const settings = getCachedItem<VoiceSettings>(VOICE_SETTINGS_KEY);
  return {
    adaptiveStream: true,
    dynacast: true,
    publishDefaults: getMicPublishDefaults(settings?.micQuality),
  };
}

/** Deps passed to each voice action */
interface VoiceActionDeps {
  dispatch: React.Dispatch<VoiceAction>;
  getVoiceState: () => VoiceState;
  getRoom: () => Room | null;
  setRoom: (room: Room | null) => void;
  showNotification?: (message: string, severity?: 'error' | 'warning') => void;
}

function dispatchSelectedDevice(
  dispatch: React.Dispatch<VoiceAction>,
  kind: MediaDeviceKind,
  deviceId: string
) {
  if (kind === 'audioinput') {
    dispatch({ type: VoiceActionType.SetSelectedAudioInputId, payload: deviceId });
  } else if (kind === 'audiooutput') {
    dispatch({ type: VoiceActionType.SetSelectedAudioOutputId, payload: deviceId });
  } else if (kind === 'videoinput') {
    dispatch({ type: VoiceActionType.SetSelectedVideoInputId, payload: deviceId });
  }
}

/**
 * Handle OS-level device changes (plug/unplug) during an active call.
 *
 * livekit-client's built-in devicechange handling follows OS-default changes,
 * but on Chromium it never moves audio input off a device that was unplugged,
 * and it never returns to a preferred device that was plugged back in (#346).
 * This runs after LiveKit's own handler (it fires on RoomEvent.MediaDevicesChanged,
 * which LiveKit emits once its handling is done).
 */
async function handleMediaDevicesChanged(
  room: Room,
  dispatch: React.Dispatch<VoiceAction>
) {
  if (room.state !== 'connected') return;

  try {
    const prefs = getCachedItem<DevicePreferences>(DEVICE_PREFERENCES_KEY);
    const devices = await navigator.mediaDevices.enumerateDevices();

    const kinds: { kind: MediaDeviceKind; preferred: string | undefined }[] = [
      { kind: 'audioinput', preferred: prefs?.audioInputDeviceId },
      { kind: 'audiooutput', preferred: prefs?.audioOutputDeviceId },
    ];

    for (const { kind, preferred } of kinds) {
      const available = devices.filter(d => d.kind === kind);
      if (available.length === 0) continue;

      const active = room.getActiveDevice(kind);

      // The user's preferred device was plugged back in — return to it
      if (preferred && preferred !== 'default' && preferred !== active &&
          available.some(d => d.deviceId === preferred)) {
        await room.switchActiveDevice(kind, preferred);
        dispatchSelectedDevice(dispatch, kind, preferred);
        logger.info('[Voice] Preferred', kind, 'device reconnected, switched back to:', preferred);
        continue;
      }

      // The active device was unplugged — fall back to the default device
      if (active && active !== 'default' && !available.some(d => d.deviceId === active)) {
        const fallback = available.some(d => d.deviceId === 'default')
          ? 'default'
          : available[0].deviceId;
        await room.switchActiveDevice(kind, fallback);
        dispatchSelectedDevice(dispatch, kind, fallback);
        logger.info('[Voice] Active', kind, 'device disconnected, fell back to:', fallback);
      }
    }
  } catch (error) {
    logger.warn('[Voice] Failed to handle media device change:', error);
  }
}

/** Rooms whose mic was on when the connection dropped, until the wait after the reconnect (or a press) settles it. */
const micAwaited = new WeakMap<Room, AbortController>();

function isMicPublished(room: Room): boolean {
  return !!room.localParticipant.getTrackPublication(TRACK_SOURCE.Microphone as Track.Source);
}

/**
 * The user (mute, unmute, deafen) or a moderator has spoken about the mic: what a reconnect left no longer matters.
 * A mic that is still unpublished is remembered as off; a press that then opens it says so itself.
 */
export function cancelMicWait(room: Room | null): void {
  const wait = room && micAwaited.get(room);
  if (!room || !wait) return;
  wait.abort();
  micAwaited.delete(room);
  if (room.state !== 'disconnected' && !isMicPublished(room)) rememberMicMuted(true);
}

/**
 * The mic was on before a reconnect. LiveKit's full reconnect unpublishes it before restarting it, and when the
 * restart fails (after sleep, say) nothing retries. The app never opens a mic by itself: give LiveKit's republish
 * its time, then remember the mic as off and tell the user.
 */
function awaitMicAfterReconnect(room: Room, deps: VoiceActionDeps, wait: AbortController): void {
  const timer = setTimeout(() => {
    micAwaited.delete(room);
    if (isMicPublished(room)) return;
    const state = deps.getVoiceState();
    const stillWanted =
      deps.getRoom() === room &&
      room.state === 'connected' &&
      !state.isDeafened &&
      !state.isServerMuted &&
      // In push-to-talk the mic rests off anyway.
      getCachedItem<VoiceSettings>(VOICE_SETTINGS_KEY)?.inputMode !== 'push_to_talk' &&
      canPublishMicrophone(
        room.localParticipant.permissions as { canPublish?: boolean; canPublishSources?: number[] } | undefined,
      );
    if (!stillWanted) return;
    logger.warn('[Voice] The microphone did not come back after the reconnect');
    noteMicIntent(room, false);
    rememberMicMuted(true);
    setMicTurnedOff(true);
  }, MIC_RESTORE_WAIT_MS);
  wait.signal.addEventListener('abort', () => clearTimeout(timer));
}

/**
 * LiveKit can end up with two mic publications (its republish is slow and the user unmutes meanwhile), and its
 * mute then silences only the first. Keep that one, unpublish the rest, and give it the current mute state. Never
 * unmutes.
 */
export function dropExtraMics(room: Room, deps: Pick<VoiceActionDeps, 'getVoiceState'> | undefined): void {
  const [kept, ...extra] = [...room.localParticipant.trackPublications.values()].filter(
    (publication) => publication.source === TRACK_SOURCE.Microphone,
  );
  if (extra.length === 0) return;
  logger.warn('[Voice] Unpublishing an extra microphone publication');
  for (const publication of extra) {
    if (!publication.track) continue;
    room.localParticipant.unpublishTrack(publication.track, true).catch((error: unknown) => {
      logger.error('[Voice] Failed to unpublish the extra microphone:', error);
    });
  }
  const state = deps?.getVoiceState();
  const intent = micIntent.get(room);
  if (state?.isServerMuted || intent === false || (state?.isDeafened && intent !== true)) {
    kept.mute().catch((error: unknown) => logger.error('[Voice] Failed to mute the microphone:', error));
  }
}

/**
 * Shared helper to connect to LiveKit room and enable microphone
 */
async function connectToLiveKitRoom(
  url: string,
  token: string,
  setRoom: (room: Room | null) => void,
  dispatch: React.Dispatch<VoiceAction>,
  options: {
    startMuted?: boolean;
    pending?: PendingJoin;
    attempt?: AttemptStart;
    deps?: VoiceActionDeps;
    /** The server takes soundboard presses for this room (#1309). */
    soundEvents?: boolean;
  } = {},
): Promise<Room> {
  logger.info('[Voice] Creating new LiveKit room instance');
  // Dynamically import livekit-client (and its Web Worker timer shim) here —
  // this is the ONLY place a Room is constructed, so this await is what
  // pulls the livekit chunk over the network. The caller already dispatches
  // SetConnecting (isConnecting: true) before calling this function, so the
  // existing "Connecting…" UI covers the chunk-load latency on first join —
  // no new loading state needed.
  const [{ Room, RoomEvent, DisconnectReason }, { installLivekitWorkerTimers }] = await Promise.all([
    import("livekit-client"),
    import("../../utils/livekitWorkerTimers"),
  ]);
  // Route livekit's connection-critical timers through a Web Worker so
  // background-tab timer throttling can't starve ping/pong on mobile (#350).
  installLivekitWorkerTimers();
  throwIfCancelled(options.pending);
  const room = new Room(getRoomOptions());
  // Marked before anyone can reach the room: it is published (setRoom) while the mic is still opening.
  if (options.soundEvents) roomsWithSoundEvents.add(room);
  if (options.pending) {
    // A hang-up from here on disconnects this room, which aborts connect().
    options.pending.room = room;
  }

  // Register connection state monitoring before connecting so we catch
  // any events that fire during the connection handshake.
  room.on(RoomEvent.Reconnecting, () => {
    logger.warn('[Voice] LiveKit reconnecting...');
    // A second drop during the wait starts it over: the mic was still on as far as the user knows.
    const waiting = micAwaited.get(room);
    waiting?.abort();
    if (waiting || room.localParticipant.isMicrophoneEnabled) micAwaited.set(room, new AbortController());
  });
  room.on(RoomEvent.Reconnected, () => {
    logger.info('[Voice] LiveKit reconnected');
    const wait = micAwaited.get(room);
    if (wait && options.deps) awaitMicAfterReconnect(room, options.deps, wait);
  });
  room.on(RoomEvent.SignalConnected, () => {
    logger.info('[Voice] LiveKit signal connected');
  });
  room.on(RoomEvent.Disconnected, (reason?: DisconnectReason) => {
    if (reason === DisconnectReason.CLIENT_INITIATED) {
      logger.info('[Voice] LiveKit disconnected by client');
      return;
    }
    logger.error('[Voice] LiveKit disconnected unexpectedly, reason:', reason);
  });
  // Keep voice state in sync when LiveKit switches devices on its own
  // (OS default change, device plugged/unplugged mid-call).
  room.on(RoomEvent.ActiveDeviceChanged, (kind: MediaDeviceKind, deviceId: string) => {
    logger.info('[Voice] Active device changed:', kind, deviceId);
    dispatchSelectedDevice(dispatch, kind, deviceId);
  });
  room.on(RoomEvent.MediaDevicesChanged, () => handleMediaDevicesChanged(room, dispatch));
  // Remember the mic state for a recovery rejoin (see SavedVoiceConnection.micMuted). Mute and unpublish are
  // different events: the user muting is TrackMuted, while a page unload, a leave or a device switch unpublishes the
  // mic. Recording an unpublish would make every reload's recovery rejoin muted (the teardown happens before the
  // saved connection is cleared), so only the mute/unmute and publish events decide what a recovery rejoin gets.
  const syncSavedMic = () => {
    if (room.state === 'disconnected') return;
    rememberMicMuted(!room.localParticipant.isMicrophoneEnabled);
    if (room.localParticipant.isMicrophoneEnabled) setMicTurnedOff(false);
  };
  room.on(RoomEvent.TrackMuted, syncSavedMic);
  room.on(RoomEvent.TrackUnmuted, syncSavedMic);
  room.on(RoomEvent.LocalTrackPublished, () => {
    dropExtraMics(room, options.deps);
    syncSavedMic();
  });

  try {
    logger.info('[Voice] Connecting to LiveKit server:', url);
    // autoSubscribe belongs in RoomConnectOptions (connect()'s third arg), NOT
    // the Room constructor — livekit-client silently ignores unknown constructor
    // options, which is why this was a no-op for the product's entire life until
    // #365. With auto-subscribe OFF, the SFU sends nothing until we ask: the
    // manual subscription layer (useTrackSubscription) owns every subscription
    // decision — mic subscribed immediately, camera/screen-share opt-in per the
    // watch/placeholder UX.
    //
    // LiveKit remembers for 5 minutes that it forced a user onto the relay, per room. If the relay is what
    // is broken every join fails, so after a failed one ignore the forced relay and try every route.
    const tryEveryRoute = !!options.attempt && recentlyMediaUnreachable(options.attempt.target);
    // A failed connect closes its peer connections, so read the ICE path while it is still running.
    const iceTimers = ICE_DURING_CONNECT_MS.map((ms) =>
      setTimeout(() => {
        void getIceSummary(room).then((ice) => {
          if (ice && options.attempt) options.attempt.ice = ice;
        });
      }, ms),
    );
    try {
      await room.connect(url, token, {
        autoSubscribe: false,
        ...(tryEveryRoute && { rtcConfig: { iceTransportPolicy: 'all' as const } }),
      });
    } finally {
      iceTimers.forEach(clearTimeout);
    }
    logger.info('[Voice] Connected to LiveKit room, state:', room.state);
    throwIfCancelled(options.pending);
    setRoom(room);
    // No setMetadata: the token can't change its own metadata (the server
    // sets `{ isDeafened }` through the deafen endpoints, see the callers)
  } catch (error) {
    if (options.pending?.cancelled) {
      throw new JoinCancelledError();
    }
    logger.error('[Voice] Failed to connect to LiveKit room:', error);
    throw error;
  }

  const voiceSettings = getCachedItem<VoiceSettings>(VOICE_SETTINGS_KEY);
  const isPushToTalk = voiceSettings?.inputMode === 'push_to_talk';

  // No SPEAK in this channel: the token can't publish a mic, so don't try
  // (and don't wait up to 5s for it to fail) — whichever way the join came
  // (sidebar, pre-join while permissions are still loading, recovery).
  const micAllowed = canPublishMicrophone(
    room.localParticipant.permissions as { canPublish?: boolean; canPublishSources?: number[] } | undefined,
  );

  // A mute or unmute pressed while this join was connecting wins.
  const startMuted = getCallMicChoice() ?? !!options.startMuted;
  setCallMicMuted(startMuted || isPushToTalk);

  if (isPushToTalk || startMuted || !micAllowed) {
    // Push-to-talk, "Join muted" and listen-only joins start with the mic off.
    logger.info(
      `[Voice] ${isPushToTalk ? 'Push to Talk mode' : micAllowed ? 'Joining muted' : 'Listen-only (no mic permission)'} - microphone starts disabled`,
    );
    try {
      await room.localParticipant.setMicrophoneEnabled(false);
    } catch {
      // Ignore errors, mic might already be disabled
    }
  } else {
    logger.info('[Voice] Voice Activity mode - attempting to enable microphone...');
    let timer: ReturnType<typeof setTimeout> | undefined;
    let timedOut = false;
    const micPromise = room.localParticipant.setMicrophoneEnabled(true, getAudioCaptureOptions());
    try {
      const timeoutPromise = new Promise<never>((_, reject) => {
        timer = setTimeout(() => {
          timedOut = true;
          reject(new Error(`Microphone enable timeout (${MIC_ENABLE_TIMEOUT_MS / 1000}s)`));
        }, MIC_ENABLE_TIMEOUT_MS);
      });
      await Promise.race([micPromise, timeoutPromise]);
      logger.info('[Voice] Microphone enabled successfully');
      // Muted while the mic was opening.
      if (getCallMicChoice() === true) {
        await room.localParticipant.setMicrophoneEnabled(false);
      }
    } catch (error) {
      logger.warn('[Voice] Failed to enable microphone (user will join muted):', error);
      if (timedOut) {
        // The enable can still succeed later: keep the mic off unless the
        // user has unmuted since (they were told they joined muted).
        micPromise.then(
          () => {
            if (micIntent.get(room) !== true && room.localParticipant.isMicrophoneEnabled) {
              logger.info('[Voice] Late microphone enable after the timeout — turning it off again');
              room.localParticipant.setMicrophoneEnabled(false).catch(() => {});
            }
          },
          () => {},
        );
      }
    } finally {
      clearTimeout(timer);
    }
  }

  const savedPreferences = getCachedItem<DevicePreferences>(DEVICE_PREFERENCES_KEY);
  // Without a saved preference, bind to the browser's 'default' pseudo-device:
  // Chromium reroutes 'default'-bound tracks when the OS default changes, which
  // is what makes plugging in a headset mid-call switch audio over (#346).
  // Browsers without a 'default' device (Firefox/Safari) skip this via the
  // existence check below — LiveKit's own devicechange handling covers them.
  const preferredAudioInput = savedPreferences?.audioInputDeviceId || 'default';
  const preferredAudioOutput = savedPreferences?.audioOutputDeviceId || 'default';
  logger.info('[Voice] Applying device preferences:', { preferredAudioInput, preferredAudioOutput });

  try {
    const devices = await navigator.mediaDevices.enumerateDevices();
    const audioInputDevices = devices.filter(d => d.kind === 'audioinput');
    const audioOutputDevices = devices.filter(d => d.kind === 'audiooutput');

    if (audioInputDevices.some(d => d.deviceId === preferredAudioInput)) {
      await room.switchActiveDevice('audioinput', preferredAudioInput);
      logger.info('[Voice] Applied audio input device:', preferredAudioInput);
    } else {
      logger.warn('[Voice] Audio input device not available, leaving browser default. Wanted:', preferredAudioInput);
      logger.info('[Voice] Available audio input devices:', audioInputDevices.map(d => ({ id: d.deviceId, label: d.label })));
    }

    if (audioOutputDevices.some(d => d.deviceId === preferredAudioOutput)) {
      await room.switchActiveDevice('audiooutput', preferredAudioOutput);
      logger.info('[Voice] Applied audio output device:', preferredAudioOutput);
    } else {
      logger.warn('[Voice] Audio output device not available, leaving browser default. Wanted:', preferredAudioOutput);
    }
  } catch (error) {
    logger.warn('[Voice] Failed to apply device preferences:', error);
  }

  // A room that died meanwhile has no publications: keep what was meant.
  if (room.state !== 'disconnected') {
    setCallMicMuted(!room.localParticipant.isMicrophoneEnabled);
  }
  logger.info('[Voice] Room connection complete');
  return room;
}

/** Rooms whose token answer had `soundEvents`: a server that takes presses (#1309). Others play the old way. */
const roomsWithSoundEvents = new WeakSet<Room>();

/** True except when an E2E test plays an old client (`window.__lkWithoutSoundEvents`). */
function canPlaySoundEvents(): boolean {
  return !(isVoiceTestHookEnabled() && (window as unknown as VoiceTestHookWindow).__lkWithoutSoundEvents);
}

// =============================================================================
// CHANNEL VOICE ACTIONS
// =============================================================================

interface JoinVoiceChannelParams {
  channelId: string;
  channelName: string;
  communityId: string;
  isPrivate: boolean;
  createdAt: string;
  user: { id: string; username: string; displayName?: string };
  connectionInfo: { url: string };
  /** Join with the microphone off ("Join muted", or listen-only). */
  startMuted?: boolean;
  /** An automatic rejoin: no connect sound (the call never ended for the user). */
  quiet?: boolean;
  /** The join slot the caller already claimed (beginJoin); claimed here when absent. */
  claimedJoin?: PendingJoin;
}

// =============================================================================
// JOIN ATTEMPT BOOKKEEPING (attempt log, failure notice, failure reports)
// =============================================================================

/** When to read the ICE path after a successful connect (the publisher connects with the first track). */
export const ICE_SUMMARY_DELAY_MS = 2000;

type AttemptStart = Pick<JoinAttempt, 'startedAt' | 'target' | 'quiet' | 'ice'>;

function startAttempt(target: JoinAttempt['target'], quiet: boolean | undefined): AttemptStart {
  resetCallMicChoice();
  // An automatic rejoin keeps the mic off, so what the notice says still holds.
  if (!quiet) setMicTurnedOff(false);
  return { startedAt: Date.now(), target, quiet: quiet === true };
}

function attemptSucceeded(start: AttemptStart, room: Room) {
  const attempt = recordJoinAttempt({ ...start, durationMs: Date.now() - start.startedAt, outcome: 'success' });
  setTimeout(() => {
    void getIceSummary(room).then((ice) => setJoinAttemptIce(attempt, ice));
  }, ICE_SUMMARY_DELAY_MS);
}

function attemptCancelled(start: AttemptStart) {
  recordJoinAttempt({ ...start, durationMs: Date.now() - start.startedAt, outcome: 'cancelled' });
}

/**
 * A join failed: log it, report it (rate-limited), and for a join the user
 * started, show the voice notice with a Retry target. Automatic rejoins
 * report only: their outcome is the loop's (lastEnded).
 */
function attemptFailed(
  start: AttemptStart,
  error: unknown,
  joinTarget: VoiceJoinTarget,
  dispatch: React.Dispatch<VoiceAction>,
) {
  const kind = classifyJoinFailure(error) ?? VoiceFailureKind.Unknown;
  const message = joinErrorMessage(error);
  const attempt = recordJoinAttempt({
    ...start,
    durationMs: Date.now() - start.startedAt,
    outcome: 'failed',
    errorKind: kind,
    errorMessage: message ?? undefined,
  });
  try {
    reportJoinFailure(attempt);
  } catch (err) {
    // Diagnostics must never change how a join fails.
    logger.warn('[Voice] Could not report the join failure:', err);
  }
  if (!start.quiet) {
    dispatch({ type: VoiceActionType.SetJoinFailure, payload: { kind, error: message, target: joinTarget } });
  }
}

export async function joinVoiceChannel(
  params: JoinVoiceChannelParams,
  deps: VoiceActionDeps
) {
  const { channelId, channelName, communityId, isPrivate, createdAt, user, connectionInfo, startMuted, quiet } = params;
  const { dispatch, setRoom } = deps;

  // Use the caller's claim (useVoiceConnection claims before leaving the
  // previous call) or claim the join slot here; a second concurrent join is
  // ignored.
  const ownJoin = params.claimedJoin ? null : beginJoin({ kind: quiet ? 'rejoin' : 'user', channelId });
  const join = params.claimedJoin ?? ownJoin;
  if (!join) return;
  const attempt = startAttempt({ type: 'channel', channelId }, quiet);

  logger.info('[Voice] === Starting voice channel join ===');
  logger.info('[Voice] Channel:', channelId, channelName);
  logger.info('[Voice] User:', user.id, user.displayName || user.username);

  try {
    dispatch({ type: VoiceActionType.SetConnecting, payload: true, channelId });

    logger.info('[Voice] Requesting LiveKit token...');
    // A 401 is handled by the API client's response interceptor, which
    // refreshes the session and retries the request (api-client-config.ts).
    const { data: tokenResponse } = await requestVoiceToken(join, (signal) =>
      livekitControllerGenerateToken({
        body: {
          roomId: channelId,
          identity: user.id,
          name: user.displayName || user.username,
          ...(canPlaySoundEvents() && { soundEvents: true }),
        },
        throwOnError: true,
        signal,
      }),
    );
    logger.info('[Voice] Got LiveKit token');

    logger.info('[Voice] Connecting to LiveKit room...');
    throwIfCancelled(join);
    const isDeafened = deps.getVoiceState().isDeafened;
    const soundEvents = !!tokenResponse.soundEvents && canPlaySoundEvents();
    const room = await connectToLiveKitRoom(connectionInfo.url, tokenResponse.token, setRoom, dispatch, { startMuted, pending: join, attempt, deps, soundEvents });
    throwIfCancelled(join);

    dispatch({
      type: VoiceActionType.SetConnected,
      payload: { channelId, channelName, communityId, isPrivate, createdAt },
    });

    // Suppress the "Update available" reload prompt while in a call — a
    // mid-call SW reload would drop the connection (see swUpdate / UpdateToast).
    setUpdateDeferred(true);

    // Connected: free the join slot now, so a slow presence request below
    // doesn't block clicking another channel. From here a hang-up (or a
    // switch, or a final disconnect) shows as the room no longer being ours.
    endJoin(join);
    const stillJoined = () => !join.cancelled && deps.getRoom() === room;

    // Register presence directly (belt-and-suspenders alongside LiveKit webhooks)
    let presenceRegistered = false;
    const presenceAbort = new AbortController();
    const presenceTimer = setTimeout(() => presenceAbort.abort(), JOIN_PRESENCE_TIMEOUT_MS);
    try {
      await voicePresenceControllerJoinPresence({ path: { channelId }, signal: presenceAbort.signal });
      presenceRegistered = true;
      logger.info('[Voice] Registered voice presence via REST');
    } catch (err) {
      logger.warn('[Voice] Failed to register voice presence (webhook will handle it):', err);
    } finally {
      clearTimeout(presenceTimer);
    }

    if (!stillJoined()) {
      // Hung up (or ended) while presence was being registered: don't save
      // the connection (a refresh would rejoin) or play the connect sound,
      // and undo the late registration, which may have landed after the
      // hang-up's leave. Not after a duplicate identity: the other device
      // (same user) is in the channel now.
      logger.info('[Voice] Left while registering presence — not completing the join');
      if (presenceRegistered && deps.getVoiceState().lastEnded?.reason !== VoiceEndReason.DuplicateIdentity) {
        sendLeavePresence(channelId);
      }
      attemptCancelled(attempt);
      return;
    }

    // A rejoin while deafened: the fresh presence must show it too.
    if (isDeafened) {
      voicePresenceControllerUpdateDeafenState({ path: { channelId }, body: { isDeafened: true } }).catch((err) => {
        logger.warn('[Voice] Failed to restore deafen state on backend:', err);
      });
    }

    queryClient.invalidateQueries({ queryKey: [{ _id: 'voicePresenceControllerGetChannelPresence' }] });
    queryClient.invalidateQueries({ queryKey: [{ _id: 'userVoicePresenceControllerGetMyVoiceChannels' }] });
    queryClient.invalidateQueries({ queryKey: [{ _id: 'dmVoicePresenceControllerGetDmPresence' }] });

    saveConnectionState({
      contextType: VoiceSessionType.Channel,
      channelId,
      channelName,
      communityId,
      isPrivate,
      createdAt,
      micMuted: isCallMicMuted(),
    });

    if (!quiet) playSound(Sounds.connected);
    attemptSucceeded(attempt, room);
    logger.info('[Voice] === Voice channel join complete ===');
  } catch (error) {
    if (join.cancelled || error instanceof JoinCancelledError) {
      // Hung up while connecting: the hang-up already reset the state.
      logger.info('[Voice] Voice channel join cancelled');
      discardCancelledRoom(join, deps);
      attemptCancelled(attempt);
      return;
    }
    logger.error("[Voice] Failed to join voice channel:", error);
    const message = error instanceof Error ? error.message : "Failed to join voice channel";
    dispatch({ type: VoiceActionType.SetConnectionError, payload: message });
    attemptFailed(
      attempt,
      error,
      // Retry keeps a muted join muted
      { type: 'channel', channelId, channelName, communityId, isPrivate, createdAt, ...(startMuted && { startMuted }) },
      dispatch,
    );
    setRoom(null);
    throw error;
  } finally {
    if (ownJoin) endJoin(ownJoin);
  }
}

/** A join was cancelled after its room connected: drop that room. */
function discardCancelledRoom(join: PendingJoin, deps: VoiceActionDeps) {
  const room = join.room;
  if (!room) return;
  void room.disconnect().catch(() => {});
  if (deps.getRoom() === room) {
    deps.setRoom(null);
  }
}

interface LeaveOptions {
  /**
   * Leave the previous call without cancelling the pending join: used by a
   * join that has already claimed the slot and leaves the old call first.
   */
  keepPendingJoin?: boolean;
}

/** Best-effort REST presence leave, aborted after LEAVE_REST_TIMEOUT_MS; never awaited by the hang-up. */
function sendLeavePresence(channelId: string): void {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), LEAVE_REST_TIMEOUT_MS);
  voicePresenceControllerLeavePresence({ path: { channelId }, signal: controller.signal })
    .then(() => logger.info('[Voice] Removed voice presence via REST'))
    .catch((err) => logger.warn('[Voice] Failed to remove voice presence (webhook will handle it):', err))
    .finally(() => clearTimeout(timer));
}

/** Tear down a room: soundboard graph and LiveKit connection, in parallel. */
async function disposeRoom(room: Room): Promise<void> {
  // Nothing keeps sounding once the call is left, switched or lost.
  soundEvents.stopAll();
  soundEventPlayer.dispose();
  const { soundboardPlayer } = await import("./soundboardPlayer");
  const results = await Promise.allSettled([
    soundboardPlayer.dispose(room),
    room.disconnect(),
  ]);
  for (const result of results) {
    if (result.status === 'rejected') {
      logger.warn('[Voice] Error while disconnecting the room:', result.reason);
    }
  }
}

/**
 * Hang up (channel or DM): cancels a pending join or a running rejoin loop,
 * updates the UI at once, and disconnects LiveKit. The REST presence leave
 * runs in the background with a timeout, so a dead network never holds up
 * the hang-up.
 */
async function leaveVoice(deps: VoiceActionDeps, options: LeaveOptions = {}) {
  const { dispatch, getVoiceState, getRoom, setRoom } = deps;
  const state = getVoiceState();
  const room = getRoom();

  cancelVoiceReconnect();
  const cancelledJoin = options.keepPendingJoin ? null : cancelPendingJoin();
  const { currentChannelId } = state;

  if (!room && !cancelledJoin && !currentChannelId && !state.currentDmGroupId && !state.isConnecting) {
    logger.warn('[Voice] leave: nothing to leave');
    return;
  }

  logger.info('[Voice] === Leaving voice ===', { channelId: currentChannelId, dmGroupId: state.currentDmGroupId });

  // Optimistic: the UI shows the call as over right away.
  setMicTurnedOff(false);
  setRoom(null);
  dispatch({ type: VoiceActionType.SetDisconnected });
  clearConnectionState();
  setUpdateDeferred(false);
  if (state.isConnected) {
    playSound(Sounds.disconnected);
  }

  if (currentChannelId && state.isConnected) {
    sendLeavePresence(currentChannelId);
  }

  if (room) {
    await disposeRoom(room);
  }
  logger.info('[Voice] === Voice leave complete ===');
}

export async function leaveVoiceChannel(deps: VoiceActionDeps, options: LeaveOptions = {}) {
  await leaveVoice(deps, options);
}

/**
 * End the call without a hang-up from the user (removed, duplicate login,
 * room deleted, every rejoin failed). No REST leave: the server already
 * knows, and for a duplicate identity it would remove the other device's
 * presence. Records the reason in voice state for the UI.
 */
export async function endVoiceSession(
  reason: VoiceEndReason,
  deps: VoiceActionDeps,
  error: string | null = null,
  /** The mic was off: a Retry of this call must join muted. */
  startMuted = false,
) {
  const { dispatch, getRoom, setRoom } = deps;
  const room = getRoom();
  cancelVoiceReconnect();
  cancelPendingJoin();
  setMicTurnedOff(false);
  logger.warn('[Voice] Voice session ended:', reason, error ?? '');

  setRoom(null);
  dispatch({ type: VoiceActionType.SetDisconnected, payload: { reason, error, ...(startMuted && { startMuted }) } });
  // Don't let a page refresh rejoin (it would kick the other device).
  clearConnectionState();
  setUpdateDeferred(false);
  playSound(Sounds.disconnected);

  if (room) {
    await disposeRoom(room);
  }
}

/**
 * Drop a dead room before an automatic rejoin, without any of a hang-up's
 * side effects (REST leave, sounds, state reset): the bar stays up showing
 * "Reconnecting".
 */
export async function discardRoomForRejoin(deps: VoiceActionDeps) {
  const room = deps.getRoom();
  if (!room) return;
  deps.setRoom(null);
  await disposeRoom(room);
}

// =============================================================================
// DM VOICE ACTIONS
// =============================================================================

interface JoinDmVoiceParams {
  dmGroupId: string;
  dmGroupName: string;
  user: { id: string; username: string; displayName?: string };
  connectionInfo: { url: string };
  /** Join with the microphone off (a rejoin keeps the mic state). */
  startMuted?: boolean;
  /** An automatic rejoin: no connect sound. */
  quiet?: boolean;
  /** The join slot the caller already claimed (beginJoin); claimed here when absent. */
  claimedJoin?: PendingJoin;
}

export async function joinDmVoice(
  params: JoinDmVoiceParams,
  deps: VoiceActionDeps
) {
  const { dmGroupId, dmGroupName, user, connectionInfo, startMuted, quiet } = params;
  const { dispatch, setRoom } = deps;

  const ownJoin = params.claimedJoin ? null : beginJoin({ kind: quiet ? 'rejoin' : 'user', dmGroupId });
  const join = params.claimedJoin ?? ownJoin;
  if (!join) return;
  const attempt = startAttempt({ type: 'dm', dmGroupId }, quiet);

  try {
    dispatch({ type: VoiceActionType.SetConnecting, payload: true, dmGroupId });

    // A 401 is handled by the API client's response interceptor, which
    // refreshes the session and retries the request (api-client-config.ts).
    const { data: tokenResponse } = await requestVoiceToken(join, (signal) =>
      livekitControllerGenerateDmToken({
        body: { roomId: dmGroupId, identity: user.id, name: user.displayName || user.username },
        throwOnError: true,
        signal,
      }),
    );

    throwIfCancelled(join);
    const room = await connectToLiveKitRoom(connectionInfo.url, tokenResponse.token, setRoom, dispatch, {
      startMuted,
      pending: join,
      attempt,
      deps,
    });
    throwIfCancelled(join);

    // A rejoin while deafened must keep showing the others we're deafened.
    // Best effort: a failure must not fail the join.
    if (deps.getVoiceState().isDeafened) {
      dmVoicePresenceControllerUpdateDmDeafenState({ path: { dmGroupId }, body: { isDeafened: true } }).catch((err) => {
        logger.warn('[Voice] Failed to restore DM deafen state:', err);
      });
    }

    dispatch({
      type: VoiceActionType.SetDmConnected,
      payload: { dmGroupId, dmGroupName },
    });

    // Suppress the update-reload prompt while in a call (see above).
    setUpdateDeferred(true);

    queryClient.invalidateQueries({ queryKey: [{ _id: 'voicePresenceControllerGetChannelPresence' }] });
    queryClient.invalidateQueries({ queryKey: [{ _id: 'userVoicePresenceControllerGetMyVoiceChannels' }] });
    queryClient.invalidateQueries({ queryKey: [{ _id: 'dmVoicePresenceControllerGetDmPresence' }] });

    saveConnectionState({
      contextType: VoiceSessionType.Dm,
      dmGroupId,
      dmGroupName,
      micMuted: isCallMicMuted(),
    });

    if (!quiet) playSound(Sounds.connected);
    attemptSucceeded(attempt, room);
  } catch (error) {
    if (join.cancelled || error instanceof JoinCancelledError) {
      logger.info('[Voice] DM voice join cancelled');
      discardCancelledRoom(join, deps);
      attemptCancelled(attempt);
      return;
    }
    logger.error("Failed to join DM voice call:", error);
    const message = error instanceof Error ? error.message : "Failed to join DM voice call";
    dispatch({ type: VoiceActionType.SetConnectionError, payload: message });
    attemptFailed(attempt, error, { type: 'dm', dmGroupId, dmGroupName, ...(startMuted && { startMuted }) }, dispatch);
    setRoom(null);
    throw error;
  } finally {
    if (ownJoin) endJoin(ownJoin);
  }
}

export async function leaveDmVoice(deps: VoiceActionDeps, options: LeaveOptions = {}) {
  await leaveVoice(deps, options);
}

// =============================================================================
// UNIFIED MEDIA ACTIONS
// =============================================================================

export async function toggleMicrophone(deps: VoiceActionDeps) {
  const { getVoiceState, getRoom } = deps;
  const state = getVoiceState();
  const { currentChannelId, currentDmGroupId } = state;
  const room = getRoom();

  if (!currentChannelId && !currentDmGroupId) {
    logger.warn('[Voice] toggleMicrophone: No channel/DM');
    return;
  }

  const rejoining = isRejoining(room, state);
  const isCurrentlyEnabled = rejoining ? !isCallMicMuted() : !!room?.localParticipant.isMicrophoneEnabled;
  const newState = !isCurrentlyEnabled;

  // Block unmute when server-muted
  if (newState && state.isServerMuted) {
    logger.warn('[Voice] toggleMicrophone: Blocked — user is server muted');
    return;
  }

  logger.info('[Voice] Toggling microphone:', isCurrentlyEnabled, '->', newState);
  cancelMicWait(room);

  if (rejoining) {
    chooseMicMuted(!newState);
    if (!room || room.state === 'disconnected') {
      playSound(newState ? Sounds.toggleOn : Sounds.toggleOff);
      return;
    }
  }
  if (!room) return;

  try {
    noteMicIntent(room, newState);
    await room.localParticipant.setMicrophoneEnabled(newState, newState ? getAudioCaptureOptions() : undefined);
    playSound(newState ? Sounds.toggleOn : Sounds.toggleOff);
    logger.info('[Voice] Microphone toggled successfully');
  } catch (error) {
    logger.error("[Voice] Failed to toggle microphone:", error);
    throw error;
  }
}

/** The old way: fetch the file and publish it as the `soundboard` track (an old server, or `carrier: 'track'`). */
async function playSoundboardTrack(
  room: Room,
  fileId: string,
  deps: VoiceActionDeps,
  cancelled: () => boolean = () => false,
): Promise<{ ended: Promise<void> }> {
  const dropped = { ended: Promise.resolve() };
  if (!getAccessToken()) {
    throw new Error('Not authenticated');
  }

  const response = await fetchWithSession(getApiUrl(`/file/${fileId}`));
  if (!response.ok) {
    throw new Error(`Failed to fetch soundboard sound (${response.status})`);
  }
  const arrayBuffer = await response.arrayBuffer();

  const { soundboardPlayer } = await import("./soundboardPlayer");
  // Left or stopped during the fetch: nothing to play.
  if (deps.getRoom() !== room || cancelled()) return dropped;
  const monitorGain = deps.getVoiceState().isDeafened ? 0 : getSoundboardVolume() / 100;
  return soundboardPlayer.play(room, fileId, arrayBuffer, { monitorGain });
}

/** The body of a refused press, as far as it is read. */
interface PlayRefusal {
  statusCode?: number;
  errorCode?: unknown;
  message?: unknown;
  retryAfterMs?: number;
}

/**
 * Play a soundboard sound to everyone in the voice channel (#1309).
 *
 * With a server that takes presses: POST, then play what the answer says (never
 * from the event). `carrier: 'event'`: every client plays the file itself.
 * `carrier: 'track'` (someone in the call has an old client): publish it as a
 * track, the old way. With an old server: the old way, without the POST. A 429
 * disables the board for `retryAfterMs`; nothing is retried.
 */
export async function playSoundboard(sound: { id: string; fileId: string }, deps: VoiceActionDeps) {
  const room = deps.getRoom();
  const state = deps.getVoiceState();
  const channelId = state.currentChannelId;
  if (!room || !channelId) {
    logger.warn('[Voice] playSoundboard: not connected to a room');
    return;
  }
  if (state.isDeafened) return;

  if (!roomsWithSoundEvents.has(room)) {
    await playSoundboardTrack(room, sound.fileId, deps);
    return;
  }

  const canSendTrack =
    room.state === 'connected' &&
    !state.isServerMuted &&
    soundboardGrantAllows(room.localParticipant.permissions);
  const press = () =>
    soundboardControllerPlaySound({
      path: { channelId },
      body: { soundId: sound.id, canSendTrack },
      throwOnError: true,
    });
  let played;
  try {
    try {
      ({ data: played } = await press());
    } catch (error) {
      const notInCall = (error as PlayRefusal | undefined)?.errorCode === ErrorCode.SOUNDBOARD_NOT_IN_CALL;
      if (!notInCall || deps.getRoom() !== room) throw error;
      // Presence can lapse while still in the call: refresh it and press once more.
      await voicePresenceControllerRefreshPresence({ path: { channelId }, throwOnError: true });
      if (deps.getRoom() !== room) return;
      ({ data: played } = await press());
    }
  } catch (error) {
    // Left or switched meanwhile: the refusal is about a call you are no longer in.
    if (deps.getRoom() !== room) return;
    const refusal = (error ?? {}) as PlayRefusal;
    if (refusal.statusCode === 429) {
      soundEvents.setCooldown(refusal.retryAfterMs ?? 1_000);
      return;
    }
    logger.warn('[Voice] The soundboard press was refused:', error);
    deps.showNotification?.(
      typeof refusal.message === 'string' ? refusal.message : "Couldn't play the sound",
      'error',
    );
    return;
  }
  // Left or switched while the server answered.
  if (deps.getRoom() !== room) return;

  if (played.carrier === 'track') {
    let cancelled = false;
    let finish: () => void = () => undefined;
    const ended = new Promise<void>((resolve) => {
      finish = resolve;
    });
    // Recorded first: this replaces (and stops) your last sound before the new clip starts.
    void soundEvents.played(played, {
      own: true,
      track: {
        ended,
        stop: () => {
          cancelled = true;
          void import("./soundboardPlayer").then(({ soundboardPlayer }) => soundboardPlayer.stop());
        },
      },
    });
    try {
      const clip = await playSoundboardTrack(room, sound.fileId, deps, () => cancelled);
      void clip.ended.then(finish);
    } catch (error) {
      finish();
      deps.showNotification?.("Couldn't play the sound", 'error');
      throw error;
    }
    return;
  }

  if ((await soundEvents.played(played, { own: true })) === 'failed') {
    deps.showNotification?.("Couldn't play the sound", 'error');
  }
}

/** Stop your own sound, here and for everyone. */
export async function stopSoundboard(deps: VoiceActionDeps) {
  const playing = soundEvents.getSnapshot().own;
  const userId = getAccessTokenUserId();
  if (!playing || !userId) return;
  soundEvents.stopped({ playId: playing.playId, userId });
  try {
    await soundboardControllerStopSound({
      path: { channelId: playing.channelId },
      body: { playId: playing.playId },
      throwOnError: true,
    });
  } catch (error) {
    logger.warn('[Voice] Could not stop the sound for the others:', error);
    deps.showNotification?.("Couldn't stop the sound for everyone", 'error');
  }
}

const RECONNECTING_MESSAGE = "You're reconnecting. Try again once you're back in the call.";

function errorName(error: unknown): string | undefined {
  return error && typeof error === 'object' && 'name' in error ? String(error.name) : undefined;
}

function cameraFailureMessage(error: unknown): string {
  if (isPermissionDenied(error)) return "Couldn't open your camera. Check the browser's permission and try again.";
  return errorName(error) === 'NotFoundError' ? 'No camera found.' : "Couldn't open your camera.";
}

/** Why a share failed, or null when the user just closed the browser's picker. */
function screenShareFailureMessage(error: unknown): string | null {
  if (errorName(error) !== 'NotAllowedError') return "Couldn't share your screen.";
  // A cancelled picker and a refusal are both NotAllowedError; Chrome names the operating system's refusal
  return error instanceof Error && error.message.includes('by system')
    ? "Couldn't share your screen. Check the browser's and the system's permission."
    : null;
}

export async function toggleCameraUnified(deps: VoiceActionDeps) {
  const { getVoiceState, getRoom } = deps;
  const { currentChannelId, currentDmGroupId, selectedVideoInputId } = getVoiceState();
  const room = getRoom();

  if (!room || (!currentChannelId && !currentDmGroupId)) {
    logger.warn('[Voice] toggleCamera: No room or channel/DM');
    return;
  }

  if (room.state !== 'connected') {
    logger.error('[Voice] toggleCamera: Room not connected, state:', room.state);
    deps.showNotification?.(RECONNECTING_MESSAGE, 'error');
    throw new Error('Room is not connected');
  }

  const isCurrentlyEnabled = room.localParticipant.isCameraEnabled;
  const newState = !isCurrentlyEnabled;
  logger.info('[Voice] Toggling camera:', isCurrentlyEnabled, '->', newState);

  try {
    // No camera chosen in this call yet: the one saved outside it (the settings page's picker) is the one to open.
    // 'default' is that picker's "System default", so it leaves the browser's own choice.
    const savedCamera = getCachedItem<DevicePreferences>(DEVICE_PREFERENCES_KEY)?.videoInputDeviceId;
    const videoInputId =
      selectedVideoInputId ?? (savedCamera !== undefined && savedCamera !== 'default' ? savedCamera : undefined);
    const videoCaptureOptions: VideoCaptureOptions | undefined = newState
      ? {
          deviceId: videoInputId ? { ideal: videoInputId } : undefined,
          // VideoResolution takes plain numbers; livekit-client converts them
          // to ideal constraints when building getUserMedia constraints.
          resolution: {
            width: 1280,
            height: 720,
          },
        }
      : undefined;

    await room.localParticipant.setCameraEnabled(newState, videoCaptureOptions);
    playSound(newState ? Sounds.toggleOn : Sounds.toggleOff);
    logger.info('[Voice] Camera toggled successfully');
  } catch (error) {
    logger.error("[Voice] Failed to toggle camera:", error);
    deps.showNotification?.(cameraFailureMessage(error), 'error');
    throw error;
  }
}

export async function toggleScreenShareUnified(deps: VoiceActionDeps) {
  const { dispatch, getVoiceState, getRoom } = deps;
  const { currentChannelId, currentDmGroupId } = getVoiceState();
  const room = getRoom();

  if (!room || (!currentChannelId && !currentDmGroupId)) {
    logger.warn('[Voice] toggleScreenShare: No room or channel/DM');
    return;
  }

  if (room.state !== 'connected') {
    logger.error('[Voice] toggleScreenShare: Room not connected, state:', room.state);
    deps.showNotification?.(RECONNECTING_MESSAGE, 'error');
    throw new Error('Room is not connected');
  }

  const isCurrentlySharing = room.localParticipant.isScreenShareEnabled;
  const newState = !isCurrentlySharing;
  logger.info('[Voice] Toggling screen share:', isCurrentlySharing, '->', newState);

  if (newState) {
    dispatch({ type: VoiceActionType.SetScreenShareAudioFailed, payload: false });
  }

  try {
    if (newState) {
      const settings = getScreenShareSettings() || DEFAULT_SCREEN_SHARE_SETTINGS;
      logger.info('[Voice] Screen share settings:', settings);

      const audioConfig = getScreenShareAudioConfig(settings.enableAudio !== false);

      logger.info('[Voice] Screen share audio config passed to LiveKit:', JSON.stringify(audioConfig));
      logger.info('[Voice] Platform:', isElectron() ? 'electron' : 'web');

      try {
        const devices = await navigator.mediaDevices.enumerateDevices();
        const audioOutputs = devices.filter(d => d.kind === 'audiooutput');
        const audioInputs = devices.filter(d => d.kind === 'audioinput');
        logger.info('[Voice] Audio output devices:', audioOutputs.map(d => ({
          deviceId: d.deviceId.substring(0, 8) + '...',
          label: d.label,
          groupId: d.groupId.substring(0, 8) + '...',
        })));
        logger.info('[Voice] Audio input devices:', audioInputs.map(d => ({
          deviceId: d.deviceId.substring(0, 8) + '...',
          label: d.label,
        })));
      } catch (e) {
        logger.warn('[Voice] Could not enumerate devices for diagnostics:', e);
      }

      try {
        const ctx = new AudioContext();
        logger.info('[Voice] AudioContext:', {
          sampleRate: ctx.sampleRate,
          state: ctx.state,
          baseLatency: ctx.baseLatency,
          outputLatency: ctx.outputLatency,
        });
        await ctx.close();
      } catch (e) {
        logger.warn('[Voice] Could not create AudioContext for diagnostics:', e);
      }

      try {
        await publishScreenShare(room, settings, audioConfig);
        playSound(Sounds.screenShareStarted);
        logger.info('[Voice] Screen share enabled with audio');
      } catch (audioError) {
        if (audioError instanceof Error) {
          logger.error('[Voice] Screen share audio error details:', {
            name: audioError.name,
            message: audioError.message,
            stack: audioError.stack,
            code: (audioError as DOMException).code,
            constraint: (audioError as unknown as { constraint?: string }).constraint,
          });
        } else {
          logger.error('[Voice] Screen share audio error (non-Error):', audioError);
        }

        try {
          const postDevices = await navigator.mediaDevices.enumerateDevices();
          const postOutputs = postDevices.filter(d => d.kind === 'audiooutput');
          logger.info('[Voice] Audio devices after failure:', postOutputs.map(d => ({
            deviceId: d.deviceId.substring(0, 8) + '...',
            label: d.label,
          })));
        } catch {
          logger.warn('[Voice] Could not enumerate devices after failure');
        }

        const isAudioError = audioError instanceof Error && (
          audioError.name === 'NotReadableError' ||
          audioError.message.includes('Could not start audio source')
        );

        if (isAudioError && settings.enableAudio !== false) {
          logger.warn('[Voice] Audio capture failed, retrying without audio');

          await publishScreenShare(room, settings, false);

          dispatch({ type: VoiceActionType.SetScreenShareAudioFailed, payload: true });
          playSound(Sounds.screenShareStarted);
          logger.info('[Voice] Screen share enabled without audio (fallback)');
        } else {
          throw audioError;
        }
      }
    } else {
      await room.localParticipant.setScreenShareEnabled(false);
      dispatch({ type: VoiceActionType.SetScreenShareAudioFailed, payload: false });
      playSound(Sounds.screenShareStopped);
    }
    logger.info('[Voice] Screen share toggled successfully');
  } catch (error) {
    logger.error("[Voice] Failed to toggle screen share:", error);
    const message = screenShareFailureMessage(error);
    if (message) deps.showNotification?.(message, 'error');
    throw error;
  }
}

export async function toggleDeafenUnified(deps: VoiceActionDeps) {
  const { dispatch, getVoiceState, getRoom } = deps;
  const { isDeafened, currentChannelId, currentDmGroupId } = getVoiceState();

  if (!currentChannelId && !currentDmGroupId) return;

  const newDeafenedState = !isDeafened;
  const room = getRoom();
  cancelMicWait(room);

  try {
    dispatch({ type: VoiceActionType.SetDeafened, payload: newDeafenedState });

    // The server sets our LiveKit metadata (what the call's tiles show) and,
    // in a channel, the presence the sidebar shows. Best effort: the deafen
    // itself is local and must not wait for it or fail with it.
    const onDeafenSyncError = (err: unknown) => {
      logger.warn('[Voice] Failed to update deafen state on backend:', err);
    };
    if (currentChannelId) {
      voicePresenceControllerUpdateDeafenState({
        path: { channelId: currentChannelId },
        body: { isDeafened: newDeafenedState },
      }).catch(onDeafenSyncError);
    } else if (currentDmGroupId) {
      dmVoicePresenceControllerUpdateDmDeafenState({
        path: { dmGroupId: currentDmGroupId },
        body: { isDeafened: newDeafenedState },
      }).catch(onDeafenSyncError);
    }

    const rejoining = isRejoining(room, getVoiceState());
    const isPushToTalk = getCachedItem<VoiceSettings>(VOICE_SETTINGS_KEY)?.inputMode === 'push_to_talk';
    if (rejoining && (!room || room.state === 'disconnected')) {
      // Same rules as below, on the state the rejoin will apply.
      if (newDeafenedState) {
        dispatch({ type: VoiceActionType.SetWasMutedBeforeDeafen, payload: isCallMicMuted() });
        chooseMicMuted(true);
      } else {
        const currentState = getVoiceState();
        chooseMicMuted(currentState.wasMutedBeforeDeafen || currentState.isServerMuted || isPushToTalk);
        playSound(Sounds.toggleOn);
      }
    } else if (newDeafenedState && room) {
      const isMicEnabled = rejoining ? !isCallMicMuted() : room.localParticipant.isMicrophoneEnabled;
      if (rejoining) chooseMicMuted(true);
      dispatch({ type: VoiceActionType.SetWasMutedBeforeDeafen, payload: !isMicEnabled });
      noteMicIntent(room, false);
      if (isMicEnabled) {
        await room.localParticipant.setMicrophoneEnabled(false);
      }
    } else if (!newDeafenedState && room) {
      // Restore mic state from before deafen (but not if server-muted)
      const currentState = getVoiceState();
      // In push-to-talk the mic rests muted: a deafen during a hold (or before
      // a mode switch) must not leave it open after undeafening.
      const unmute = !currentState.wasMutedBeforeDeafen && !currentState.isServerMuted && !isPushToTalk;
      if (rejoining) chooseMicMuted(!unmute);
      if (unmute) {
        noteMicIntent(room, true);
        await room.localParticipant.setMicrophoneEnabled(true, getAudioCaptureOptions());
      }
      // Play sound only on undeafen — user can't hear it while deafened
      playSound(Sounds.toggleOn);
    }
  } catch (error) {
    logger.error("Failed to toggle deafen:", error);
    dispatch({ type: VoiceActionType.SetDeafened, payload: isDeafened });
    throw error;
  }
}

// =============================================================================
// DEVICE SWITCHING ACTIONS
// =============================================================================

const MICROPHONE_PERMISSION_DENIED_MESSAGE =
  "Couldn't open your microphone. Check the browser's permission and try again.";

function isPermissionDenied(error: unknown): boolean {
  if (!error || typeof error !== 'object' || !('name' in error)) return false;
  return error.name === 'NotAllowedError' || error.name === 'PermissionDeniedError';
}

/** The newest microphone pick per room: an older one stops falling back, saving and notifying. */
const latestAudioInputPick = new WeakMap<Room, number>();

/** The browser's microphones, or null when they can't be told apart (no list, or blank ids before permission). */
async function listAudioInputs(): Promise<MediaDeviceInfo[] | null> {
  try {
    const devices = await navigator.mediaDevices?.enumerateDevices?.();
    const inputs = devices?.filter((device) => device.kind === 'audioinput');
    return inputs && !inputs.some((device) => device.deviceId === '') ? inputs : null;
  } catch (error) {
    logger.warn('[Voice] Failed to list audio input devices:', error);
    return null;
  }
}

async function audioInputDeviceName(deviceId: string): Promise<string> {
  try {
    const devices = await navigator.mediaDevices?.enumerateDevices?.();
    const label = devices
      ?.find((device) => device.kind === 'audioinput' && device.deviceId === deviceId)
      ?.label.trim();
    if (label) return label;
  } catch (error) {
    logger.warn('[Voice] Failed to read the audio input device name:', error);
  }
  return deviceId === 'default' ? 'System default' : 'Microphone';
}

export async function switchAudioInputDevice(
  deviceId: string,
  deps: VoiceActionDeps
) {
  const { dispatch, getVoiceState, getRoom, showNotification } = deps;
  const state = getVoiceState();
  const { currentChannelId, currentDmGroupId } = state;
  const room = getRoom();

  if (!room || (!currentChannelId && !currentDmGroupId)) return;

  const pick = (latestAudioInputPick.get(room) ?? 0) + 1;
  latestAudioInputPick.set(room, pick);
  const superseded = () => latestAudioInputPick.get(room) !== pick || getRoom() !== room;
  // Read before switching. The voice state's selection may be from an earlier call.
  const previousDeviceId = room.getActiveDevice('audioinput') ?? state.selectedAudioInputId;

  const rememberInput = (id: string) => {
    dispatch({ type: VoiceActionType.SetSelectedAudioInputId, payload: id });
    // Persist so the preference survives page refresh
    const saved = getCachedItem<DevicePreferences>(DEVICE_PREFERENCES_KEY);
    setCachedItem(DEVICE_PREFERENCES_KEY, { ...saved, audioInputDeviceId: id });
    window.dispatchEvent(new Event(DEVICE_PREFERENCES_CHANGED_EVENT));
  };

  // With the mic muted or unpublished, LiveKit "switches" to a missing device
  // without opening anything, so check the list first.
  const inputs = await listAudioInputs();
  const isListed = (id: string) => !inputs || inputs.some((device) => device.deviceId === id);
  if (superseded()) return;

  if (isListed(deviceId)) {
    try {
      await room.switchActiveDevice('audioinput', deviceId);
      if (superseded()) return;
      rememberInput(deviceId);
      logger.info('[Voice] Switched audio input device:', deviceId);
      return;
    } catch (error) {
      logger.error("Failed to switch audio input device:", error);
      if (superseded()) return;
      if (isPermissionDenied(error)) {
        showNotification?.(MICROPHONE_PERMISSION_DENIED_MESSAGE, 'error');
        return;
      }
    }
  } else {
    logger.warn('[Voice] Audio input device is not available:', deviceId);
  }

  // Firefox and Safari have no 'default' device: take the first listed one.
  const systemDefaultId = isListed('default')
    ? 'default'
    : inputs?.find((device) => device.deviceId !== deviceId)?.deviceId;
  const candidates = [previousDeviceId, systemDefaultId].filter(
    (candidate, index, all): candidate is string =>
      Boolean(candidate) && candidate !== deviceId && all.indexOf(candidate) === index,
  ).filter(isListed);
  for (const candidate of candidates) {
    if (superseded()) return;
    try {
      await room.switchActiveDevice('audioinput', candidate);
      if (superseded()) return;
      rememberInput(candidate);
      const name = await audioInputDeviceName(candidate);
      if (superseded()) return;
      logger.info('[Voice] Switched back to audio input device:', candidate, name);
      showNotification?.(`That microphone isn't available. Switched back to ${name}.`, 'error');
      return;
    } catch (error) {
      logger.warn('[Voice] Fallback audio input device failed:', candidate, error);
      if (superseded()) return;
      if (isPermissionDenied(error)) {
        showNotification?.(MICROPHONE_PERMISSION_DENIED_MESSAGE, 'error');
        return;
      }
    }
  }

  if (superseded()) return;
  showNotification?.("That microphone isn't available, and no other one could be started.", 'error');
}

export async function switchAudioOutputDevice(
  deviceId: string,
  deps: VoiceActionDeps
) {
  const { dispatch, getVoiceState, getRoom } = deps;
  const { currentChannelId, currentDmGroupId } = getVoiceState();
  const room = getRoom();

  if (!room || (!currentChannelId && !currentDmGroupId)) return;

  try {
    await room.switchActiveDevice('audiooutput', deviceId);
    dispatch({ type: VoiceActionType.SetSelectedAudioOutputId, payload: deviceId });
    const saved = getCachedItem<DevicePreferences>(DEVICE_PREFERENCES_KEY);
    setCachedItem(DEVICE_PREFERENCES_KEY, { ...saved, audioOutputDeviceId: deviceId });
    logger.info('[Voice] Switched audio output device:', deviceId);
  } catch (error) {
    logger.error("Failed to switch audio output device:", error);
    throw error;
  }
}

export async function switchVideoInputDevice(
  deviceId: string,
  deps: VoiceActionDeps
) {
  const { dispatch, getVoiceState, getRoom } = deps;
  const { currentChannelId, currentDmGroupId } = getVoiceState();
  const room = getRoom();

  if (!room || (!currentChannelId && !currentDmGroupId)) return;

  try {
    await room.switchActiveDevice('videoinput', deviceId);
    dispatch({ type: VoiceActionType.SetSelectedVideoInputId, payload: deviceId });
    const saved = getCachedItem<DevicePreferences>(DEVICE_PREFERENCES_KEY);
    setCachedItem(DEVICE_PREFERENCES_KEY, { ...saved, videoInputDeviceId: deviceId });
  } catch (error) {
    logger.error("Failed to switch video input device:", error);
    throw error;
  }
}
