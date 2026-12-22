/**
 * The call bar as both shells show it: where the call is, its phase, the mic
 * (tap to mute, push-to-talk key, touch hold-to-talk, blocked, server-muted),
 * deafen, screen share, who is talking, and the actions. The classic
 * `VoiceBottomBarContent` renders its labels from this model, so the two bars
 * cannot drift (design §5).
 *
 * No hook here changes the call by itself: the call's behaviour runs in
 * `VoiceSessionEffects`. The model only reads state and hands out actions.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useContext, useMemo, useRef, useSyncExternalStore } from 'react';
import { useNavigate } from 'react-router-dom';
import { VoiceSessionType, VoiceStateContext, useOptionalVoiceDispatch } from '../contexts/VoiceContext';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { useOptionalRoom } from '../hooks/useRoom';
import { leaveVoiceChannel } from '../features/voice/voiceActions';
import { isMicTurnedOff, MIC_TURNED_OFF_MESSAGE, setMicTurnedOff, subscribeCallMic } from '../features/voice/callMic';
import { useLocalMediaState } from '../hooks/useLocalMediaState';
import { usePushToTalkStatus } from '../hooks/usePushToTalk';
import { useVoicePublishPermissions } from '../hooks/useVoicePublishPermissions';
import { useSpeaking } from '../hooks/useSpeaking';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { logger } from '../utils/logger';
import { isElectron } from '../utils/platform';

export type CallPhase = 'connecting' | 'connected' | 'reconnecting';

export type CallPlace =
  | { kind: 'channel'; name: string; channelId: string; communityId: string | null }
  | { kind: 'dm'; name: string; dmGroupId: string };

/** The active call, when it is a channel call, and the call bar's Leave. */
export interface ActiveChannelCall {
  /** The community of the channel the call is in; null when the call is a DM (or there is no call). */
  communityId: string | null;
  /** Leaves the call, as the call bar's Leave does (REST presence leave, then the room). */
  leave(): void;
}

/**
 * The active channel call and its leave action, or null outside the voice providers (a test, a story, the
 * marketing page). Used where a screen or socket handler must hang up before the call's route or community goes
 * away; the leave path is the call bar's own (`leaveVoiceChannel`).
 */
export function useActiveChannelCall(): ActiveChannelCall | null {
  const state = useContext(VoiceStateContext);
  const dispatchContext = useOptionalVoiceDispatch();
  const roomContext = useOptionalRoom();
  const leave = useCallback(() => {
    if (!dispatchContext || !roomContext) return;
    leaveVoiceChannel({
      dispatch: dispatchContext.dispatch,
      getVoiceState: () => dispatchContext.stateRef.current,
      getRoom: roomContext.getRoom,
      setRoom: roomContext.setRoom,
    }).catch((error: unknown) => logger.warn('[Voice] Leaving the call failed:', error));
  }, [dispatchContext, roomContext]);
  if (!state || !dispatchContext || !roomContext) return null;
  return {
    communityId: state.contextType === VoiceSessionType.Channel ? state.communityId : null,
    leave,
  };
}

export type MicMode = 'toggle' | 'pushToTalkKey' | 'holdToTalk';

export interface CallBarMic {
  /** The microphone is publishing. */
  on: boolean;
  /** The control's accessible name: "Mute", or "Hold to talk" for touch hold-to-talk. */
  label: string;
  /** The tooltip: what the control does now, or why it can't. */
  title: string;
  /** Extra context for assistive tech (a block, push-to-talk, server mute); null when the name says it all. */
  description: string | null;
  /** No SPEAK permission (or a timeout) and the mic is off: turning it on is not allowed. */
  blocked: boolean;
  serverMuted: boolean;
  mode: MicMode;
  /** Tapping toggles the mic (off under push-to-talk and server mute). */
  tappable: boolean;
  /** The push-to-talk key's name ("V"); null unless push-to-talk is on. */
  keyLabel: string | null;
  /** The push-to-talk key (or a touch hold) is held. */
  transmitting: boolean;
  /** You are speaking with the mic on. */
  speaking: boolean;
}

/**
 * The bar's actions. Each is the classic bar's function for the same action; a failure (for example the room
 * dropped mid-press) is logged as a warning, never left as an unhandled rejection.
 */
