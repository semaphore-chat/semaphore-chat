import { describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { ChannelType } from '../../types/channel.type';
import type { CallVideoTile, CallVideoTrack } from '../../data/callVideo';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../data/voiceRoom';
import { ROOM_EVENT } from '../../features/voice/livekitEvents';

const voice = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  joinVoiceChannel: vi.fn(),
}));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({
    state: voice.state,
    actions: { joinVoiceChannel: voice.joinVoiceChannel },
  }),
}));

const roomPeople = vi.hoisted(() => ({ current: null as unknown }));
vi.mock('../../data/voiceRoom', () => ({
  useVoiceRoomPeople: () => roomPeople.current,
}));

const callVideo = vi.hoisted(() => ({ current: null as unknown }));
vi.mock('../../data/callVideo', () => ({
  useCallVideo: () => callVideo.current,
}));

const localMedia = vi.hoisted(() => ({ current: { videoTrack: null as CallVideoTrack | null } }));
vi.mock('../../hooks/useLocalMediaState', () => ({
  useLocalMediaState: () => localMedia.current,
}));

import { roomMode, stageTiles, useVoiceStage } from '../../data/voiceStage';

const track: CallVideoTrack = { attach: (element) => element, detach: (element) => element };

function person(id: string, over: Partial<VoiceRoomPerson> = {}): VoiceRoomPerson {
  return {
    id,
    name: id,
    avatarFileId: `avatar-${id}`,
    deafened: false,
    serverMuted: false,
    ...over,
  };
}

function roomPeopleOf(people: VoiceRoomPerson[], over: Partial<VoiceRoomPeople> = {}): VoiceRoomPeople {
  return {
    people,
    users: [],
    count: people.length,
    speaking: new Set(),
    youAreHere: true,
    localIdentity: 'me',
    status: 'success',
    isLoading: false,
    error: null,
    ...over,
  };
}

function remoteTile(over: Partial<CallVideoTile> & Pick<CallVideoTile, 'id' | 'identity' | 'kind'>): CallVideoTile {
  return { name: over.identity, watched: false, track: null, speaking: false, ...over };
}

function stageInput(over: Partial<Parameters<typeof stageTiles>[0]> = {}) {
  return {
    people: roomPeopleOf([person('me')]),
    remote: null,
    local: { camera: null, screen: null },
    youId: 'me',
    focusId: null,
    ...over,
  };
}

describe('roomMode', () => {
  const state = (over: Partial<Parameters<typeof roomMode>[0]> = {}) => ({
    contextType: VoiceSessionType.Channel,
    currentChannelId: 'ch-1',
    isConnected: false,
    isConnecting: false,
    reconnect: null,
    ...over,
  });

  it('in this room and connected → inCall', () => {
    expect(roomMode(state({ isConnected: true, currentChannelId: 'ch-1' }), 'ch-1', false)).toBe('inCall');
  });

  it('in this room and connecting → joining', () => {
    expect(roomMode(state({ isConnecting: true, currentChannelId: 'ch-1' }), 'ch-1', false)).toBe('joining');
  });

  it('in this room while reconnecting → joining', () => {
    expect(
      roomMode(
        state({
          isConnected: true,
          currentChannelId: 'ch-1',
          reconnect: { attempt: 1, maxAttempts: 5, nextRetryAt: null },
        }),
        'ch-1',
        false,
      ),
    ).toBe('joining');
  });

  it('another channel is prejoin', () => {
    expect(roomMode(state({ isConnected: true, currentChannelId: 'other' }), 'ch-1', false)).toBe('prejoin');
  });

  it('a DM call is prejoin for this channel', () => {
    expect(
      roomMode(
        state({ contextType: VoiceSessionType.Dm, isConnected: true, currentChannelId: null }),
        'ch-1',
        false,
      ),
    ).toBe('prejoin');
  });

  it('not in the room while a recovery runs → rejoining', () => {
    expect(roomMode(state(), 'ch-1', true)).toBe('rejoining');
  });

  it('a room you are in wins over a pending recovery', () => {
    expect(roomMode(state({ isConnected: true, currentChannelId: 'ch-1' }), 'ch-1', true)).toBe('inCall');
  });

  it('otherwise → prejoin', () => {
    expect(roomMode(state(), 'ch-1', false)).toBe('prejoin');
  });
});

