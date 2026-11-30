import type { Track } from 'livekit-client';
import { VOLUME_STORAGE_PREFIX, SCREENSHARE_VOLUME_STORAGE_PREFIX } from '../../constants/voice';
import { TRACK_SOURCE } from './livekitEvents';
import { audioBoostManager, boostKey } from './audioBoostManager';
import { isBoostableAudioTrack } from './isBoostableAudioTrack';

/** The two per-person audio sources with their own stored volume: the mic and a share's audio. */
export type ParticipantVolumeSource = 'voice' | 'share';

/** The boostable audio publication shape both LiveKit's and test fakes' maps have. */
export interface VolumeAudioPublication {
  track?: unknown;
  source: string | Track.Source;
}

export interface VolumeParticipant {
  audioTrackPublications: {
    forEach(callback: (publication: VolumeAudioPublication) => void): void;
  };
}

/** What applying a volume needs of a room: its people, by identity. Structural, so tests can fake it. */
export interface VolumeRoom {
  localParticipant?: { identity: string } | null;
  remoteParticipants: { get(identity: string): VolumeParticipant | undefined };
}

/** The per-source localStorage key a person's volume is stored under. */
export function volumeStorageKey(identity: string, source: ParticipantVolumeSource): string {
  const prefix = source === 'share' ? SCREENSHARE_VOLUME_STORAGE_PREFIX : VOLUME_STORAGE_PREFIX;
  return `${prefix}${identity}`;
}

/**
 * Reads the stored per-user volume for an audio source as a percent (0-200).
 * Returns null when unset or invalid. Values are stored as 0-2.0 floats under
 * a per-source localStorage prefix (mic vs screen share audio).
 *
 * IMPORTANT: this module is imported directly (statically) by AudioRenderer,
 * an always-mounted component — see livekitEvents.ts for why `Track` is a
 * type-only import here.
 */
export function getStoredVolumePercent(
  identity: string,
  source: Track.Source | string,
): number | null {
  const prefix =
    source === TRACK_SOURCE.ScreenShareAudio
      ? SCREENSHARE_VOLUME_STORAGE_PREFIX
      : VOLUME_STORAGE_PREFIX;
  try {
    const raw = localStorage.getItem(`${prefix}${identity}`);
    if (raw === null) return null;
    const parsed = parseFloat(raw);
    if (!Number.isFinite(parsed)) return null;
    return Math.round(Math.min(Math.max(parsed, 0), 2) * 100);
  } catch {
    // localStorage may throw in sandboxed/private environments
    return null;
  }
}

/**
 * Writes a person's volume for an audio source, as the 0-2.0 float classic
 * stores (percent / 100, clamped to 0-200 first). The persistent volume hooks
 * apply it on (re)subscribe; a live change is applied with
 * `applyParticipantVolume`.
 */
export function setStoredVolumePercent(
  identity: string,
  source: ParticipantVolumeSource,
  percent: number,
): void {
  const clamped = Math.min(Math.max(percent, 0), 200);
  try {
    localStorage.setItem(volumeStorageKey(identity, source), String(clamped / 100));
  } catch {
    // ignore storage errors
  }
}

/**
 * Applies a 0-200 percent volume to a person's matching audio publications
 * through the app-wide boost manager (it owns the GainNode wiring above 100%,
 * so the audible path outlives the control that changed it). Your own
 * publications are left alone; a volume is what you hear of someone else.
 */
export function applyParticipantVolume(
  room: VolumeRoom | null | undefined,
  identity: string,
  source: ParticipantVolumeSource,
  percent: number,
): void {
  if (!room || room.localParticipant?.identity === identity) return;
  const participant = room.remoteParticipants.get(identity);
  if (!participant) return;
  const wanted = source === 'share' ? TRACK_SOURCE.ScreenShareAudio : TRACK_SOURCE.Microphone;
  participant.audioTrackPublications.forEach((publication) => {
    if (publication.track && publication.source === wanted && isBoostableAudioTrack(publication.track)) {
      audioBoostManager.applyVolume(
        publication.track,
        boostKey(identity, publication.source),
        percent,
      );
    }
  });
}
