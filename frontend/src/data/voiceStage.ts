/**
 * The Lounge's voice stage: which mode the room is in (prejoin, joining, in the
 * call, rejoining), and the tiles the stage shows. Headless and pure where it
 * can be: `roomMode` and `stageTiles` are plain functions; `useVoiceStage` only
 * reads the room, the people and your local media.
 *
 * Watching stays opt-in, exactly as the classic app: a published share or
 * camera is not received until someone calls `watch`, and neither this module
 * nor the hook does that by itself.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js),
 * no livekit-client values (its types only; event names come from
 * features/voice/livekitEvents).
 */
import { useEffect, useMemo, useState, type Dispatch, type SetStateAction } from 'react';
import type { Track } from 'livekit-client';
import { VoiceSessionType, type VoiceState } from '../contexts/VoiceContext';
import type { Channel } from '../types/channel.type';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { useLocalMediaState } from '../hooks/useLocalMediaState';
import { ROOM_EVENT, TRACK_SOURCE } from '../features/voice/livekitEvents';
import { useCallVideo, type CallVideo, type CallVideoTrack } from './callVideo';
import { useVoiceRoomPeople, type VoiceRoomPeople } from './voiceRoom';

export type RoomMode = 'prejoin' | 'joining' | 'inCall' | 'rejoining';

/**
 * Pure: which stage this channel gets. In this room is the same test the call
 * slot uses (a channel call that is connected or connecting); a reconnect keeps
 * the call connected, so it reads as joining until it settles. A saved
 * connection being recovered into this channel, while not in it yet, is
 * rejoining.
 */
export function roomMode(
  state: Pick<VoiceState, 'contextType' | 'currentChannelId' | 'isConnected' | 'isConnecting' | 'reconnect'>,
  channelId: string,
  recoveryPending: boolean,
): RoomMode {
  const inRoom =
    state.contextType === VoiceSessionType.Channel &&
    state.currentChannelId === channelId &&
    (state.isConnected || state.isConnecting);
  if (inRoom) return state.isConnecting || state.reconnect !== null ? 'joining' : 'inCall';
  return recoveryPending ? 'rejoining' : 'prejoin';
}

export interface StageTile {
  id: string;
  kind: 'screen' | 'camera' | 'avatar';
  identity: string;
  name: string;
  avatarFileId: string | null;
  isLocal: boolean;
  watched: boolean;
  offered: boolean;
  track: CallVideoTrack | null;
  speaking: boolean;
  deafened: boolean;
  serverMuted: boolean;
}

export interface StageLocalMedia {
  /** Your own camera track (`useLocalMediaState().videoTrack`). */
  camera: CallVideoTrack | null;
  /** Your own screen-share track (the local participant's ScreenShare publication). */
  screen: CallVideoTrack | null;
}

export interface StageTilesInput {
  people: VoiceRoomPeople;
  remote: Pick<CallVideo, 'tiles'> | null;
  local: StageLocalMedia;
  youId: string;
  focusId: string | null;
}

export interface StageTiles {
  focus: StageTile | null;
  strip: StageTile[];
  grid: StageTile[];
}

/**
 * Pure: the stage's tiles. Remote shares first, then people in room order (a
 * watched camera with a track, else an avatar offering a published camera),
 * you last. Nothing here watches anything.
 */