export interface CallBarActions {
  toggleMute(): void;
  toggleDeafen(): void;
  leave(): void;
  /** Cancel an automatic reconnect (hangs up). */
  cancel(): void;
  /** Stop your screen share (no-op when not sharing). Starting one needs the picker: classic only. */
  stopSharing(): void;
  /** Go to the call's route (the Lounge's room on the stage, or the classic call view). */
  openCallView(): void;
  /** Touch hold-to-talk: start transmitting. False when nothing started (server-muted). */
  holdStart(): boolean;
  /** Touch hold-to-talk: stop. False when no hold was running (idempotent across pointer events). */
  holdEnd(): boolean;
  /** Put the mic notice away. */
  dismissMicNotice(): void;
}

export interface CallBarModel {
  place: CallPlace;
  phase: CallPhase;
  /** 1-based attempt while reconnecting, else null. */
  reconnectAttempt: number | null;
  /** The line under the name: "Voice Connected" / "DM Voice Call" (phase aside). */
  kindLabel: string;
  mic: CallBarMic;
  /** A reconnect left the mic off: said until dismissed or the mic is on again. Null otherwise. */
  micNotice: string | null;
  deafened: boolean;
  sharingScreen: boolean;
  /** Who else is talking ("dropbear"), first speaker only; null when nobody is. */
  talking: string | null;
  actions: CallBarActions;
  /** The classic voice room or DM route. */
  callViewPath: string;
}

/** Runs a call action; a failure (sync or async) is logged as a warning instead of escaping. */
function settle(what: string, action: () => Promise<unknown> | unknown): void {
  try {
    const result = action();
    if (result instanceof Promise) {
      result.catch((error: unknown) => logger.warn(`[Voice] Call bar: ${what} failed:`, error));
    }
  } catch (error) {
    logger.warn(`[Voice] Call bar: ${what} failed:`, error);
  }
}

/**
 * @param touch the layout is touch-first: push-to-talk becomes hold-to-talk on the mic button.
 * @param options.shell which shell's bar this is. The Lounge's call view is the route itself (a channel's room on the
 *   stage, or a DM conversation with its call inline), so its Open call view only navigates, carrying the state a DM
 *   conversation shows its call from: there is no classic stage to reveal the video tiles on. The classic shell (the
 *   default) also reveals them, and so does a DM call in the desktop app, whose DM routes are the old shell's.
 * @returns null when not in a call (or joining one).
 */
