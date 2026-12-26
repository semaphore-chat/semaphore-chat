/**
 * Who is in a voice room, and joining one.
 *
 * People come from LiveKit when you are in the room (instant, includes you
 * before the server's presence catches up) and from the server's presence
 * query otherwise (design F8). Everything that lists a room's people reads this, so
 * they always agree.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js).
 * No livekit-client values: the room arrives through the voice context and its
 * events are named through `features/voice/livekitEvents`.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import {
  dmVoicePresenceControllerGetDmPresenceOptions,
  voicePresenceControllerGetChannelPresenceOptions,
} from '../api-client/@tanstack/react-query.gen';
import type { VoicePresenceUserDto } from '../api-client/types.gen';
import { ChannelType, type Channel } from '../types/channel.type';
import { VoiceSessionType } from '../contexts/VoiceContext';
import { useVoiceConnection, type VoiceJoinOptions } from '../hooks/useVoiceConnection';
import { useServerMutedVoiceUsers } from '../hooks/useServerMutedVoiceUsers';
import { useSpeaking } from '../hooks/useSpeaking';
import { useCallPresenceUsers } from '../hooks/useCallPresenceUsers';
import { playSound, Sounds } from '../hooks/useSound';
import { ROOM_EVENT } from '../features/voice/livekitEvents';
import { getUserInfo } from '../features/users/userApiHelpers';
import { logger } from '../utils/logger';
import type { QueryStatus } from './channels';
import { getPendingVoiceJoin, setPendingVoiceJoin } from './voiceJoin';
import type { CallPlaceRef } from './callPlace';

export interface VoiceRoomPerson {
  id: string;
  name: string;
  avatarFileId: string | null;
  deafened: boolean;
  serverMuted: boolean;
  /** Their app keeps the call's voices for a replay; absent means no. */
  recordsVoices?: boolean;
}

export interface VoiceRoomPeople {
  /** The room's people, in the source's order. */
  people: VoiceRoomPerson[];
  /** The same people as the presence DTO. */
  users: VoicePresenceUserDto[];
  /** How many are here (the server's count when read from presence). */
  count: number;
  /** Who is speaking; only known in your own room (empty elsewhere). */
  speaking: ReadonlySet<string>;
  youAreHere: boolean;
  /** Your LiveKit identity while you are in any call. */
  localIdentity: string | undefined;
  status: QueryStatus;
  isLoading: boolean;
  error: unknown;
}

/** Pure: the presence DTO as a person. */
export function toVoiceRoomPerson(user: VoicePresenceUserDto): VoiceRoomPerson {
  return {
    id: user.id,
    name: user.displayName || user.username,
    avatarFileId: user.avatarUrl ?? null,
    deafened: user.isDeafened,
    serverMuted: user.isServerMuted,
    ...(user.recordsVoices && { recordsVoices: true }),
  };
}

const NOBODY: ReadonlySet<string> = new Set();

interface LiveKitParticipantLike {
  identity: string;
  name?: string;
  metadata?: string;
}

function readDeafened(participant: LiveKitParticipantLike): boolean {
  try {
    if (participant.metadata) {
      return (JSON.parse(participant.metadata) as { isDeafened?: boolean }).isDeafened ?? false;
    }
  } catch {
    /* ignore malformed metadata */
  }
  return false;
}

/**
 * Who is in a call: a channel's room or a DM group's, from LiveKit when you are
 * in it and from the matching server presence otherwise.
 */
