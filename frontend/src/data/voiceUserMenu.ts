/**
 * The voice user menu's server-side half: whether this is you, whether you may
 * server-mute them, whether they are server-muted now, and the two actions
 * (open their profile; server mute/unmute).
 *
 * The RBAC check and the REST call are classic's (`VoiceUserContextMenu`):
 * MUTE_PARTICIPANT on the community, and
 * `livekitControllerMuteParticipant` on the current channel. The muted flag
 * comes from the REST voice-presence cache, which the socket hub keeps current
 * (LiveKit does not carry server mute).
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback } from 'react';
import { livekitControllerMuteParticipant } from '../api-client/sdk.gen';
import { useVoice } from '../contexts/VoiceContext';
import { useUserProfile } from '../contexts/UserProfileContext';
import { RBAC_ACTIONS } from '../constants/rbacActions';
import { useCanPerformAction } from '../features/roles/useUserPermissions';
import { useOptionalRoom } from '../hooks/useRoom';
import { useServerMutedVoiceUsers } from '../hooks/useServerMutedVoiceUsers';
import { logger } from '../utils/logger';

export interface VoiceUserMenu {
  /** This is your own participant: classic's menu offers only View profile. */
  isLocal: boolean;
  canServerMute: boolean;
  serverMuted: boolean;
  toggleServerMute(): Promise<void>;
  openProfile(): void;
}

export function useVoiceUserMenu(identity: string, communityId: string): VoiceUserMenu {
  const state = useVoice();
  const room = useOptionalRoom()?.room ?? null;
  const mutedUsers = useServerMutedVoiceUsers(state.currentChannelId);
  const serverMuted = mutedUsers.has(identity);
  const canServerMute = useCanPerformAction('COMMUNITY', communityId, RBAC_ACTIONS.MUTE_PARTICIPANT);
  const { openProfile } = useUserProfile();
  const channelId = state.currentChannelId;

  const toggleServerMute = useCallback(async () => {
    if (!channelId) return;
    try {
      await livekitControllerMuteParticipant({
        path: { channelId },
        body: { participantIdentity: identity, mute: !serverMuted },
        throwOnError: true,
      });
    } catch (error) {
      logger.error('Failed to server mute/unmute participant:', error);
    }
  }, [channelId, identity, serverMuted]);

  const open = useCallback(() => openProfile(identity), [identity, openProfile]);

  return {
    isLocal: room?.localParticipant?.identity === identity,
    canServerMute,
    serverMuted,
    toggleServerMute,
    openProfile: open,
  };
}
