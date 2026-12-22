import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import { useVoiceRecovery } from '../../hooks/useVoiceRecovery';
import { useDmRecoveryPending, useRecoveryPending, setRecoveryPending } from '../../data/voiceRecovery';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import type { SavedVoiceConnection } from '../../features/voice/voiceActions';

const mockJoin = vi.fn().mockResolvedValue(undefined);
const mockJoinDm = vi.fn().mockResolvedValue(undefined);
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({
    state: { isConnected: false, isConnecting: false },
    actions: { joinVoiceChannel: mockJoin, joinDmVoice: mockJoinDm },
  }),
}));

vi.mock('@tanstack/react-query', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useQuery: () => ({ data: { id: 'me' }, isLoading: false }),
}));

let mockSaved: SavedVoiceConnection | null = null;
const mockClearSaved = vi.fn();
vi.mock('../../features/voice/voiceActions', () => ({
  getSavedConnection: () => mockSaved,
  clearSavedConnection: () => mockClearSaved(),
}));

vi.mock('../../utils/logger', () => ({ logger: { info: vi.fn(), warn: vi.fn(), error: vi.fn() } }));

const base: SavedVoiceConnection = {
  userId: 'me',
  contextType: VoiceSessionType.Channel,
  channelId: 'ch-1',
  channelName: 'Hangout',
  communityId: 'c1',
  isPrivate: false,
  createdAt: '2025-01-01T00:00:00Z',
  timestamp: Date.now(),
};

describe('useVoiceRecovery — mic state', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('rejoins muted when the saved connection had the mic off', async () => {
    mockSaved = { ...base, micMuted: true };
    renderHook(() => useVoiceRecovery());
    await waitFor(() => expect(mockJoin).toHaveBeenCalled());
    expect(mockJoin).toHaveBeenCalledWith('ch-1', 'Hangout', 'c1', false, '2025-01-01T00:00:00Z', { startMuted: true });
  });

  it('rejoins with the mic on when it was on', async () => {
    mockSaved = { ...base, micMuted: false };
    renderHook(() => useVoiceRecovery());
    await waitFor(() => expect(mockJoin).toHaveBeenCalled());
    expect(mockJoin).toHaveBeenCalledWith('ch-1', 'Hangout', 'c1', false, '2025-01-01T00:00:00Z', { startMuted: false });
  });

  it('rejoins a DM call muted when the mic was off', async () => {
    mockSaved = {
      userId: 'me',
      contextType: VoiceSessionType.Dm,
      dmGroupId: 'dm-1',
      dmGroupName: 'Hangout',
      micMuted: true,
      timestamp: Date.now(),
    };
    renderHook(() => useVoiceRecovery());
    await waitFor(() => expect(mockJoinDm).toHaveBeenCalledWith('dm-1', 'Hangout', { startMuted: true }));
  });

  it('treats an older saved record without micMuted as unmuted', async () => {
    mockSaved = { ...base };
    renderHook(() => useVoiceRecovery());
    await waitFor(() => expect(mockJoin).toHaveBeenCalled());
    expect(mockJoin.mock.calls[0][5]).toEqual({ startMuted: false });
  });
});

describe('useVoiceRecovery — whose connection', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("never rejoins another user's saved connection (someone signed in after them), and forgets it", async () => {
    mockSaved = { ...base, userId: 'previous-user' };
    renderHook(() => useVoiceRecovery());
    await waitFor(() => expect(mockClearSaved).toHaveBeenCalled());
    expect(mockJoin).not.toHaveBeenCalled();
  });

  it('never rejoins a saved connection that does not say whose it is', async () => {
    mockSaved = { ...base, userId: undefined };
    renderHook(() => useVoiceRecovery());
    await waitFor(() => expect(mockClearSaved).toHaveBeenCalled());
    expect(mockJoin).not.toHaveBeenCalled();
  });

  it("rejoins the signed-in user's own saved connection", async () => {
    mockSaved = { ...base };
    renderHook(() => useVoiceRecovery());
    await waitFor(() => expect(mockJoin).toHaveBeenCalled());
  });
});

/** `Promise.withResolvers` is ES2024; the app targets ES2020. */
function deferred() {
  let resolve!: () => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<void>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('useVoiceRecovery — recovery pending', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setRecoveryPending(null);
  });

  it("pending from the attempt's start until it settles", async () => {
    mockSaved = { ...base };
    const attempt = deferred();
    mockJoin.mockReturnValueOnce(attempt.promise);
    const { result } = renderHook(() => ({
      recovery: useVoiceRecovery(),
      pending: useRecoveryPending('ch-1'),
    }));

    await waitFor(() => expect(mockJoin).toHaveBeenCalled());
    expect(result.current.pending).toBe(true);
    expect(result.current.recovery.isRecovering).toBe(true);

    attempt.resolve();
    await waitFor(() => expect(result.current.pending).toBe(false));
    expect(result.current.recovery.isRecovering).toBe(false);
  });

  it('clears pending when the attempt fails', async () => {
    mockSaved = { ...base };
    const attempt = deferred();
    mockJoin.mockReturnValueOnce(attempt.promise);
    const { result } = renderHook(() => ({
      recovery: useVoiceRecovery(),
      pending: useRecoveryPending('ch-1'),
    }));

    await waitFor(() => expect(result.current.pending).toBe(true));
    attempt.reject(new Error('nope'));
    await waitFor(() => expect(result.current.pending).toBe(false));
    expect(result.current.recovery.recoveryError).toBe('nope');
  });

  it('a DM recovery holds its own `dm:<id>` key, not a channel id', async () => {
    mockSaved = {
      userId: 'me',
      contextType: VoiceSessionType.Dm,
      dmGroupId: 'dm-1',
      dmGroupName: 'Hangout',
      timestamp: Date.now(),
    };
    const attempt = deferred();
    mockJoinDm.mockReturnValueOnce(attempt.promise);
    const { result } = renderHook(() => ({
      recovery: useVoiceRecovery(),
      dmPending: useDmRecoveryPending('dm-1'),
      rawKey: useRecoveryPending('dm:dm-1'),
      channelKey: useRecoveryPending('dm-1'),
    }));

    await waitFor(() => expect(mockJoinDm).toHaveBeenCalledWith('dm-1', 'Hangout', { startMuted: false }));
    expect(mockJoin).not.toHaveBeenCalled();
    expect(result.current.dmPending).toBe(true);
    expect(result.current.rawKey).toBe(true);
    expect(result.current.channelKey).toBe(false);

    attempt.resolve();
    await waitFor(() => expect(result.current.dmPending).toBe(false));
    expect(result.current.rawKey).toBe(false);
  });
});
