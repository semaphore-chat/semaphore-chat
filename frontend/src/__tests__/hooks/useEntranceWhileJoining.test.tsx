import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook } from '@testing-library/react';

const handlers = vi.hoisted(() => new Map<string, (payload: unknown) => void>());
vi.mock('../../socket-hub/useServerEvent', () => ({
  useServerEvent: (event: string, handler: (payload: unknown) => void) => handlers.set(event, handler),
}));
const events = vi.hoisted(() => ({ hold: vi.fn(), setPeopleBlocked: vi.fn() }));
vi.mock('../../features/voice/soundEventPlayer', () => ({ soundEvents: events }));
const voice = vi.hoisted(() => ({ connectingChannelId: null as string | null }));
vi.mock('../../contexts/VoiceContext', () => ({ useVoice: () => voice }));
const friends = vi.hoisted(() => ({ asked: [] as boolean[] }));
const BLOCKED = vi.hoisted(() => [{ id: 'foe' }]);
vi.mock('../../data/friends', () => ({
  useBlockedUsers: (enabled: boolean) => {
    friends.asked.push(enabled);
    return { blocked: enabled ? BLOCKED : [] };
  },
}));

import { useEntranceWhileJoining } from '../../hooks/useEntranceWhileJoining';

beforeEach(() => {
  vi.clearAllMocks();
  friends.asked.length = 0;
  voice.connectingChannelId = null;
});

describe('useEntranceWhileJoining', () => {
  it('hands every soundboard event to the player to keep', () => {
    renderHook(() => useEntranceWhileJoining());
    handlers.get('soundboardSoundPlayed')!({ playId: 'p' });
    expect(events.hold).toHaveBeenCalledWith({ playId: 'p' });
  });

  it('asks for the blocked people with the join', () => {
    const view = renderHook(() => useEntranceWhileJoining());
    expect(friends.asked[friends.asked.length - 1]).toBe(false);
    voice.connectingChannelId = 'room';
    view.rerender();
    expect(friends.asked[friends.asked.length - 1]).toBe(true);
    expect(events.setPeopleBlocked).toHaveBeenCalledWith(new Set(['foe']));
  });
});
