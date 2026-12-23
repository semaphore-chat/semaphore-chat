/**
 * The voice user menu's server-side half: whether this is you, whether you may
 * server-mute them, whether they are server-muted now, the two actions (open
 * their profile; server mute/unmute; remove from your call, on the same right),
 * and whether the last mute failed.
 *
 * The RBAC check and the REST call are classic's (`VoiceUserContextMenu`):
 * MUTE_PARTICIPANT on the community, and
 * `livekitControllerMuteParticipant` on the current channel. The muted flag
 * comes from the REST voice-presence cache, which the socket hub keeps current
 * (LiveKit does not carry server mute). So does the person's `canModerate`,
 * the moderator's per-target check on top of the community permission.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 */
import { useCallback, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { voicePresenceControllerGetChannelPresenceOptions } from '../api-client/@tanstack/react-query.gen';
import { livekitControllerMuteParticipant, livekitControllerRemoveParticipant } from '../api-client/sdk.gen';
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
  /** The last server mute/unmute failed; the menu says so instead of closing. */
  muteFailed: boolean;
  /** Resolves true when the server accepted the change. */
  toggleServerMute(): Promise<boolean>;
  /**
   * Takes them out of your call alone: they stay a member and may join again.
   * Rejects with the server's answer when it refuses. The server checks the
   * right and the rank that server mute needs (`canServerMute`).
   */
  removeFromCall(): Promise<void>;
  openProfile(): void;
}

/**
 * The menu's server half. `communityId` is null in a DM call: there is no
 * community permission to check, no channel presence to read and no server
 * mute, so `canServerMute` is false there.
 */
export function useVoiceUserMenu(identity: string, communityId: string | null): VoiceUserMenu {
  const state = useVoice();
  const room = useOptionalRoom()?.room ?? null;
  const channelId = state.currentChannelId;
  const mutedUsers = useServerMutedVoiceUsers(channelId);
  const serverMuted = mutedUsers.has(identity);
  const { data: presence } = useQuery({
    ...voicePresenceControllerGetChannelPresenceOptions({ path: { channelId: channelId ?? '' } }),
    enabled: !!channelId && communityId !== null,
    // Read again as the menu opens: a socket write makes the cached answer look
    // fresh, but it names nobody's `canModerate`.
    refetchOnMount: 'always',
  });
  // Socket events add people without it; then the community check alone decides.
  const canModerate = presence?.users.find((user) => user.id === identity)?.canModerate;
  const permitted = useCanPerformAction(
    'COMMUNITY',
    communityId ?? undefined,
    RBAC_ACTIONS.MUTE_PARTICIPANT,
  );
  const canServerMute = communityId !== null && permitted && (canModerate ?? true);
  const { openProfile } = useUserProfile();
  const [muteFailed, setMuteFailed] = useState(false);

  const toggleServerMute = useCallback(async (): Promise<boolean> => {
    if (!channelId || communityId === null) return false;
    setMuteFailed(false);
    try {
      await livekitControllerMuteParticipant({
        path: { channelId },
        body: { participantIdentity: identity, mute: !serverMuted },
        throwOnError: true,
      });
      return true;
    } catch (error) {
      logger.error('Failed to server mute/unmute participant:', error);
      setMuteFailed(true);
      return false;
    }
  }, [channelId, communityId, identity, serverMuted]);

  const removeFromCall = useCallback(async (): Promise<void> => {
    if (!channelId || communityId === null) throw new Error('Not in a channel call');
    try {
      await livekitControllerRemoveParticipant({
        path: { channelId },
        body: { participantIdentity: identity },
        throwOnError: true,
      });
    } catch (error) {
      logger.error('Failed to remove participant from the call:', error);
      throw error;
    }
  }, [channelId, communityId, identity]);

  const open = useCallback(() => openProfile(identity), [identity, openProfile]);

  return {
    isLocal: room?.localParticipant?.identity === identity,
    canServerMute,
    serverMuted,
    muteFailed,
    toggleServerMute,
    removeFromCall,
    openProfile: open,
  };
}
