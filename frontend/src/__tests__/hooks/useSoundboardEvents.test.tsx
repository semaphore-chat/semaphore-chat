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
  setPeopleBlocked: vi.fn(),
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
const call = vi.hoisted(() => ({ room: null as unknown }));
vi.mock('../../hooks/useRoom', () => ({ useRoom: () => ({ room: call.room }) }));
const boost = vi.hoisted(() => ({ applyVolume: vi.fn() }));
vi.mock('../../features/voice/audioBoostManager', () => ({
  boostKey: (identity: string, source: string) => `${identity}:${source}`,
  audioBoostManager: boost,
}));
const friends = vi.hoisted(() => ({ blocked: [{ id: 'foe' }], asked: [] as boolean[] }));
vi.mock('../../data/friends', () => ({
  useBlockedUsers: (enabled: boolean) => {
    friends.asked.push(enabled);
    return { blocked: friends.blocked };
  },
}));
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

import { setSoundboardMuted } from '../../features/voice/volumeStorage';
import { VOICE_SETTINGS_CHANGED_EVENT } from '../../features/voice/soundboardVolume';
import { useSoundboardEvents, PRELOAD_DELAY_MS } from '../../hooks/useSoundboardEvents';

// One client, as in the app: a new one per render would rerun the preload by itself.
let client = new QueryClient();
const wrapper = ({ children }: { children: ReactNode }) => (
  <QueryClientProvider client={client}>{children}</QueryClientProvider>
);

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  client = new QueryClient();
  localStorage.clear();
  voice.state.isDeafened = false;
  voice.state.contextType = 'channel';
  call.room = null;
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

  it('hands over the block list, loaded only in a channel call', () => {
    friends.asked.length = 0;
    renderHook(() => useSoundboardEvents(), { wrapper });
    expect(events.setPeopleBlocked).toHaveBeenLastCalledWith(new Set(['foe']));
    expect(friends.asked).toContain(true);
    friends.asked.length = 0;
    voice.state.contextType = 'dm';
    renderHook(() => useSoundboardEvents(), { wrapper });
    expect(friends.asked).not.toContain(true);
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

  it('has no soundboard in a DM call', () => {
    voice.state.contextType = 'dm';
    renderHook(() => useSoundboardEvents(), { wrapper });
    expect(events.setCall).toHaveBeenLastCalledWith(null, 'c1', 'me');
  });

  it("stops nobody for another channel's stop or an update that is not a server mute", () => {
    renderHook(() => useSoundboardEvents(), { wrapper });
    handlers.get('soundboardSoundStopped')!({ channelId: 'other', playId: 'p', userId: 'bo' });
    handlers.get('voiceChannelUserUpdated')!({ channelId: 'room', userId: 'cy', user: { isServerMuted: false } });
    expect(events.stopped).not.toHaveBeenCalled();
    expect(events.stopUser).not.toHaveBeenCalled();
  });

  it('applies a volume or mute change at once, to playing sounds and old-way tracks', () => {
    const track = { setVolume: vi.fn() };
    const publication = { trackName: 'soundboard', source: 'unknown', track };
    call.room = { remoteParticipants: new Map([['bo', { identity: 'bo', audioTrackPublications: new Map([['s', publication]]) }]]) };
    renderHook(() => useSoundboardEvents(), { wrapper });

    events.refreshGains.mockClear();
    localStorage.setItem('semaphore_voice_settings', JSON.stringify({ soundboardVolume: 30 }));
    window.dispatchEvent(new CustomEvent(VOICE_SETTINGS_CHANGED_EVENT));
    expect(player.setOutput).toHaveBeenLastCalledWith(30, false);
    expect(events.refreshGains).toHaveBeenCalledTimes(1);
    expect(boost.applyVolume).toHaveBeenLastCalledWith(track, 'bo:unknown', 30);

    setSoundboardMuted('bo', true);
    expect(events.refreshGains).toHaveBeenCalledTimes(2);
    expect(boost.applyVolume).toHaveBeenLastCalledWith(track, 'bo:unknown', 0);
  });

  it('one bad file does not end the preload, and a rejoin preloads again', async () => {
    call.room = {};
    player.preload.mockRejectedValueOnce(new Error('404'));
    const view = renderHook(() => useSoundboardEvents(), { wrapper });
    await vi.advanceTimersByTimeAsync(PRELOAD_DELAY_MS);
    expect(player.preload.mock.calls).toEqual([['a'], ['b']]);
    player.preload.mockClear();
    call.room = {};
    view.rerender();
    await vi.advanceTimersByTimeAsync(PRELOAD_DELAY_MS);
    expect(player.preload.mock.calls).toEqual([['a'], ['b']]);
  });
});
