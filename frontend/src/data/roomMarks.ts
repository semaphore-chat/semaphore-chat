/**
 * The marks beside each person in the room you are connected to, read from LiveKit: their microphone is off,
 * they are deafened, they share their screen. Other rooms' people come from the server's voice presence, which
 * carries only deafened and server mute, so their marks are those two. That is a deliberate divergence from the
 * native client, which shows no marks outside your own room (a follow-up gives native the same).
 *
 * Headless and free of livekit-client values (event names and track sources are the string mirrors in
 * features/voice/livekitEvents), like `useCallVideo`. The listener on the room is this hook's own; it changes
 * nothing about the call.
 */
import { useEffect, useMemo, useState } from 'react';
import type { Participant, TrackPublication } from 'livekit-client';
import { useVoiceConnection } from '../hooks/useVoiceConnection';
import { ROOM_EVENT, TRACK_SOURCE } from '../features/voice/livekitEvents';

/** One person's marks in your own room. */
export interface PersonMarks {
  /** Their microphone is off: muted, or never published (listening only). */
  micOff: boolean;
  deafened: boolean;
  /** Sharing their screen. */
  streaming: boolean;
}

/** The events that change someone's microphone, share or deafen. */
const ROOM_EVENTS = [
  ROOM_EVENT.TrackPublished,
  ROOM_EVENT.TrackUnpublished,
  ROOM_EVENT.TrackMuted,
  ROOM_EVENT.TrackUnmuted,
  ROOM_EVENT.LocalTrackPublished,
  ROOM_EVENT.LocalTrackUnpublished,
  ROOM_EVENT.ParticipantConnected,
  ROOM_EVENT.ParticipantDisconnected,
  ROOM_EVENT.ParticipantMetadataChanged,
] as const;

const NONE: ReadonlyMap<string, PersonMarks> = new Map();

function publication(participant: Participant, source: string): TrackPublication | undefined {
  for (const [, pub] of participant.trackPublications) {
    if (pub.source === source) return pub;
  }
  return undefined;
}

function deafenedIn(metadata: string | undefined): boolean {
  if (!metadata) return false;
  try {
    return (JSON.parse(metadata) as { isDeafened?: boolean }).isDeafened ?? false;
  } catch {
    return false;
  }
}

/** Pure: one participant's marks (exported for tests). */
export function personMarks(participant: Participant): PersonMarks {
  const mic = publication(participant, TRACK_SOURCE.Microphone);
  const screen = publication(participant, TRACK_SOURCE.ScreenShare);
  return {
    micOff: !mic || mic.isMuted,
    deafened: deafenedIn(participant.metadata),
    streaming: !!screen && !screen.isMuted,
  };
}

/**
 * Each person's marks by user id (the LiveKit identity), while `active` (this device is connected to the room
 * being shown); an empty map otherwise.
 */
export function useRoomMarks(active: boolean): ReadonlyMap<string, PersonMarks> {
  const { state } = useVoiceConnection();
  const room = active && state.isConnected ? state.room : null;

  const [version, setVersion] = useState(0);
  useEffect(() => {
    if (!room) return;
    const bump = () => setVersion((v) => v + 1);
    for (const event of ROOM_EVENTS) room.on(event, bump);
    return () => {
      for (const event of ROOM_EVENTS) room.off(event, bump);
    };
  }, [room]);

  return useMemo(() => {
    void version;
    if (!room) return NONE;
    const marks = new Map<string, PersonMarks>();
    const local = room.localParticipant;
    if (local?.identity) marks.set(local.identity, personMarks(local));
    room.remoteParticipants.forEach((participant) => marks.set(participant.identity, personMarks(participant)));
    return marks;
  }, [room, version]);
}
