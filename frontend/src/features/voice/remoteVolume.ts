/**
 * The volume (percent, 0 to 200) you hear one remote audio publication at. A `soundboard` track (#1309) follows the
 * person's voice volume, the overall soundboard volume and "Mute soundboard". No livekit-client values here.
 */
import type { Track } from 'livekit-client';
import { SOUNDBOARD_TRACK_NAME } from './soundboardPlayer';
import { getSoundboardVolume } from './soundboardVolume';
import { getStoredVolumePercent, isSoundboardMuted } from './volumeStorage';
import { TRACK_SOURCE } from './livekitEvents';

export function remoteAudioPercent(
  identity: string,
  publication: { source: Track.Source | string; trackName?: string },
): number {
  if (publication.trackName !== SOUNDBOARD_TRACK_NAME) {
    return getStoredVolumePercent(identity, publication.source) ?? 100;
  }
  if (isSoundboardMuted(identity)) return 0;
  const voice = getStoredVolumePercent(identity, TRACK_SOURCE.Microphone) ?? 100;
  return Math.round((voice * getSoundboardVolume()) / 100);
}
