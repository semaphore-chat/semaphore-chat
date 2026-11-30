/**
 * The join's pending store and `voiceJoinMode`: one join at a time across every caller, named from the press
 * until it settles, so the stage can show the join instead of an enabled Join.
 */
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';

const m = vi.hoisted(() => ({ joinVoiceChannel: vi.fn() }));

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../features/users/userApiHelpers', () => ({
  getUserInfo: vi.fn(async (id: string) => ({ avatarUrl: `avatar-${id}` })),
}));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({
    state: { currentChannelId: null, isConnected: false },
    actions: { joinVoiceChannel: m.joinVoiceChannel },
  }),
}));
vi.mock('../../hooks/useSound', () => ({ playSound: vi.fn(), Sounds: { error: 'error' } }));
vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import { getPendingVoiceJoin, usePendingVoiceJoin, voiceJoinMode } from '../../data/voiceJoin';
import { useJoinVoiceRoom } from '../../data/voiceRoom';

const channel = {
  id: 'vc-1',
  name: 'Squad Up',
  communityId: 'c-1',
  isPrivate: false,
  createdAt: '2026-01-01T00:00:00.000Z',
};

beforeEach(() => {
  vi.clearAllMocks();
});

describe('voiceJoinMode', () => {
  it.each([
    [{ connect: true, speak: true }, 'full'],
    [{ connect: true, speak: false }, 'listen-only'],
    [{ connect: false, speak: true }, 'none'],
    [{ connect: false, speak: false }, 'none'],
  ] as const)('%o → %s', (can, mode) => {
    expect(voiceJoinMode(can)).toBe(mode);
  });
});

describe('the pending join', () => {
  it('names the channel from the press until the join settles, and a second press is busy', async () => {
    let finish: () => void = () => {};
    m.joinVoiceChannel.mockReturnValue(new Promise<void>((resolve) => (finish = resolve)));
    const { result } = renderHook(() => ({ join: useJoinVoiceRoom(), pending: usePendingVoiceJoin() }));
    expect(result.current.pending).toBeNull();

    let first: Promise<string> | undefined;
    act(() => {
      first = result.current.join(channel);
    });
    expect(getPendingVoiceJoin()).toBe('vc-1');
    await waitFor(() => expect(result.current.pending).toBe('vc-1'));

    // A double press (any caller) joins once.
    await expect(result.current.join(channel)).resolves.toBe('busy');
    expect(m.joinVoiceChannel).toHaveBeenCalledTimes(1);
    expect(m.joinVoiceChannel).toHaveBeenCalledWith('vc-1', 'Squad Up', 'c-1', false, '2026-01-01T00:00:00.000Z', undefined);

    await act(async () => finish());
    await expect(first).resolves.toBe('joined');
    await waitFor(() => expect(result.current.pending).toBeNull());
    expect(getPendingVoiceJoin()).toBeNull();
  });

  it('clears on a failure too', async () => {
    m.joinVoiceChannel.mockRejectedValue(new Error('503'));
    const { result } = renderHook(() => useJoinVoiceRoom());
    await expect(result.current(channel)).resolves.toBe('failed');
    expect(getPendingVoiceJoin()).toBeNull();
  });

  it("is busy, not joined, when another join path already holds the single slot", async () => {
    // handleJoinVoiceChannel reports false when it could not claim the slot (Retry, a recovery, a classic join).
    m.joinVoiceChannel.mockResolvedValue(false);
    const { result } = renderHook(() => useJoinVoiceRoom());
    await expect(result.current(channel)).resolves.toBe('busy');
    expect(getPendingVoiceJoin()).toBeNull();
  });
});
