/**
 * A DM's call data (`dmCallMode`, `useDmCall`): the mode's precedence, the ring
 * for this group only, starting with or without video, and the pending join.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import type { IncomingCallPrompt } from '../../data/incomingCall';
import type { VoiceRoomPeople } from '../../data/voiceRoom';

const voice = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  joinDmVoice: vi.fn(),
  toggleVideo: vi.fn(),
}));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({
    state: voice.state,
    actions: { joinDmVoice: voice.joinDmVoice, toggleVideo: voice.toggleVideo },
  }),
}));

const roomPeople = vi.hoisted(() => ({ current: null as unknown }));
vi.mock('../../data/voiceRoom', () => ({
  useCallPeople: () => roomPeople.current,
  useVoiceRoomPeople: () => roomPeople.current,
}));

const incoming = vi.hoisted(() => ({
  call: null as null | { dmGroupId: string; dmGroupName: string; callerName: string; callerAvatar: string | null; startedAt: number },
  prompt: null as IncomingCallPrompt | null,
}));
vi.mock('../../contexts/IncomingCallContext', () => ({
  useIncomingCall: () => ({ incomingCall: incoming.call, dismissCall: vi.fn(), showIncomingCall: vi.fn() }),
}));
vi.mock('../../data/incomingCall', () => ({ useIncomingCallPrompt: () => incoming.prompt }));

const recovery = vi.hoisted(() => ({ pending: false }));
vi.mock('../../data/voiceRecovery', () => ({ useDmRecoveryPending: () => recovery.pending }));

const dmGroup = vi.hoisted(() => ({ current: { id: 'dm-1', name: 'Hangout', isGroup: true, members: [] } as unknown }));
vi.mock('../../hooks/useDmGroup', () => ({ useDmGroup: () => ({ data: dmGroup.current }) }));
vi.mock('../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));

const logger = vi.hoisted(() => ({ error: vi.fn(), info: vi.fn(), warn: vi.fn() }));
vi.mock('../../utils/logger', () => ({ logger }));

import { dmCallMode, useDmCall } from '../../data/dmCall';
import { setCallPending } from '../../data/voiceJoin';

function people(count: number): VoiceRoomPeople {
  return {
    people: Array.from({ length: count }, (_, i) => ({
      id: `u-${i}`,
      name: `User ${i}`,
      avatarFileId: null,
      deafened: false,
      serverMuted: false,
    })),
    users: [],
    count,
    speaking: new Set(),
    youAreHere: false,
    localIdentity: undefined,
    status: 'success',
    isLoading: false,
    error: null,
  };
}

const idle = {
  contextType: null,
  currentDmGroupId: null,
  connectingDmGroupId: null,
  isConnected: false,
  isConnecting: false,
  reconnect: null,
};

/** `Promise.withResolvers` is ES2024; the app targets ES2020. */
function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

const input = (over: Partial<Parameters<typeof dmCallMode>[2]> = {}) => ({
  ringingHere: false,
  othersInCall: 0,
  recoveryPending: false,
  ...over,
});

describe('dmCallMode', () => {
  it('idle when nothing rings and nobody is in it', () => {
    expect(dmCallMode(idle, 'dm-1', input())).toBe('idle');
  });

  it('available when someone else is in it', () => {
    expect(dmCallMode(idle, 'dm-1', input({ othersInCall: 2 }))).toBe('available');
  });

  it('ringing when the ring is this DM’s', () => {
    expect(dmCallMode(idle, 'dm-1', input({ ringingHere: true }))).toBe('ringing');
  });

  it('rejoining while its saved connection is recovered', () => {
    expect(dmCallMode(idle, 'dm-1', input({ recoveryPending: true }))).toBe('rejoining');
  });

  it('joining while a join for this DM is in flight, even before it connects', () => {
    expect(
      dmCallMode(
        { ...idle, isConnecting: true, connectingDmGroupId: 'dm-1' },
        'dm-1',
        input({ ringingHere: true, recoveryPending: true }),
      ),
    ).toBe('joining');
    expect(
      dmCallMode({ ...idle, isConnecting: true, connectingDmGroupId: 'dm-2' }, 'dm-1', input()),
    ).toBe('idle');
  });

  it('inCall when connected to it', () => {
    expect(
      dmCallMode(
        { ...idle, isConnected: true, contextType: VoiceSessionType.Dm, currentDmGroupId: 'dm-1' },
        'dm-1',
        input({ ringingHere: true, othersInCall: 3, recoveryPending: true }),
      ),
    ).toBe('inCall');
  });

  it('a reconnect in this DM reads as joining, not inCall', () => {
    expect(
      dmCallMode(
        {
          ...idle,
          isConnected: true,
          contextType: VoiceSessionType.Dm,
          currentDmGroupId: 'dm-1',
          reconnect: { attempt: 1, maxAttempts: 5, nextRetryAt: null },
        },
        'dm-1',
        input(),
      ),
    ).toBe('joining');
  });

  it('precedence: joining > rejoining > ringing > available', () => {
    const joining = { ...idle, isConnecting: true, connectingDmGroupId: 'dm-1' };
    expect(dmCallMode(joining, 'dm-1', input({ ringingHere: true, othersInCall: 1, recoveryPending: true }))).toBe(
      'joining',
    );
    expect(dmCallMode(idle, 'dm-1', input({ ringingHere: true, othersInCall: 1, recoveryPending: true }))).toBe(
      'rejoining',
    );
    expect(dmCallMode(idle, 'dm-1', input({ ringingHere: true, othersInCall: 1 }))).toBe('ringing');
    expect(dmCallMode(idle, 'dm-1', input({ othersInCall: 1 }))).toBe('available');
  });

  it('another DM’s call is not this DM’s', () => {
    expect(
      dmCallMode(
        { ...idle, isConnected: true, contextType: VoiceSessionType.Dm, currentDmGroupId: 'dm-2' },
        'dm-1',
        input(),
      ),
    ).toBe('idle');
  });
});

