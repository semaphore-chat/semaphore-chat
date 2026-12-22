import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';

const handlers = vi.hoisted(() => new Map<string, (payload: unknown) => void>());
vi.mock('../../socket-hub/useServerEvent', () => ({
  useServerEvent: (event: string, handler: (payload: unknown) => void) => handlers.set(event, handler),
}));
const events = vi.hoisted(() => ({
  setCall: vi.fn(),
  setBlocked: vi.fn(),
  received: vi.fn(() => Promise.resolve()),
  stopped: vi.fn(),
  stopUser: vi.fn(),
  timedOut: vi.fn(),
  refreshGains: vi.fn(),
}));
const player = vi.hoisted(() => ({
  setOutput: vi.fn(),
  setSink: vi.fn(),
  preload: vi.fn(() => Promise.resolve(true)),
}));
vi.mock('../../features/voice/soundEventPlayer', () => ({ soundEvents: events, soundEventPlayer: player }));
const voice = vi.hoisted(() => ({
  state: {
    contextType: 'channel',
    currentChannelId: 'room',
    communityId: 'c1',
    isDeafened: false,
    selectedAudioOutputId: 'headset',
  },
}));
vi.mock('../../contexts/VoiceContext', () => ({
  useVoice: () => voice.state,
  VoiceSessionType: { Channel: 'channel', Dm: 'dm' },
}));
vi.mock('../../hooks/useRoom', () => ({ useRoom: () => ({ room: null }) }));
vi.mock('../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));
vi.mock('../../hooks/useServerMutedVoiceUsers', () => ({
  useServerMutedVoiceUsers: () => new Set(['muted-one']),
}));
vi.mock('../../api-client/@tanstack/react-query.gen', () => ({
  soundboardControllerListCommunitySoundsOptions: () => ({
    queryKey: ['sounds'],
    queryFn: () => Promise.resolve([{ fileId: 'a' }, { fileId: 'b' }]),
  }),
}));

import { useSoundboardEvents, PRELOAD_DELAY_MS } from '../../hooks/useSoundboardEvents';

const wrapper = ({ children }: { children: ReactNode }) => (
  <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>
);

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  localStorage.clear();
  voice.state.isDeafened = false;
});
afterEach(() => vi.useRealTimers());

describe('useSoundboardEvents', () => {
  it('follows the call, the server-muted, deafen and the chosen speaker', () => {
    const view = renderHook(() => useSoundboardEvents(), { wrapper });
    expect(events.setCall).toHaveBeenLastCalledWith('room', 'c1', 'me');
    expect(events.setBlocked).toHaveBeenCalledWith(new Set(['muted-one']));
    expect(player.setSink).toHaveBeenLastCalledWith('headset');
    expect(player.setOutput).toHaveBeenLastCalledWith(100, false);
    voice.state.isDeafened = true;
    view.rerender();
    expect(player.setOutput).toHaveBeenLastCalledWith(100, true);
    view.unmount();
    expect(events.setCall).toHaveBeenLastCalledWith(null, null, null);
  });

  it('plays events and stops for a stop, a leave, a server mute and a timeout in this call only', () => {
    renderHook(() => useSoundboardEvents(), { wrapper });
    const fire = (name: string, payload: object) => handlers.get(name)!(payload);
    fire('soundboardSoundPlayed', { playId: 'p' });
    expect(events.received).toHaveBeenCalledWith({ playId: 'p' });
    fire('soundboardSoundStopped', { channelId: 'room', playId: 'p', userId: 'bo' });
    fire('voiceChannelUserLeft', { channelId: 'other', userId: 'bo' });
    expect(events.stopUser).not.toHaveBeenCalled();
    fire('voiceChannelUserLeft', { channelId: 'room', userId: 'bo' });
    fire('voiceChannelUserUpdated', { channelId: 'room', userId: 'cy', user: { isServerMuted: true } });
    fire('userTimedOut', { communityId: 'c1', userId: 'dee' });
    expect(events.stopped).toHaveBeenCalledTimes(1);
    expect(events.stopUser.mock.calls).toEqual([['bo'], ['cy']]);
    expect(events.timedOut).toHaveBeenCalled();
  });

  it('preloads after a delay, and not at volume 0', async () => {
    renderHook(() => useSoundboardEvents(), { wrapper });
    await vi.advanceTimersByTimeAsync(PRELOAD_DELAY_MS - 1);
    expect(player.preload).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(player.preload.mock.calls).toEqual([['a'], ['b']]);

    player.preload.mockClear();
    localStorage.setItem('semaphore_voice_settings', JSON.stringify({ soundboardVolume: 0 }));
    renderHook(() => useSoundboardEvents(), { wrapper });
    await vi.advanceTimersByTimeAsync(PRELOAD_DELAY_MS);
    expect(player.preload).not.toHaveBeenCalled();
  });
});
