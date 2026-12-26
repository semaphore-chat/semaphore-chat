/**
 * Every remote audio publication of a room, put to the volume it is heard at here. What that is belongs to
 * audioBoostManager; this says which publications it covers.
 */
import { Track, type RemoteParticipant, type RemoteTrackPublication, type Room } from 'livekit-client';
import { audioBoostManager, boostKey } from './audioBoostManager';
import { isBoostableAudioTrack } from './isBoostableAudioTrack';
import { remoteAudioPercent } from './remoteVolume';
import { SOUNDBOARD_TRACK_NAME } from './soundboardPlayer';

/** Voice, screen share sound and the soundboard (Source.Unknown, identified by its name). */
export function isRemoteAudioPublication(publication: { source: Track.Source | string; trackName?: string }): boolean {
  return (
    publication.source === Track.Source.Microphone ||
    publication.source === Track.Source.ScreenShareAudio ||
    publication.trackName === SOUNDBOARD_TRACK_NAME
  );
}

export function applyPublicationAudio(participant: RemoteParticipant, publication: RemoteTrackPublication): void {
  const { track } = publication;
  if (!track || !isBoostableAudioTrack(track) || !isRemoteAudioPublication(publication)) return;
  audioBoostManager.applyVolume(
    track,
    boostKey(participant.identity, publication.source),
    remoteAudioPercent(participant.identity, publication),
  );
}

export function applyRemoteAudio(room: Room): void {
  room.remoteParticipants.forEach((participant) => {
    participant.audioTrackPublications.forEach((publication) =>
      applyPublicationAudio(participant, publication as RemoteTrackPublication),
    );
  });
}
