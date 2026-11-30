/**
 * The call-place stage (`useCallStage`, `absentTiles`): a DM's members as
 * absent tiles, in the grid only, and media only from the call in front.
 */
import { describe, expect, it, vi } from 'vitest';
import { renderHook } from '@testing-library/react';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { ChannelType } from '../../types/channel.type';
import type { CallVideoTile, CallVideoTrack } from '../../data/callVideo';
import type { VoiceRoomPeople, VoiceRoomPerson } from '../../data/voiceRoom';
import { absentTiles, stageTiles, useCallStage, type Member } from '../../data/voiceStage';

const voice = vi.hoisted(() => ({ state: {} as Record<string, unknown> }));
vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: voice.state, actions: { joinVoiceChannel: vi.fn() } }),
}));

const roomPeople = vi.hoisted(() => ({ current: null as unknown }));
vi.mock('../../data/voiceRoom', () => ({
  useCallPeople: () => roomPeople.current,
  useVoiceRoomPeople: () => roomPeople.current,
}));

const callVideo = vi.hoisted(() => ({ current: null as unknown }));
vi.mock('../../data/callVideo', () => ({ useCallVideo: () => callVideo.current }));

const localMedia = vi.hoisted(() => ({
  current: { videoTrack: null as CallVideoTrack | null, isCameraEnabled: false },
}));
vi.mock('../../hooks/useLocalMediaState', () => ({ useLocalMediaState: () => localMedia.current }));
vi.mock('../../hooks/useCurrentUser', () => ({ useCurrentUser: () => ({ user: { id: 'me' } }) }));

const track: CallVideoTrack = { attach: (element) => element, detach: (element) => element };

function person(id: string): VoiceRoomPerson {
  return { id, name: id, avatarFileId: `avatar-${id}`, deafened: false, serverMuted: false };
}

function roomPeopleOf(people: VoiceRoomPerson[]): VoiceRoomPeople {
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
  };
}

function remoteTile(over: Partial<CallVideoTile> & Pick<CallVideoTile, 'id' | 'identity' | 'kind'>): CallVideoTile {
  return { name: over.identity, watched: false, track: null, speaking: false, ...over };
}

const member = (id: string): Member => ({ id, name: `Name ${id}`, avatarFileId: `avatar-${id}` });

describe('absentTiles', () => {
  it('places members not in the call, in their order, excluding you', () => {
    const tiles = absentTiles(
      [member('a'), member('me'), member('b'), member('c')],
      { people: [person('me'), person('b')] },
      'me',
    );
    expect(tiles.map((tile) => [tile.id, tile.kind])).toEqual([
      ['a:absent', 'absent'],
      ['c:absent', 'absent'],
    ]);
    expect(tiles[0]).toMatchObject({
      identity: 'a',
      name: 'Name a',
      avatarFileId: 'avatar-a',
      isLocal: false,
      watched: false,
      offered: false,
      track: null,
      speaking: false,
      ringing: false,
    });
  });

  it('a member who declined the ring is absent but no longer ringing; the others still ring', () => {
    const tiles = absentTiles([member('a'), member('b')], { people: [] }, 'me', true, new Set(['b']));
    expect(tiles.map((tile) => [tile.id, tile.ringing])).toEqual([
      ['a:absent', true],
      ['b:absent', false],
    ]);
  });

  it('marks every absent member while the call rings', () => {
    const tiles = absentTiles([member('a'), member('b')], { people: [] }, 'me', true);
    expect(tiles.every((tile) => tile.ringing === true)).toBe(true);
  });
});

describe('stageTiles with absent members', () => {
  const absent = absentTiles([member('a'), member('c')], { people: [person('me'), person('b')] }, 'me');

  it('goes after the people in the call and before you', () => {
    const { grid } = stageTiles({
      people: roomPeopleOf([person('me'), person('b')]),
      remote: null,
      local: { camera: null, screen: null },
      youId: 'me',
      focusId: null,
      absent,
    });
    expect(grid.map((tile) => tile.id)).toEqual(['b:avatar', 'a:absent', 'c:absent', 'me:avatar']);
  });

  it('never appears in a focus strip, and cannot be the focus', () => {
    const focused = stageTiles({
      people: roomPeopleOf([person('me'), person('b')]),
      remote: null,
      local: { camera: null, screen: null },
      youId: 'me',
      focusId: 'b:avatar',
      absent,
    });
    expect(focused.focus).toMatchObject({ id: 'b:avatar' });
    expect(focused.strip.map((tile) => tile.id)).toEqual(['me:avatar']);
    expect(focused.grid).toEqual([]);

    const pointedAtAbsent = stageTiles({
      people: roomPeopleOf([person('me'), person('b')]),
      remote: null,
      local: { camera: null, screen: null },
      youId: 'me',
      focusId: 'a:absent',
      absent,
    });
    expect(pointedAtAbsent.focus).toBeNull();
    expect(pointedAtAbsent.grid.map((tile) => tile.id)).toEqual(['b:avatar', 'a:absent', 'c:absent', 'me:avatar']);
  });
});

