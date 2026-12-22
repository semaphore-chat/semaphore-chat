/**
 * The mic across a dropped call: the real rejoin hook, join actions and
 * toggles against a fake Room that behaves like livekit-client 2.22.3, which
 * clears its publications before it reports the disconnect.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import React, { useState, useRef } from 'react';
import { renderHook, act } from '@testing-library/react';

const { rooms, storage, hooks } = vi.hoisted(() => ({
  rooms: [] as import('./fakeRoom').FakeRoom[],
  storage: new Map<string, unknown>(),
  hooks: { connect: () => Promise.resolve() },
}));

vi.mock('livekit-client', async () => {
  const { createFakeLivekit } = await import('./fakeRoom');
  return createFakeLivekit(rooms, () => hooks.connect());
});

vi.mock('../../api-client/sdk.gen', () => ({
  livekitControllerGenerateToken: vi.fn().mockResolvedValue({ data: { token: 't' } }),
  livekitControllerGenerateDmToken: vi.fn().mockResolvedValue({ data: { token: 't' } }),
  voicePresenceControllerJoinPresence: vi.fn().mockResolvedValue(undefined),
  voicePresenceControllerLeavePresence: vi.fn().mockResolvedValue(undefined),
  voicePresenceControllerUpdateDeafenState: vi.fn().mockResolvedValue(undefined),
  dmVoicePresenceControllerUpdateDmDeafenState: vi.fn().mockResolvedValue(undefined),
  voiceDiagnosticsControllerReportJoinFailure: vi.fn().mockResolvedValue(undefined),
}));
vi.mock('../../utils/storage', () => ({
  getCachedItem: (key: string) => storage.get(key) ?? null,
  setCachedItem: (key: string, value: unknown) => storage.set(key, value),
  removeCachedItem: (key: string) => storage.delete(key),
}));
vi.mock('../../hooks/useSound', () => ({ playSound: vi.fn(), Sounds: {} }));
vi.mock('../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import { useVoiceForegroundResync, REJOIN_BACKOFF_MS } from '../../hooks/useVoiceForegroundResync';
import { useLocalMediaState } from '../../hooks/useLocalMediaState';
import { VoiceProvider } from '../../contexts/VoiceProvider';
import { RoomContext } from '../../contexts/RoomContextDef';
import { useVoice, useVoiceDispatch, VoiceSessionType } from '../../contexts/VoiceContext';
import {
  joinVoiceChannel,
  joinDmVoice,
  discardRoomForRejoin,
  endVoiceSession,
  toggleMicrophone,
  toggleDeafenUnified,
} from '../../features/voice/voiceActions';
import { cancelVoiceReconnect } from '../../features/voice/reconnectControl';
import type { Room } from 'livekit-client';

type VoiceActionDeps = Parameters<typeof toggleMicrophone>[0];

const channel = {
  channelId: 'ch-1',
  channelName: 'General',
  communityId: 'c1',
  isPrivate: false,
  createdAt: '2026-01-01',
};
const dm = { dmGroupId: 'dm-1', dmGroupName: 'Alice' };
const user = { id: 'u1', username: 'me' };
const connectionInfo = { url: 'ws://livekit' };

function useHarness() {
  const state = useVoice();
  const { dispatch, stateRef } = useVoiceDispatch();
  const [room, setRoomState] = useState<Room | null>(null);
  const roomRef = useRef<Room | null>(null);
  const deps: VoiceActionDeps = {
    dispatch,
    getVoiceState: () => stateRef.current,
    getRoom: () => roomRef.current,
    setRoom: (next) => {
      roomRef.current = next;
      setRoomState(next);
    },
  };
  const ended = useRef<unknown[][]>([]);
  const join = {
    channel: (startMuted?: boolean, quiet?: boolean) =>
      joinVoiceChannel({ ...channel, user, connectionInfo, startMuted, quiet }, deps),
    dm: (startMuted?: boolean, quiet?: boolean) =>
      joinDmVoice({ ...dm, user, connectionInfo, startMuted, quiet }, deps),
  };
  useVoiceForegroundResync({
    room,
    getRoom: deps.getRoom,
    state,
    actions: {
      joinVoiceChannel: async (_i, _n, _c, _p, _d, options) => {
        await discardRoomForRejoin(deps);
        await join.channel(options?.startMuted, options?.quiet);
      },
      joinDmVoice: async (_i, _n, options) => {
        await discardRoomForRejoin(deps);
        await join.dm(options?.startMuted, options?.quiet);
        return 'joined';
      },
      endVoiceSession: async (reason, error, startMuted) => {
        ended.current.push([reason, error, startMuted]);
        await endVoiceSession(reason, deps, error, startMuted);
      },
    },
  });
  return {
    state,
    join,
    ended: ended.current,
    toggleMic: () => toggleMicrophone(deps),
    toggleDeafen: () => toggleDeafenUnified(deps),
  };
}

const wrapper = ({ children }: { children: React.ReactNode }) => <VoiceProvider>{children}</VoiceProvider>;
const advance = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms).then(() => undefined));
const live = () => rooms[rooms.length - 1];
const micOn = () => live().localParticipant.isMicrophoneEnabled;
const saved = () => storage.get('semaphore_voice_connection') as { micMuted?: boolean } | undefined;

async function startCall(type: 'channel' | 'dm', startMuted = false) {
  const view = renderHook(() => useHarness(), { wrapper });
  await act(() => view.result.current.join[type](startMuted));
  const run = (fn: (h: ReturnType<typeof useHarness>) => Promise<unknown>) =>
    act(async () => {
      await fn(view.result.current);
    });
  return {
    view,
    mute: () => run((h) => h.toggleMic()),
    deafen: () => run((h) => h.toggleDeafen()),
    drop: async () => {
      await act(async () => {
        live().drop();
      });
    },
    rejoin: async () => {
      const before = rooms.length;
      await advance(REJOIN_BACKOFF_MS[0]);
      // The join imports livekit: fake timers don't wait for that.
      await act(async () => {
        await vi.dynamicImportSettled();
      });
      expect(rooms).toHaveLength(before + 1);
    },
  };
}

beforeEach(() => {
  vi.useFakeTimers();
  rooms.length = 0;
  storage.clear();
  hooks.connect = () => Promise.resolve();
});
afterEach(() => {
  cancelVoiceReconnect();
  vi.useRealTimers();
});

describe.each(['channel', 'dm'] as const)('mic across a dropped %s call', (type) => {
  it('comes back on when it was on, and is saved that way', async () => {
    const call = await startCall(type);
    expect(micOn()).toBe(true);
    await call.drop();
    expect(saved()?.micMuted).toBe(false);
    await call.rejoin();

    expect(micOn()).toBe(true);
    expect(saved()?.micMuted).toBe(false);
  });

  it('stays off when it was muted', async () => {
    const call = await startCall(type);
    await call.mute();
    await call.drop();
    await call.rejoin();

    expect(micOn()).toBe(false);
    expect(saved()?.micMuted).toBe(true);
  });

  it('respects a mute, then an unmute, pressed while reconnecting', async () => {
    const call = await startCall(type);
    await call.drop();
    await call.mute();
    expect(saved()?.micMuted).toBe(true);
    await call.rejoin();
    expect(micOn()).toBe(false);

    await call.drop();
    await call.mute();
    await call.rejoin();
    expect(micOn()).toBe(true);
  });

  it('joins muted when deafened while reconnecting, and undeafening reopens the mic', async () => {
    const call = await startCall(type);
    await call.drop();
    await call.deafen();
    await call.rejoin();
    expect(micOn()).toBe(false);

    await call.deafen();
    expect(micOn()).toBe(true);
  });

  it('deafen then undeafen while reconnecting leaves the mic as it was', async () => {
    const call = await startCall(type);
    await call.drop();
    await call.deafen();
    await call.deafen();
    await call.rejoin();
    expect(micOn()).toBe(true);

    await call.mute();
    await call.drop();
    await call.deafen();
    await call.deafen();
    await call.rejoin();
    expect(micOn()).toBe(false);
  });

  it('respects a mute pressed while the rejoin is connecting', async () => {
    const call = await startCall(type);
    let connected = () => {};
    hooks.connect = () => new Promise<void>((resolve) => (connected = resolve));
    await call.drop();
    await call.rejoin();
    await call.mute();
    await act(async () => connected());

    expect(micOn()).toBe(false);
    expect(saved()?.micMuted).toBe(true);
  });

  it.each([
    ['on', false],
    ['muted', true],
  ])('hands Retry the mic state after giving up (%s)', async (_name, muted) => {
    const call = await startCall(type);
    if (muted) await call.mute();
    hooks.connect = () => Promise.reject(new Error('unreachable'));
    await call.drop();
    for (const delay of REJOIN_BACKOFF_MS) await advance(delay);

    expect(call.view.result.current.ended).toHaveLength(1);
    expect(call.view.result.current.ended[0][2]).toBe(muted ? true : undefined);
    expect(!!call.view.result.current.state.lastEnded?.target?.startMuted).toBe(muted);
  });

  it('rejoins with the mic off in push-to-talk', async () => {
    storage.set('semaphore_voice_settings', { inputMode: 'push_to_talk' });
    const call = await startCall(type);
    await call.drop();
    await call.rejoin();
    expect(micOn()).toBe(false);
  });
});

describe('the mic button while reconnecting', () => {
  it('shows what the rejoin will apply, not the dead room', async () => {
    const call = await startCall('channel');
    const button = renderHook(() => useLocalMediaState(), {
      wrapper: ({ children }) => (
        <VoiceProvider initialState={{ contextType: VoiceSessionType.Channel, reconnect: { attempt: 1, maxAttempts: 11, nextRetryAt: null } }}>
          <RoomContext.Provider value={{ room: null, setRoom: vi.fn(), getRoom: () => null }}>
            {children}
          </RoomContext.Provider>
        </VoiceProvider>
      ),
    });
    expect(button.result.current.isMicrophoneEnabled).toBe(true);

    await call.drop();
    await call.mute();
    expect(button.result.current.isMicrophoneEnabled).toBe(false);
  });
});
