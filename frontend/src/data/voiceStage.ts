/**
 * The Lounge's voice stage: which mode the room is in (prejoin, joining, in the
 * call, rejoining), and the tiles the stage shows. Headless and pure where it
 * can be: `roomMode` and `stageTiles` are plain functions; `useVoiceStage` only
 * reads the room, the people and your local media.
 *
 * Watching stays opt-in: a published share or
 * camera is not received until someone calls `watch`, and neither this module
 * nor the hook does that by itself.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js),
 * no livekit-client values (its types only; event names come from
 * features/voice/livekitEvents).
 */
import { useEffect, useMemo, useState, type Dispatch, type SetStateAction } from 'react';
import type { Participant, Track, TrackPublication } from 'livekit-client';
import { VoiceSessionType, type VoiceState } from '../contexts/VoiceContext';
import type { Channel } from '../types/channel.type';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { useCurrentUser } from '../hooks/useCurrentUser';
import { useLocalMediaState } from '../hooks/useLocalMediaState';
import { ROOM_EVENT, TRACK_SOURCE } from '../features/voice/livekitEvents';
import { useCallVideo, type CallVideo, type CallVideoTrack } from './callVideo';
import type { CallPlaceRef } from './callPlace';
import { useCallPeople, useVoiceRoomPeople, type VoiceRoomPeople } from './voiceRoom';

export type RoomMode = 'prejoin' | 'joining' | 'inCall' | 'rejoining';

/**
 * Pure: which stage this channel gets. A channel join still in flight for
 * this channel is joining — the connection's own `isConnecting`, or the
 * module's pending join (set from the press until the join settles, so the
 * gap while another call is being left is joining too, never an enabled
 * Join). Once in this room is the same test the call slot uses (a channel
 * call that is connected or connecting). A reconnect keeps the call
 * connected, so it reads as joining until it settles. A saved connection
 * being recovered into this channel, while not in it yet, is rejoining.
 */
export function roomMode(
  state: Pick<
    VoiceState,
    'contextType' | 'currentChannelId' | 'connectingChannelId' | 'isConnected' | 'isConnecting' | 'reconnect'
  >,
  channelId: string,
  recoveryPending: boolean,
  pendingJoin: string | null = null,
): RoomMode {
  // In this room and connected, the pending join is the one that just connected: it is not joining any more (the
  // store clears only after presence), so the room is inCall and its controls are live.
  const connectedHere =
    state.isConnected && state.contextType === VoiceSessionType.Channel && state.currentChannelId === channelId;
  const joining = (state.isConnecting && state.connectingChannelId === channelId) || (pendingJoin === channelId && !connectedHere);
  if (joining) return 'joining';
  const inRoom =
    state.contextType === VoiceSessionType.Channel &&
    state.currentChannelId === channelId &&
    (state.isConnected || state.isConnecting);
  if (inRoom) return state.isConnecting || state.reconnect !== null ? 'joining' : 'inCall';
  return recoveryPending ? 'rejoining' : 'prejoin';
}

export interface StageTile {
  id: string;
  kind: 'screen' | 'camera' | 'avatar' | 'absent';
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
  /** Their app keeps the call's voices for a replay; absent means no. */
  recordsVoices?: boolean;
  /** An absent DM member whose call is ringing. Only absent tiles carry it. */
  ringing?: boolean;
}

/** A DM group member the stage can place as an absent tile. */
export interface Member {
  id: string;
  name: string;
  avatarFileId: string | null;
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
  /** Members not in the call (a DM): grid only, after the people in it and before you. */
  absent?: StageTile[];
}

export interface StageTiles {
  /** Every tile in grid order (shares, people, absent members, you): what the layouts arrange. */
  tiles: StageTile[];
  focus: StageTile | null;
  strip: StageTile[];
  grid: StageTile[];
}

const NO_DECLINES: ReadonlySet<string> = new Set();

/**
 * Pure: a DM's members who are not in the call, in the members' order. The
 * caller excludes the current user (or passes the id as `youId`); someone in
 * the call already has a tile. `ringing` marks them while the call rings,
 * except the members in `declined`, who turned it down.
 */
export function absentTiles(
  members: readonly Member[],
  people: Pick<VoiceRoomPeople, 'people'>,
  youId: string,
  ringing = false,
  declined: ReadonlySet<string> = NO_DECLINES,
): StageTile[] {
  const inCall = new Set(people.people.map((person) => person.id));
  return members
    .filter((member) => member.id !== youId && !inCall.has(member.id))
    .map((member) => ({
      id: `${member.id}:absent`,
      kind: 'absent',
      identity: member.id,
      name: member.name,
      avatarFileId: member.avatarFileId,
      isLocal: false,
      watched: false,
      offered: false,
      track: null,
      speaking: false,
      deafened: false,
      serverMuted: false,
      ringing: ringing && !declined.has(member.id),
    }));
}

/**
 * Pure: the stage's tiles. Remote shares first, then people in room order (a
 * watched camera with a track, else an avatar offering a published camera),
 * you last — your camera when it is on, else your avatar (so a call always
 * shows you, as in Discord). Nothing here watches anything.
 */
