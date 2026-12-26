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

/** Once the call token is back, a join waits no longer than this for the channel: the call matters more. */
export const CHANNEL_BITRATE_GRACE_MS = 250;

/** The channel's current bitrate, asked of the server. Null when unset or unknown. */
export async function fetchChannelBitrate(channelId: string): Promise<number | null> {
  try {
    const channel = await queryClient.fetchQuery({
      ...channelsControllerFindOneOptions({ path: { id: channelId } }),
      staleTime: 0,
      retry: false,
    });
    return channel?.voiceBitrateKbps ?? null;
  } catch (error) {
    logger.warn('[Voice] Could not read the channel bitrate:', error);
    return null;
  }
}

/**
 * What a join does with that read once it has its token: a short wait, then
 * null. `useChannelBitrate` sets the rate after connecting.
 */
export async function channelBitrateWithinGrace(read: Promise<number | null>): Promise<number | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      read,
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), CHANNEL_BITRATE_GRACE_MS);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

/** The newest rate asked for in each room, and the end of its line of changes. */
const changes = new WeakMap<Room, { kbps: number | null; done: Promise<void> }>();

/**
 * Moves a running call to the channel's bitrate. The sender's parameters change
 * in place, so the sound is not interrupted. The room's and the publication's
 * options change too: a later publish (unmute after a muted join, a full
 * reconnect's republish) uses them.
 *
 * Changes run one after the other (Chromium rejects a `setParameters` that
 * overlaps another), and each one applies the newest rate asked for.
 */
export function applyChannelBitrate(room: Room, kbps: number | null): Promise<void> {
  const change = changes.get(room) ?? { kbps, done: Promise.resolve() };
  change.kbps = kbps;
  change.done = change.done.then(() => setMicBitrate(room, change.kbps));
  changes.set(room, change);
  return change.done;
}

/** Never rejects: a failed change is tried again by the next call. */
async function setMicBitrate(room: Room, kbps: number | null): Promise<void> {
  try {
    const settings = getCachedItem<VoiceSettings>(VOICE_SETTINGS_STORAGE_KEY);
    const { audioPreset } = getMicPublishDefaults(settings?.micQuality, kbps);
    room.options.publishDefaults = { ...room.options.publishDefaults, audioPreset };

    const mic = room.localParticipant.getTrackPublication(TRACK_SOURCE.Microphone as Track.Source);
    if (!mic) return;
    if (mic.options) mic.options = { ...mic.options, audioPreset };
    const sender = mic.track?.sender;
    if (!sender) return;
    // The sender says what is really being sent: the options can be ahead of it.
    const parameters = sender.getParameters();
    const encoding = parameters.encodings?.[0];
    if (!encoding || encoding.maxBitrate === audioPreset.maxBitrate) return;
    encoding.maxBitrate = audioPreset.maxBitrate;
    await sender.setParameters(parameters);
  } catch (error) {
    logger.warn('[Voice] Could not change the microphone bitrate:', error);
  }
}
