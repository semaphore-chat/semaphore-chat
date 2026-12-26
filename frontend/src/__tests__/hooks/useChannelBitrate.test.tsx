import { describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClient } from '@tanstack/react-query';
import type { Room } from 'livekit-client';
import { ServerEvents } from '@semaphore-chat/shared';
import { useChannelBitrate } from '../../hooks/useChannelBitrate';
import { applyChannelBitrate } from '../../features/voice/channelBitrate';
import { createEventBus } from '../../socket-hub/emitter';
import { channelsControllerFindOne } from '../../api-client/sdk.gen';
import { createTestHubWrapper } from '../test-utils/wrappers';

vi.mock('../../features/voice/channelBitrate', () => ({ applyChannelBitrate: vi.fn() }));
vi.mock('../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  channelsControllerFindOne: vi.fn(),
}));

const room = {} as Room;
const answers = (voiceBitrateKbps: number) => ({ data: { id: 'ch-1', voiceBitrateKbps } }) as never;

describe('useChannelBitrate', () => {
  it('applies the rate, and the new one when the channel is updated', async () => {
    vi.mocked(channelsControllerFindOne).mockResolvedValueOnce(answers(64)).mockResolvedValue(answers(128));
    const eventBus = createEventBus();
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
    renderHook(() => useChannelBitrate('ch-1', room), { wrapper: createTestHubWrapper({ queryClient, eventBus }) });
    await waitFor(() => expect(applyChannelBitrate).toHaveBeenCalledWith(room, 64));

    // Another channel's update is not ours
    act(() => eventBus.emit(ServerEvents.CHANNEL_UPDATED, { communityId: 'c1', channel: { id: 'other' } } as never));
    expect(channelsControllerFindOne).toHaveBeenCalledTimes(1);

    act(() => eventBus.emit(ServerEvents.CHANNEL_UPDATED, { communityId: 'c1', channel: { id: 'ch-1' } } as never));
    await waitFor(() => expect(applyChannelBitrate).toHaveBeenLastCalledWith(room, 128));
  });
});