function fakeRoom(screenTrack: CallVideoTrack | null = null) {
  const room = {
    localParticipant: {
      identity: 'me',
      getTrackPublication: () =>
        screenTrack ? { source: 'screen_share', isMuted: false, isSubscribed: true, track: screenTrack } : undefined,
    },
    remoteParticipants: new Map(),
    on: vi.fn(),
    off: vi.fn(),
  };
  return room;
}

const loungeRoom = { id: 'ch-1', type: ChannelType.VOICE };

function stageSetup(state: Record<string, unknown>) {
  voice.state = state;
  roomPeople.current = roomPeopleOf([person('me'), person('a')]);
  const watch = vi.fn();
  callVideo.current = {
    tiles: [remoteTile({ id: 'a:camera', identity: 'a', kind: 'camera', watched: true, track })],
    watch,
    stopWatching: vi.fn(),
    stopWatchingTile: vi.fn(),
  };
  localMedia.current = { videoTrack: track, isCameraEnabled: true };
  return { watch };
}

describe('useCallStage', () => {
  it("a DM call puts no media on a channel stage", () => {
    const { watch } = stageSetup({
      isConnected: true,
      contextType: VoiceSessionType.Dm,
      currentDmGroupId: 'dm-1',
      room: fakeRoom(track),
    });
    const { result } = renderHook(() => useCallStage({ kind: 'channel', channel: loungeRoom }));

    expect(result.current.grid.map((tile) => [tile.id, tile.kind, tile.track])).toEqual([
      ['a:avatar', 'avatar', null],
      ['me:avatar', 'avatar', null],
    ]);
    expect(result.current.focus).toBeNull();
    result.current.watch({ identity: 'a', kind: 'camera' });
    expect(watch).not.toHaveBeenCalled();
  });

  it("a channel call puts no media on a DM stage", () => {
    stageSetup({
      isConnected: true,
      contextType: VoiceSessionType.Channel,
      currentChannelId: 'ch-1',
      room: fakeRoom(track),
    });
    const { result } = renderHook(() => useCallStage({ kind: 'dm', dmGroupId: 'dm-1' }));

    expect(result.current.grid.map((tile) => [tile.id, tile.kind, tile.track])).toEqual([
      ['a:avatar', 'avatar', null],
      ['me:avatar', 'avatar', null],
    ]);
    expect(result.current.focus).toBeNull();
  });

  it('excludes you from the absent tiles before the call starts', () => {
    voice.state = { isConnected: false, contextType: null, currentDmGroupId: null, room: null };
    roomPeople.current = { ...roomPeopleOf([person('a')]), localIdentity: undefined };
    callVideo.current = { tiles: [], watch: vi.fn(), stopWatching: vi.fn(), stopWatchingTile: vi.fn() };
    localMedia.current = { videoTrack: null, isCameraEnabled: false };

    const { result } = renderHook(() =>
      useCallStage({ kind: 'dm', dmGroupId: 'dm-1' }, { members: [member('me'), member('a'), member('b')] }),
    );
    expect(result.current.grid.map((tile) => tile.id)).toEqual(['a:avatar', 'b:absent']);
  });

  it('shows the DM call’s media when you are in it, with its absent members in the grid', () => {
    stageSetup({
      isConnected: true,
      contextType: VoiceSessionType.Dm,
      currentDmGroupId: 'dm-1',
      room: fakeRoom(track),
    });
    const { result } = renderHook(() =>
      useCallStage({ kind: 'dm', dmGroupId: 'dm-1' }, { members: [member('me'), member('a'), member('b')] }),
    );

    expect(result.current.grid.map((tile) => [tile.id, tile.kind])).toEqual([
      ['me:screen', 'screen'],
      ['a:camera', 'camera'],
      ['b:absent', 'absent'],
      ['me:camera', 'camera'],
    ]);
  });
});
