import { useQuery } from '@tanstack/react-query';
import {
  dmVoicePresenceControllerGetDmPresenceOptions,
  voicePresenceControllerGetChannelPresenceOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { VoicePresenceUserDto } from '../api-client/types.gen';

/** A call: a channel's room or a DM group's. */
export interface PresenceCall {
  kind: 'channel' | 'dm';
  id: string;
}

const EMPTY: readonly VoicePresenceUserDto[] = [];
/** A failed read is tried again soon: the replay notice is only as good as this list. */
const RETRY_MS = 10_000;

/**
 * The server's presence of a call, from the cache the socket hub keeps current. It is read also while you are in
 * the call: LiveKit does not carry the server's marks (the replay ones). Null reads nothing.
 */
export function useCallPresenceUsers(call: PresenceCall | null): readonly VoicePresenceUserDto[] {
  const channel = useQuery({
    ...voicePresenceControllerGetChannelPresenceOptions({ path: { channelId: call?.kind === 'channel' ? call.id : '' } }),
    enabled: call?.kind === 'channel',
    refetchInterval: (query) => (query.state.status === 'error' ? RETRY_MS : false),
  });
  const dm = useQuery({
    ...dmVoicePresenceControllerGetDmPresenceOptions({ path: { dmGroupId: call?.kind === 'dm' ? call.id : '' } }),
    enabled: call?.kind === 'dm',
    refetchInterval: (query) => (query.state.status === 'error' ? RETRY_MS : false),
  });
  if (!call) return EMPTY;
  return (call.kind === 'channel' ? channel.data?.users : dm.data?.users) ?? EMPTY;
}
