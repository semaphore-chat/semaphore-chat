/**
 * Entrance sounds that arrive while you are still joining. The call's effects (`useSoundboardEvents`) mount only
 * once the call is set, so this listens from above them and hands the event to the player to keep.
 * No livekit-client here: it is part of the first load.
 */
import { useEffect, useMemo } from 'react';
import { ServerEvents } from '@semaphore-chat/shared';
import { useVoice } from '../contexts/VoiceContext';
import { useBlockedUsers } from '../data/friends';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { soundEvents } from '../features/voice/soundEventPlayer';

export function useEntranceWhileJoining(): void {
  const { connectingChannelId } = useVoice();
  useServerEvent(ServerEvents.SOUNDBOARD_SOUND_PLAYED, (payload) => soundEvents.hold(payload));
  // Asked for with the join, so a blocked person's held entrance is already known to be theirs.
  const { blocked } = useBlockedUsers(Boolean(connectingChannelId));
  const blockedIds = useMemo(() => blocked.map((person) => person.id), [blocked]);
  useEffect(() => {
    if (blockedIds.length > 0) soundEvents.setPeopleBlocked(new Set(blockedIds));
  }, [blockedIds]);
}
