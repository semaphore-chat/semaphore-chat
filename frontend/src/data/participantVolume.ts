/**
 * One person's audio volume for the Lounge's voice stage: the mic ("User
 * volume") or a share's audio ("Stream volume"), 0-200%.
 *
 * The storage and the live application are the classic app's
 * (`volumeStorage`), so the two shells always agree on the current value:
 * the same localStorage keys and 0-2.0 floats, and the same app-wide
 * `audioBoostManager` path for volumes above 100%. `useRemoteVolumeEffect`
 * re-applies a stored volume when a track is (re)subscribed, so writing the
 * stored value plus applying it live covers a track that arrives later.
 *
 * "Mute for me" is volume 0 that remembers what to restore, as classic's
 * menu and share control do; the value to restore is kept alongside (a mute
 * and a reload still restore it), while the current value stays under the
 * classic key.
 *
 * Headless: no UI imports (see the `src/data` lint block in eslint.config.js),
 * no livekit-client values (types only).
 */
import { useCallback, useContext, useRef, useState } from 'react';
import { VoiceStateContext } from '../contexts/VoiceContext';
import { useOptionalRoom } from '../hooks/useRoom';
import { useParticipantTracks } from '../hooks/useParticipantTracks';
import { TRACK_SOURCE } from '../features/voice/livekitEvents';
import {
  applyParticipantVolume,
  getStoredVolumePercent,
  setStoredVolumePercent,
  volumeStorageKey,
  type ParticipantVolumeSource,
} from '../features/voice/volumeStorage';

export interface ParticipantVolume {
  /** 0-200. */
  percent: number;
  setPercent(percent: number): void;
  /** Volume is 0 ("mute for me"), not the person's own mute. */
  muted: boolean;
  toggleMuted(): void;
  /** They publish audio for this source (the share has audio; the mic is published). */
  hasTrack: boolean;
}

const RESTORE_SUFFIX = ':last';

function readRestorePercent(identity: string, source: ParticipantVolumeSource): number | null {
  try {
    const raw = localStorage.getItem(`${volumeStorageKey(identity, source)}${RESTORE_SUFFIX}`);
    if (raw === null) return null;
    const parsed = parseFloat(raw);
    return Number.isFinite(parsed) ? Math.round(Math.min(Math.max(parsed, 0), 2) * 100) : null;
  } catch {
    return null;
  }
}

function writeRestorePercent(
  identity: string,
  source: ParticipantVolumeSource,
  percent: number,
): void {
  try {
    localStorage.setItem(`${volumeStorageKey(identity, source)}${RESTORE_SUFFIX}`, String(percent / 100));
  } catch {
    // ignore storage errors
  }
}

export function useParticipantVolume(
  identity: string,
  source: ParticipantVolumeSource,
): ParticipantVolume {
  const room = useOptionalRoom()?.room ?? null;
  const deafened = useContext(VoiceStateContext)?.isDeafened ?? false;
  const { participant } = useParticipantTracks(identity);

  const [percent, setPercentState] = useState(
    () => getStoredVolumePercent(identity, source === 'share' ? TRACK_SOURCE.ScreenShareAudio : TRACK_SOURCE.Microphone) ?? 100,
  );
  // The value an unmute restores. A mute keeps it; a slider value above 0 replaces it.
  const restoreRef = useRef(
    percent > 0 ? percent : readRestorePercent(identity, source) ?? 100,
  );

  const setPercent = useCallback(
    (next: number) => {
      const clamped = Math.round(Math.min(Math.max(next, 0), 200));
      setPercentState(clamped);
      setStoredVolumePercent(identity, source, clamped);
      if (clamped > 0) {
        restoreRef.current = clamped;
        writeRestorePercent(identity, source, clamped);
      }
      // Deafened audio is silenced by useDeafenEffect; the stored volume is
      // applied when it ends, so a change now must not unmute the room.
      if (!deafened) applyParticipantVolume(room, identity, source, clamped);
    },
    [deafened, identity, room, source],
  );

  const toggleMuted = useCallback(() => {
    setPercent(percent === 0 ? (restoreRef.current > 0 ? restoreRef.current : 100) : 0);
  }, [percent, setPercent]);

  let hasTrack = false;
  if (participant) {
    const wanted = source === 'share' ? TRACK_SOURCE.ScreenShareAudio : TRACK_SOURCE.Microphone;
    participant.audioTrackPublications.forEach((publication) => {
      if (publication.source === wanted) hasTrack = true;
    });
  }

  return { percent, setPercent, muted: percent === 0, toggleMuted, hasTrack };
}
