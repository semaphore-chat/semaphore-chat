import type { Track } from 'livekit-client';
import { VOLUME_STORAGE_PREFIX, SCREENSHARE_VOLUME_STORAGE_PREFIX } from '../../constants/voice';
import { TRACK_SOURCE } from './livekitEvents';
import { audioBoostManager, boostKey } from './audioBoostManager';
import { isBoostableAudioTrack } from './isBoostableAudioTrack';
import { getSoundboardVolume } from './soundboardVolume';

/** The two per-person audio sources with their own stored volume: the mic and a share's audio. */
export type ParticipantVolumeSource = 'voice' | 'share';

/** The boostable audio publication shape both LiveKit's and test fakes' maps have. */
export interface VolumeAudioPublication {
  track?: unknown;
  source: string | Track.Source;
  trackName?: string;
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

/** Suffix of the key holding the value an unmute restores (the last non-zero volume). */
const RESTORE_SUFFIX = ':last';

/** The per-source localStorage key a person's volume is stored under. */
export function volumeStorageKey(identity: string, source: ParticipantVolumeSource): string {
  const prefix = source === 'share' ? SCREENSHARE_VOLUME_STORAGE_PREFIX : VOLUME_STORAGE_PREFIX;
  return `${prefix}${identity}`;
}

const listeners = new Set<() => void>();

/**
 * Subscribes to changes this module writes to a stored volume (any writer,
 * classic's menus included). Returns the unsubscribe. Components read the
 * value with `useSyncExternalStore`, so several controls for one person — the
 * menu, the share's button — always show the same value.
 */
export function subscribeVolumeStorage(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

const SOUNDBOARD_MUTED_PREFIX = 'soundboard-muted:';

/** "Mute soundboard" for one person, on this device. */
export function isSoundboardMuted(identity: string): boolean {
  try {
    return localStorage.getItem(`${SOUNDBOARD_MUTED_PREFIX}${identity}`) !== null;
  } catch {
    return false;
  }
}

export function setSoundboardMuted(identity: string, muted: boolean): void {
  try {
    if (muted) localStorage.setItem(`${SOUNDBOARD_MUTED_PREFIX}${identity}`, '1');
    else localStorage.removeItem(`${SOUNDBOARD_MUTED_PREFIX}${identity}`);
  } catch {
    // ignore storage errors
  }
  for (const listener of listeners) listener();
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
 * Reads the value an unmute restores (the last volume above 0) as a percent
 * (0-200), or null when unset or invalid. Kept beside the current value so a
 * mute and a reload still restore it.
 */
export function getStoredRestorePercent(
  identity: string,
  source: ParticipantVolumeSource,
): number | null {
  try {
    const raw = localStorage.getItem(`${volumeStorageKey(identity, source)}${RESTORE_SUFFIX}`);
    if (raw === null) return null;
    const parsed = parseFloat(raw);
    return Number.isFinite(parsed) ? Math.round(Math.min(Math.max(parsed, 0), 2) * 100) : null;
  } catch {
    return null;
  }
}

/**
 * Writes a person's volume for an audio source, as the 0-2.0 float classic
 * stores (percent / 100, clamped to 0-200 first), and — for any value above 0 —
 * that value as the one an unmute restores. Every writer goes through here, so
 * classic's menus keep the restore value current too. The persistent volume
 * hooks apply it on (re)subscribe; a live change is applied with
 * `applyParticipantVolume`.
 */
export function setStoredVolumePercent(
  identity: string,
  source: ParticipantVolumeSource,
  percent: number,
): void {
  const clamped = Math.min(Math.max(percent, 0), 200);
  try {
    const key = volumeStorageKey(identity, source);
    localStorage.setItem(key, String(clamped / 100));
    if (clamped > 0) localStorage.setItem(`${key}${RESTORE_SUFFIX}`, String(clamped / 100));
  } catch {
    // ignore storage errors
  }
  for (const listener of listeners) listener();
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
    if (!publication.track || !isBoostableAudioTrack(publication.track)) return;
    // Their soundboard track follows the voice volume too (scaled by the soundboard's own).
    if (source === 'voice' && publication.trackName === 'soundboard') {
      audioBoostManager.applyVolume(
        publication.track,
        boostKey(identity, publication.source),
        isSoundboardMuted(identity) ? 0 : Math.round((percent * getSoundboardVolume()) / 100),
      );
    } else if (publication.source === wanted) {
      audioBoostManager.applyVolume(
        publication.track,
        boostKey(identity, publication.source),
        percent,
      );
    }
  });
}