export function useCallPeople(place: CallPlaceRef): VoiceRoomPeople {
  const { state: voiceState } = useVoiceConnection();
  const { speakingMap } = useSpeaking();
  const [livekitParticipants, setLivekitParticipants] = useState<VoicePresenceUserDto[]>([]);

  const youAreHere =
    place.kind === 'channel'
      ? voiceState.currentChannelId === place.channel.id && voiceState.isConnected
      : voiceState.contextType === VoiceSessionType.Dm &&
        voiceState.currentDmGroupId === place.dmGroupId &&
        voiceState.isConnected;
  const isVoice = place.kind === 'channel' && place.channel.type === ChannelType.VOICE;

  // The server's presence, only when NOT in this call (LiveKit says who is
  // there). One query is enabled; the other is a disabled placeholder so the
  // response type stays one shape per source.
  const channelPresence = useQuery({
    ...voicePresenceControllerGetChannelPresenceOptions({
      path: { channelId: place.kind === 'channel' ? place.channel.id : '' },
    }),
    enabled: place.kind === 'channel' && isVoice && !youAreHere,
    refetchInterval: 120_000,
  });
  const dmPresence = useQuery({
    ...dmVoicePresenceControllerGetDmPresenceOptions({
      path: { dmGroupId: place.kind === 'dm' ? place.dmGroupId : '' },
    }),
    enabled: place.kind === 'dm' && !youAreHere,
    refetchInterval: 120_000,
  });
  const presence = place.kind === 'channel' ? channelPresence : dmPresence;
  const backendPresence = presence.data;
  const backendStatus = presence.status;
  const backendLoading = presence.isLoading;
  const backendError = presence.error;

  // In this room: the participants straight from LiveKit.
  useEffect(() => {
    if (!youAreHere || !voiceState.room) {
      setLivekitParticipants([]);
      return;
    }

    const room = voiceState.room;
    let updateVersion = 0;

    const updateParticipants = async () => {
      const version = ++updateVersion;

      const allParticipants: { identity: string; name: string | undefined; isDeafened: boolean }[] = [];
      const local = room.localParticipant;
      if (local && local.identity) {
        allParticipants.push({ identity: local.identity, name: local.name || undefined, isDeafened: readDeafened(local) });
      }
      room.remoteParticipants.forEach((participant) => {
        allParticipants.push({
          identity: participant.identity,
          name: participant.name || undefined,
          isDeafened: readDeafened(participant),
        });
      });

      const userInfos = await Promise.all(allParticipants.map((p) => getUserInfo(p.identity)));

      // Discard stale updates if a newer one was started
      if (version !== updateVersion) return;

      setLivekitParticipants(
        allParticipants.map((p, i) => ({
          id: p.identity,
          username: p.name || p.identity,
          displayName: p.name || undefined,
          avatarUrl: userInfos[i]?.avatarUrl ?? undefined,
          // Not shown anywhere; the DTO requires it
          joinedAt: new Date().toISOString(),
          isDeafened: p.isDeafened,
          // LiveKit doesn't carry server mute; it comes from the presence cache below
          isServerMuted: false,
        })),
      );
    };

    // Debounce rapid event bursts (e.g. multiple participants joining at once)
    let debounceTimer: ReturnType<typeof setTimeout> | null = null;
    const debouncedUpdate = () => {
      if (debounceTimer) clearTimeout(debounceTimer);
      debounceTimer = setTimeout(() => updateParticipants(), 100);
    };

    void updateParticipants();

    const events = [
      ROOM_EVENT.ParticipantConnected,
      ROOM_EVENT.ParticipantDisconnected,
      ROOM_EVENT.Connected,
      ROOM_EVENT.ParticipantMetadataChanged,
    ] as const;
    events.forEach((event) => room.on(event, debouncedUpdate));

    return () => {
      updateVersion++; // Invalidate any in-flight async updates
      if (debounceTimer) clearTimeout(debounceTimer);
      events.forEach((event) => room.off(event, debouncedUpdate));
    };
  }, [youAreHere, voiceState.room]);

  // The replay mark is the server's too, in a channel's room and a DM's
  const presenceUsers = useCallPresenceUsers(
    youAreHere ? { kind: place.kind, id: place.kind === 'channel' ? place.channel.id : place.dmGroupId } : null,
  );
  const recording = useMemo(
    () => new Set(presenceUsers.filter((u) => u.recordsVoices === true).map((u) => u.id)),
    [presenceUsers],
  );
  // Server mute (a channel's room only) is the server's: the presence cache the socket hub keeps current
  const serverMuted = useServerMutedVoiceUsers(place.kind === 'channel' && youAreHere ? place.channel.id : null);
  const users = useMemo(
    () =>
      youAreHere
        ? livekitParticipants.map((p) => ({
            ...p,
            isServerMuted: serverMuted.has(p.id),
            recordsVoices: recording.has(p.id),
          }))
        : (backendPresence?.users ?? []),
    [youAreHere, livekitParticipants, serverMuted, recording, backendPresence],
  );
  const people = useMemo(() => users.map(toVoiceRoomPerson), [users]);

  const speaking = useMemo<ReadonlySet<string>>(() => {
    if (!youAreHere) return NOBODY;
    const ids = new Set<string>();
    for (const user of users) if (speakingMap.get(user.id)) ids.add(user.id);
    return ids;
  }, [youAreHere, users, speakingMap]);

  return {
    people,
    users,
    count: youAreHere ? users.length : (backendPresence?.count ?? 0),
    speaking,
    youAreHere,
    localIdentity: voiceState.room?.localParticipant?.identity,
    status: youAreHere ? 'success' : backendStatus,
    isLoading: !youAreHere && backendLoading,
    error: youAreHere ? null : backendError,
  };
}

/** A channel's room: `useCallPeople` with the channel as the place. */
export function useVoiceRoomPeople(channel: Pick<Channel, 'id' | 'type'>): VoiceRoomPeople {
  return useCallPeople({ kind: 'channel', channel });
}

/** `busy`: a join is still running (a double tap, or another join path holds the single slot). */
export type JoinVoiceRoomOutcome = 'joined' | 'alreadyHere' | 'failed' | 'busy';

/**
 * Join a community voice room. Never navigates (each caller does:
 * the Lounge's card at once so its stage shows the join).
 * One join runs at a time across callers — the module's pending join
 * (`usePendingVoiceJoin`) — so a second press is 'busy' and the stage can show
 * the join instead of an enabled Join. A failure logs and plays the error
 * sound; the voice notice (`useVoiceNotice`) explains it and offers Retry.
 */
export function useJoinVoiceRoom(): (
  channel: Pick<Channel, 'id' | 'name' | 'communityId' | 'isPrivate' | 'createdAt'>,
  /** Defaults to the channel's own community. */
  communityId?: string,
  /** Passed through to the join (muted, quiet rejoin). */
  options?: VoiceJoinOptions,
) => Promise<JoinVoiceRoomOutcome> {
  const { state, actions } = useVoiceConnection();
  const { currentChannelId, isConnected } = state;
  const { joinVoiceChannel } = actions;
  return useCallback(
    async (channel, communityId = channel.communityId, options) => {
      if (currentChannelId === channel.id && isConnected) return 'alreadyHere';
      // One join at a time, every caller: a second tap while the first runs does nothing. Set before
      // the first await, so the stage sees it on the next render.
      if (getPendingVoiceJoin() !== null) return 'busy';
      setPendingVoiceJoin(channel.id);
      try {
        const started = await joinVoiceChannel(channel.id, channel.name, communityId, channel.isPrivate || false, channel.createdAt, options);
        // False: another join path (Retry, a recovery) already held the single slot, so this press
        // started nothing — 'busy', never 'joined'.
        return started === false ? 'busy' : 'joined';
      } catch (error) {
        logger.error('Failed to join voice channel:', error);
        playSound(Sounds.error);
        return 'failed';
      } finally {
        setPendingVoiceJoin(null);
      }
    },
    [currentChannelId, isConnected, joinVoiceChannel],
  );
}