describe('stageTiles', () => {
  it('one tile per person: an avatar when no camera is watched', () => {
    const { grid } = stageTiles(
      stageInput({ people: roomPeopleOf([person('me'), person('a'), person('b')]) }),
    );
    expect(grid.map((tile) => [tile.id, tile.kind])).toEqual([
      ['a:avatar', 'avatar'],
      ['b:avatar', 'avatar'],
    ]);
  });

  it('a watched camera with a track is the person’s camera tile', () => {
    const { grid } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me'), person('a')]),
        remote: {
          tiles: [remoteTile({ id: 'a:camera', identity: 'a', kind: 'camera', watched: true, track })],
        },
      }),
    );
    expect(grid).toEqual([
      expect.objectContaining({ id: 'a:camera', kind: 'camera', watched: true, offered: false, track }),
    ]);
  });

  it('a published camera that is not watched is an offer on the avatar tile', () => {
    const { grid } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me'), person('a')]),
        remote: { tiles: [remoteTile({ id: 'a:camera', identity: 'a', kind: 'camera', watched: false })] },
      }),
    );
    expect(grid[0]).toMatchObject({ id: 'a:avatar', kind: 'avatar', offered: true, track: null });
  });

  it('a watched camera with no track yet stays an avatar, without an offer', () => {
    const { grid } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me'), person('a')]),
        remote: { tiles: [remoteTile({ id: 'a:camera', identity: 'a', kind: 'camera', watched: true, track: null })] },
      }),
    );
    expect(grid[0]).toMatchObject({ id: 'a:avatar', kind: 'avatar', offered: false });
  });

  it('one tile per screen share, remote or local', () => {
    const { grid } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me'), person('a'), person('b')]),
        remote: {
          tiles: [
            remoteTile({ id: 'a:screen', identity: 'a', kind: 'screen' }),
            remoteTile({ id: 'b:screen', identity: 'b', kind: 'screen' }),
          ],
        },
        local: { camera: null, screen: track },
      }),
    );
    expect(grid.map((tile) => [tile.id, tile.kind])).toEqual([
      ['a:screen', 'screen'],
      ['b:screen', 'screen'],
      ['me:screen', 'screen'],
      ['a:avatar', 'avatar'],
      ['b:avatar', 'avatar'],
    ]);
  });

  it('your own camera and share use your local tracks, watched, never offered', () => {
    const { grid } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me')], { localIdentity: 'me' }),
        local: { camera: track, screen: track },
      }),
    );
    expect(grid.map((tile) => [tile.id, tile.kind, tile.isLocal, tile.watched, tile.offered])).toEqual([
      ['me:screen', 'screen', true, true, false],
      ['me:camera', 'camera', true, true, false],
    ]);
    expect(grid.every((tile) => tile.track === track)).toBe(true);
  });

  it('a camera that is turned off makes neither a tile nor an offer', () => {
    const { grid } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me'), person('a')]),
        local: { camera: null, screen: null },
      }),
    );
    expect(grid).toEqual([expect.objectContaining({ id: 'a:avatar', offered: false })]);
  });

  it('the focus is the tile with focusId while it exists', () => {
    const { focus, strip, grid } = stageTiles(
      stageInput({ people: roomPeopleOf([person('me'), person('a'), person('b')]), focusId: 'b:avatar' }),
    );
    expect(focus).toMatchObject({ id: 'b:avatar' });
    expect(strip.map((tile) => tile.id)).toEqual(['a:avatar']);
    expect(grid).toEqual([]);
  });

  it('without a focusId the focus falls back to the first watched remote share', () => {
    const { focus, strip } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me'), person('a'), person('b')]),
        remote: {
          tiles: [
            remoteTile({ id: 'a:screen', identity: 'a', kind: 'screen', watched: false }),
            remoteTile({ id: 'b:screen', identity: 'b', kind: 'screen', watched: true, track }),
          ],
        },
      }),
    );
    expect(focus).toMatchObject({ id: 'b:screen' });
    expect(strip.map((tile) => tile.id)).toEqual(['a:screen', 'a:avatar', 'b:avatar']);
  });

  it('without any focus the grid is every tile and the strip is empty', () => {
    const { focus, strip, grid } = stageTiles(
      stageInput({ people: roomPeopleOf([person('me'), person('a')]), focusId: 'gone:camera' }),
    );
    expect(focus).toBeNull();
    expect(strip).toEqual([]);
    expect(grid.map((tile) => tile.id)).toEqual(['a:avatar']);
  });

  it('orders shares first, then people in room order, you last', () => {
    const { grid } = stageTiles(
      stageInput({
        people: roomPeopleOf([person('me'), person('b'), person('a')]),
        remote: { tiles: [remoteTile({ id: 'a:screen', identity: 'a', kind: 'screen' })] },
        local: { camera: track, screen: track },
      }),
    );
    expect(grid.map((tile) => tile.id)).toEqual(['a:screen', 'me:screen', 'b:avatar', 'a:avatar', 'me:camera']);
  });
});

