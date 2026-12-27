import { useEffect } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { ServerEvents } from '@semaphore-chat/shared';
import type { Room, RoomEvent } from 'livekit-client';
import { channelsControllerFindOneOptions } from '../api-client/@tanstack/react-query.gen';
import { applyChannelBitrate } from '../features/voice/channelBitrate';
import { ROOM_EVENT } from '../features/voice/livekitEvents';
import { useServerEvent } from '../socket-hub/useServerEvent';

/**
 * Keeps a running channel call on the channel's bitrate: CHANNEL_UPDATED
 * refetches the channel, and the new rate goes to the microphone's sender.
 * (An event missed while disconnected is covered by the hub's refetch of the
 * channel after it reconnects.)
 */
export function useChannelBitrate(channelId: string | null, room: Room | null): void {
  const queryClient = useQueryClient();
  const options = channelsControllerFindOneOptions({ path: { id: channelId ?? '' } });
  const { data } = useQuery({ ...options, enabled: !!channelId });
  // Undefined until the channel loads: nothing to say yet.
  const kbps = data === undefined ? undefined : (data.voiceBitrateKbps ?? null);

  useServerEvent(ServerEvents.CHANNEL_UPDATED, ({ channel }) => {
    if (channel.id === channelId) void queryClient.invalidateQueries({ queryKey: options.queryKey });
  });

  useEffect(() => {
    if (!channelId || !room || kbps === undefined) return;
    const apply = () => void applyChannelBitrate(room, kbps);
    apply();
    // A publish under way during a change may still carry the old rate.
    room.on(ROOM_EVENT.LocalTrackPublished as RoomEvent.LocalTrackPublished, apply);
    return () => {
      room.off(ROOM_EVENT.LocalTrackPublished as RoomEvent.LocalTrackPublished, apply);
    };
  }, [channelId, room, kbps]);
}
