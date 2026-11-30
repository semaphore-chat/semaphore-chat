import { describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import type { RemoteParticipant } from 'livekit-client';

const voice = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  actions: {} as Record<string, unknown>,
}));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: voice.state, actions: voice.actions }),
}));
vi.mock('../../hooks/useSpeaking', () => ({
  useSpeaking: () => ({ speakingMap: new Map<string, boolean>(), isSpeaking: () => false }),
}));

import { callVideoTiles, useCallVideo } from '../../data/callVideo';

const track = { attach: (e: HTMLMediaElement) => e, detach: (e: HTMLMediaElement) => e };

function participant(identity: string, name: string, pubs: { source: string; isMuted?: boolean; isSubscribed?: boolean; track?: unknown }[]) {
  return {
    identity,
    name,
    trackPublications: new Map(pubs.map((p, i) => [`${identity}-${i}`, { isMuted: false, isSubscribed: false, track: undefined, ...p }])),
  } as unknown as RemoteParticipant;
}

const none = { cameras: new Set<string>(), screens: new Set<string>() };

describe('callVideoTiles', () => {
  it("finds a publication by LiveKit's getTrackPublication(source) when the participant has it", () => {
    const share = { source: 'screen_share', isMuted: false, isSubscribed: true, track };
    const p = {
      identity: 'd',
      name: 'dropbear',
      trackPublications: new Map(),
      getTrackPublication: (source: string) => (source === 'screen_share' ? share : undefined),
    } as unknown as RemoteParticipant;
    const tiles = callVideoTiles([p], { cameras: new Set(), screens: new Set(['d']) }, () => false);
    expect(tiles).toEqual([expect.objectContaining({ id: 'd:screen', watched: true, track })]);
  });

  it('shares first, then cameras; mic-only participants give no tile', () => {
    const tiles = callVideoTiles(
      [
        participant('a', 'aiko', [{ source: 'camera' }, { source: 'microphone' }]),
        participant('b', 'bo', [{ source: 'microphone' }]),
        participant('c', 'cat', [{ source: 'screen_share' }, { source: 'screen_share_audio' }]),
      ],
      none,
      () => false,
    );
    expect(tiles.map((t) => t.id)).toEqual(['c:screen', 'a:camera']);
  });

  it('a camera turned off is not offered; a muted share is offered without a picture', () => {
    const tiles = callVideoTiles(
      [participant('a', 'aiko', [{ source: 'camera', isMuted: true }, { source: 'screen_share', isMuted: true, isSubscribed: true, track }])],
      none,
      () => false,
    );
    expect(tiles).toHaveLength(1);
    expect(tiles[0]).toMatchObject({ kind: 'screen', track: null });
  });

  it('the track only once subscribed; watched from the classic watch state; speaking; name falls back to identity', () => {
    const tiles = callVideoTiles(
      [participant('a', '', [{ source: 'screen_share', isSubscribed: true, track }]), participant('b', 'bo', [{ source: 'camera' }])],
      { cameras: new Set(['b']), screens: new Set() },
      (id) => id === 'a',
    );
    expect(tiles[0]).toMatchObject({ name: 'a', watched: false, track, speaking: true });
    expect(tiles[1]).toMatchObject({ name: 'bo', watched: true, track: null, speaking: false });
  });
});

describe('useCallVideo stopWatchingTile', () => {
  it('stopWatchingTile stops only that share or camera', () => {
    const stopWatchingScreenShare = vi.fn();
    const stopWatchingCamera = vi.fn();
    const room = { remoteParticipants: new Map(), on: vi.fn(), off: vi.fn() };
    voice.state = {
      isConnected: true,
      room,
      watchingCameras: new Set(['cam']),
      watchingScreenShares: new Set(['scr']),
    };
    voice.actions = {
      watchScreenShare: vi.fn(),
      watchCamera: vi.fn(),
      stopWatchingScreenShare,
      stopWatchingCamera,
    };
    const { result } = renderHook(() => useCallVideo());

    result.current!.stopWatchingTile({ identity: 'scr', kind: 'screen' });
    expect(stopWatchingScreenShare).toHaveBeenCalledWith('scr');
    expect(stopWatchingCamera).not.toHaveBeenCalled();

    result.current!.stopWatchingTile({ identity: 'cam', kind: 'camera' });
    expect(stopWatchingCamera).toHaveBeenCalledWith('cam');
    expect(stopWatchingScreenShare).toHaveBeenCalledTimes(1);
  });
});
