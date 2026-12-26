/**
 * The bitrate a voice channel sets for its members' microphones
 * (`voiceBitrateKbps`, edited in the channel's settings). Null keeps each
 * person's own Settings → Voice & Video quality, as do DM calls.
 */
import type { Room, Track } from 'livekit-client';
import { channelsControllerFindOneOptions } from '../../api-client/@tanstack/react-query.gen';
import { queryClient } from '../../queryClient';
import { getCachedItem } from '../../utils/storage';
import { VOICE_SETTINGS_STORAGE_KEY } from './soundboardVolume';
import type { VoiceSettings } from '../../hooks/useVoiceSettings';
import { getMicPublishDefaults } from '../../utils/voiceQuality';
import { logger } from '../../utils/logger';
import { TRACK_SOURCE } from './livekitEvents';

/** A join waits no longer than this for the channel: the call matters more. */
export const CHANNEL_BITRATE_TIMEOUT_MS = 3000;

/** The channel's current bitrate, asked of the server. Null when unset or unknown. */
export async function fetchChannelBitrate(channelId: string): Promise<number | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const channel = await Promise.race([
      queryClient.fetchQuery({ ...channelsControllerFindOneOptions({ path: { id: channelId } }), staleTime: 0, retry: false }),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), CHANNEL_BITRATE_TIMEOUT_MS);
      }),
    ]);
    return channel?.voiceBitrateKbps ?? null;
  } catch (error) {
    logger.warn('[Voice] Could not read the channel bitrate:', error);
    return null;
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Moves a running call to the channel's bitrate. The sender's parameters change
 * in place, so the sound is not interrupted. The room's and the publication's
 * options change too: a later publish (unmute after a muted join, a full
 * reconnect's republish) uses them.
 */
export async function applyChannelBitrate(room: Room, kbps: number | null): Promise<void> {
  const settings = getCachedItem<VoiceSettings>(VOICE_SETTINGS_STORAGE_KEY);
  const { audioPreset } = getMicPublishDefaults(settings?.micQuality, kbps);
  if (room.options.publishDefaults?.audioPreset?.maxBitrate === audioPreset.maxBitrate) return;
  room.options.publishDefaults = { ...room.options.publishDefaults, audioPreset };

  const mic = room.localParticipant.getTrackPublication(TRACK_SOURCE.Microphone as Track.Source);
  if (!mic) return;
  if (mic.options) mic.options = { ...mic.options, audioPreset };
  const sender = mic.track?.sender;
  if (!sender) return;
  try {
    const parameters = sender.getParameters();
    if (!parameters.encodings?.[0]) return;
    parameters.encodings[0].maxBitrate = audioPreset.maxBitrate;
    await sender.setParameters(parameters);
  } catch (error) {
    // The next join picks it up.
    logger.warn('[Voice] Could not change the microphone bitrate:', error);
  }
}
