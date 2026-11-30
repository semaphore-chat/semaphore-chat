/**
 * A DM's call, headlessly: what the conversation can offer (start, join, the
 * incoming ring), who is in it, and whether the call is moving.
 *
 * `dmCallMode` is pure and ordered: in the call (or joining it, a reconnect
 * included) first, then a recovery into it, then the ring, then someone else
 * already in it, then nothing.
 *
 * Headless: no UI imports; the prompt is the same `useIncomingCallPrompt` the
 * old shell's banner renders.
 */
import { useCallback, useMemo } from 'react';
import { VoiceSessionType, type VoiceState } from '../contexts/VoiceContext';
import { useIncomingCall } from '../contexts/IncomingCallContext';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useDmGroup } from '../hooks/useDmGroup';
import { useLocalMediaState } from '../hooks/useLocalMediaState';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { getDmDisplayName } from '../utils/dmHelpers';
import { logger } from '../utils/logger';
import { dmPlaceKey } from './callPlace';
import { useIncomingCallPrompt, type IncomingCallPrompt } from './incomingCall';
import { useCallPeople, type VoiceRoomPeople } from './voiceRoom';
import { useDmRecoveryPending } from './voiceRecovery';
import { claimCallPending, clearCallPending, useCallPending } from './voiceJoin';

export type DmCallMode = 'idle' | 'available' | 'ringing' | 'rejoining' | 'joining' | 'inCall';

/**
 * What pressing start/join did. `alreadyHere` never leaves and rejoins this
 * DM's call, `busy` is a press while a join for another place (or this one) is
 * running, and `notReady` comes before the DM group's name has loaded.
 */
export type DmCallOutcome = 'joined' | 'alreadyHere' | 'busy' | 'cancelled' | 'failed' | 'notReady';

export interface DmCallInput {
  /** The ring belongs to this DM. */
  ringingHere: boolean;
  /** How many other people are in the call. */
  othersInCall: number;
  /** A saved connection is being recovered into this DM. */
  recoveryPending: boolean;
}

/**
 * Pure: the DM's call mode. Precedence: inCall, or joining this DM (a reconnect
 * counts as joining) > rejoining > ringing > available (someone is in it) >
 * idle.
 */
export function dmCallMode(
  state: Pick<
    VoiceState,
    'contextType' | 'currentDmGroupId' | 'connectingDmGroupId' | 'isConnected' | 'isConnecting' | 'reconnect'
  >,
  dmGroupId: string,
  { ringingHere, othersInCall, recoveryPending }: DmCallInput,
): DmCallMode {
  const inThisDm = state.contextType === VoiceSessionType.Dm && state.currentDmGroupId === dmGroupId;
  const joiningThisDm = state.isConnecting && state.connectingDmGroupId === dmGroupId;
  if (joiningThisDm) return 'joining';
  if (inThisDm) {
    // A reconnect keeps the call connected; it reads as joining until it settles.
    if (state.isConnecting || state.reconnect !== null) return 'joining';
    if (state.isConnected) return 'inCall';
  }
  if (recoveryPending) return 'rejoining';
  if (ringingHere) return 'ringing';
  if (othersInCall > 0) return 'available';
  return 'idle';
}

export interface DmCall {
  mode: DmCallMode;
  people: VoiceRoomPeople;
  /** The ring, when it is this DM's. */
  prompt: IncomingCallPrompt | null;
  /** Joins, then turns the camera on when `video`. */
  start(options: { video: boolean }): Promise<DmCallOutcome>;
  join(): Promise<DmCallOutcome>;
  /** The name of the other call you are in, if any (joining this DM moves you). */
  elsewhere: string | null;
  /** A join started from the call surface is still running. */
  pending: boolean;
}

/** The DM's call, for the conversation's call control and its stage. */
export function useDmCall(dmGroupId: string): DmCall {
  const { state, actions } = useVoiceConnection();
  const { joinDmVoice, toggleVideo } = actions;
  const { isCameraEnabled } = useLocalMediaState();
  const people = useCallPeople({ kind: 'dm', dmGroupId });
  const { incomingCall } = useIncomingCall();
  const incomingPrompt = useIncomingCallPrompt();
  const recoveryPending = useDmRecoveryPending(dmGroupId);
  const { data: dmGroup } = useDmGroup(dmGroupId);
  const { user } = useCurrentUser();
  const key = dmPlaceKey(dmGroupId);
  const pending = useCallPending(key);

  const ringingHere = incomingCall?.dmGroupId === dmGroupId;
  const mode = dmCallMode(state, dmGroupId, {
    ringingHere,
    othersInCall: people.count,
    recoveryPending,
  });
  const prompt = ringingHere ? incomingPrompt : null;

  const inThisDm = state.contextType === VoiceSessionType.Dm && state.currentDmGroupId === dmGroupId;
  const joiningHere = state.isConnecting && state.connectingDmGroupId === dmGroupId;
  const elsewhere =
    (state.isConnected || state.isConnecting) && !inThisDm && !joiningHere
      ? state.channelName || state.dmGroupName || null
      : null;

  // The voice session keeps the name (the bar and recovery need it), so the
  // call waits for the conversation's group.
  const dmGroupName = dmGroup ? getDmDisplayName(dmGroup, user?.id) : null;

  // A camera failure must not undo a join: log it, and report the join itself.
  const turnCameraOn = useCallback(async () => {
    try {
      await toggleVideo();
    } catch (error) {
      logger.error('Joined the DM call but the camera failed:', error);
    }
  }, [toggleVideo]);

  const enter = useCallback(
    async (video: boolean): Promise<DmCallOutcome> => {
      // Already in this call: never leave and rejoin it. A video start only
      // turns the camera on when it is off.
      if (inThisDm && state.isConnected) {
        if (video && !isCameraEnabled) await turnCameraOn();
        return 'alreadyHere';
      }
      // One join at a time: a double tap (this DM) or a press while another
      // join runs changes nothing.
      if (joiningHere || pending) return 'busy';
      if (!dmGroupName) return 'notReady';
      // Another call place's join is pending: do not take over its marker.
      if (!claimCallPending(key)) return 'busy';
      try {
        const outcome = await joinDmVoice(dmGroupId, dmGroupName);
        // 'busy': another join path held the voice slot; 'cancelled': hung up.
        if (outcome !== 'joined') return outcome;
        if (video) await turnCameraOn();
        return 'joined';
      } catch (error) {
        logger.error('Failed to start DM voice call:', error);
        return 'failed';
      } finally {
        clearCallPending(key);
      }
    },
    [
      inThisDm,
      state.isConnected,
      isCameraEnabled,
      joiningHere,
      pending,
      dmGroupName,
      key,
      dmGroupId,
      joinDmVoice,
      turnCameraOn,
    ],
  );

  const start = useCallback((options: { video: boolean }) => enter(options.video), [enter]);
  const join = useCallback(() => enter(false), [enter]);

  return useMemo(
    () => ({ mode, people, prompt, start, join, elsewhere, pending }),
    [mode, people, prompt, start, join, elsewhere, pending],
  );
}
