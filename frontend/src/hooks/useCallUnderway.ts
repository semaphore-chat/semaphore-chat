import { useVoice } from '../contexts/VoiceContext';
import { useAnyRecoveryPending } from '../data/voiceRecovery';
import { getSavedConnection } from '../features/voice/voiceActions';

/**
 * Whether a reload now could lose a call: one that is connected, joining or rejoining, one being recovered after
 * the last reload, or a saved connection that recovery has not picked up yet.
 */
export function useCallUnderway(): boolean {
  const { contextType, isConnecting, reconnect } = useVoice();
  const recovering = useAnyRecoveryPending();
  return contextType !== null || isConnecting || reconnect !== null || recovering || getSavedConnection() !== null;
}