export function useCallBarModel(touch: boolean, options: { shell?: 'lounge' | 'classic' } = {}): CallBarModel | null {
  const shell = options.shell ?? 'classic';
  const navigate = useNavigate();
  const { state, actions } = useVoiceConnection();
  const { isMicrophoneEnabled, isScreenShareEnabled } = useLocalMediaState();
  const publish = useVoicePublishPermissions();
  const { isSpeaking, speakingMap } = useSpeaking();
  const { user: currentUser } = useCurrentUser();
  const { isActive: isPTTActive, isKeyHeld, currentKeyDisplay, pttPress, pttRelease } = usePushToTalkStatus();

  // Hold-to-talk: one engaged hold at a time; the release path is idempotent
  // across pointerup / pointercancel / lostpointercapture.
  const holdEngagedRef = useRef(false);
  const micTurnedOff = useSyncExternalStore(subscribeCallMic, isMicTurnedOff);
  const serverMuted = state.isServerMuted;
  const holdStart = useCallback(() => {
    if (serverMuted) return false;
    holdEngagedRef.current = true;
    void pttPress?.();
    return true;
  }, [serverMuted, pttPress]);
  const holdEnd = useCallback(() => {
    if (!holdEngagedRef.current) return false;
    holdEngagedRef.current = false;
    void pttRelease?.();
    return true;
  }, [pttRelease]);

  // In a call = in a channel or a DM; the context type picks which (as the classic bar always did).
  const place = useMemo<CallPlace | null>(() => {
    if (!state.currentChannelId && !state.currentDmGroupId) return null;
    if (state.contextType === VoiceSessionType.Dm) {
      return { kind: 'dm', name: state.dmGroupName || 'Direct Message', dmGroupId: state.currentDmGroupId ?? '' };
    }
    return {
      kind: 'channel',
      name: state.channelName || 'Voice Channel',
      channelId: state.currentChannelId ?? '',
      communityId: state.communityId,
    };
  }, [state.contextType, state.currentChannelId, state.currentDmGroupId, state.channelName, state.dmGroupName, state.communityId]);

  // No community known (a channel call before its context arrived): the home
  // page, never a "/community/null/..." route.
  const callViewPath = !place
    ? '/'
    : place.kind === 'dm'
      ? `/direct-messages/${place.dmGroupId}`
      : place.communityId
        ? `/community/${place.communityId}/channel/${place.channelId}`
        : '/';

  const { revealVideoTiles, toggleScreenShare } = actions;
  const openCallView = useCallback(() => {
    // The state asks a Lounge DM conversation to show its call (it may be hidden in the conversation already).
    navigate(callViewPath, { state: { showCall: true } });
    // The classic call view shows the video tiles only once they are revealed. The Lounge's views show them
    // themselves: a channel's stage, and a DM conversation's inline call. The desktop app keeps a DM's route on
    // the old shell (the Lounge is web-only), so there its conversation is the classic call view and needs them.
    if (shell === 'classic' || (place?.kind === 'dm' && isElectron())) revealVideoTiles();
  }, [navigate, callViewPath, shell, place, revealVideoTiles]);
  const stopSharing = useCallback(() => {
    if (isScreenShareEnabled) settle('stop sharing', toggleScreenShare);
  }, [isScreenShareEnabled, toggleScreenShare]);

  const { toggleMute, toggleDeafen, leaveVoiceChannel, cancelReconnect } = actions;
  // Stable while the call's actions are, so memo'd children of the bar can skip renders.
  const barActions = useMemo<CallBarActions>(
    () => ({
      toggleMute: () => settle('mute', toggleMute),
      toggleDeafen: () => settle('deafen', toggleDeafen),
      leave: () => settle('leave', leaveVoiceChannel),
      cancel: () => settle('cancel reconnect', cancelReconnect),
      stopSharing,
      openCallView,
      holdStart,
      holdEnd,
      dismissMicNotice: () => setMicTurnedOff(false),
    }),
    [toggleMute, toggleDeafen, leaveVoiceChannel, cancelReconnect, stopSharing, openCallView, holdStart, holdEnd],
  );

  const room = state.room;
  const talking = useMemo(() => {
    for (const [id, speaking] of speakingMap) {
      if (!speaking || id === currentUser?.id) continue;
      const participant = room?.remoteParticipants?.get(id);
      return participant?.name || participant?.identity || null;
    }
    return null;
  }, [speakingMap, currentUser?.id, room]);

  if (!(state.isConnected || state.isConnecting) || !place) return null;

  const blocked = !publish.canSpeak && !isMicrophoneEnabled;
  const holdToTalk = isPTTActive && touch;
  const title = blocked
    ? publish.speakBlockedReason
    : serverMuted
      ? 'Server Muted — contact a moderator'
      : holdToTalk
        ? isKeyHeld ? 'Transmitting...' : 'Hold to talk'
        : isPTTActive
          ? isKeyHeld ? 'Transmitting...' : `Hold ${currentKeyDisplay} to talk`
          : !isMicrophoneEnabled ? 'Unmute' : 'Mute';
  // Names stay fixed ("Mute") with aria-pressed carrying the state; hold-to-talk isn't a toggle.
  const label = holdToTalk && !blocked ? 'Hold to talk' : 'Mute';
  const description = title === 'Mute' || title === 'Unmute' || title === label ? null : title;
  const youAreSpeaking = currentUser ? isSpeaking(currentUser.id) : false;

  return {
    place,
    phase: state.reconnect ? 'reconnecting' : state.isConnected ? 'connected' : 'connecting',
    reconnectAttempt: state.reconnect?.attempt ?? null,
    kindLabel: place.kind === 'dm' ? 'DM Voice Call' : 'Voice Connected',
    mic: {
      on: isMicrophoneEnabled,
      label,
      title,
      description,
      blocked,
      serverMuted,
      mode: holdToTalk ? 'holdToTalk' : isPTTActive ? 'pushToTalkKey' : 'toggle',
      tappable: !isPTTActive && !serverMuted,
      keyLabel: isPTTActive ? currentKeyDisplay : null,
      transmitting: isKeyHeld,
      speaking: isMicrophoneEnabled && youAreSpeaking,
    },
    // Not while pressing the mic button can't help.
    micNotice: micTurnedOff && !isMicrophoneEnabled && !serverMuted && !blocked ? MIC_TURNED_OFF_MESSAGE : null,
    deafened: state.isDeafened,
    sharingScreen: isScreenShareEnabled,
    talking,
    actions: barActions,
    callViewPath,
  };
}
