/**
 * Soundboard sounds as events (#1309), for the call you are in: plays what others send, stops it for the reasons
 * that stop it, and preloads the community's sounds. Your own presses go through `playSoundboard` (voiceActions),
 * from the POST's answer. Mounted by VoiceSessionEffects, above every layout.
 */
import { useEffect, useMemo } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { ServerEvents } from '@semaphore-chat/shared';
import { soundboardControllerListCommunitySoundsOptions } from '../api-client/@tanstack/react-query.gen';
import { useVoice, VoiceSessionType } from '../contexts/VoiceContext';
import { useRoom } from './useRoom';
import { useCurrentUser } from './useCurrentUser';
import { useServerMutedVoiceUsers } from './useServerMutedVoiceUsers';
import { useBlockedUsers } from '../data/friends';
import { useServerEvent } from '../socket-hub/useServerEvent';
import { soundEvents, soundEventPlayer } from '../features/voice/soundEventPlayer';
import {
  getSoundboardVolume,
  subscribeSoundboardVolume,
} from '../features/voice/soundboardVolume';
import { subscribeVolumeStorage } from '../features/voice/volumeStorage';
import { remoteAudioPercent } from '../features/voice/remoteVolume';
import { audioBoostManager, boostKey } from '../features/voice/audioBoostManager';
import { isBoostableAudioTrack } from '../features/voice/isBoostableAudioTrack';
import { SOUNDBOARD_TRACK_NAME } from '../features/voice/soundboardPlayer';
import { getCachedItem } from '../utils/storage';
import { logger } from '../utils/logger';

/** How long after joining the sounds are preloaded, so the join itself comes first. */
export const PRELOAD_DELAY_MS = 3_000;
const DEVICE_PREFERENCES_KEY = 'semaphore_device_preferences';

export function useSoundboardEvents(): void {
  const { contextType, currentChannelId, communityId, isDeafened, selectedAudioOutputId } = useVoice();
  const { room } = useRoom();
  const { user } = useCurrentUser();
  const queryClient = useQueryClient();
  const channelId = contextType === VoiceSessionType.Channel ? currentChannelId : null;
  const selfId = user?.id ?? null;

  useEffect(() => {
    soundEvents.setCall(channelId, communityId, selfId);
  }, [channelId, communityId, selfId]);
  useEffect(() => () => soundEvents.setCall(null, null, null), []);

  const serverMuted = useServerMutedVoiceUsers(channelId);
  useEffect(() => {
    soundEvents.setBlocked(serverMuted);
  }, [serverMuted, channelId]);

  // Entrance sounds of people you blocked stay silent. Until the list is loaded nobody counts as blocked.
  const { blocked } = useBlockedUsers(channelId !== null);
  const blockedIds = useMemo(() => new Set(blocked.map((person) => person.id)), [blocked]);
  useEffect(() => {
    soundEvents.setPeopleBlocked(blockedIds);
  }, [blockedIds]);

  // Overall volume and deafen (the master gain), per-person volume and mute, on playing sounds and on the
  // `soundboard` tracks of the old way.
  useEffect(() => {
    const apply = () => {
      soundEventPlayer.setOutput(getSoundboardVolume(), isDeafened);
      soundEvents.refreshGains();
      room?.remoteParticipants?.forEach((participant) => {
        participant.audioTrackPublications.forEach((publication) => {
          const { track } = publication;
          if (publication.trackName !== SOUNDBOARD_TRACK_NAME || !track || !isBoostableAudioTrack(track)) return;
          if (isDeafened) return;
          audioBoostManager.applyVolume(
            track,
            boostKey(participant.identity, publication.source),
            remoteAudioPercent(participant.identity, publication),
          );
        });
      });
    };
    apply();
    const offVolume = subscribeSoundboardVolume(apply);
    const offPeople = subscribeVolumeStorage(apply);
    return () => {
      offVolume();
      offPeople();
    };
  }, [room, isDeafened]);

  // The chosen speaker; the state follows device changes during the call.
  useEffect(() => {
    soundEventPlayer.setSink(
      selectedAudioOutputId ??
        getCachedItem<{ audioOutputDeviceId?: string }>(DEVICE_PREFERENCES_KEY)?.audioOutputDeviceId,
    );
  }, [selectedAudioOutputId]);

  useEffect(() => {
    if (!channelId || !communityId) return;
    let cancelled = false;
    const timer = setTimeout(() => {
      void (async () => {
        if (getSoundboardVolume() === 0) return;
        try {
          const sounds = await queryClient.fetchQuery(
            soundboardControllerListCommunitySoundsOptions({ path: { communityId } }),
          );
          for (const sound of sounds) {
            if (cancelled) return;
            try {
              if (!(await soundEventPlayer.preload(sound.fileId))) return;
            } catch (error) {
              logger.debug(`[Soundboard] Could not preload ${sound.fileId}`, error);
            }
          }
        } catch (error) {
          // No READ_SOUNDBOARD_SOUND, or offline: sounds are fetched when played.
          logger.debug('[Soundboard] Preload skipped', error);
        }
      })();
    }, PRELOAD_DELAY_MS);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
    // `room`: a rejoin dropped the cache with the old room.
  }, [room, channelId, communityId, queryClient]);

  useServerEvent(ServerEvents.SOUNDBOARD_SOUND_PLAYED, (payload) => {
    void soundEvents.received(payload);
  });
  useServerEvent(ServerEvents.SOUNDBOARD_SOUND_STOPPED, (payload) => {
    if (payload.channelId === channelId) soundEvents.stopped(payload);
  });
  useServerEvent(ServerEvents.VOICE_CHANNEL_USER_LEFT, (payload) => {
    if (payload.channelId === channelId) soundEvents.stopUser(payload.userId);
  });
  useServerEvent(ServerEvents.VOICE_CHANNEL_USER_UPDATED, (payload) => {
    if (payload.channelId === channelId && payload.user.isServerMuted) soundEvents.stopUser(payload.userId);
  });
  useServerEvent(ServerEvents.USER_TIMED_OUT, (payload) => {
    soundEvents.timedOut(payload);
  });
}
