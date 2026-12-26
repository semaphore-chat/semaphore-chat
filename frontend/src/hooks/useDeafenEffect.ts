import { useEffect } from 'react';
import { logger } from '../utils/logger';
import { useVoice } from '../contexts/VoiceContext';
import { useRoom } from './useRoom';
import { audioBoostManager } from '../features/voice/audioBoostManager';
import { applyRemoteAudio } from '../features/voice/remoteAudio';

/**
 * Deafen: tells audioBoostManager, which silences every remote audio path, and applies it to everyone in the room.
 * Undeafen brings each person back at their stored volume (0 stays silent).
 *
 * People and tracks that arrive later are useRemoteVolumeEffect's. Mount both once, above the screens.
 */
export const useDeafenEffect = () => {
  const { room } = useRoom();
  const { isDeafened } = useVoice();

  useEffect(() => {
    if (!room) return;
    // The flag first, so GainNode paths and track volumes change together.
    audioBoostManager.setDeafened(isDeafened);
    applyRemoteAudio(room);
    logger.dev(isDeafened ? '[Voice] Deafened' : '[Voice] Not deafened: remote audio at the stored volumes');
  }, [room, isDeafened]);
};
