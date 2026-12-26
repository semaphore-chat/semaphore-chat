import { useEffect } from 'react';
import { RoomEvent, type RemoteTrackPublication, type RemoteParticipant } from 'livekit-client';
import { useRoom } from './useRoom';
import { audioBoostManager, boostKey } from '../features/voice/audioBoostManager';
import { applyPublicationAudio, applyRemoteAudio, isRemoteAudioPublication } from '../features/voice/remoteAudio';

/**
 * Puts every remote audio track to its volume (stored per person, 0 while deafened) whenever something that can
 * change it happens, and tears boost wiring down when tracks or participants go away. An unmute and LiveKit's
 * unmuting of the elements are watched by audioBoostManager on the track and element themselves.
 *
 * This is the persistent half of remote volume application. UI surfaces (context menu, screenshare popover) only
 * write localStorage and forward live slider changes to the audioBoostManager: the audible path must never depend
 * on an ephemeral component staying mounted.
 */
export const useRemoteVolumeEffect = () => {
  const { room } = useRoom();

  useEffect(() => {
    if (!room) return;

    const handleTrackSubscribed = (
      _track: unknown,
      publication: RemoteTrackPublication,
      participant: RemoteParticipant,
    ) => applyPublicationAudio(participant, publication);

    const applyAll = () => applyRemoteAudio(room);

    const handleTrackUnsubscribed = (
      _track: unknown,
      publication: RemoteTrackPublication,
      participant: RemoteParticipant,
    ) => {
      if (!isRemoteAudioPublication(publication)) return;
      audioBoostManager.removeEntry(boostKey(participant.identity, publication.source));
    };

    const handleParticipantDisconnected = (participant: RemoteParticipant) => {
      audioBoostManager.removeForParticipant(participant.identity);
    };

    const handleDisconnected = () => {
      audioBoostManager.reset();
    };

    // Also covers what is already there when this mounts.
    applyAll();
    room.on(RoomEvent.TrackSubscribed, handleTrackSubscribed);
    room.on(RoomEvent.ParticipantConnected, applyAll);
    room.on(RoomEvent.Reconnected, applyAll);
    // After a startAudio().
    room.on(RoomEvent.AudioPlaybackStatusChanged, applyAll);
    room.on(RoomEvent.TrackUnsubscribed, handleTrackUnsubscribed);
    room.on(RoomEvent.ParticipantDisconnected, handleParticipantDisconnected);
    room.on(RoomEvent.Disconnected, handleDisconnected);

    return () => {
      room.off(RoomEvent.TrackSubscribed, handleTrackSubscribed);
      room.off(RoomEvent.ParticipantConnected, applyAll);
      room.off(RoomEvent.Reconnected, applyAll);
      room.off(RoomEvent.AudioPlaybackStatusChanged, applyAll);
      room.off(RoomEvent.TrackUnsubscribed, handleTrackUnsubscribed);
      room.off(RoomEvent.ParticipantDisconnected, handleParticipantDisconnected);
      room.off(RoomEvent.Disconnected, handleDisconnected);
    };
  }, [room]);
};
