import { useEffect } from 'react';
import { useQuery } from '@tanstack/react-query';
import type { Room } from 'livekit-client';
import { channelsControllerFindOneOptions } from '../api-client/@tanstack/react-query.gen';
import { applyChannelBitrate } from '../features/voice/channelBitrate';

/**
 * Keeps a running channel call on the channel's bitrate: CHANNEL_UPDATED
 * refetches the channel, and the new rate goes to the microphone's sender.
 */
export function useChannelBitrate(channelId: string | null, room: Room | null): void {
  const { data } = useQuery({
    ...channelsControllerFindOneOptions({ path: { id: channelId ?? '' } }),
    enabled: !!channelId,
  });
  // Undefined until the channel loads: nothing to say yet.
  const kbps = data === undefined ? undefined : (data.voiceBitrateKbps ?? null);

  useEffect(() => {
    if (!channelId || !room || kbps === undefined) return;
    void applyChannelBitrate(room, kbps);
  }, [channelId, room, kbps]);
}
