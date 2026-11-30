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

const media = vi.hoisted(() => ({ isCameraEnabled: false }));
vi.mock('../../hooks/useLocalMediaState', () => ({ useLocalMediaState: () => media }));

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

import { dmCallMode, useDmCall, type DmCallOutcome } from '../../data/dmCall';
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
function deferred<T = void>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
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
    media.isCameraEnabled = false;
    voice.joinDmVoice.mockResolvedValue('joined');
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
    const join = deferred<'joined'>();
    voice.joinDmVoice.mockReturnValue(join.promise);
    const { result } = renderHook(() => useDmCall('dm-1'));

    let started!: Promise<DmCallOutcome>;
    act(() => {
      started = result.current.start({ video: true });
    });
    expect(result.current.pending).toBe(true);
    expect(voice.joinDmVoice).toHaveBeenCalledWith('dm-1', 'Hangout');

    join.resolve('joined');
    await act(async () => {
      await started;
    });
    await expect(started).resolves.toBe('joined');
    expect(voice.toggleVideo).toHaveBeenCalledTimes(1);
    expect(result.current.pending).toBe(false);
  });

  it.each(['busy', 'cancelled'] as const)(
    'a video start whose join is %s leaves the camera alone',
    async (outcome) => {
      voice.joinDmVoice.mockResolvedValue(outcome);
      const { result } = renderHook(() => useDmCall('dm-1'));

      let started!: Promise<DmCallOutcome>;
      await act(async () => {
        started = result.current.start({ video: true });
      });
      await expect(started).resolves.toBe(outcome);
      expect(voice.toggleVideo).not.toHaveBeenCalled();
      expect(result.current.pending).toBe(false);
    },
  );

  it('join() leaves the camera alone', async () => {
    const { result } = renderHook(() => useDmCall('dm-1'));
    let joined!: Promise<DmCallOutcome>;
    await act(async () => {
      joined = result.current.join();
    });
    await expect(joined).resolves.toBe('joined');
    expect(voice.joinDmVoice).toHaveBeenCalledWith('dm-1', 'Hangout');
    expect(voice.toggleVideo).not.toHaveBeenCalled();
  });

  it('is alreadyHere, without rejoining, once connected to this DM’s call', async () => {
    voice.state = { ...idle, isConnected: true, contextType: VoiceSessionType.Dm, currentDmGroupId: 'dm-1' };
    const { result } = renderHook(() => useDmCall('dm-1'));

    let joined!: Promise<DmCallOutcome>;
    await act(async () => {
      joined = result.current.join();
    });
    await expect(joined).resolves.toBe('alreadyHere');
    expect(voice.joinDmVoice).not.toHaveBeenCalled();
    expect(voice.toggleVideo).not.toHaveBeenCalled();
  });

  it('a video start while already here turns the camera on only when it is off', async () => {
    voice.state = { ...idle, isConnected: true, contextType: VoiceSessionType.Dm, currentDmGroupId: 'dm-1' };
    const { result, rerender } = renderHook(() => useDmCall('dm-1'));

    media.isCameraEnabled = true;
    rerender();
    let started!: Promise<DmCallOutcome>;
    await act(async () => {
      started = result.current.start({ video: true });
    });
    await expect(started).resolves.toBe('alreadyHere');
    expect(voice.toggleVideo).not.toHaveBeenCalled();

    media.isCameraEnabled = false;
    rerender();
    await act(async () => {
      started = result.current.start({ video: true });
    });
    await expect(started).resolves.toBe('alreadyHere');
    expect(voice.toggleVideo).toHaveBeenCalledTimes(1);
    expect(voice.joinDmVoice).not.toHaveBeenCalled();
  });

  it('is busy while this DM’s join is running, so a double tap does nothing', async () => {
    const join = deferred<'joined'>();
    voice.joinDmVoice.mockReturnValue(join.promise);
    const { result } = renderHook(() => useDmCall('dm-1'));

    let first!: Promise<DmCallOutcome>;
    act(() => {
      first = result.current.join();
    });
    expect(result.current.pending).toBe(true);

    await expect(result.current.start({ video: true })).resolves.toBe('busy');
    expect(voice.joinDmVoice).toHaveBeenCalledTimes(1);
    expect(voice.toggleVideo).not.toHaveBeenCalled();

    await act(async () => {
      join.resolve('joined');
      await first;
    });
    await expect(first).resolves.toBe('joined');
  });

  it('is busy while the voice session is already joining this DM', async () => {
    voice.state = { ...idle, isConnecting: true, connectingDmGroupId: 'dm-1' };
    const { result } = renderHook(() => useDmCall('dm-1'));
    await expect(result.current.join()).resolves.toBe('busy');
    expect(voice.joinDmVoice).not.toHaveBeenCalled();
  });

  it('pressing A then B is busy, and A’s pending press stays', async () => {
    const joinA = deferred<'joined'>();
    voice.joinDmVoice.mockReturnValue(joinA.promise);
    const a = renderHook(() => useDmCall('dm-1'));
    const b = renderHook(() => useDmCall('dm-2'));

    let pressedA!: Promise<DmCallOutcome>;
    act(() => {
      pressedA = a.result.current.join();
    });
    expect(a.result.current.pending).toBe(true);

    await expect(b.result.current.join()).resolves.toBe('busy');
    expect(voice.joinDmVoice).toHaveBeenCalledTimes(1);
    expect(a.result.current.pending).toBe(true);
    expect(b.result.current.pending).toBe(false);

    await act(async () => {
      joinA.resolve('joined');
      await pressedA;
    });
    expect(a.result.current.pending).toBe(false);
  });

  it('reports notReady until the DM group (and so its name) is known', async () => {
    dmGroup.current = undefined;
    const { result } = renderHook(() => useDmCall('dm-1'));
    let started!: Promise<DmCallOutcome>;
    await act(async () => {
      started = result.current.start({ video: true });
    });
    await expect(started).resolves.toBe('notReady');
    expect(voice.joinDmVoice).not.toHaveBeenCalled();
    expect(result.current.pending).toBe(false);
  });

  it('logs a failed join, reports failed and clears pending', async () => {
    voice.joinDmVoice.mockRejectedValue(new Error('unreachable'));
    const { result } = renderHook(() => useDmCall('dm-1'));
    let joined!: Promise<DmCallOutcome>;
    await act(async () => {
      joined = result.current.join();
    });
    await expect(joined).resolves.toBe('failed');
    expect(logger.error).toHaveBeenCalled();
    expect(result.current.pending).toBe(false);
  });

  it('logs a camera failure separately from a successful join', async () => {
    voice.toggleVideo.mockRejectedValue(new Error('no camera'));
    const { result } = renderHook(() => useDmCall('dm-1'));
    let started!: Promise<DmCallOutcome>;
    await act(async () => {
      started = result.current.start({ video: true });
    });
    await expect(started).resolves.toBe('joined');
    expect(logger.error).toHaveBeenCalledWith('Joined the DM call but the camera failed:', expect.any(Error));
  });
});
