import { describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import type { Participant } from 'livekit-client';

const voice = vi.hoisted(() => ({ state: {} as Record<string, unknown> }));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: voice.state, actions: {} }),
}));

import { personMarks, useRoomMarks } from '../../data/roomMarks';

type Pub = { source: string; isMuted?: boolean };

function participant(identity: string, pubs: Pub[], metadata?: string) {
  return {
    identity,
    metadata,
    trackPublications: new Map(pubs.map((p, i) => [`${identity}-${i}`, { isMuted: false, ...p }])),
  } as unknown as Participant;
}

/** A room whose events can be fired, and whose participants can change between them. */
function fakeRoom(local: Participant, remotes: Participant[]) {
  const handlers = new Map<string, Set<() => void>>();
  const room = {
    localParticipant: local,
    remoteParticipants: new Map(remotes.map((r) => [r.identity, r])),
    on: (event: string, fn: () => void) => {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event)!.add(fn);
    },
    off: (event: string, fn: () => void) => handlers.get(event)?.delete(fn),
    emit: (event: string) => handlers.get(event)?.forEach((fn) => fn()),
    listeners: () => [...handlers.values()].reduce((n, set) => n + set.size, 0),
  };
  return room;
}

describe('personMarks', () => {
  it('mic on, no share, not deafened: no marks', () => {
    expect(personMarks(participant('a', [{ source: 'microphone' }]))).toEqual({ micOff: false, deafened: false, streaming: false });
  });

  it('a muted microphone, or none published (listening only), is mic off', () => {
    expect(personMarks(participant('a', [{ source: 'microphone', isMuted: true }])).micOff).toBe(true);
    expect(personMarks(participant('a', [])).micOff).toBe(true);
  });

  it('a published, unmuted screen share is Live; a camera is not', () => {
    expect(personMarks(participant('a', [{ source: 'screen_share' }])).streaming).toBe(true);
    expect(personMarks(participant('a', [{ source: 'screen_share', isMuted: true }])).streaming).toBe(false);
    expect(personMarks(participant('a', [{ source: 'camera' }])).streaming).toBe(false);
  });

  it('deafened from the metadata; malformed metadata is not deafened', () => {
    expect(personMarks(participant('a', [], JSON.stringify({ isDeafened: true }))).deafened).toBe(true);
    expect(personMarks(participant('a', [], '{nope')).deafened).toBe(false);
  });
});

describe('useRoomMarks', () => {
  it('empty while not active or not connected, and listens to nothing', () => {
    const room = fakeRoom(participant('me', []), []);
    voice.state = { isConnected: true, room };
    const { result } = renderHook(() => useRoomMarks(false));
    expect(result.current.size).toBe(0);
    expect(room.listeners()).toBe(0);

    voice.state = { isConnected: false, room };
    const other = renderHook(() => useRoomMarks(true));
    expect(other.result.current.size).toBe(0);
  });

  it('you and everyone else by identity, updated on a track event, and unsubscribed on unmount', () => {
    const me = participant('me', [{ source: 'microphone' }]);
    const pub = { source: 'microphone', isMuted: false };
    const dropbear = {
      identity: 'u-dropbear',
      metadata: undefined,
      trackPublications: new Map([['m', pub]]),
    } as unknown as Participant;
    const room = fakeRoom(me, [dropbear]);
    voice.state = { isConnected: true, room };
    const { result, unmount } = renderHook(() => useRoomMarks(true));
    expect([...result.current.keys()]).toEqual(['me', 'u-dropbear']);
    expect(result.current.get('u-dropbear')?.micOff).toBe(false);

    pub.isMuted = true;
    act(() => room.emit('trackMuted'));
    expect(result.current.get('u-dropbear')?.micOff).toBe(true);

    unmount();
    expect(room.listeners()).toBe(0);
  });
});