export function stageTiles({ people, remote, local, youId, focusId }: StageTilesInput): StageTiles {
  const personById = new Map(people.people.map((person) => [person.id, person]));
  const speaking = (identity: string) => people.speaking.has(identity);
  const base = (identity: string) => {
    const person = personById.get(identity);
    return {
      identity,
      name: person?.name ?? identity,
      avatarFileId: person?.avatarFileId ?? null,
      speaking: speaking(identity),
      deafened: person?.deafened ?? false,
      serverMuted: person?.serverMuted ?? false,
    };
  };

  const screens: StageTile[] = [];
  for (const tile of remote?.tiles ?? []) {
    if (tile.kind !== 'screen') continue;
    screens.push({
      id: tile.id,
      kind: 'screen',
      ...base(tile.identity),
      isLocal: false,
      watched: tile.watched,
      offered: !tile.watched,
      track: tile.track,
      speaking: tile.speaking,
    });
  }
  if (local.screen) {
    screens.push({
      id: `${youId}:screen`,
      kind: 'screen',
      ...base(youId),
      isLocal: true,
      watched: true,
      offered: false,
      track: local.screen,
      speaking: speaking(youId),
    });
  }

  const personTiles: StageTile[] = [];
  for (const person of people.people) {
    if (person.id === youId) continue;
    const camera = remote?.tiles.find((tile) => tile.kind === 'camera' && tile.identity === person.id);
    if (camera && camera.watched && camera.track) {
      personTiles.push({
        id: camera.id,
        kind: 'camera',
        ...base(person.id),
        isLocal: false,
        watched: true,
        offered: false,
        track: camera.track,
        speaking: camera.speaking,
      });
    } else {
      personTiles.push({
        id: `${person.id}:avatar`,
        kind: 'avatar',
        ...base(person.id),
        isLocal: false,
        watched: false,
        offered: camera !== undefined && !camera.watched,
        track: null,
        speaking: speaking(person.id),
      });
    }
  }

  const mine: StageTile[] = [];
  if (local.camera) {
    mine.push({
      id: `${youId}:camera`,
      kind: 'camera',
      ...base(youId),
      isLocal: true,
      watched: true,
      offered: false,
      track: local.camera,
      speaking: speaking(youId),
    });
  }

  const tiles = [...screens, ...personTiles, ...mine];
  const focus =
    (focusId !== null ? tiles.find((tile) => tile.id === focusId) : undefined) ??
    screens.find((tile) => !tile.isLocal && tile.watched) ??
    null;
  if (focus === null) return { focus: null, strip: [], grid: tiles };
  return { focus, strip: tiles.filter((tile) => tile.id !== focus.id), grid: [] };
}

const NOOP_WATCH: CallVideo['watch'] = () => {};
const NOOP_STOP_TILE: CallVideo['stopWatchingTile'] = () => {};

export interface VoiceStage extends StageTiles {
  people: VoiceRoomPeople;
  watch: CallVideo['watch'];
  stopWatchingTile: CallVideo['stopWatchingTile'];
  focusId: string | null;
  setFocus: Dispatch<SetStateAction<string | null>>;
}

/** The stage of one Lounge voice channel. Mount it only while the room is shown. */
export function useVoiceStage(channel: Pick<Channel, 'id' | 'type'>): VoiceStage {
  const people = useVoiceRoomPeople(channel);
  const video = useCallVideo();
  const { videoTrack } = useLocalMediaState();
  const { state } = useVoiceConnection();
  const room = state.isConnected ? state.room : null;
  const [focusId, setFocus] = useState<string | null>(null);

  // A local publication changed in place; re-read the share below. Same events
  // callVideo.ts listens to, removed with the listeners that added them.
  const [localTrackVersion, setLocalTrackVersion] = useState(0);
  useEffect(() => {
    if (!room) return;
    const bump = () => setLocalTrackVersion((version) => version + 1);
    room.on(ROOM_EVENT.LocalTrackPublished, bump);
    room.on(ROOM_EVENT.LocalTrackUnpublished, bump);
    return () => {
      room.off(ROOM_EVENT.LocalTrackPublished, bump);
      room.off(ROOM_EVENT.LocalTrackUnpublished, bump);
    };
  }, [room]);

  const localScreen = useMemo<CallVideoTrack | null>(() => {
    if (!room) return null;
    const publication = room.localParticipant.getTrackPublication(TRACK_SOURCE.ScreenShare as Track.Source);
    if (!publication || publication.isMuted || !publication.track) return null;
    return publication.track;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- localTrackVersion: the publication changed in place
  }, [room, localTrackVersion]);

  const youId = people.localIdentity ?? '';
  const tiles = useMemo(
    () =>
      stageTiles({
        people,
        remote: video,
        local: { camera: videoTrack ?? null, screen: localScreen },
        youId,
        focusId,
      }),
    [people, video, videoTrack, localScreen, youId, focusId],
  );

  return {
    ...tiles,
    people,
    watch: video?.watch ?? NOOP_WATCH,
    stopWatchingTile: video?.stopWatchingTile ?? NOOP_STOP_TILE,
    focusId,
    setFocus,
  };
}