export function stageTiles({ people, remote, local, youId, focusId, absent = [] }: StageTilesInput): StageTiles {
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
      ...(person?.recordsVoices && { recordsVoices: true }),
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
  } else if (personById.has(youId)) {
    mine.push({
      id: `${youId}:avatar`,
      kind: 'avatar',
      ...base(youId),
      isLocal: true,
      watched: false,
      offered: false,
      track: null,
      speaking: speaking(youId),
    });
  }

  // Absent members are grid pieces only: a focus strip is the people in the
  // call, and an absent tile has no media to focus.
  const tiles = [...screens, ...personTiles, ...mine];
  const focus =
    (focusId !== null ? tiles.find((tile) => tile.id === focusId) : undefined) ??
    screens.find((tile) => !tile.isLocal && tile.watched) ??
    null;
  const all = [...screens, ...personTiles, ...absent, ...mine];
  if (focus === null) {
    return { tiles: all, focus: null, strip: [], grid: all };
  }
  return { tiles: all, focus, strip: tiles.filter((tile) => tile.id !== focus.id), grid: [] };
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

/** What a stage adds to a call: the DM's members (as absent tiles) and whether it rings. */
export interface CallStageExtra {
  members?: Member[];
  ringing?: boolean;
  /** Members who declined the ring: absent, but no longer "Calling…". */
  declined?: ReadonlySet<string>;
}

/**
 * The stage of one call place with the people already read: the shared half of
 * `useCallStage` and `useVoiceStage`. Mount it only while the room is shown.
 */
function useStageFor(
  place: CallPlaceRef,
  people: VoiceRoomPeople,
  extra?: CallStageExtra,
  /** Your id before a join: LiveKit's identity does not exist until the call starts. */
  currentUserId?: string,
): VoiceStage {
  const video = useCallVideo();
  const { videoTrack, isCameraEnabled } = useLocalMediaState();
  const { state } = useVoiceConnection();
  // Only the call in front of the user may put media on this stage: a call in
  // another channel (or a DM) keeps its tracks to itself.
  const here =
    place.kind === 'channel'
      ? state.contextType === VoiceSessionType.Channel &&
        state.currentChannelId === place.channel.id &&
        state.isConnected
      : state.contextType === VoiceSessionType.Dm &&
        state.currentDmGroupId === place.dmGroupId &&
        state.isConnected;
  const room = here ? state.room : null;
  const [focusId, setFocus] = useState<string | null>(null);

  // A local publication changed in place; re-read the share below. Same events
  // callVideo.ts listens to, removed with the listeners that added them.
  const [localTrackVersion, setLocalTrackVersion] = useState(0);
  useEffect(() => {
    if (!room) return;
    const bump = () => setLocalTrackVersion((version) => version + 1);
    const bumpLocalMute = (_publication: TrackPublication, participant: Participant) => {
      if (participant === room.localParticipant) bump();
    };
    const localEvents = [
      ROOM_EVENT.LocalTrackPublished,
      ROOM_EVENT.LocalTrackUnpublished,
      ROOM_EVENT.LocalTrackSubscribed,
    ] as const;
    const muteEvents = [ROOM_EVENT.TrackMuted, ROOM_EVENT.TrackUnmuted] as const;
    for (const event of localEvents) room.on(event, bump);
    for (const event of muteEvents) room.on(event, bumpLocalMute);
    return () => {
      for (const event of localEvents) room.off(event, bump);
      for (const event of muteEvents) room.off(event, bumpLocalMute);
    };
  }, [room]);

  const localScreen = useMemo<CallVideoTrack | null>(() => {
    if (!room) return null;
    const publication = room.localParticipant.getTrackPublication(TRACK_SOURCE.ScreenShare as Track.Source);
    if (!publication || publication.isMuted || !publication.track) return null;
    return publication.track;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- localTrackVersion: the publication changed in place
  }, [room, localTrackVersion]);

  const youId = people.localIdentity ?? currentUserId ?? '';
  const absent = useMemo(
    () =>
      extra?.members
        ? absentTiles(extra.members, people, youId, extra.ringing === true, extra.declined)
        : [],
    [extra?.members, extra?.ringing, extra?.declined, people, youId],
  );
  // Turning the camera off mutes its track but leaves it published, so the
  // track alone is not "camera on".
  const camera = isCameraEnabled ? videoTrack ?? null : null;
  const tiles = useMemo(
    () =>
      stageTiles({
        people,
        remote: here ? video : null,
        local: here ? { camera, screen: localScreen } : { camera: null, screen: null },
        youId,
        focusId,
        absent,
      }),
    [here, people, video, camera, localScreen, youId, focusId, absent],
  );

  return {
    ...tiles,
    people,
    watch: here ? video?.watch ?? NOOP_WATCH : NOOP_WATCH,
    stopWatchingTile: here ? video?.stopWatchingTile ?? NOOP_STOP_TILE : NOOP_STOP_TILE,
    focusId,
    setFocus,
  };
}

/** The stage of a call place: a channel's room or a DM group. */
export function useCallStage(place: CallPlaceRef, extra?: CallStageExtra): VoiceStage {
  const people = useCallPeople(place);
  const { user } = useCurrentUser();
  return useStageFor(place, people, extra, user?.id);
}

/** A channel's stage: `useCallStage` with the channel as the place. */
export function useVoiceStage(channel: Pick<Channel, 'id' | 'type'>): VoiceStage {
  const people = useVoiceRoomPeople(channel);
  return useStageFor({ kind: 'channel', channel }, people);
}