describe('useDmCall', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setCallPending(null);
    voice.joinDmVoice.mockResolvedValue(undefined);
    voice.toggleVideo.mockResolvedValue(undefined);
    roomPeople.current = people(1);
    incoming.call = null;
    incoming.prompt = null;
    recovery.pending = false;
    dmGroup.current = { id: 'dm-1', name: 'Hangout', isGroup: true, members: [] };
    voice.state = {
      ...idle,
      isConnected: true,
      contextType: VoiceSessionType.Channel,
      currentChannelId: 'ch-1',
      channelName: 'Lobby',
    };
  });

  it('names the other call you would leave, and offers it when someone is there', () => {
    const { result } = renderHook(() => useDmCall('dm-1'));
    expect(result.current.mode).toBe('available');
    expect(result.current.elsewhere).toBe('Lobby');
    expect(result.current.pending).toBe(false);
  });

  it('has no elsewhere once you are joining this DM (the join moves you)', () => {
    voice.state = {
      ...voice.state,
      isConnecting: true,
      connectingDmGroupId: 'dm-1',
    };
    const { result } = renderHook(() => useDmCall('dm-1'));
    expect(result.current.mode).toBe('joining');
    expect(result.current.elsewhere).toBeNull();
  });

  it('carries the ring only for this DM', () => {
    const prompt: IncomingCallPrompt = {
      dmGroupId: 'dm-1',
      callerName: 'Pri',
      callerAvatarFileId: null,
      groupName: 'Hangout',
      accept: vi.fn(),
      decline: vi.fn(),
    };
    incoming.call = {
      dmGroupId: 'dm-1',
      dmGroupName: 'Hangout',
      callerName: 'Pri',
      callerAvatar: null,
      startedAt: 1,
    };
    incoming.prompt = prompt;
    roomPeople.current = people(0);
    voice.state = idle;

    const { result } = renderHook(() => useDmCall('dm-1'));
    expect(result.current.mode).toBe('ringing');
    expect(result.current.prompt).toBe(prompt);

    incoming.call = { ...incoming.call, dmGroupId: 'dm-2' };
    const other = renderHook(() => useDmCall('dm-1'));
    expect(other.result.current.mode).toBe('idle');
    expect(other.result.current.prompt).toBeNull();
  });

  it('start({ video: true }) joins, then turns the camera on; pending covers the join', async () => {
    const join = deferred();
    voice.joinDmVoice.mockReturnValue(join.promise);
    const { result } = renderHook(() => useDmCall('dm-1'));

    let started!: Promise<void>;
    act(() => {
      started = result.current.start({ video: true });
    });
    expect(result.current.pending).toBe(true);
    expect(voice.joinDmVoice).toHaveBeenCalledWith('dm-1', 'Hangout');

    join.resolve();
    await act(async () => {
      await started;
    });
    expect(voice.toggleVideo).toHaveBeenCalledTimes(1);
    expect(result.current.pending).toBe(false);
  });

  it('join() leaves the camera alone', async () => {
    const { result } = renderHook(() => useDmCall('dm-1'));
    await act(async () => {
      await result.current.join();
    });
    expect(voice.joinDmVoice).toHaveBeenCalledWith('dm-1', 'Hangout');
    expect(voice.toggleVideo).not.toHaveBeenCalled();
  });

  it('does nothing until the DM group (and so its name) is known', async () => {
    dmGroup.current = undefined;
    const { result } = renderHook(() => useDmCall('dm-1'));
    await act(async () => {
      await result.current.start({ video: true });
    });
    expect(voice.joinDmVoice).not.toHaveBeenCalled();
    expect(result.current.pending).toBe(false);
  });

  it('logs a failed join and clears pending', async () => {
    voice.joinDmVoice.mockRejectedValue(new Error('unreachable'));
    const { result } = renderHook(() => useDmCall('dm-1'));
    await act(async () => {
      await result.current.join();
    });
    expect(logger.error).toHaveBeenCalled();
    expect(result.current.pending).toBe(false);
  });
});
