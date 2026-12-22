import { useRef } from 'react';
import { ServerEvents } from '@semaphore-chat/shared';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { useVoiceDispatch, VoiceActionType } from '../contexts/VoiceContext';
import { useRoom } from './useRoom';
import { useCurrentUser } from './useCurrentUser';
import { logger } from '../utils/logger';
import { cancelMicWait } from '../features/voice/voiceActions';
import { playSound, Sounds } from './useSound';

/**
 * Hook that listens for VOICE_CHANNEL_USER_UPDATED events and enforces
 * server mute state on the local user.
 *
 * When the local user is server-muted:
 * - Dispatches SET_SERVER_MUTED to VoiceContext
 * - Forces mic off via LiveKit
 *
 * When the local user is server-unmuted:
 * - Dispatches SET_SERVER_MUTED(false) to VoiceContext
 * - Does NOT re-enable mic (user must unmute themselves)
 */
export const useServerMuteEffect = () => {
  const { dispatch } = useVoiceDispatch();
  const { room } = useRoom();
  const { user } = useCurrentUser();
  const wasServerMutedRef = useRef(false);

  useServerEvent(ServerEvents.VOICE_CHANNEL_USER_UPDATED, (payload) => {
    if (!user || payload.userId !== user.id) return;

    const isServerMuted = payload.user.isServerMuted ?? false;

    dispatch({ type: VoiceActionType.SetServerMuted, payload: isServerMuted });

    // Only play error sound on the unmuted → muted transition
    if (isServerMuted && !wasServerMutedRef.current) {
      playSound(Sounds.error);
    }
    wasServerMutedRef.current = isServerMuted;

    if (isServerMuted && room) {
      cancelMicWait(room);
      room.localParticipant.setMicrophoneEnabled(false).catch((err) => {
        logger.warn('[Voice] Failed to force mic off for server mute:', err);
      });
    }

    logger.info('[Voice] Server mute state updated:', isServerMuted);
  });
};
