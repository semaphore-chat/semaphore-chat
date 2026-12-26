import { useEffect, useRef } from 'react';
import { logger } from '../utils/logger';
import { useVoice } from '../contexts/VoiceContext';
import { useRoom } from './useRoom';
import { Track } from 'livekit-client';
import { audioBoostManager, boostKey } from '../features/voice/audioBoostManager';
import { isBoostableAudioTrack, setTrackSilenced } from '../features/voice/isBoostableAudioTrack';
import { remoteAudioPercent } from '../features/voice/remoteVolume';
import { SOUNDBOARD_TRACK_NAME } from '../features/voice/soundboardPlayer';

function isBoostableAudioSource(source: Track.Source | string): boolean {
  return source === Track.Source.Microphone || source === Track.Source.ScreenShareAudio;
}

/**
 * Deafen must silence every remote audio path. Soundboard tracks are published
 * as Source.Unknown and identified by their publication NAME, so match on that
 * in addition to the boostable sources.
 */
function isDeafenableAudioPublication(publication: {
  source: Track.Source | string;
  trackName?: string;
}): boolean {
  return (
    isBoostableAudioSource(publication.source) ||
    publication.trackName === SOUNDBOARD_TRACK_NAME
  );
}

/**
 * Hook that implements proper deafen functionality by muting received audio tracks
 *
 * When isDeafened is true:
 * - Disables every remote audio track and sets its volume to 0 (iOS ignores the volume)
 * - Silences all GainNode boost paths (>100% volumes) via the audioBoostManager
 * - Also mutes the user's microphone (standard deafen behavior)
 *
 * When isDeafened is false:
 * - Restores each participant's per-user stored volume (from localStorage),
 *   including >100% boost levels, via the audioBoostManager
 * - Falls back to 100% if no stored volume exists
 *
 * This hook should be used once at the app level or in a persistent voice component.
 *
 * @example
 * // In your main voice component or App.tsx
 * useDeafenEffect();
 */
export const useDeafenEffect = () => {
  const { room } = useRoom();
  const { isDeafened } = useVoice();
  const timeoutRefs = useRef<ReturnType<typeof setTimeout>[]>([]);

  useEffect(() => {
    if (!room) return;

    // Mute all remote audio tracks (volume = 0)
    const muteAllRemoteAudio = () => {
      room.remoteParticipants.forEach((participant) => {
        participant.audioTrackPublications.forEach((publication) => {
          const { track } = publication;
          if (track && isBoostableAudioTrack(track) && isDeafenableAudioPublication(publication)) {
            track.setVolume(0);
            setTrackSilenced(track, true);
          }
        });
      });
    };

    // Restore per-user stored volumes (including >100% boost) for all remote audio tracks
    const restoreRemoteAudioVolumes = () => {
      room.remoteParticipants.forEach((participant) => {
        participant.audioTrackPublications.forEach((publication) => {
          const { track } = publication;
          if (track && isBoostableAudioTrack(track) && isDeafenableAudioPublication(publication)) {
            const volumePercent = remoteAudioPercent(participant.identity, publication);
            audioBoostManager.applyVolume(
              track,
              boostKey(participant.identity, publication.source),
              volumePercent,
            );
          }
        });
      });
    };

    // Apply current deafen state. The boost manager flag must flip first so
    // GainNode paths are silenced/restored consistently with track volumes.
    if (isDeafened) {
      audioBoostManager.setDeafened(true);
      muteAllRemoteAudio();
      logger.dev('[Voice] Deafened: muted all remote audio tracks');
    } else {
      audioBoostManager.setDeafened(false);
      restoreRemoteAudioVolumes();
      logger.dev('[Voice] Undeafened: restored per-user remote audio volumes');
    }

    // Handle new participants joining while deafened
    const handleParticipantConnected = () => {
      if (isDeafened) {
        const t = setTimeout(() => muteAllRemoteAudio(), 100);
        timeoutRefs.current.push(t);
      }
    };

    // Handle new track publications while deafened
    const handleTrackSubscribed = () => {
      if (isDeafened) {
        // At once, and again once the element is attached.
        muteAllRemoteAudio();
        const t = setTimeout(() => muteAllRemoteAudio(), 100);
        timeoutRefs.current.push(t);
      }
    };

    room.on('participantConnected', handleParticipantConnected);
    room.on('trackSubscribed', handleTrackSubscribed);

    // Cleanup
    return () => {
      room.off('participantConnected', handleParticipantConnected);
      room.off('trackSubscribed', handleTrackSubscribed);
      timeoutRefs.current.forEach(clearTimeout);
      timeoutRefs.current = [];
    };
  }, [room, isDeafened]);
};
