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

const room = { on: vi.fn(), off: vi.fn() } as unknown as Room;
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

  it('applies a change again when the microphone that was being published arrives', async () => {
    const { applyChannelBitrate: apply } = await vi.importActual<typeof import('../../features/voice/channelBitrate')>(
      '../../features/voice/channelBitrate',
    );
    vi.mocked(applyChannelBitrate).mockImplementation(apply);
    vi.mocked(channelsControllerFindOne).mockReset().mockResolvedValueOnce(answers(64)).mockResolvedValue(answers(128));
    const listeners = new Set<() => void>();
    const mic: { publication?: unknown } = {};
    const publishing = {
      options: { publishDefaults: {} },
      localParticipant: { getTrackPublication: () => mic.publication },
      on: (_: string, listener: () => void) => listeners.add(listener),
      off: (_: string, listener: () => void) => listeners.delete(listener),
    } as unknown as Room;
    const eventBus = createEventBus();
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
    const { unmount } = renderHook(() => useChannelBitrate('ch-1', publishing), {
      wrapper: createTestHubWrapper({ queryClient, eventBus }),
    });
    await waitFor(() => expect(publishing.options.publishDefaults?.audioPreset?.maxBitrate).toBe(64_000));
    act(() => eventBus.emit(ServerEvents.CHANNEL_UPDATED, { communityId: 'c1', channel: { id: 'ch-1' } } as never));
    await waitFor(() => expect(publishing.options.publishDefaults?.audioPreset?.maxBitrate).toBe(128_000));

    // The publish began before the change, so its sender carries the old rate
    const setParameters = vi.fn(async () => {});
    mic.publication = { track: { sender: { getParameters: () => ({ encodings: [{ maxBitrate: 64_000 }] }), setParameters } } };
    act(() => listeners.forEach((listener) => listener()));

    await waitFor(() => expect(setParameters).toHaveBeenCalledWith({ encodings: [{ maxBitrate: 128_000 }] }));
    unmount();
    expect(listeners.size).toBe(0);
  });
});