function fakeRoom(screenTrack: CallVideoTrack | null = null) {
  const on = vi.fn();
  const off = vi.fn();
  const publication = screenTrack
    ? { source: 'screen_share', isMuted: false, isSubscribed: true, track: screenTrack }
    : undefined;
  const room = {
    localParticipant: { identity: 'me', getTrackPublication: () => publication },
    remoteParticipants: new Map(),
    on,
    off,
  };
  return { room, on, off };
}

const loungeRoom = { id: 'ch-1', type: ChannelType.VOICE };

describe('useVoiceStage', () => {
  it('mounting watches nothing and joins nothing', () => {
    const { room } = fakeRoom();
    const watch = vi.fn();
    const stopWatchingTile = vi.fn();
    voice.state = { isConnected: true, room };
    roomPeople.current = roomPeopleOf([person('me'), person('a')]);
    callVideo.current = { tiles: [], watch, stopWatching: vi.fn(), stopWatchingTile };
    localMedia.current = { videoTrack: null };

    renderHook(() => useVoiceStage(loungeRoom));

    expect(voice.joinVoiceChannel).not.toHaveBeenCalled();
    expect(watch).not.toHaveBeenCalled();
    expect(stopWatchingTile).not.toHaveBeenCalled();
  });

  it('unmount removes the room listeners', () => {
    const { room, on, off } = fakeRoom();
    voice.state = { isConnected: true, room };
    roomPeople.current = roomPeopleOf([person('me')]);
    callVideo.current = { tiles: [], watch: vi.fn(), stopWatching: vi.fn(), stopWatchingTile: vi.fn() };
    localMedia.current = { videoTrack: null };

    const { unmount } = renderHook(() => useVoiceStage(loungeRoom));

    expect(on.mock.calls.map(([event]) => event)).toEqual([
      ROOM_EVENT.LocalTrackPublished,
      ROOM_EVENT.LocalTrackUnpublished,
    ]);
    const added = on.mock.calls.map(([event, handler]) => [event, handler]);
    unmount();
    expect(off.mock.calls).toEqual(expect.arrayContaining(added));
    expect(off).toHaveBeenCalledTimes(added.length);
  });

  it('your local screen share comes from the local participant publication', () => {
    const { room } = fakeRoom(track);
    voice.state = { isConnected: true, room };
    roomPeople.current = roomPeopleOf([person('me')]);
    callVideo.current = { tiles: [], watch: vi.fn(), stopWatching: vi.fn(), stopWatchingTile: vi.fn() };
    localMedia.current = { videoTrack: null };

    const { result } = renderHook(() => useVoiceStage(loungeRoom));

    expect(result.current.grid).toEqual([
      expect.objectContaining({ id: 'me:screen', kind: 'screen', isLocal: true, watched: true, track }),
    ]);
  });
});
