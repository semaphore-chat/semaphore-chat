/**
 * The ringing direct-message call, with what answering and declining it do. Headless: the old
 * shell's IncomingCallBanner and the new shell's banner both render from it.
 */
import { useIncomingCall } from '../contexts/IncomingCallContext';
import { useVoiceConnection, type DmVoiceJoinOutcome } from '../hooks/useVoiceConnection';
import { playSound, Sounds } from '../hooks/useSound';
import { logger } from '../utils/logger';
import { dmVoicePresenceControllerDeclineDmVoiceCall } from '../api-client/sdk.gen';

export interface IncomingCallPrompt {
  /** The DM group the call rings for. */
  dmGroupId: string;
  callerName: string;
  /** The caller's avatar file id (an authenticated file), or null. */
  callerAvatarFileId: string | null;
  groupName: string;
  /**
   * Joins the call, then stops the ringing when the join landed. A failed join is logged
   * (`'failed'`), and any outcome but `'joined'` leaves the prompt ringing.
   */
  accept(): Promise<DmVoiceJoinOutcome | 'failed'>;
  /** Stops the ringing now and tells the caller (best effort). */
  decline(): void;
}

/** The call ringing for this user, or null when nothing rings. */
export function useIncomingCallPrompt(): IncomingCallPrompt | null {
  const { incomingCall, dismissCall } = useIncomingCall();
  const { actions } = useVoiceConnection();
  if (!incomingCall) {
    return null;
  }
  return {
    dmGroupId: incomingCall.dmGroupId,
    callerName: incomingCall.callerName,
    callerAvatarFileId: incomingCall.callerAvatar,
    groupName: incomingCall.dmGroupName,
    accept: async () => {
      try {
        const outcome = await actions.joinDmVoice(incomingCall.dmGroupId, incomingCall.dmGroupName);
        if (outcome === 'joined') dismissCall();
        return outcome;
      } catch (error) {
        logger.error('Failed to accept incoming DM voice call:', error);
        return 'failed';
      }
    },
    decline: () => {
      playSound(Sounds.callEnded);
      // Stop ringing here whatever the server answers: the request only tells
      // the caller and this account's other devices.
      dismissCall();
      dmVoicePresenceControllerDeclineDmVoiceCall({
        path: { dmGroupId: incomingCall.dmGroupId },
        throwOnError: true,
      }).catch((error: unknown) => {
        logger.warn('Failed to decline the incoming DM voice call:', error);
      });
    },
  };
}
